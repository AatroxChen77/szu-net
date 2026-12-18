//! Connectivity checks never follow portal redirects or consult proxy settings.
mod identity;
#[cfg(windows)]
mod windows_dns;
use futures_util::StreamExt;
use reqwest::{Client, Url};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};
use tokio::{sync::mpsc::Sender, time::timeout};

#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub enum Kind {
    NoNetwork,
    Online,
    Degraded,
    DnsFailure,
    AuthRequired,
    OutsideCampus,
}

#[derive(Clone, Debug)]
pub struct Probe {
    pub kind: Kind,
    pub zone: Option<String>,
    pub network_id: Option<String>,
    pub latency_ms: Option<u64>,
    pub detail: Option<&'static str>,
}

const TEACHING_HOST: &str = "net.szu.edu.cn";

#[derive(Clone, Copy)]
struct Route {
    ip: Ipv4Addr,
    interface: Option<u32>,
}

impl Route {
    async fn resolve(
        self,
        host: &str,
        port: u16,
        budget: Duration,
    ) -> Option<(Vec<SocketAddr>, bool)> {
        #[cfg(windows)]
        if let Some(index) = self.interface {
            if let Ok(Some(addresses)) = timeout(
                (budget / 2).min(Duration::from_millis(300)),
                windows_dns::lookup(host.to_owned(), port, index),
            )
            .await
            {
                return Some((addresses, false));
            }
        }
        let addresses: Vec<_> = timeout(budget, tokio::net::lookup_host((host, port)))
            .await
            .ok()?
            .ok()?
            .filter(SocketAddr::is_ipv4)
            .collect();
        (!addresses.is_empty()).then_some((addresses, self.interface.is_some()))
    }
}

const DORM: Ipv4Addr = Ipv4Addr::new(172, 30, 255, 42);

// UDP connect asks the kernel to select a source address without sending data.
fn source(target: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((target, 80)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() => {
            Some(ip)
        }
        _ => None,
    }
}

// The DHCP lease may change while the user remains on the same network.
// A different gateway, subnet or local interface invalidates dorm consent.
fn fingerprint(
    adapter: &str,
    subnet: netdev::ipnet::Ipv4Net,
    gateway: Ipv4Addr,
    mac: netdev::MacAddr,
) -> Option<String> {
    if mac == netdev::MacAddr::zero() || gateway.is_unspecified() {
        return None;
    }
    let data = format!("{}|{}|{}|{}", adapter, subnet.trunc(), gateway, mac);
    Some(format!("{:x}", Sha256::digest(data)))
}

fn builder(ip: Ipv4Addr, limit: Duration) -> reqwest::ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .local_address(IpAddr::V4(ip))
        .timeout(limit)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signal {
    Pass,
    Portal(&'static str),
    Foreign,
    Miss,
    Dns,
}

fn redirect(location: &str) -> Signal {
    let Ok(url) = Url::parse(location) else {
        return Signal::Foreign;
    };
    if !url.username().is_empty() || url.password().is_some() {
        return Signal::Foreign;
    }
    match (url.scheme(), url.host_str(), url.port()) {
        ("https" | "http", Some(TEACHING_HOST), None) => Signal::Portal("teaching"),
        ("http", Some("172.30.255.42"), None | Some(801)) => Signal::Portal("dorm"),
        _ => Signal::Foreign,
    }
}

pub async fn bounded(mut response: reqwest::Response, max: usize) -> Option<Vec<u8>> {
    if !response.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    while let Some(piece) = response.chunk().await.ok()? {
        if piece.len() > max - body.len() {
            return None;
        }
        body.extend_from_slice(&piece);
    }
    Some(body)
}

async fn check(
    route: Route,
    url: &str,
    expected: Option<&[u8]>,
    limit: Duration,
    used_system_dns: &mut bool,
) -> Signal {
    let start = Instant::now();
    let Ok(target) = Url::parse(url) else {
        return Signal::Miss;
    };
    let Some(host) = target.host_str() else {
        return Signal::Miss;
    };
    // Pin this resolution so the request cannot resolve through another interface.
    let Ok(Some((v4, fallback))) = timeout(limit * 3 / 4, route.resolve(host, 80, limit)).await
    else {
        return Signal::Dns;
    };
    *used_system_dns = fallback;
    let Ok(client) = builder(route.ip, limit.saturating_sub(start.elapsed()))
        .resolve_to_addrs(host, &v4)
        .build()
    else {
        return Signal::Miss;
    };
    let Ok(response) = client.get(url).send().await else {
        return Signal::Miss;
    };
    if response.status().is_redirection() {
        return response
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(redirect)
            .unwrap_or(Signal::Foreign);
    }
    let passed = match expected {
        None => response.status() == 204,
        Some(body) => {
            response.status() == 200 && bounded(response, 128).await.as_deref() == Some(body)
        }
    };
    if passed {
        Signal::Pass
    } else {
        Signal::Miss
    }
}

async fn assess(
    zone: &str,
    primary: Signal,
    secondary: impl std::future::Future<Output = Signal>,
) -> External {
    use Signal::*;
    if primary == Pass {
        return External(Kind::Online, None, false);
    }
    let secondary = secondary.await;
    let (kind, zone) = match (primary, secondary) {
        (_, Pass) => (Kind::Degraded, None),
        (Dns, _) | (_, Dns) => (Kind::DnsFailure, None),
        (Foreign, _) | (_, Foreign) => (Kind::OutsideCampus, None),
        (Portal(x), Portal(y)) if x != y => (Kind::OutsideCampus, None),
        (Portal(x), _) | (_, Portal(x)) if zone == "auto" || zone == x => {
            (Kind::AuthRequired, Some(x))
        }
        (Portal(_), _) | (_, Portal(_)) => (Kind::OutsideCampus, None),
        _ => (Kind::Degraded, None),
    };
    External(kind, zone, secondary == Pass)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Session {
    Skipped,
    Online,
    Offline,
    Mismatch,
    Unknown,
}

fn parse_session(body: &[u8], ip: Ipv4Addr) -> Session {
    let Some(data) = std::str::from_utf8(body)
        .ok()
        .and_then(|s| s.trim().trim_end_matches(';').strip_prefix("check("))
        .and_then(|s| s.strip_suffix(')'))
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
    else {
        return Session::Unknown;
    };
    match data["error"].as_str() {
        Some("ok") if data["online_ip"].as_str().and_then(|s| s.parse().ok()) == Some(ip) => {
            Session::Online
        }
        Some("ok") => Session::Mismatch,
        Some("not_online_error") if data["online_ip"].is_null() || data["online_ip"] == "" => {
            Session::Offline
        }
        _ => Session::Unknown,
    }
}

// Only the local CONFIG fields on the fixed HTTPS page are evidence.
// Never follow a probe redirect or use its query parameters for authentication.
fn matches_page(page: &str, ip: Ipv4Addr) -> bool {
    let Some((config, _)) = page
        .split_once("var CONFIG = {")
        .and_then(|(_, rest)| rest.split_once("};"))
    else {
        return false;
    };
    let field = |key: &str| {
        config
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim() == key)
            .and_then(|(_, value)| {
                value
                    .trim()
                    .trim_end_matches(',')
                    .trim()
                    .strip_prefix('"')?
                    .strip_suffix('"')
            })
    };
    field("acid") == Some("12") && field("ip").and_then(|s| s.parse().ok()) == Some(ip)
}

async fn query_session(route: Route, limit: Duration) -> Option<Session> {
    let (addresses, _) = route.resolve(TEACHING_HOST, 443, limit).await?;
    let client = builder(route.ip, limit)
        .resolve_to_addrs(TEACHING_HOST, &addresses)
        .build()
        .ok()?;
    let response = client
        .get("https://net.szu.edu.cn/cgi-bin/rad_user_info?callback=check")
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .ok()?;
    let status = parse_session(&bounded(response, 32768).await?, route.ip);
    if status != Session::Offline {
        return Some(status);
    }
    Some(if verify_page(&client, route.ip).await? {
        Session::Offline
    } else {
        Session::Mismatch
    })
}

async fn verify_page(client: &Client, ip: Ipv4Addr) -> Option<bool> {
    let page = client
        .get("https://net.szu.edu.cn/srun_portal_pc?ac_id=12")
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .ok()?;
    let bytes = bounded(page, 65536).await?;
    Some(matches_page(std::str::from_utf8(&bytes).ok()?, ip))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct External(Kind, Option<&'static str>, bool);
type Verdict = (Kind, Option<&'static str>);
fn combine(external: External, session: Session) -> Verdict {
    match session {
        Session::Offline => (Kind::AuthRequired, Some("teaching")),
        Session::Online if external.2 => (Kind::Online, None),
        Session::Online | Session::Mismatch if external.0 != Kind::Online => (Kind::Degraded, None),
        _ => (external.0, external.1),
    }
}

async fn inspect(zone: &str, limit: Duration) -> (Probe, Option<Route>) {
    let start = Instant::now();
    let mut p = Probe {
        kind: Kind::NoNetwork,
        zone: None,
        network_id: None,
        latency_ms: None,
        detail: None,
    };
    let Some(default_ip) = source(Ipv4Addr::new(1, 1, 1, 1)) else {
        return (p, None);
    };

    // The OS default can be a tunnel. In explicit teaching mode, bind the
    // probes to the actual Ethernet or Wi-Fi source when it is unambiguous.
    let (teaching_link, default_virtual): (Option<identity::TeachingLink>, bool) = {
        #[cfg(windows)]
        {
            if zone == "teaching" {
                identity::teaching_link(default_ip)
                    .await
                    .map_or((None, false), |selection| {
                        (selection.link, selection.default_virtual)
                    })
            } else {
                (None, false)
            }
        }
        #[cfg(not(windows))]
        {
            (None, false)
        }
    };
    if default_virtual && teaching_link.is_none() {
        p.kind = Kind::Degraded;
        p.detail = Some("Tunnel is the default route and no unique physical adapter was found");
        return (p, None);
    }
    let route = Route {
        ip: teaching_link.as_ref().map_or(default_ip, |link| link.ip),
        interface: teaching_link.as_ref().map(|link| link.index),
    };
    let ip = route.ip;
    let mut primary_system_dns = false;
    let mut secondary_system_dns = false;
    let session_check = async {
        if zone != "teaching" || teaching_link.is_none() {
            return Session::Skipped;
        }
        timeout(limit, query_session(route, limit))
            .await
            .ok()
            .flatten()
            .unwrap_or(Session::Unknown)
    };
    const PRIMARY: &str = "http://connect.rom.miui.com/generate_204";
    let external_check = async {
        let primary = check(route, PRIMARY, None, limit / 2, &mut primary_system_dns).await;
        let secondary = check(
            route,
            "http://www.msftconnecttest.com/connecttest.txt",
            Some(b"Microsoft Connect Test"),
            limit / 2,
            &mut secondary_system_dns,
        );
        assess(zone, primary, secondary).await
    };
    let (external, session) = tokio::join!(external_check, session_check);
    let (mut kind, found) = combine(external, session);
    // A confirmed session rules out login. Use only the remaining probe time
    // to distinguish transient external failures from a genuine outage.
    let remaining = (limit + limit / 8).saturating_sub(start.elapsed());
    if session == Session::Online
        && kind == Kind::Degraded
        && remaining >= Duration::from_millis(200)
    {
        let budget = remaining.min(Duration::from_millis(1200));
        if matches!(
            timeout(
                budget,
                check(route, PRIMARY, None, budget, &mut primary_system_dns)
            )
            .await,
            Ok(Signal::Pass)
        ) {
            kind = Kind::Online;
        }
    }
    if session == Session::Offline {
        p.detail = Some("Teaching session offline and physical address verified");
    } else if session == Session::Mismatch {
        p.detail = Some("Campus session address or zone mismatch");
    } else if session == Session::Online {
        p.detail = Some(if kind == Kind::Online {
            "Teaching session and Internet verified"
        } else {
            "Teaching session active but Internet probe failed"
        });
    } else if session == Session::Unknown && kind == Kind::OutsideCampus {
        p.detail = Some("Teaching status unavailable and redirect unrecognized");
    } else if kind == Kind::OutsideCampus {
        p.detail = Some("Probe redirects did not confirm the configured campus zone");
    } else if kind == Kind::DnsFailure && route.interface.is_some() {
        p.detail = Some("Physical and system DNS could not resolve a connectivity probe");
    } else if kind == Kind::Online && ip != default_ip {
        p.detail = Some(if primary_system_dns || secondary_system_dns {
            "Internet reachable through the physical adapter with system DNS"
        } else {
            "Internet reachable through the physical adapter"
        });
    }
    p.kind = kind;
    p.latency_ms = Some(start.elapsed().as_millis() as u64);
    if let Some(found) = found {
        p.network_id = match teaching_link {
            Some(link) if found == "teaching" => Some(link.id),
            #[cfg(windows)]
            _ if found == "teaching" => identity::teaching_link(default_ip)
                .await
                .and_then(|selection| selection.link)
                .filter(|link| link.ip == ip)
                .map(|link| link.id),
            _ => identity::identify(ip, found == "dorm").await,
        };
        if p.network_id.is_none()
            || (found == "dorm" && (!ip.is_private() || source(DORM) != Some(ip)))
        {
            p.kind = Kind::OutsideCampus;
            p.detail = Some("Campus portal detected but its network route could not be verified");
        } else {
            p.zone = Some(found.to_owned());
        }
    }
    (p, Some(route))
}

pub async fn probe(zone: &str, limit: Duration) -> Probe {
    timeout(limit, inspect(zone, limit.mul_f32(0.8)))
        .await
        .map(|v| v.0)
        .unwrap_or(Probe {
            kind: Kind::Degraded,
            zone: None,
            network_id: None,
            latency_ms: None,
            detail: Some("Connectivity probe timed out"),
        })
}

/// Recheck portal evidence and route immediately before constructing a login.
pub async fn confirmed_client(
    zone: &str,
    id: &str,
    limit: Duration,
    request_timeout: Duration,
) -> Option<(Ipv4Addr, Client)> {
    let (p, route) = timeout(limit, inspect(zone, limit.mul_f32(0.8)))
        .await
        .ok()?;
    if p.kind != Kind::AuthRequired
        || p.zone.as_deref() != Some(zone)
        || p.network_id.as_deref() != Some(id)
    {
        return None;
    }
    let route = route?;
    let mut client = builder(route.ip, request_timeout);
    if zone == "teaching" {
        let (addresses, _) = timeout(limit, route.resolve(TEACHING_HOST, 443, limit))
            .await
            .ok()??;
        client = client.resolve_to_addrs(TEACHING_HOST, &addresses);
    }
    Some((route.ip, client.build().ok()?))
}

pub async fn watch(tx: Sender<()>) {
    use if_watch::tokio::IfWatcher;
    while !tx.is_closed() {
        if let Ok(mut watcher) = IfWatcher::new() {
            loop {
                tokio::select! {
                    _=tx.closed()=>return,
                    event=watcher.next()=>match event{
                        Some(Ok(_))=>{let _=tx.try_send(());}
                        _=>break,
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Signal::*;
    #[tokio::test]
    async fn primary_success_skips_secondary() {
        let verdict = assess("auto", Pass, async { panic!("secondary requested") }).await;
        assert_eq!(verdict, External(Kind::Online, None, false));
    }

    #[tokio::test]
    async fn require_unambiguous_portal() {
        let t = Portal("teaching");
        let d = Portal("dorm");
        for (a, b, want) in [
            (d, Pass, Kind::Degraded),
            (Miss, Dns, Kind::DnsFailure),
            (Dns, t, Kind::DnsFailure),
            (t, Dns, Kind::DnsFailure),
            (Miss, Miss, Kind::Degraded),
            (Foreign, t, Kind::OutsideCampus),
            (t, d, Kind::OutsideCampus),
            (t, Miss, Kind::AuthRequired),
            (d, d, Kind::AuthRequired),
        ] {
            assert_eq!(assess("auto", a, async { b }).await.0, want);
        }
        assert_eq!(assess("dorm", t, async { t }).await.0, Kind::OutsideCampus);
    }

    #[test]
    fn gateway_scope() {
        let first = netdev::MacAddr::from_octets([2, 1, 2, 3, 4, 5]);
        let other = netdev::MacAddr::from_octets([2, 1, 2, 3, 4, 6]);
        let id = |ip: &str, mac| {
            fingerprint(
                "eth0",
                ip.parse().unwrap(),
                Ipv4Addr::new(172, 20, 1, 1),
                mac,
            )
        };
        let initial = id("172.20.1.5/24", first);
        assert!(initial.is_some());
        assert_eq!(initial, id("172.20.1.10/24", first));
        assert_ne!(initial, id("172.20.1.5/24", other));
        assert_ne!(initial, id("172.20.2.5/24", first));
        assert_eq!(id("172.20.1.5/24", netdev::MacAddr::zero()), None);
    }

    #[test]
    fn exact_hosts_only() {
        for url in [
            "https://net.szu.edu.cn.bad/",
            "http://net.szu.edu.cn@other.org",
            "http://172.30.255.42:8080/",
            "https://other.org/#net.szu.edu.cn",
            "/login",
        ] {
            assert_eq!(redirect(url), Foreign);
        }
        assert_eq!(redirect("https://net.szu.edu.cn/"), Portal("teaching"));
        assert_eq!(redirect("http://172.30.255.42:801/"), Portal("dorm"));
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    #[tokio::test]
    #[cfg(windows)]
    #[ignore = "read-only test on an authenticated SZU teaching network"]
    async fn live_teaching_session() {
        for _ in 0..4 {
            let (p, route) = timeout(
                Duration::from_secs(3),
                inspect("teaching", Duration::from_millis(2400)),
            )
            .await
            .unwrap();
            assert_eq!(p.detail, Some("Teaching session and Internet verified"));
            let route = route.unwrap();
            let limit = Duration::from_secs(3);
            let (addresses, _) = route.resolve(TEACHING_HOST, 443, limit).await.unwrap();
            let client = builder(route.ip, limit)
                .resolve_to_addrs(TEACHING_HOST, &addresses)
                .build()
                .unwrap();
            assert_eq!(verify_page(&client, route.ip).await, Some(true));
        }
    }

    #[tokio::test]
    async fn active_session_accepts_verified_backup() {
        let backup = assess("teaching", Signal::Dns, async { Signal::Pass }).await;
        assert_eq!(combine(backup, Session::Online).0, Kind::Online);
        assert_eq!(combine(backup, Session::Unknown).0, Kind::Degraded);
        let failed = assess("teaching", Signal::Miss, async { Signal::Miss }).await;
        assert_eq!(combine(failed, Session::Online).0, Kind::Degraded);
    }

    #[tokio::test]
    async fn offline_session_recovers_unrecognized_redirects() {
        let old = assess("teaching", Signal::Foreign, async { Signal::Foreign }).await;
        assert_eq!(old.0, Kind::OutsideCampus);
        assert_eq!(
            combine(old, Session::Offline),
            (Kind::AuthRequired, Some("teaching"))
        );
        assert_eq!(combine(old, Session::Online).0, Kind::Degraded);
        assert_eq!(combine(old, Session::Unknown), (old.0, old.1));
        assert_eq!(
            combine(
                External(Kind::AuthRequired, Some("teaching"), false),
                Session::Mismatch
            )
            .0,
            Kind::Degraded
        );
        assert_eq!(
            combine(External(Kind::Online, None, false), Session::Offline).0,
            Kind::AuthRequired
        );
    }

    #[test]
    fn portal_requires_explicit_status_and_matching_address() {
        let ip = Ipv4Addr::new(10, 0, 0, 2);
        let page = "var CONFIG = {\n acid : \"12\",\n ip : \"10.0.0.2\",\n};";
        assert!(matches_page(page, ip));
        assert!(!matches_page(page, Ipv4Addr::LOCALHOST));
        assert!(!matches_page(&page.replace("12", "1"), ip));
        assert_eq!(
            parse_session(br#"check({"error":"ok","online_ip":"10.0.0.2"});"#, ip),
            Session::Online
        );
        assert_eq!(
            parse_session(br#"check({"error":"ok","online_ip":"10.0.0.3"})"#, ip),
            Session::Mismatch
        );
        assert_eq!(
            parse_session(br#"check({"error":"not_online_error"})"#, ip),
            Session::Offline
        );
        for body in [
            "check({})",
            "check({\"error\":\"busy\"})",
            "fake({\"error\":\"not_online_error\"})",
            "<html>",
        ] {
            assert_eq!(parse_session(body.as_bytes(), ip), Session::Unknown);
        }
    }
}
