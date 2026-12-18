//! Single-account portal client. Never propagate reqwest errors (URLs contain secrets).
mod srun;
use reqwest::Client;
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use szu_network::{bounded, confirmed_client};

const CHALLENGE: &str = "https://net.szu.edu.cn/cgi-bin/get_challenge";
const PORTAL: &str = "https://net.szu.edu.cn/cgi-bin/srun_portal";
const DORM: &str = "http://172.30.255.42:801/eportal/portal/login";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Invalid,
    Transient,
    Blocked,
    AddressMismatch,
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
    url: &str,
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

fn valid_challenge(value: &Value, ip: &str) -> bool {
    let ok = value["error"].as_str().or(value["res"].as_str()) == Some("ok");
    ok && ["res", "error"]
        .iter()
        .all(|k| value.get(k).is_none_or(|s| s == "ok"))
        && value["client_ip"].as_str().or(value["online_ip"].as_str()) == Some(ip)
        && value.get("online_ip").is_none_or(|s| s == "" || s == ip)
}
async fn teaching(
    client: &Client,
    user: &str,
    password: &str,
    ip: &str,
    point: &szu_network::AccessPoint,
    endpoints: (&str, &str),
) -> Option<Outcome> {
    let ts = timestamp()?;
    let challenge = request(
        client,
        endpoints.0,
        &format!("jQuery112404953340710317169_{ts}"),
        &[("username", user), ("ip", ip), ("_", &ts)],
    )
    .await?;
    if !valid_challenge(&challenge, ip) {
        return Some(Outcome::AddressMismatch);
    }
    let token = challenge.get("challenge")?.as_str()?;
    if !(16..=128).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let (info, hash, checksum) = srun::payload(user, password, ip, token, &point.id);
    let ts = timestamp()?;
    let password_hash = format!("{{MD5}}{hash}");
    let mut params = vec![
        ("action", "login"),
        ("username", user),
        ("password", password_hash.as_str()),
        ("ac_id", point.id.as_str()),
        ("ip", ip),
        ("chksum", &checksum),
        ("info", &info),
        ("n", "200"),
        ("type", "1"),
        ("os", "windows+10"),
        ("name", "windows"),
        ("double_stack", "0"),
        ("_", &ts),
    ];
    let controller = point.controller.map(|v| v.to_string());
    if let Some(ref addr) = controller {
        params.push(("ac-ip", addr));
    }
    request(
        client,
        endpoints.1,
        &format!("jQuery11240645308969735664_{ts}"),
        &params,
    )
    .await
    .map(|v| interpret("teaching", &v))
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
        let Some((ip, client, access)) = confirmed_client(zone, network_id, limit, timeout).await
        else {
            return Outcome::Blocked;
        };
        let ip = ip.to_string();
        let result = match zone {
            "teaching" => {
                let Some(point) = access else {
                    return Outcome::Blocked;
                };
                return teaching(
                    &client,
                    username,
                    password,
                    &ip,
                    &point,
                    (CHALLENGE, PORTAL),
                )
                .await
                .unwrap_or(Outcome::Transient);
            }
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
    fn challenge_must_match_route() {
        let ip = "10.1.1.2";
        assert!(valid_challenge(&json!({"error":"ok","client_ip":ip}), ip));
        for bad in [
            json!({"error":"ok","client_ip":"10.1.1.3"}),
            json!({"error":"ok"}),
            json!({"error":"ok","res":"fail","client_ip":ip}),
        ] {
            assert!(!valid_challenge(&bad, ip));
        }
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

#[cfg(test)]
#[path = "../../../tests/mock_portal.rs"]
mod mock;
#[tokio::test]
async fn mock_login_checks_challenge_before_submission() {
    for valid in [true, false] {
        let mut steps = vec![(
            "/challenge",
            if valid {
                r#"{"error":"ok","challenge":"0123456789abcdef","client_ip":"10.0.0.2"}"#
            } else {
                r#"{"error":"ok","challenge":"0123456789abcdef","client_ip":"10.0.0.3"}"#
            },
        )];
        if valid {
            steps.push(("ac_id=37", r#"{"error":"ok"}"#));
        }
        let (base, task) = mock::server(steps);
        let point = szu_network::AccessPoint {
            id: "37".into(),
            controller: None,
        };
        let c = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let outcome = teaching(
            &c,
            "mock",
            "mock-password",
            "10.0.0.2",
            &point,
            (&format!("{base}/challenge"), &format!("{base}/login")),
        )
        .await;
        assert_eq!(
            outcome,
            Some(if valid {
                Outcome::Accepted
            } else {
                Outcome::AddressMismatch
            })
        );
        task.join().unwrap();
    }
}
