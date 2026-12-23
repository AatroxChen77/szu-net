use std::{
    net::{Ipv4Addr, SocketAddr},
    ptr,
};
use tokio::sync::Semaphore;
use windows_sys::Win32::NetworkManagement::Dns::{
    DnsFree, DnsFreeRecordList, DnsQueryEx, DNS_QUERY_NO_HOSTS_FILE, DNS_QUERY_NO_MULTICAST,
    DNS_QUERY_REQUEST, DNS_QUERY_REQUEST_VERSION1, DNS_QUERY_RESULT, DNS_QUERY_RESULTS_VERSION1,
    DNS_QUERY_TREAT_AS_FQDN, DNS_QUERY_WIRE_ONLY, DNS_RECORDA, DNS_TYPE_A,
};

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(PartialEq, Eq, Clone)]
struct Key {
    pool: Option<Ipv4Addr>,
    host: String,
    port: u16,
    index: u32,
    source: Ipv4Addr,
    server: Option<Ipv4Addr>,
}
#[derive(Default)]
struct Cache(Vec<(Key, Instant, Vec<SocketAddr>)>);
impl Cache {
    fn get(&mut self, key: &Key, now: Instant) -> Option<Vec<SocketAddr>> {
        self.0.retain(|(_, until, _)| *until > now);
        self.0
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, _, v)| v.clone())
    }
    fn put(&mut self, key: Key, now: Instant, ttl: u32, addresses: &[SocketAddr]) {
        self.0.retain(|(k, until, _)| *until > now && k != &key);
        if ttl == 0
            || addresses.is_empty()
            || addresses
                .iter()
                .any(|a| !matches!(a.ip(),std::net::IpAddr::V4(ip) if crate::usable(ip) && !suspected(key.pool,key.source,ip)))
        {
            return;
        }
        if self.0.len() >= 16 {
            self.0.remove(0);
        }
        self.0.push((
            key,
            now + Duration::from_secs(ttl.min(90).into()),
            addresses.to_vec(),
        ));
    }
}
// Limit the heuristic to a nearby block of the *active* virtual resolver.
// Never blacklist an entire public /8 or the physical campus subnet.
pub(super) fn suspected(pool: Option<Ipv4Addr>, physical: Ipv4Addr, addr: Ipv4Addr) -> bool {
    pool.is_some_and(|anchor| {
        anchor.octets()[..2] == addr.octets()[..2] && physical.octets()[..2] != addr.octets()[..2]
    })
}
static CACHE: Mutex<Cache> = Mutex::new(Cache(Vec::new()));

// Only the two external connectivity probes use this cache. A successful
// response can extend the idle deadline but never the DNS age limit.
#[derive(Clone, PartialEq, Eq)]
struct Endpoint {
    pool: Option<Ipv4Addr>,
    tunnel: bool,
    index: u32,
    source: Ipv4Addr,
    server: Option<Ipv4Addr>,
    host: String,
}
#[derive(Default)]
struct Recent(Vec<LivePeer>);
const MAX_IDLE: Duration = Duration::from_secs(180);
const MAX_DNS_AGE: Duration = Duration::from_secs(600);
struct LivePeer {
    key: Endpoint,
    addr: SocketAddr,
    idle_until: Instant,
    hard_until: Instant,
}
impl LivePeer {
    fn valid(&self, now: Instant) -> bool {
        now < self.idle_until && now < self.hard_until
    }
}
impl Recent {
    fn get(&self, key: &Endpoint, now: Instant) -> Option<SocketAddr> {
        self.0
            .iter()
            .find(|peer| &peer.key == key && peer.valid(now))
            .map(|peer| peer.addr)
    }
    fn confirm(&mut self, key: &Endpoint, now: Instant, addr: SocketAddr) {
        if let Some(peer) = self
            .0
            .iter_mut()
            .find(|p| &p.key == key && p.addr == addr && p.valid(now))
        {
            peer.idle_until = now + MAX_IDLE;
        }
    }
    fn remember(&mut self, key: Endpoint, now: Instant, addr: SocketAddr) {
        if !matches!(addr.ip(),std::net::IpAddr::V4(ip) if crate::usable(ip)&&!ip.is_private())
            || addr.port() != 80
        {
            return;
        }
        self.0.retain(|peer| peer.key != key && peer.valid(now));
        if self.0.len() >= 4 {
            self.0.remove(0);
        }
        self.0.push(LivePeer {
            key,
            addr,
            idle_until: now + MAX_IDLE,
            hard_until: now + MAX_DNS_AGE,
        });
    }
}
static RECENT: Mutex<Recent> = Mutex::new(Recent(Vec::new()));
fn endpoint(route: &crate::Route, host: &str) -> Option<Endpoint> {
    Some(Endpoint {
        pool: route.pool,
        tunnel: route.tunnel,
        index: route.interface?,
        source: route.ip,
        server: route.dns,
        host: host.into(),
    })
}
pub(super) fn recent(route: &crate::Route, host: &str) -> Option<SocketAddr> {
    RECENT
        .lock()
        .ok()?
        .get(&endpoint(route, host)?, Instant::now())
}
pub(super) fn validated(route: &crate::Route, host: &str, addr: SocketAddr, reused: bool) {
    if let (Some(key), Ok(mut recent)) = (endpoint(route, host), RECENT.lock()) {
        if reused {
            recent.confirm(&key, Instant::now(), addr);
        } else {
            recent.remember(key, Instant::now(), addr);
        }
    }
}

#[test]
fn validated_probe_survives_dns_outage_but_not_indefinitely() {
    let key = Endpoint {
        pool: None,
        tunnel: true,
        index: 9,
        source: Ipv4Addr::new(10, 0, 0, 2),
        server: None,
        host: "probe".into(),
    };
    let mut recent = Recent::default();
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let addr = "1.1.1.1:80".parse().unwrap();
    recent.remember(key.clone(), start, addr);
    // 21:17:xx resolved, then a real HTTP 204 at +62s and +124s.
    for n in [62, 124, 186, 248, 310, 372, 434, 496, 558] {
        assert_eq!(recent.get(&key, at(n)), Some(addr));
        recent.confirm(&key, at(n), addr);
    }
    assert!(recent.get(&key, at(600)).is_none());
    recent.confirm(&key, at(601), addr);
    assert!(recent.get(&key, at(602)).is_none());
    recent.remember(key.clone(), at(605), addr);
    recent.confirm(&key, at(700), "1.0.0.1:80".parse().unwrap());
    assert!(recent.get(&key, at(785)).is_none());
}

#[test]
fn recent_probe_is_short_lived_and_scoped_to_the_link() {
    let mut c = Recent::default();
    let now = Instant::now();
    let k = Endpoint {
        pool: None,
        tunnel: true,
        index: 5,
        source: Ipv4Addr::new(10, 0, 0, 2),
        server: None,
        host: "probe".into(),
    };
    for a in ["198.18.1.1:80", "192.168.1.1:80", "1.1.1.1:443"] {
        c.remember(k.clone(), now, a.parse().unwrap());
        assert!(c.get(&k, now).is_none());
    }
    let a = "1.1.1.1:80".parse().unwrap();
    c.remember(k.clone(), now, a);
    assert_eq!(c.get(&k, now), Some(a));
    assert!(c
        .get(
            &Endpoint {
                tunnel: false,
                ..k.clone()
            },
            now
        )
        .is_none());
    assert!(c
        .get(
            &Endpoint {
                index: 6,
                ..k.clone()
            },
            now
        )
        .is_none());
    assert!(c
        .get(
            &Endpoint {
                host: "other".into(),
                ..k.clone()
            },
            now
        )
        .is_none());
    assert!(c.get(&k, now + Duration::from_secs(180)).is_none());
}

pub(super) fn invalidate() {
    if let Ok(mut r) = RECENT.lock() {
        r.0.clear();
    }
    refresh();
}
pub(super) fn refresh() {
    if let Ok(mut c) = CACHE.lock() {
        c.0.clear();
    }
}
static REQUESTS: Semaphore = Semaphore::const_new(3);

pub(super) async fn lookup(
    host: String,
    port: u16,
    index: u32,
    server: Option<Ipv4Addr>,
    source: Ipv4Addr,
    pool: Option<Ipv4Addr>,
) -> Option<Vec<SocketAddr>> {
    let key = Key {
        pool,
        host: host.clone(),
        port,
        index,
        source,
        server,
    };
    if let Some(hit) = CACHE.lock().ok()?.get(&key, Instant::now()) {
        return Some(hit);
    }
    // Keep the permit in the synchronous worker even if Tokio times out.
    let permit = REQUESTS.try_acquire().ok()?;
    let (addresses, ttl) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        query(&host, port, index, server)
    })
    .await
    .ok()
    .flatten()?;
    CACHE.lock().ok()?.put(key, Instant::now(), ttl, &addresses);
    Some(addresses)
}

struct Records(*mut DNS_RECORDA);
impl Drop for Records {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: DnsQueryEx allocated and returned the owned list.
            unsafe { DnsFree(self.0.cast(), DnsFreeRecordList) }
        }
    }
}

fn query(
    host: &str,
    port: u16,
    index: u32,
    server: Option<Ipv4Addr>,
) -> Option<(Vec<SocketAddr>, u32)> {
    let name: Vec<u16> = host.encode_utf16().chain([0]).collect();
    // One sockaddr_in, owned until the synchronous DnsQueryEx returns.
    let mut servers: windows_sys::Win32::NetworkManagement::Dns::DNS_ADDR_ARRAY =
        unsafe { std::mem::zeroed() };
    if let Some(server) = server {
        servers.MaxCount = 1;
        servers.AddrCount = 1;
        servers.Family = windows_sys::Win32::Networking::WinSock::AF_INET;
        let mut sa = [0i8; 32];
        sa[..2].copy_from_slice(&servers.Family.to_ne_bytes().map(|v| v as i8));
        sa[2..4].copy_from_slice(&53u16.to_be_bytes().map(|v| v as i8));
        sa[4..8].copy_from_slice(&server.octets().map(|v| v as i8));
        servers.AddrArray[0].MaxSa = sa;
        servers.AddrArray[0].Data.DnsAddrUserDword = [16, 0, 0, 0, 0, 0, 0, 0];
    }
    let request = DNS_QUERY_REQUEST {
        Version: DNS_QUERY_REQUEST_VERSION1,
        QueryName: name.as_ptr(),
        QueryType: DNS_TYPE_A,
        QueryOptions: u64::from(
            DNS_QUERY_WIRE_ONLY
                | DNS_QUERY_NO_HOSTS_FILE
                | DNS_QUERY_NO_MULTICAST
                | DNS_QUERY_TREAT_AS_FQDN,
        ),
        pDnsServerList: if server.is_some() {
            &mut servers
        } else {
            ptr::null_mut()
        },
        // DnsQueryEx rejects a custom server list plus a nonzero interface
        // index (ERROR_INVALID_PARAMETER). Prefer the adapter DNS server.
        InterfaceIndex: if server.is_some() { 0 } else { index },
        pQueryCompletionCallback: None,
        pQueryContext: ptr::null_mut(),
    };
    let mut result = DNS_QUERY_RESULT {
        Version: DNS_QUERY_RESULTS_VERSION1,
        QueryStatus: 0,
        QueryOptions: 0,
        pQueryRecords: ptr::null_mut(),
        Reserved: ptr::null_mut(),
    };
    // SAFETY: the synchronous request uses the live UTF-16 name and writable
    // output struct for the duration of the call.
    let status = unsafe { DnsQueryEx(&request, &mut result, ptr::null_mut()) };
    let records = Records(result.pQueryRecords);
    if status != 0 || result.QueryStatus != 0 {
        return None;
    }
    let mut addresses = Vec::new();
    let mut ttl = 90u32;
    let mut record = records.0;
    // SAFETY: DNS API returned this linked list and Records retains it.
    while let Some(entry) = unsafe { record.as_ref() } {
        record = entry.pNext;
        ttl = ttl.min(entry.dwTtl);
        if entry.wType == DNS_TYPE_A && entry.wDataLength == 4 {
            let ip = Ipv4Addr::from(unsafe { entry.Data.A.IpAddress }.to_ne_bytes());
            if !ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast() && !ip.is_broadcast()
            {
                addresses.push(SocketAddr::from((ip, port)));
            }
        }
    }
    (!addresses.is_empty()).then_some((addresses, ttl))
}

pub(super) fn proxy_enabled() -> Option<bool> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let key: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings"
        .encode_utf16()
        .chain([0])
        .collect();
    let name: Vec<u16> = "ProxyEnable".encode_utf16().chain([0]).collect();
    let mut value = 0u32;
    let mut len = 4;
    // Only read the user proxy toggle, never server URLs or credentials.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut len,
        )
    };
    (code == 0).then_some(value != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_expires_and_never_reuses_fake_or_cross_link_answers() {
        let mut cache = Cache::default();
        let key = Key {
            pool: None,
            host: "test".into(),
            port: 443,
            index: 3,
            source: Ipv4Addr::new(10, 0, 0, 1),
            server: None,
        };
        let now = Instant::now();
        cache.put(key.clone(), now, 300, &["198.18.1.2:443".parse().unwrap()]);
        assert!(cache.get(&key, now).is_none());
        cache.put(key.clone(), now, 3, &["10.0.0.2:443".parse().unwrap()]);
        assert!(cache.get(&key, now).is_some());
        assert!(cache
            .get(
                &Key {
                    index: 4,
                    ..key.clone()
                },
                now
            )
            .is_none());
        assert!(cache.get(&key, now + Duration::from_secs(3)).is_none());
    }
    #[test]
    fn a_vpn_switch_cannot_reuse_a_virtual_answer() {
        let mut cache = Cache::default();
        let key = Key {
            host: "campus".into(),
            index: 1,
            server: None,
            source: Ipv4Addr::new(172, 31, 1, 3),
            port: 443,
            pool: None,
        };
        let now = Instant::now();
        let addr = "28.0.3.5:443".parse().unwrap();
        cache.put(key.clone(), now, 60, &[addr]);
        assert!(cache.get(&key, now).is_some());
        let tunnel = Key {
            pool: Some(Ipv4Addr::new(28, 0, 0, 1)),
            ..key
        };
        assert!(cache.get(&tunnel, now).is_none());
        cache.put(tunnel.clone(), now, 60, &[addr]);
        assert!(cache.get(&tunnel, now).is_none());
    }
    #[tokio::test]
    #[ignore = "requires a reachable IPv4 DNS server on the Windows physical adapter"]
    async fn live_adapter_dns() {
        let default = crate::source(Ipv4Addr::new(1, 1, 1, 1)).unwrap();
        let link = crate::identity::teaching_link(default)
            .await
            .unwrap()
            .link
            .unwrap();
        assert!(link.dns.is_some());
        let results = lookup(
            crate::TEACHING_HOST.into(),
            443,
            link.index,
            link.dns,
            link.ip,
            link.pool,
        )
        .await;
        assert!(results.is_some_and(|list| list
            .iter()
            .any(|v| matches!(v.ip(),std::net::IpAddr::V4(ip) if crate::usable(ip)))));
    }
}
