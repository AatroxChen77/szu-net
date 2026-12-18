//! Untrusted IPv4 intercepts may identify a page, never a login destination.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Index(u32),
    Ac(u32),
}

fn number(s: &str) -> Option<u32> {
    if valid_id(s) {
        s.parse().ok()
    } else {
        None
    }
}

pub(super) fn from_headers(headers: &reqwest::header::HeaderMap, ip: Ipv4Addr) -> Signal {
    let server = headers
        .get("server")
        .and_then(|s| s.to_str().ok())
        .is_some_and(|s| s.trim().to_ascii_lowercase().starts_with("srun"));
    let mut locations = headers.get_all("location").iter();
    match (
        locations.next().and_then(|h| h.to_str().ok()),
        locations.next(),
    ) {
        (Some(raw), None) => classify(raw, ip, server),
        _ => Signal::Foreign,
    }
}

fn classify(raw: &str, ip: Ipv4Addr, server: bool) -> Signal {
    let original = redirect(raw);
    if original != Signal::Foreign || !server || !ip.is_private() {
        return original;
    }
    let Ok(u) = Url::parse(raw) else {
        return original;
    };
    if !matches!(u.scheme(), "http" | "https")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || !u
            .host_str()
            .and_then(|h| h.parse::<Ipv4Addr>().ok())
            .is_some_and(|addr| addr.is_private() && addr != ip && addr != DORM)
    {
        return original;
    }
    let mut peer = None;
    let mut ac = None;
    for (key, value) in u.query_pairs() {
        match key.to_ascii_lowercase().as_str() {
            "user_ip" | "userip" | "wlanuserip" | "wlan_user_ip" | "ip" if peer.is_none() => {
                if value.parse::<Ipv4Addr>() != Ok(ip) {
                    return original;
                }
                peer = Some(ip);
            }
            "ac_id" | "acid" if ac.is_none() => {
                let Some(id) = number(&value) else {
                    return original;
                };
                ac = Some(id);
            }
            "user_ip" | "userip" | "wlanuserip" | "wlan_user_ip" | "ip" | "ac_id" | "acid" => {
                return original
            }
            _ => {}
        }
    }
    if peer.is_none() {
        return original;
    }
    let path = u.path().to_ascii_lowercase();
    let entry = match path.as_str() {
        "/srun_portal_pc" | "/srun_portal_phone" | "/srun_portal" | "/index.html" | "/" => {
            ac.map(Entry::Ac)
        }
        _ => path
            .strip_prefix("/index_")
            .and_then(|p| p.strip_suffix(".html"))
            .and_then(number)
            .map(Entry::Index),
    };
    entry.map(Signal::Srun).unwrap_or(original)
}

pub(super) fn candidate(
    signals: (Option<Signal>, Option<Signal>),
    zone: &str,
    session: Session,
) -> Option<Entry> {
    if !matches!(zone, "auto" | "teaching") || session != Session::Unknown {
        return None;
    }
    let mut entry = None;
    for signal in [signals.0, signals.1].into_iter().flatten() {
        match signal {
            Signal::Srun(e) if entry.is_none() || entry == Some(e) => entry = Some(e),
            Signal::Transport
            | Signal::Miss
            | Signal::Timeout
            | Signal::Dns
            | Signal::Portal("teaching") => {}
            _ => return None,
        }
    }
    entry
}

// Rebuild a fixed-origin request from an integer only. Do not forward any
// HTTP query, client identifier, address, MAC, controller or redirect target.
pub(super) async fn verify(
    client: &Client,
    base: &str,
    ip: Ipv4Addr,
    entry: Entry,
) -> Option<AccessPoint> {
    match entry {
        Entry::Index(id) => discover_index(client, base, ip, id).await,
        Entry::Ac(id) => {
            confirm_page(
                client,
                base,
                ip,
                AccessPoint {
                    id: id.to_string(),
                    controller: None,
                },
            )
            .await
        }
    }
}

pub(super) async fn verify_on_route(
    route: &Route,
    limit: Duration,
    entry: Entry,
) -> Option<AccessPoint> {
    let (addresses, _) = route.resolve(TEACHING_HOST, 443, limit).await?;
    let client = builder(route.ip, limit)
        .resolve_to_addrs(TEACHING_HOST, &addresses)
        .build()
        .ok()?;
    verify(&client, BASE, route.ip, entry).await
}
#[cfg(test)]
mod tests {
    use super::*;
    const SRC: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);
    const FEEDBACK: &str =
        "http://172.31.63.36/index_12.html?vlan_id1=0&vlan_id2=0&mac=redacted&user_ip=10.0.0.2";

    #[test]
    fn recognize_scoped_variants() {
        for (url, entry) in [
            (FEEDBACK, Entry::Index(12)),
            (
                "http://172.31.0.7:8080/index_37.html?user_ip=10.0.0.2",
                Entry::Index(37),
            ),
            (
                "https://10.0.0.7/srun_portal_pc?ac_id=31&wlanuserip=10.0.0.2",
                Entry::Ac(31),
            ),
            (
                "http://192.168.5.6/srun_portal_phone?ac_id=45&user_ip=10.0.0.2",
                Entry::Ac(45),
            ),
        ] {
            assert_eq!(classify(url, SRC, true), Signal::Srun(entry));
        }
        for url in [
            "http://172.31.0.7/index_12.html?user_ip=10.0.0.3",
            "http://172.31.0.7/index_12.html?user_ip=10.0.0.2&user_ip=10.0.0.2",
            "http://172.31.0.7/index_12.html?user_ip=10.0.0.2&ac_id=0",
            "http://172.31.0.7/index_0.html?user_ip=10.0.0.2",
            "http://172.31.0.7/index_12.html.evil?user_ip=10.0.0.2",
            "http://user@172.31.0.7/index_12.html?user_ip=10.0.0.2",
            "http://net.szu.edu.cn.evil.invalid/index_12.html?user_ip=10.0.0.2",
            "http://127.0.0.1/index_12.html?user_ip=10.0.0.2",
        ] {
            assert!(!matches!(classify(url, SRC, true), Signal::Srun(_)));
        }
        assert_eq!(classify(FEEDBACK, SRC, false), Signal::Foreign);
        assert_eq!(
            classify("http://172.30.255.42:801/", SRC, true),
            Signal::Portal("dorm")
        );
    }

    #[tokio::test]
    async fn replay_reset_then_srun_with_unavailable_status() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("server", "SrunServer1.0".parse().unwrap());
        headers.insert("location", FEEDBACK.parse().unwrap());
        let hint = from_headers(&headers, SRC);
        headers.append("location", FEEDBACK.parse().unwrap());
        assert_eq!(from_headers(&headers, SRC), Signal::Foreign);
        let signals = (Some(Signal::Transport), Some(hint));
        let entry = candidate(signals, "auto", Session::Unknown).unwrap();
        let (base, task) = mock::server(vec![
            (
                "/index_12.html HTTP/",
                r#"<meta content="0;URL=/srun_portal_pc?ac_id=37">"#,
            ),
            (
                "/srun_portal_pc?ac_id=37 HTTP/",
                "var CONFIG={acid:'37',ip:'10.0.0.2'};",
            ),
        ]);
        let client = builder(Ipv4Addr::LOCALHOST, Duration::from_secs(2))
            .build()
            .unwrap();
        let point = verify(&client, &base, SRC, entry).await.unwrap();
        task.join().unwrap();
        assert_eq!(point.id, "37"); // The index number is not an access controller ID.
        let ext = assess("auto", Signal::Transport, async { hint }).await;
        assert_eq!(combine(ext, Session::Unknown), (Kind::Degraded, None));
        assert_eq!(
            combine(ext, Session::Verified),
            (Kind::AuthRequired, Some("teaching"))
        );
        assert_eq!(combine(ext, Session::Online), (Kind::Degraded, None));
        for s in [
            Session::Limited,
            Session::Mismatch,
            Session::Online,
            Session::Skipped,
        ] {
            assert_eq!(candidate(signals, "auto", s), None);
        }
        assert_eq!(candidate(signals, "dorm", Session::Unknown), None);
        for other in [
            Signal::Portal("dorm"),
            Signal::Foreign,
            Signal::Pass,
            Signal::Srun(Entry::Index(9)),
        ] {
            assert_eq!(
                candidate((Some(other), Some(hint)), "auto", Session::Unknown),
                None
            );
        }
    }
    #[tokio::test]
    async fn do_not_accept_wrong_peer_or_controller() {
        for page in [
            "var CONFIG={acid:'37',ip:'10.0.0.3'};",
            "var CONFIG={acid:'38',ip:'10.0.0.2'};",
        ] {
            let (base, task) = mock::server(vec![("/srun_portal_pc?ac_id=37 HTTP/", page)]);
            let c = builder(Ipv4Addr::LOCALHOST, Duration::from_secs(2))
                .build()
                .unwrap();
            assert!(verify(&c, &base, SRC, Entry::Ac(37)).await.is_none());
            task.join().unwrap();
        }
    }
}
