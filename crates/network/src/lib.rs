//! Connectivity checks never follow portal redirects or consult proxy settings.
use futures_util::StreamExt;
use reqwest::{Client, Url};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, Ipv4Addr, UdpSocket},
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

struct Route {
    ip: Ipv4Addr,
    id: Option<String>,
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

async fn route() -> Option<Route> {
    tokio::task::spawn_blocking(|| {
        let ip = source(Ipv4Addr::new(1, 1, 1, 1))?;
        let id = netdev::get_interfaces()
            .into_iter()
            .find(|i| i.is_up() && !i.is_tun() && i.is_physical() && i.ipv4_addrs().contains(&ip))
            .and_then(|i| {
                let gateway = i.gateway?;
                let subnet = *i.ipv4.iter().find(|a| a.addr() == ip)?;
                fingerprint(&i.name, subnet, *gateway.ipv4.first()?, gateway.mac_addr)
            });
        Some(Route { ip, id })
    })
    .await
    .ok()
    .flatten()
}

pub fn direct(ip: Ipv4Addr, limit: Duration) -> Option<Client> {
    builder(ip, limit).build().ok()
}
fn builder(ip: Ipv4Addr, limit: Duration) -> reqwest::ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .local_address(ip)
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
        ("https" | "http", Some("net.szu.edu.cn"), None) => Signal::Portal("teaching"),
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

async fn check(ip: Ipv4Addr, url: &str, expected: Option<&[u8]>, limit: Duration) -> Signal {
    let Ok(target) = Url::parse(url) else {
        return Signal::Miss;
    };
    let Some(host) = target.host_str() else {
        return Signal::Miss;
    };
    // Pin the successful lookup for this request. A second DNS failure must
    // never be mistaken for an ordinary HTTP timeout.
    let Ok(Ok(addresses)) = timeout(limit / 2, tokio::net::lookup_host((host, 80))).await else {
        return Signal::Dns;
    };
    let v4: Vec<_> = addresses.filter(|a| a.is_ipv4()).collect();
    if v4.is_empty() {
        return Signal::Dns;
    }
    let Ok(client) = builder(ip, limit / 2).resolve_to_addrs(host, &v4).build() else {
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
) -> (Kind, Option<&'static str>) {
    use Signal::*;
    if primary == Pass {
        return (Kind::Online, None);
    }
    match (primary, secondary.await) {
        (_, Pass) => (Kind::Degraded, None),
        (Dns, _) | (_, Dns) => (Kind::DnsFailure, None),
        (Foreign, _) | (_, Foreign) => (Kind::OutsideCampus, None),
        (Portal(x), Portal(y)) if x != y => (Kind::OutsideCampus, None),
        (Portal(x), _) | (_, Portal(x)) if zone == "auto" || zone == x => {
            (Kind::AuthRequired, Some(x))
        }
        (Portal(_), _) | (_, Portal(_)) => (Kind::OutsideCampus, None),
        _ => (Kind::Degraded, None),
    }
}
async fn inspect(zone: &str, limit: Duration) -> (Probe, Option<Ipv4Addr>) {
    let start = Instant::now();
    let mut p = Probe {
        kind: Kind::NoNetwork,
        zone: None,
        network_id: None,
        latency_ms: None,
    };
    let Some(route) = route().await else {
        return (p, None);
    };
    p.network_id = route.id;
    let primary = check(
        route.ip,
        "http://connect.rom.miui.com/generate_204",
        None,
        limit / 2,
    )
    .await;
    let secondary = check(
        route.ip,
        "http://www.msftconnecttest.com/connecttest.txt",
        Some(b"Microsoft Connect Test"),
        limit / 2,
    );
    let (kind, found) = assess(zone, primary, secondary).await;
    p.kind = kind;
    p.latency_ms = Some(start.elapsed().as_millis() as u64);
    if let Some(found) = found {
        if p.network_id.is_none()
            || (found == "dorm" && (!route.ip.is_private() || source(DORM) != Some(route.ip)))
        {
            p.kind = Kind::OutsideCampus;
        } else {
            p.zone = Some(found.to_owned());
        }
    }
    (p, Some(route.ip))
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
        })
}

/// Recheck portal evidence and route immediately before constructing a login.
pub async fn confirmed_source(zone: &str, id: &str, limit: Duration) -> Option<Ipv4Addr> {
    let (p, ip) = timeout(limit, inspect(zone, limit.mul_f32(0.8)))
        .await
        .ok()?;
    if p.kind != Kind::AuthRequired
        || p.zone.as_deref() != Some(zone)
        || p.network_id.as_deref() != Some(id)
    {
        return None;
    }
    let current = route().await?;
    (Some(current.ip) == ip && current.id == p.network_id).then_some(current.ip)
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
        assert_eq!(verdict, (Kind::Online, None));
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
