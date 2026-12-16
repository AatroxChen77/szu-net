//! Single-account portal client. Never propagate reqwest errors (URLs contain secrets).
mod srun;
use reqwest::Client;
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use szu_network::{bounded, confirmed_source, direct};

const CHALLENGE: &str = "https://net.szu.edu.cn/cgi-bin/get_challenge";
const PORTAL: &str = "https://net.szu.edu.cn/cgi-bin/srun_portal";
const DORM: &str = "http://172.30.255.42:801/eportal/portal/login";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Invalid,
    Transient,
    Blocked,
}

fn decode(bytes: &[u8], callback: &str) -> Option<Value> {
    let text = std::str::from_utf8(bytes)
        .ok()?
        .trim()
        .trim_end_matches(';')
        .trim();
    let json = if text.starts_with('{') {
        text
    } else {
        text.strip_prefix(callback)?
            .trim()
            .strip_prefix('(')?
            .strip_suffix(')')?
    };
    let parsed: Value = serde_json::from_str(json).ok()?;
    parsed.is_object().then_some(parsed)
}

async fn request(
    client: &Client,
    url: &'static str,
    callback: &str,
    params: &[(&str, &str)],
) -> Option<Value> {
    let response = client
        .get(url)
        .query(&[("callback", callback)])
        .query(params)
        .send()
        .await
        .ok()?;
    decode(&bounded(response, 16384).await?, callback)
}

fn timestamp() -> Option<String> {
    Some(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis()
            .to_string(),
    )
}

async fn teaching(client: &Client, user: &str, password: &str, ip: &str) -> Option<Value> {
    let ts = timestamp()?;
    let challenge = request(
        client,
        CHALLENGE,
        &format!("jQuery112404953340710317169_{ts}"),
        &[("username", user), ("ip", ip), ("_", &ts)],
    )
    .await?;
    let token = challenge.get("challenge")?.as_str()?;
    if !(16..=128).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let (info, hash, checksum) = srun::payload(user, password, ip, token);
    let ts = timestamp()?;
    request(
        client,
        PORTAL,
        &format!("jQuery11240645308969735664_{ts}"),
        &[
            ("action", "login"),
            ("username", user),
            ("password", &format!("{{MD5}}{hash}")),
            ("ac_id", "12"),
            ("ip", ip),
            ("chksum", &checksum),
            ("info", &info),
            ("n", "200"),
            ("type", "1"),
            ("os", "windows+10"),
            ("name", "windows"),
            ("double_stack", "0"),
            ("_", &ts),
        ],
    )
    .await
}

async fn dorm(client: &Client, user: &str, password: &str, ip: &str) -> Option<Value> {
    request(
        client,
        DORM,
        "dr1003",
        &[
            ("login_method", "1"),
            ("user_account", &format!(",0,{user}")),
            ("user_password", password),
            ("wlan_user_ip", ip),
            ("jsVersion", "4.1.3"),
        ],
    )
    .await
}

fn interpret(zone: &str, data: &Value) -> Outcome {
    for key in ["error_msg", "msg", "error", "res", "suc_msg"] {
        let Some(text) = data.get(key).and_then(Value::as_str) else {
            continue;
        };
        let msg = text.to_ascii_lowercase();
        if [
            "密码错误",
            "密码不正确",
            "用户名或密码",
            "账号或密码错误",
            "invalid credentials",
            "password error",
            "incorrect password",
            "invalid password",
            "e2531",
            "e2553",
        ]
        .iter()
        .any(|s| msg.contains(s))
        {
            return Outcome::Invalid;
        }
        if msg.contains("已经在线") || msg.contains("already online") || msg == "ip_already_online"
        {
            return Outcome::Accepted;
        }
    }
    match zone {
        "dorm" if data["result"] == 1 || data["msg"] == "成功" => Outcome::Accepted,
        "teaching"
            if data["error"] == "ok" || data["suc_msg"].as_str().is_some_and(|v| !v.is_empty()) =>
        {
            Outcome::Accepted
        }
        _ => Outcome::Transient,
    }
}

fn authorized(zone: &str, id: &str, consent: Option<&str>) -> bool {
    !id.is_empty() && (zone == "teaching" || (zone == "dorm" && consent == Some(id)))
}

pub async fn login(
    zone: &str,
    username: &str,
    password: &str,
    network_id: &str,
    dorm_network: Option<&str>,
    timeout: Duration,
) -> Outcome {
    if !authorized(zone, network_id, dorm_network)
        || username.is_empty()
        || password.is_empty()
        || username.len() > 256
        || password.len() > 1024
    {
        return Outcome::Blocked;
    }
    tokio::time::timeout(timeout, async {
        let limit = (timeout / 2).min(Duration::from_secs(5));
        let Some(ip) = confirmed_source(zone, network_id, limit).await else {
            return Outcome::Blocked;
        };
        let Some(client) = direct(ip, timeout) else {
            return Outcome::Transient;
        };
        let ip = ip.to_string();
        let result = match zone {
            "teaching" => teaching(&client, username, password, &ip).await,
            "dorm" => dorm(&client, username, password, &ip).await,
            _ => return Outcome::Blocked,
        };
        result
            .map(|data| interpret(zone, &data))
            .unwrap_or(Outcome::Transient)
    })
    .await
    .unwrap_or(Outcome::Transient)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn consent_is_network_specific() {
        assert!(!authorized("auto", "id", Some("id")));
        assert!(!authorized("dorm", "id", Some("other")));
        assert!(!authorized("dorm", "id", None));
        assert!(!authorized("dorm", "", Some("")));
        assert!(authorized("dorm", "id", Some("id")));
        assert!(authorized("teaching", "id", None));
    }
    #[test]
    fn strict_jsonp() {
        let response = br#"dr1003({"result":1});"#;
        assert!(decode(response, "other").is_none());
        assert!(decode(br#"dr1003({"result":1});bad()"#, "dr1003").is_none());
        assert!(decode(b"<html>already online</html>", "dr1003").is_none());
        assert_eq!(
            interpret("dorm", &decode(response, "dr1003").unwrap()),
            Outcome::Accepted
        );
    }
    #[test]
    fn outcomes() {
        assert_eq!(
            interpret("dorm", &json!({"result":0,"msg":"密码错误"})),
            Outcome::Invalid
        );
        assert_eq!(
            interpret("dorm", &json!({"result":0,"msg":"已经在线"})),
            Outcome::Accepted
        );
        assert_eq!(
            interpret("teaching", &json!({"suc_msg":"login_ok"})),
            Outcome::Accepted
        );
        assert_eq!(
            interpret("teaching", &json!({"error_msg":"E2531"})),
            Outcome::Invalid
        );
        assert_eq!(
            interpret("teaching", &json!({"error_msg":"server busy"})),
            Outcome::Transient
        );
    }
}
