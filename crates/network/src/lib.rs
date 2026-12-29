//! Connectivity checks never follow portal redirects or consult proxy settings.
mod identity;
mod srun;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU8, Ordering};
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
    pub diagnostics: Value,
    pub access: Option<AccessPoint>,
    pub kind: Kind,
    pub zone: Option<String>,
    pub network_id: Option<String>,
    pub latency_ms: Option<u64>,
    pub detail: Option<&'static str>,
}

const TEACHING_HOST: &str = "net.szu.edu.cn";

fn fake(ip: Ipv4Addr) -> bool {
    matches!(ip.octets(), [198, 18 | 19, _, _])
}
fn usable(ip: Ipv4Addr) -> bool {
    !fake(ip)
        && !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_broadcast()
        && !ip.is_multicast()
        && !ip.is_link_local()
}
fn campus_endpoint(ip: Ipv4Addr, interface: Option<u32>) -> Option<SocketAddr> {
    (interface.is_some() && matches!(ip.octets(), [172, 31, _, _]))
        .then_some(SocketAddr::from(([172, 31, 63, 36], 443)))
}

mod campus;
struct Route {
    campus: campus::Path,
    #[cfg(windows)]
    pool: Option<Ipv4Addr>,
    flags: AtomicU8,
    #[cfg(windows)]
    dns: Option<Ipv4Addr>,
    #[cfg(windows)]
    tunnel: bool,
    ip: Ipv4Addr,
    interface: Option<u32>,
}

impl Route {
    fn filter(&self, addresses: Vec<SocketAddr>, bit: u8) -> Option<Vec<SocketAddr>> {
        let addresses: Vec<_> = addresses
            .into_iter()
            .filter(|a| match a.ip() {
                IpAddr::V4(ip) => {
                    #[cfg(windows)]
                    if windows_dns::suspected(self.pool, self.ip, ip) {
                        self.flags
                            .fetch_or(if a.port() == 443 { 4 | 64 } else { 4 }, Ordering::Relaxed);
                        return false;
                    }
                    if fake(ip) {
                        self.flags
                            .fetch_or(if a.port() == 443 { 4 | 64 } else { 4 }, Ordering::Relaxed);
                    }
                    usable(ip)
                }
                _ => false,
            })
            .collect();
        if addresses.is_empty() {
            return None;
        }
        self.flags.fetch_or(bit, Ordering::Relaxed);
        Some(addresses)
    }
    // Only for the fixed campus HTTPS origin on a physical SZU subnet.
    // Keep the hostname, TLS validation and source binding. Never use an
    // intercepted Location as an address or as a destination for credentials.
    async fn teaching_addresses(&self, limit: Duration) -> Option<Vec<SocketAddr>> {
        if let Some(addrs) = self.campus.selected.get() {
            return Some(addrs.clone());
        }
        self.teaching_lookup(limit, |budget| self.resolve(TEACHING_HOST, 443, budget))
            .await
    }
    async fn teaching_lookup<F: std::future::Future<Output = Option<(Vec<SocketAddr>, bool)>>>(
        &self,
        limit: Duration,
        resolve: impl FnOnce(Duration) -> F,
    ) -> Option<Vec<SocketAddr>> {
        let fallback = campus_endpoint(self.ip, self.interface);
        let budget = if fallback.is_some() {
            (limit / 4).min(Duration::from_millis(650))
        } else {
            limit
        };
        if let Some((addresses, _)) = resolve(budget).await {
            if let Some(peer) = fallback.filter(|peer| addresses.contains(peer)) {
                return Some(vec![peer]);
            }
            return Some(addresses);
        }
        let peer = fallback?;
        self.flags.fetch_or(32, Ordering::Relaxed);
        Some(vec![peer])
    }
    async fn resolve(
        &self,
        host: &str,
        port: u16,
        budget: Duration,
    ) -> Option<(Vec<SocketAddr>, bool)> {
        let system = async {
            let addresses = tokio::net::lookup_host((host, port)).await.ok()?.collect();
            Some((self.filter(addresses, 2)?, self.interface.is_some()))
        };
        #[cfg(windows)]
        if let Some(index) = self.interface {
            let adapter = async {
                let addresses =
                    windows_dns::lookup(host.to_owned(), port, index, self.dns, self.ip, self.pool)
                        .await?;
                Some((self.filter(addresses, 1)?, false))
            };
            return timeout(budget, resolve_ordered(self.tunnel, adapter, system))
                .await
                .ok()?;
        }
        timeout(budget, system).await.ok()?
    }
}

// With a virtual default route a DHCP server address does not guarantee
// a separate path. Try the Windows resolver (including its cache) before
// requesting a wire-only query. HTTP stays pinned to the physical source.
#[cfg(windows)]
async fn resolve_ordered<T>(
    tunnel: bool,
    adapter: impl std::future::Future<Output = Option<T>>,
    system: impl std::future::Future<Output = Option<T>>,
) -> Option<T> {
    let delay = Duration::from_millis(120);
    let (first, second) = if tunnel {
        hedge(system, adapter, delay, Option::is_some).await
    } else {
        hedge(adapter, system, delay, Option::is_some).await
    };
    first.flatten().or_else(|| second.flatten())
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
    Cancelled,
    Portal(&'static str),
    Srun(srun::Entry),
    Foreign,
    Miss,
    Dns,
    Timeout,
    Transport,
}

fn code(signal: Option<Signal>) -> &'static str {
    match signal {
        None | Some(Signal::Cancelled) => "skipped",
        Some(Signal::Pass) => "ok",
        Some(Signal::Dns) => "dns",
        Some(Signal::Timeout) => "timeout",
        Some(Signal::Transport) => "transport",
        Some(Signal::Portal(_)) => "portal",
        Some(Signal::Srun(_)) => "srun",
        Some(Signal::Foreign) => "redirect",
        Some(Signal::Miss) => "response",
    }
}

// Start the backup only on a slow or negative result. Drop the losing future
// only on success. Negative signals must be combined to detect conflicts.
async fn hedge<T>(
    first: impl std::future::Future<Output = T>,
    second: impl std::future::Future<Output = T>,
    delay: Duration,
    pass: impl Fn(&T) -> bool,
) -> (Option<T>, Option<T>) {
    tokio::pin!(first, second);
    if let Ok(a) = timeout(delay, &mut first).await {
        return if pass(&a) {
            (Some(a), None)
        } else {
            (Some(a), Some(second.await))
        };
    }
    tokio::select! {
        biased;
        a=&mut first=> if pass(&a){(Some(a),None)} else {(Some(a),Some(second.await))},
        b=&mut second=> if pass(&b){(None,Some(b))} else {(Some(first.await),Some(b))},
    }
}

async fn probes(
    first: impl std::future::Future<Output = Signal>,
    second: impl std::future::Future<Output = Signal>,
    limit: Duration,
) -> (Option<Signal>, Option<Signal>) {
    let end = tokio::time::Instant::now() + limit;
    hedge(
        async {
            tokio::time::timeout_at(end, first)
                .await
                .unwrap_or(Signal::Timeout)
        },
        async {
            tokio::time::timeout_at(end, second)
                .await
                .unwrap_or(Signal::Timeout)
        },
        Duration::from_millis(240).min(limit / 4),
        |v| *v == Signal::Pass,
    )
    .await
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

const PRIMARY: &str = "http://connect.rom.miui.com/generate_204";

/// Refresh only an already known external probe on the current physical link.
/// No session API, login, cached-address fallback or redirect following.
#[cfg(windows)]
pub async fn refresh_external_dns() {
    let budget = Duration::from_secs(3);
    let _ = timeout(budget, async {
        let selection = identity::adapters(source(Ipv4Addr::new(1, 1, 1, 1))?).await?;
        let link = selection.link?;
        let route = Route {
            ip: link.ip,
            interface: Some(link.index),
            dns: link.dns,
            tunnel: selection.default_virtual,
            campus: Default::default(),
            pool: link.pool,
            flags: AtomicU8::new(0),
        };
        windows_dns::recent(&route, Url::parse(PRIMARY).ok()?.host_str()?)?;
        Some(check_inner(&route, PRIMARY, None, budget, &mut false, false).await)
    })
    .await;
}

async fn check(
    route: &Route,
    url: &str,
    expected: Option<&[u8]>,
    limit: Duration,
    used_system_dns: &mut bool,
) -> Signal {
    check_inner(route, url, expected, limit, used_system_dns, true).await
}

async fn check_inner(
    route: &Route,
    url: &str,
    expected: Option<&[u8]>,
    limit: Duration,
    used_system_dns: &mut bool,
    allow_recent: bool,
) -> Signal {
    let start = Instant::now();
    let Ok(target) = Url::parse(url) else {
        return Signal::Miss;
    };
    let Some(host) = target.host_str() else {
        return Signal::Miss;
    };
    let resolve = async {
        timeout(limit * 3 / 4, route.resolve(host, 80, limit))
            .await
            .ok()
            .flatten()
    };
    // Under TUN, hedge only a slow lookup with a live request to a previously
    // verified peer on this exact link. No stale redirect can lead to login.
    #[cfg(windows)]
    let resolution = if allow_recent && route.tunnel {
        if let Some(addr) = windows_dns::recent(route, host) {
            let backup = async {
                if windows_dns::recent(route, host) != Some(addr) {
                    return Signal::Dns;
                }
                route.flags.fetch_or(8, Ordering::Relaxed);
                send_probe(
                    route,
                    &target,
                    expected,
                    limit.saturating_sub(start.elapsed()),
                    vec![addr],
                    true,
                )
                .await
            };
            match race_dns(resolve, backup, limit).await {
                Ok(fresh) => Some(fresh),
                Err(result) => return result,
            }
        } else {
            resolve.await
        }
    } else {
        resolve.await
    };
    #[cfg(not(windows))]
    let resolution = resolve.await;
    let (v4, stale) = match resolution {
        Some((addresses, system)) => {
            *used_system_dns = system;
            (addresses, false)
        }
        None if !allow_recent => return Signal::Dns,
        None => {
            #[cfg(windows)]
            if let Some(addr) = windows_dns::recent(route, host) {
                route.flags.fetch_or(8, Ordering::Relaxed);
                (vec![addr], true)
            } else {
                return Signal::Dns;
            }
            #[cfg(not(windows))]
            return Signal::Dns;
        }
    };
    send_probe(
        route,
        &target,
        expected,
        limit.saturating_sub(start.elapsed()),
        v4,
        stale,
    )
    .await
}

#[cfg(windows)]
async fn race_dns<T>(
    resolve: impl std::future::Future<Output = Option<T>>,
    backup: impl std::future::Future<Output = Signal>,
    limit: Duration,
) -> Result<T, Signal> {
    tokio::pin!(resolve);
    if let Ok(result) = timeout(Duration::from_millis(350).min(limit / 3), &mut resolve).await {
        return match result {
            Some(fresh) => Ok(fresh),
            None => Err(backup.await),
        };
    }
    tokio::pin!(backup);
    tokio::select! {
        biased;
        answer=&mut resolve=>match answer {Some(fresh)=>Ok(fresh),None=>Err(backup.await)},
        result=&mut backup=>if result==Signal::Pass {Err(result)}else{resolve.await.ok_or(result)}
    }
}

async fn send_probe(
    route: &Route,
    target: &Url,
    expected: Option<&[u8]>,
    budget: Duration,
    v4: Vec<SocketAddr>,
    stale: bool,
) -> Signal {
    let Some(host) = target.host_str() else {
        return Signal::Miss;
    };
    let url = target.as_str();
    if budget.is_zero() {
        return Signal::Timeout;
    }
    let Ok(client) = builder(route.ip, budget)
        .resolve_to_addrs(host, &v4)
        .build()
    else {
        return Signal::Miss;
    };
    let response = match client.get(url).send().await {
        Ok(r) => r,
        Err(e) => {
            return if e.is_timeout() {
                Signal::Timeout
            } else {
                Signal::Transport
            }
        }
    };
    if response.status().is_redirection() {
        if stale {
            return Signal::Dns;
        }
        return srun::from_headers(response.headers(), route.ip);
    }
    #[cfg(windows)]
    let peer = response.remote_addr();
    let passed = match expected {
        None => response.status() == 204,
        Some(body) => {
            response.status() == 200 && bounded(response, 128).await.as_deref() == Some(body)
        }
    };
    if passed {
        #[cfg(windows)]
        if let Some(addr) = peer.filter(|addr| v4.contains(addr)) {
            windows_dns::validated(route, host, addr, stale);
            if stale {
                route.flags.fetch_or(16, Ordering::Relaxed);
            }
        }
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
        (Cancelled | Dns | Timeout | Transport, Pass) => (Kind::Online, None),
        (_, Pass) => (Kind::Degraded, None),
        (Srun(_), _) | (_, Srun(_)) => (Kind::Degraded, None),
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
    Verified,
    Limited,
    Skipped,
    Online,
    Offline,
    Mismatch,
    Conflict,
    Unverified,
    Unknown,
}

fn parse_session(body: &[u8], ip: Ipv4Addr) -> Session {
    let Some(data) = std::str::from_utf8(body)
        .ok()
        .and_then(|s| {
            let s = s.trim().trim_end_matches(';');
            if s.starts_with('{') {
                Some(s)
            } else {
                s.strip_prefix("check(")?.strip_suffix(')')
            }
        })
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
    else {
        return Session::Unknown;
    };
    let error = data["error"].as_str();
    let res = data["res"].as_str();
    if error.is_some() && res.is_some() && error != res {
        return Session::Conflict;
    }
    if let Some(client) = data.get("client_ip").filter(|v| !v.is_null() && *v != "") {
        if client.as_str().and_then(|s| s.parse().ok()) != Some(ip) {
            return Session::Mismatch;
        }
    }
    match error.or(res) {
        Some("speed_limit_error") => Session::Limited,
        Some("ok") if data["online_ip"].as_str().and_then(|s| s.parse().ok()) == Some(ip) => {
            Session::Online
        }
        Some("ok") => Session::Mismatch,
        Some("not_online_error" | "ip_not_online_error" | "not_online")
            if data["online_ip"].is_null()
                || data["online_ip"] == ""
                || data["online_ip"].as_str().and_then(|s| s.parse().ok()) == Some(ip) =>
        {
            Session::Offline
        }
        _ if !data["online_ip"].is_null() && data["online_ip"] != "" => Session::Mismatch,
        _ => Session::Unknown,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPoint {
    pub id: String,
    pub controller: Option<Ipv4Addr>,
}

fn valid_id(id: &str) -> bool {
    id.len() <= 10
        && id.bytes().all(|v| v.is_ascii_digit())
        && id.parse::<u32>().is_ok_and(|v| v > 0)
}

fn parameters(raw: &str) -> Option<AccessPoint> {
    let base = Url::parse("https://net.szu.edu.cn/").ok()?;
    let url = base.join(&raw.replace("&amp;", "&")).ok()?;
    if url.origin() != base.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/srun_portal_pc"
    {
        return None;
    }
    let mut id = None;
    let mut controller = None;
    for (key, v) in url.query_pairs() {
        match key.as_ref() {
            "ac_id" if id.is_none() && valid_id(&v) => id = Some(v.into_owned()),
            "ac-ip" | "ac_ip" if controller.is_none() => {
                controller = Some(v.parse::<Ipv4Addr>().ok().filter(|a| usable(*a))?)
            }
            "ac_id" | "ac-ip" | "ac_ip" => return None,
            _ => {}
        }
    }
    Some(AccessPoint {
        id: id?,
        controller,
    })
}

fn config(page: &str, ip: Ipv4Addr) -> Option<AccessPoint> {
    let (_, rest) = page.split_once("CONFIG")?;
    let rest = rest
        .trim_start()
        .strip_prefix('=')?
        .trim_start()
        .strip_prefix('{')?;
    let (section, _) = rest.split_once('}')?;
    let field = |key: &str| {
        let mut items = section
            .split(',')
            .filter_map(|kv| kv.split_once(':'))
            .filter(|(k, _)| k.trim().trim_matches(['\'', '"']) == key);
        let value = items.next()?.1.trim().trim_matches(['\'', '"']);
        items.next().is_none().then_some(value)
    };
    let id = field("acid")?;
    if !valid_id(id) || field("ip")?.parse::<Ipv4Addr>().ok()? != ip {
        return None;
    }
    Some(AccessPoint {
        id: id.into(),
        controller: None,
    })
}

async fn discover(client: &Client, base: &str, ip: Ipv4Addr) -> Option<AccessPoint> {
    discover_index(client, base, ip, 1).await
}

async fn discover_index(client: &Client, base: &str, ip: Ipv4Addr, id: u32) -> Option<AccessPoint> {
    let mut index = client
        .get(format!("{base}/index_{id}.html"))
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .ok()?;
    // Some controllers expose numbered pages only on the intercept host.
    // A missing page can use the canonical index, but a mismatch must stop.
    if id != 1 && index.status() == 404 {
        index = client
            .get(format!("{base}/index_1.html"))
            .header("Cache-Control", "no-cache")
            .send()
            .await
            .ok()?;
    }
    let entry = if index.status().is_redirection() {
        parameters(index.headers().get("location")?.to_str().ok()?)?
    } else {
        if !index.status().is_success() {
            return None;
        }
        let bytes = bounded(index, 65536).await?;
        let page = std::str::from_utf8(&bytes).ok()?;
        if page.contains("CONFIG") {
            return config(page, ip);
        }
        let start = page.to_ascii_lowercase().find("url=")? + 4;
        parameters(
            page[start..]
                .trim_start()
                .split(['"', '\'', '<', '>', '\n'])
                .next()?
                .trim(),
        )?
    };
    confirm_page(client, base, ip, entry).await
}

async fn confirm_page(
    client: &Client,
    base: &str,
    ip: Ipv4Addr,
    entry: AccessPoint,
) -> Option<AccessPoint> {
    // Reconstruct the request from typed fields. Never follow an arbitrary URL.
    let mut request = client
        .get(format!("{base}/srun_portal_pc"))
        .query(&[("ac_id", &entry.id)]);
    if let Some(addr) = entry.controller {
        request = request.query(&[("ac-ip", addr)])
    }
    let page = request
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .ok()?;
    if !page.status().is_success() {
        return None;
    }
    let bytes = bounded(page, 65536).await?;
    let confirmed = config(std::str::from_utf8(&bytes).ok()?, ip)?;
    (entry.id == confirmed.id).then_some(entry)
}

static LIMITED_UNTIL: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

async fn query_session(
    route: &Route,
    limit: Duration,
    access: &mut Option<AccessPoint>,
) -> Option<Session> {
    if LIMITED_UNTIL
        .lock()
        .ok()?
        .is_some_and(|end| Instant::now() < end)
    {
        return Some(Session::Limited);
    }
    let (client, response) = route
        .campus_call(limit, |client| async move {
            let response = status_response(&client, BASE).await?;
            Some((client, response))
        })
        .await?;
    let status = finish_status(&client, BASE, route.ip, access, response).await?;
    if status == Session::Limited {
        *LIMITED_UNTIL.lock().ok()? = Some(Instant::now() + Duration::from_secs(120));
    }
    Some(status)
}

const BASE: &str = "https://net.szu.edu.cn";
async fn status_response(client: &Client, base: &str) -> Option<reqwest::Response> {
    client
        .get(format!("{base}/cgi-bin/rad_user_info?callback=check"))
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .ok()
}

#[cfg(test)]
async fn read_status(
    client: &Client,
    base: &str,
    ip: Ipv4Addr,
    access: &mut Option<AccessPoint>,
) -> Option<Session> {
    finish_status(
        client,
        base,
        ip,
        access,
        status_response(client, base).await?,
    )
    .await
}
async fn finish_status(
    client: &Client,
    base: &str,
    ip: Ipv4Addr,
    access: &mut Option<AccessPoint>,
    response: reqwest::Response,
) -> Option<Session> {
    if response.status() == 429 {
        return Some(Session::Limited);
    }
    if !response.status().is_success() {
        return Some(Session::Unknown);
    }
    let status = parse_session(&bounded(response, 32768).await.unwrap_or_default(), ip);
    if status != Session::Offline {
        return Some(status);
    }
    *access = discover(client, base, ip).await;
    Some(if access.is_some() {
        Session::Offline
    } else {
        Session::Unverified
    })
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct External(Kind, Option<&'static str>, bool);
type Verdict = (Kind, Option<&'static str>);
fn combine(external: External, session: Session) -> Verdict {
    match session {
        Session::Offline | Session::Verified => (Kind::AuthRequired, Some("teaching")),
        Session::Online | Session::Limited if external.2 => (Kind::Online, None),
        Session::Online
        | Session::Limited
        | Session::Mismatch
        | Session::Conflict
        | Session::Unverified
            if external.0 != Kind::Online || external.2 =>
        {
            (Kind::Degraded, None)
        }
        _ => (external.0, external.1),
    }
}

// An anonymous public probe can use the virtual source only after a
// physical HTTPS session match. It can never establish portal evidence.
fn tunnel_retry(virtual_default: bool, session: Session, signals: [Option<Signal>; 2]) -> bool {
    virtual_default
        && session == Session::Online
        && signals
            .iter()
            .all(|s| matches!(s, Some(Signal::Dns | Signal::Timeout | Signal::Transport)))
}

async fn check_virtual_source(ip: Ipv4Addr, budget: Duration) -> Signal {
    let Ok(client) = builder(ip, budget).build() else {
        return Signal::Transport;
    };
    match client.get(PRIMARY).send().await {
        Ok(r) if r.status() == 204 => Signal::Pass,
        Ok(_) => Signal::Miss,
        Err(e) if e.is_timeout() => Signal::Timeout,
        Err(_) => Signal::Transport,
    }
}

async fn inspect(zone: &str, limit: Duration) -> (Probe, Option<Route>) {
    let start = Instant::now();
    let mut p = Probe {
        kind: Kind::NoNetwork,
        diagnostics: Value::Null,
        access: None,
        zone: None,
        network_id: None,
        latency_ms: None,
        detail: None,
    };
    let Some(default_ip) = source(Ipv4Addr::new(1, 1, 1, 1)) else {
        return (p, None);
    };

    // The OS default can be a tunnel. Bind the
    // probes to the actual Ethernet or Wi-Fi source when it is unambiguous.
    let (teaching_link, default_virtual): (Option<identity::TeachingLink>, bool) = {
        #[cfg(windows)]
        {
            identity::teaching_link(default_ip)
                .await
                .map_or((None, false), |selection| {
                    (selection.link, selection.default_virtual)
                })
        }
        #[cfg(not(windows))]
        {
            (None, false)
        }
    };
    if default_virtual && teaching_link.is_none() {
        p.kind = Kind::Degraded;
        p.diagnostics = json!({"tunnel":true,"physical":false});
        p.detail = Some("Tunnel is the default route and no unique physical adapter was found");
        return (p, None);
    }
    let limit = limit
        .saturating_sub(start.elapsed())
        .max(Duration::from_millis(100));
    let route = Route {
        campus: Default::default(),
        #[cfg(windows)]
        pool: teaching_link.as_ref().and_then(|link| link.pool),
        flags: AtomicU8::new(0),
        #[cfg(windows)]
        tunnel: default_virtual,
        #[cfg(windows)]
        dns: teaching_link.as_ref().and_then(|l| l.dns),
        ip: teaching_link.as_ref().map_or(default_ip, |link| link.ip),
        interface: teaching_link.as_ref().map(|link| link.index),
    };
    let ip = route.ip;
    let mut primary_system_dns = false;
    let mut secondary_system_dns = false;
    let session_check = async {
        if zone == "dorm" || teaching_link.is_none() {
            return Session::Skipped;
        }
        timeout(limit * 2 / 3, query_session(&route, limit, &mut p.access))
            .await
            .ok()
            .flatten()
            .unwrap_or(Session::Unknown)
    };

    let external_check = async {
        let primary = check(&route, PRIMARY, None, limit, &mut primary_system_dns);
        let secondary = check(
            &route,
            "http://www.msftconnecttest.com/connecttest.txt",
            Some(b"Microsoft Connect Test"),
            limit,
            &mut secondary_system_dns,
        );
        probes(primary, secondary, limit).await
    };
    let ((primary, secondary), mut session) = tokio::join!(external_check, session_check);
    let intercepted =
        matches!(primary, Some(Signal::Srun(_))) || matches!(secondary, Some(Signal::Srun(_)));
    if let Some(entry) = srun::candidate((primary, secondary), zone, session) {
        let budget = (limit + limit / 8).saturating_sub(start.elapsed());
        if budget >= Duration::from_millis(150) {
            p.access = timeout(budget, srun::verify_on_route(&route, budget, entry))
                .await
                .ok()
                .flatten();
            if p.access.is_some() {
                session = Session::Verified;
            }
        }
    }
    let external = assess(zone, primary.unwrap_or(Signal::Cancelled), async {
        secondary.unwrap_or(Signal::Miss)
    })
    .await;
    let mut retry = None;
    let dorm_conflict =
        session == Session::Offline && [primary, secondary].contains(&Some(Signal::Portal("dorm")));
    let (mut kind, found) = if dorm_conflict {
        (Kind::Degraded, None)
    } else {
        combine(external, session)
    };
    // A confirmed session rules out login. Use only the remaining probe time
    // to distinguish transient external failures from a genuine outage.
    let remaining = (limit + limit / 8).saturating_sub(start.elapsed());
    if session == Session::Online
        && kind == Kind::Degraded
        && remaining >= Duration::from_millis(200)
    {
        let budget = remaining.min(Duration::from_millis(1200));
        retry = Some(
            timeout(budget, async {
                if tunnel_retry(default_virtual, session, [primary, secondary]) {
                    check_virtual_source(default_ip, budget).await
                } else {
                    check(&route, PRIMARY, None, budget, &mut primary_system_dns).await
                }
            })
            .await
            .unwrap_or(Signal::Timeout),
        );
        if retry == Some(Signal::Pass) {
            kind = Kind::Online;
        }
    }
    if session == Session::Verified {
        p.detail = Some("IPv4 Srun portal verified over campus HTTPS");
    } else if intercepted && matches!(session, Session::Unknown | Session::Skipped) {
        p.detail = Some("IPv4 Srun redirect detected but not verified");
    } else if session == Session::Offline {
        p.detail = Some("Teaching session offline and physical address verified");
    } else if session == Session::Limited {
        p.detail = Some("Campus session query limited; login paused");
    } else if session == Session::Conflict {
        p.detail = Some("Campus session response has conflicting status fields");
    } else if session == Session::Unverified {
        p.detail = Some("Campus session offline but portal verification failed");
    } else if session == Session::Mismatch {
        p.detail = Some("Campus session address or zone mismatch");
    } else if session == Session::Online {
        p.detail = Some(if kind == Kind::Online {
            "Teaching session and Internet verified"
        } else {
            match (primary, secondary) {
                (Some(Signal::Dns), Some(Signal::Dns)) => {
                    "Teaching session active but Internet probe failed (both DNS lookups failed)"
                }
                (Some(Signal::Timeout), _) | (_, Some(Signal::Timeout)) => {
                    "Teaching session active but Internet probe failed (timeout)"
                }
                (Some(Signal::Transport), _) | (_, Some(Signal::Transport)) => {
                    "Teaching session active but Internet probe failed (transport)"
                }
                _ => "Teaching session active but Internet probe failed",
            }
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
    let flags = route.flags.load(Ordering::Relaxed);
    if flags & 16 != 0
        && kind == Kind::Online
        && matches!(
            session,
            Session::Online | Session::Unknown | Session::Skipped
        )
    {
        p.detail =
            Some("External DNS lookup failed but a recent address passed a live Internet check");
    }
    let proxy: Option<bool> = {
        #[cfg(windows)]
        {
            windows_dns::proxy_enabled()
        }
        #[cfg(not(windows))]
        {
            None
        }
    };
    let campus_path = route.campus.reason(flags);
    let via_tunnel =
        retry == Some(Signal::Pass) && tunnel_retry(default_virtual, session, [primary, secondary]);
    if session == Session::Online && kind == Kind::Online {
        p.detail = Some(match campus_path {
            "virtual" => "Virtual DNS answer filtered, campus HTTPS and Internet verified",
            "timeout" => "Campus connection timed out, fallback HTTPS and Internet verified",
            "transport" => "Campus connection failed, fallback HTTPS and Internet verified",
            "dns" => "Campus DNS unavailable, fallback HTTPS and Internet verified",
            _ if external.2 => "Campus session and backup Internet response verified",
            _ => p.detail.unwrap_or("Teaching session and Internet verified"),
        });
    } else if session == Session::Unknown && kind == Kind::Online && external.2 {
        p.detail = Some("Backup Internet response verified, campus session unknown");
    } else if session == Session::Unknown && kind == Kind::Degraded {
        p.detail = Some(match campus_path {
            "virtual" => "Virtual DNS answer filtered, campus session unavailable",
            "timeout" => "Campus connection timed out",
            "transport" => "Campus connection failed",
            _ => "Probe results inconclusive",
        });
    }
    if via_tunnel {
        p.detail = Some("Campus session verified, Internet reachable via tunnel");
    }
    p.diagnostics = json!({"via_tunnel":via_tunnel,"campus_path":campus_path,"campus_fallback":flags&32!=0,"recent":flags&8!=0,"primary":code(primary),"secondary":code(secondary),"retry":code(retry),"physical":route.interface.is_some(),"tunnel":default_virtual,"proxy":proxy,"fake":flags&4!=0,"adapter_dns":flags&1!=0,"system_dns":flags&2!=0,"internet":kind==Kind::Online||external.0==Kind::Online||external.2,"session":match session{Session::Verified=>"verified",Session::Limited=>"limited",Session::Skipped=>"skipped",Session::Online=>"online",Session::Offline=>"offline",Session::Unknown=>"unknown",Session::Mismatch=>"mismatch",Session::Conflict=>"conflict",Session::Unverified=>"unverified"},"access":p.access.is_some()});
    if session == Session::Online {
        p.zone = Some("teaching".into());
        p.network_id = teaching_link.as_ref().map(|l| l.id.clone());
    }
    if dorm_conflict {
        p.detail = Some("Conflicting campus zones");
    }
    if kind == Kind::DnsFailure && flags & 4 != 0 {
        p.detail = Some("Fake-IP filtered and DNS unavailable");
    }
    if matches!(
        kind,
        Kind::DnsFailure | Kind::Degraded | Kind::OutsideCampus
    ) {
        #[cfg(windows)]
        windows_dns::refresh();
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
            #[cfg(windows)]
            link => link.and_then(|l| l.dorm_id),
            #[cfg(not(windows))]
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

/// Compare the OS default route against the source-bound probe only on demand.
pub async fn diagnose(zone: &str, limit: Duration) -> Probe {
    let normal = async {
        let route = Route {
            ip: source(Ipv4Addr::new(1, 1, 1, 1))?,
            interface: None,
            campus: Default::default(),
            #[cfg(windows)]
            pool: None,
            flags: AtomicU8::new(0),
            #[cfg(windows)]
            dns: None,
            #[cfg(windows)]
            tunnel: false,
        };
        let result = check(
            &route,
            "http://connect.rom.miui.com/generate_204",
            None,
            limit,
            &mut false,
        )
        .await;
        Some((
            result == Signal::Pass,
            route.flags.load(Ordering::Relaxed) & 4 != 0,
        ))
    };
    let (mut p, result) = tokio::join!(probe(zone, limit), timeout(limit, normal));
    if let Ok(Some((ok, fake))) = result {
        p.diagnostics["default_route"] = json!(ok);
        if fake {
            p.diagnostics["fake"] = json!(true);
        }
    }
    p
}

pub async fn probe(zone: &str, limit: Duration) -> Probe {
    timeout(limit, inspect(zone, limit.mul_f32(0.8)))
        .await
        .map(|v| v.0)
        .unwrap_or(Probe {
            kind: Kind::Degraded,
            diagnostics: Value::Null,
            access: None,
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
) -> Option<(Ipv4Addr, Client, Option<AccessPoint>)> {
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
        let addresses = timeout(limit, route.teaching_addresses(limit))
            .await
            .ok()??;
        client = client.resolve_to_addrs(TEACHING_HOST, &addresses);
    }
    let client = client.build().ok()?;
    let access = if zone == "teaching" {
        let point = match p.access {
            Some(ac) => ac,
            None => discover(&client, BASE, route.ip).await?,
        };
        #[cfg(windows)]
        {
            let default = source(Ipv4Addr::new(1, 1, 1, 1))?;
            let current = identity::teaching_link(default).await?.link?;
            if current.ip != route.ip || current.id != id {
                return None;
            }
        }
        Some(point)
    } else {
        None
    };
    Some((route.ip, client, access))
}

pub fn invalidate_dns() {
    if let Ok(mut until) = LIMITED_UNTIL.lock() {
        *until = None;
    }
    #[cfg(windows)]
    windows_dns::invalidate();
}

pub async fn watch(tx: Sender<()>) {
    use if_watch::tokio::IfWatcher;
    while !tx.is_closed() {
        if let Ok(mut watcher) = IfWatcher::new() {
            // Route metric changes need not add or remove an interface.
            let mut previous = source(Ipv4Addr::new(1, 1, 1, 1));
            let mut route_tick = tokio::time::interval(Duration::from_secs(5));
            route_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _=route_tick.tick()=>{
                        let current = source(Ipv4Addr::new(1,1,1,1));
                        if current!=previous {
                            previous=current;
                            let _=tx.try_send(());
                        }
                    }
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
    #[ignore = "read-only public probe with an active Windows TUN"]
    async fn live_virtual_source() {
        let default = source(Ipv4Addr::new(1, 1, 1, 1)).unwrap();
        assert!(identity::adapters(default).await.unwrap().default_virtual);
        assert_eq!(
            check_virtual_source(default, Duration::from_secs(3)).await,
            Signal::Pass
        );
    }

    #[tokio::test]
    #[cfg(windows)]
    #[ignore = "read-only test on an authenticated SZU teaching network"]
    async fn live_fixed_campus_endpoint_without_dns() {
        let default = source(Ipv4Addr::new(1, 1, 1, 1)).unwrap();
        let link = identity::teaching_link(default)
            .await
            .unwrap()
            .link
            .unwrap();
        let peer = campus_endpoint(link.ip, Some(link.index)).unwrap();
        let client = builder(link.ip, Duration::from_secs(4))
            .resolve(TEACHING_HOST, peer)
            .build()
            .unwrap();
        assert_eq!(
            read_status(&client, BASE, link.ip, &mut None).await,
            Some(Session::Online)
        );
        assert!(discover(&client, BASE, link.ip).await.is_some());
    }
    #[tokio::test]
    #[cfg(windows)]
    #[ignore = "read-only test on an authenticated SZU teaching network"]
    async fn live_teaching_session() {
        for zone in ["teaching", "auto", "teaching", "auto"] {
            let (p, route) = timeout(
                Duration::from_secs(3),
                inspect(zone, Duration::from_millis(2400)),
            )
            .await
            .unwrap();
            eprintln!("{:?} {}", p.detail, p.diagnostics);
            assert_eq!(p.kind, Kind::Online);
            assert_eq!(p.diagnostics["internet"], true);
            assert!(p.detail.is_some());
            assert_eq!(p.diagnostics["physical"], true);
            assert_eq!(p.diagnostics["session"], "online");
            let route = route.unwrap();
            let limit = Duration::from_secs(3);
            let addresses = route.teaching_addresses(limit).await.unwrap();
            let client = builder(route.ip, limit)
                .resolve_to_addrs(TEACHING_HOST, &addresses)
                .build()
                .unwrap();
            assert!(discover(&client, BASE, route.ip).await.is_some());
        }
    }

    #[tokio::test]
    async fn active_session_accepts_verified_backup() {
        let backup = assess("teaching", Signal::Dns, async { Signal::Pass }).await;
        assert_eq!(combine(backup, Session::Online).0, Kind::Online);
        assert_eq!(combine(backup, Session::Unknown).0, Kind::Online);
        let failed = assess("teaching", Signal::Miss, async { Signal::Miss }).await;
        assert_eq!(combine(failed, Session::Online).0, Kind::Degraded);
    }

    #[tokio::test]
    async fn virtual_probe_is_never_campus_evidence() {
        let failed = [Some(Signal::Dns), Some(Signal::Timeout)];
        assert!(tunnel_retry(true, Session::Online, failed));
        assert!(!tunnel_retry(false, Session::Online, failed));
        for state in [
            Session::Unknown,
            Session::Offline,
            Session::Conflict,
            Session::Limited,
            Session::Mismatch,
        ] {
            assert!(!tunnel_retry(true, state, failed));
        }
        for signal in [
            Signal::Foreign,
            Signal::Portal("teaching"),
            Signal::Pass,
            Signal::Miss,
        ] {
            assert!(!tunnel_retry(
                true,
                Session::Online,
                [Some(signal), failed[1]]
            ));
        }
    }

    #[tokio::test]
    async fn backup_never_overrides_portal_or_identity_conflict() {
        for first in [Signal::Portal("teaching"), Signal::Foreign] {
            let ext = assess("auto", first, async { Signal::Pass }).await;
            assert_eq!(combine(ext, Session::Unknown).0, Kind::Degraded);
        }
        for first in [Signal::Dns, Signal::Timeout, Signal::Transport] {
            let ext = assess("teaching", first, async { Signal::Pass }).await;
            assert_eq!(combine(ext, Session::Unknown).0, Kind::Online);
            assert_eq!(combine(ext, Session::Offline).0, Kind::AuthRequired);
            assert_eq!(combine(ext, Session::Conflict).0, Kind::Degraded);
        }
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

    #[tokio::test]
    #[cfg(windows)]
    async fn dns_failure_uses_only_the_fixed_campus_origin() {
        let mut route = Route {
            ip: Ipv4Addr::new(172, 31, 99, 2),
            interface: Some(9),
            dns: None,
            tunnel: true,
            campus: Default::default(),
            #[cfg(windows)]
            pool: None,
            flags: AtomicU8::new(0),
        };
        let limit = Duration::from_secs(4);
        let resolved = SocketAddr::from(([172, 31, 99, 3], 443));
        assert_eq!(
            route
                .teaching_lookup(limit, |_| async { Some((vec![resolved], true)) })
                .await,
            Some(vec![resolved])
        );
        assert_eq!(route.flags.load(Ordering::Relaxed), 0);
        assert_eq!(
            route
                .teaching_lookup(limit, |budget| async move {
                    assert!(budget <= Duration::from_millis(650));
                    None
                })
                .await,
            Some(vec![SocketAddr::from(([172, 31, 63, 36], 443))])
        );
        assert_ne!(route.flags.load(Ordering::Relaxed) & 32, 0);
        route.interface = None;
        assert!(route
            .teaching_lookup(limit, |_| async { None })
            .await
            .is_none());
    }
    #[test]
    fn campus_fallback_is_scoped_and_conflicts_never_login() {
        let ip = Ipv4Addr::new(172, 31, 99, 2);
        assert_eq!(campus_endpoint(ip, Some(9)).unwrap().port(), 443);
        assert!(campus_endpoint(ip, None).is_none());
        assert!(campus_endpoint(Ipv4Addr::new(192, 168, 0, 2), Some(9)).is_none());
        assert_eq!(
            parse_session(
                br#"{"error":"not_online_error","online_ip":"172.31.99.3"}"#,
                ip
            ),
            Session::Mismatch
        );
        assert_eq!(
            parse_session(
                br#"{"error":"not_online_error","client_ip":"172.31.99.3"}"#,
                ip
            ),
            Session::Mismatch
        );
        for status in [Session::Mismatch, Session::Conflict, Session::Unverified] {
            assert_eq!(
                combine(
                    External(Kind::AuthRequired, Some("teaching"), false),
                    status
                ),
                (Kind::Degraded, None)
            );
        }
    }
    #[test]
    fn alternate_offline_codes_and_conflicts() {
        let ip = Ipv4Addr::LOCALHOST;
        for body in [
            r#"check({"res":"ip_not_online_error"})"#,
            r#"{"error":"not_online"}"#,
            r#"{"error":"not_online_error","online_ip":"127.0.0.1"}"#,
        ] {
            assert_eq!(parse_session(body.as_bytes(), ip), Session::Offline);
        }
        assert_eq!(
            parse_session(br#"check({"error":"not_online_error","res":"ok"})"#, ip),
            Session::Conflict
        );
    }
    #[test]
    fn portal_requires_explicit_status_and_matching_address() {
        let ip = Ipv4Addr::new(10, 0, 0, 2);
        let page = "var CONFIG = {\n acid : \"12\",\n ip : \"10.0.0.2\",\n};";
        assert_eq!(config(page, ip).unwrap().id, "12");
        assert!(config(page, Ipv4Addr::LOCALHOST).is_none());
        assert_eq!(config(&page.replace("12", "31"), ip).unwrap().id, "31");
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

#[cfg(test)]
#[path = "../../../tests/mock_portal.rs"]
mod mock;
#[cfg(test)]
mod regression {
    use super::*;
    #[tokio::test]
    async fn expired_session_dynamic_zone_then_online() {
        let (base, task) = mock::server(vec![
            (
                "/cgi-bin/rad_user_info",
                r#"check({"error":"not_online_error"})"#,
            ),
            (
                "/index_1.html",
                r#"<meta content="0;URL=/srun_portal_pc?ac_id=37&amp;ac-ip=10.0.0.3">"#,
            ),
            (
                "/srun_portal_pc?ac_id=37&ac-ip=10.0.0.3",
                "var CONFIG={acid:'37',ip:'10.0.0.2'};",
            ),
            (
                "/cgi-bin/rad_user_info",
                r#"{"error":"ok","online_ip":"10.0.0.2"}"#,
            ),
        ]);
        let client = builder(Ipv4Addr::LOCALHOST, Duration::from_secs(2))
            .build()
            .unwrap();
        let ip = Ipv4Addr::new(10, 0, 0, 2);
        let mut access = None;
        assert_eq!(
            read_status(&client, &base, ip, &mut access).await,
            Some(Session::Offline)
        );
        assert_eq!(access.unwrap().id, "37");
        assert_eq!(
            read_status(&client, &base, ip, &mut None).await,
            Some(Session::Online)
        );
        task.join().unwrap();
    }
    #[tokio::test]
    async fn offline_with_matching_address_needs_confirmed_portal() {
        let (base, task) = mock::server(vec![
            (
                "/cgi-bin/rad_user_info",
                r#"{"error":"not_online_error","online_ip":"10.0.0.2"}"#,
            ),
            (
                "/index_1.html",
                r#"<meta content="0;url=/srun_portal_pc?ac_id=12">"#,
            ),
            ("ac_id=12", "var CONFIG={acid:'12',ip:'10.0.0.2'};"),
        ]);
        let c = builder(Ipv4Addr::LOCALHOST, Duration::from_secs(2))
            .build()
            .unwrap();
        let mut access = None;
        let status = read_status(&c, &base, Ipv4Addr::new(10, 0, 0, 2), &mut access)
            .await
            .unwrap();
        assert_eq!(status, Session::Offline);
        assert_eq!(access.unwrap().id, "12");
        assert_eq!(
            combine(External(Kind::DnsFailure, None, false), status),
            (Kind::AuthRequired, Some("teaching"))
        );
        task.join().unwrap();
    }
    #[tokio::test]
    async fn mismatched_controller_page_blocks_login() {
        let (base, task) = mock::server(vec![
            ("/cgi-bin/rad_user_info", r#"{"res":"not_online"}"#),
            (
                "/index_1.html",
                r#"<meta content="0;url=/srun_portal_pc?ac_id=37">"#,
            ),
            ("ac_id=37", "var CONFIG={acid:'38',ip:'10.0.0.2'};"),
        ]);
        let c = builder(Ipv4Addr::LOCALHOST, Duration::from_secs(2))
            .build()
            .unwrap();
        assert_eq!(
            read_status(&c, &base, Ipv4Addr::new(10, 0, 0, 2), &mut None).await,
            Some(Session::Unverified)
        );
        task.join().unwrap();
    }
    #[test]
    fn reject_unsafe_portal_and_dns_answers() {
        for url in [
            "//example.org/srun_portal_pc?ac_id=1",
            "/srun_portal_pc?ac_id=1&ac_id=2",
            "/srun_portal_pc?ac_id=0",
            "/srun_portal_pc?ac_id=x",
            "/srun_portal_pc?ac_id=1&ac_ip=198.18.0.2",
        ] {
            assert!(parameters(url).is_none());
        }
        let r = Route {
            ip: Ipv4Addr::LOCALHOST,
            interface: None,
            campus: Default::default(),
            #[cfg(windows)]
            pool: None,
            flags: AtomicU8::new(0),
            #[cfg(windows)]
            dns: None,
            #[cfg(windows)]
            tunnel: false,
        };
        for bit in [1, 2] {
            assert!(r
                .filter(
                    vec![
                        "198.18.0.1:443".parse().unwrap(),
                        "198.19.255.255:80".parse().unwrap()
                    ],
                    bit
                )
                .is_none());
            assert_eq!(
                r.filter(
                    vec![
                        "198.19.0.1:443".parse().unwrap(),
                        "10.0.0.1:443".parse().unwrap()
                    ],
                    bit
                )
                .unwrap()
                .len(),
                1
            );
        }
        assert_eq!(r.flags.load(Ordering::Relaxed), 7 | 64);
    }
}

// Deterministic DNS and probe timing, without touching the network.
#[cfg(test)]
mod timing_tests {
    use super::*;
    use Signal::*;
    async fn after(ms: u64, value: Signal) -> Signal {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        value
    }
    #[tokio::test(start_paused = true)]
    async fn limited_status_never_authorizes_login() {
        let limited = parse_session(
            br#"{"res":"speed_limit_error","error":"speed_limit_error"}"#,
            Ipv4Addr::LOCALHOST,
        );
        assert_eq!(limited, Session::Limited);
        let portal = assess("auto", Portal("teaching"), async { Portal("teaching") }).await;
        assert_eq!(combine(portal, limited), (Kind::Degraded, None));
    }
    #[tokio::test(start_paused = true)]
    async fn normal_path_never_starts_backup() {
        assert_eq!(
            probes(
                after(90, Pass),
                async { panic!("unnecessary request") },
                Duration::from_millis(2400)
            )
            .await,
            (Some(Pass), None)
        );
    }
    #[tokio::test(start_paused = true)]
    async fn late_adapter_dns_survives_failed_system_lookup() {
        let result = hedge(
            after(1250, Pass),
            after(50, Dns),
            Duration::from_millis(120),
            |v| *v == Pass,
        )
        .await;
        assert_eq!(result, (Some(Pass), Some(Dns)));
    }
    #[tokio::test(start_paused = true)]
    async fn slow_primary_or_backup_can_still_verify() {
        let limit = Duration::from_millis(2400);
        assert_eq!(
            probes(after(1600, Pass), after(100, Dns), limit).await,
            (Some(Pass), Some(Dns))
        );
        let start = tokio::time::Instant::now();
        assert_eq!(
            probes(after(5000, Dns), after(1400, Pass), limit).await,
            (None, Some(Pass))
        );
        assert!(start.elapsed() < limit);
    }
    #[tokio::test(start_paused = true)]
    async fn retain_both_negative_results_and_bound_the_deadline() {
        let limit = Duration::from_millis(2400);
        let conflicting = (Portal("teaching"), Portal("dorm"));
        assert_eq!(
            probes(after(500, conflicting.0), after(10, conflicting.1), limit).await,
            (Some(conflicting.0), Some(conflicting.1))
        );
        let start = tokio::time::Instant::now();
        assert_eq!(
            probes(after(5000, Pass), after(5000, Pass), limit).await,
            (Some(Timeout), Some(Timeout))
        );
        assert!(start.elapsed() <= limit + Duration::from_millis(2));
        assert_eq!(
            probes(after(800, Dns), after(1000, Dns), limit).await,
            (Some(Dns), Some(Dns))
        );
    }
}

// Observe only external endpoints without polling the campus session API.
#[tokio::test]
#[ignore]
async fn live_external_series() {
    let mut verified = 0;
    for i in 0..13 {
        if i != 0 {
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
        let p = probe("dorm", Duration::from_secs(3)).await;
        eprintln!(
            "sample {i} {:?} {:?} {}",
            p.kind, p.latency_ms, p.diagnostics
        );
        verified += usize::from(p.diagnostics["internet"] == true);
    }
    assert_eq!(verified, 13);
}

#[cfg(all(test, windows))]
mod dns_order_tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn tunnel_uses_system_cache_before_wire_queries() {
        let hit = async { Some(2) };
        assert_eq!(
            resolve_ordered(true, async { panic!("unnecessary DHCP lookup") }, hit).await,
            Some(2)
        );
        assert_eq!(
            resolve_ordered(false, async { Some(1) }, async {
                panic!("unexpected system lookup")
            })
            .await,
            Some(1)
        );
    }
    #[tokio::test(start_paused = true)]
    async fn tunnel_still_recovers_from_filtered_or_stalled_system_dns() {
        assert_eq!(
            resolve_ordered(true, async { Some(1) }, async { None }).await,
            Some(1)
        );
        assert_eq!(
            resolve_ordered(true, async { Some(1) }, std::future::pending()).await,
            Some(1)
        );
        assert_eq!(
            resolve_ordered::<u8>(true, async { None }, async { None }).await,
            None
        );
    }
}

#[cfg(windows)]
#[tokio::test(start_paused = true)]
async fn tun_dns_hedge_is_bounded_and_never_uses_a_negative_to_cancel_dns() {
    use tokio::time::{sleep, Instant};
    let budget = Duration::from_secs(3);
    let now = Instant::now();
    assert_eq!(
        race_dns(
            async { Some(1) },
            async { panic!("warm resolver should win") },
            budget
        )
        .await,
        Ok(1)
    );
    assert_eq!(
        race_dns::<u8>(std::future::pending(), async { Signal::Pass }, budget).await,
        Err(Signal::Pass)
    );
    assert_eq!(now.elapsed(), Duration::from_millis(350));
    assert_eq!(
        race_dns(
            async {
                sleep(Duration::from_millis(450)).await;
                Some(2)
            },
            async { Signal::Transport },
            budget
        )
        .await,
        Ok(2)
    );
    assert_eq!(
        race_dns::<u8>(async { None }, async { Signal::Dns }, budget).await,
        Err(Signal::Dns)
    );
}
