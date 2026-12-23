//! Derive consent only from a single physical interface with a known next hop.
#[cfg(any(not(windows), test))]
use crate::DORM;
#[cfg(not(windows))]
use crate::{fingerprint, source};
#[cfg(not(windows))]
use netdev::Interface;
#[cfg(any(not(windows), test))]
use netdev::MacAddr;
use std::net::Ipv4Addr;
use tokio::sync::Semaphore;

// Keep the permit in the blocking closure. A Tokio timeout can drop the join
// handle but cannot cancel a synchronous interface or ARP query.
static DISCOVERY: Semaphore = Semaphore::const_new(1);

#[derive(Clone)]
pub(super) struct TeachingLink {
    pub ip: Ipv4Addr,
    pub index: u32,
    #[cfg(windows)]
    pub dns: Option<Ipv4Addr>,
    #[cfg(windows)]
    pub pool: Option<Ipv4Addr>,
    #[cfg(windows)]
    pub dorm_id: Option<String>,
    pub id: String,
}

#[cfg(windows)]
pub(super) struct TeachingSelection {
    pub link: Option<TeachingLink>,
    pub default_virtual: bool,
    alternatives: Vec<TeachingLink>,
}

// Windows adapter selection for both HTTPS and network-specific dorm consent.
#[cfg(windows)]
pub(super) async fn adapters(default: Ipv4Addr) -> Option<TeachingSelection> {
    let permit = DISCOVERY.try_acquire().ok()?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        windows::teaching_link(default)
    })
    .await
    .ok()?
}

#[cfg(windows)]
pub(super) async fn teaching_link(default: Ipv4Addr) -> Option<TeachingSelection> {
    let mut selection = adapters(default).await?;
    if selection.default_virtual
        && selection.link.is_none()
        && (2..=3).contains(&selection.alternatives.len())
    {
        // Anonymous HTTPS evidence only. Never try credentials on candidate links.
        let results = futures_util::future::join_all(selection.alternatives.drain(..).map(
            |link| async move {
                let route = crate::Route {
                    ip: link.ip,
                    interface: Some(link.index),
                    dns: link.dns,
                    pool: link.pool,
                    campus: Default::default(),
                    tunnel: true,
                    flags: std::sync::atomic::AtomicU8::new(0),
                };
                let budget = std::time::Duration::from_millis(750);
                let session =
                    tokio::time::timeout(budget, crate::query_session(&route, budget, &mut None))
                        .await
                        .ok()
                        .flatten();
                matches!(
                    session,
                    Some(crate::Session::Online | crate::Session::Offline)
                )
                .then_some(link)
            },
        ))
        .await;
        selection.link = unique_verified(results);
    }
    Some(selection)
}

#[cfg(any(windows, test))]
fn unique_verified<T>(results: Vec<Option<T>>) -> Option<T> {
    let mut links = results.into_iter().flatten();
    let first = links.next()?;
    links.next().is_none().then_some(first)
}
#[cfg(test)]
#[test]
fn ambiguity_needs_exactly_one_verified_route() {
    assert_eq!(unique_verified(vec![Some(1), None]), Some(1));
    assert_eq!(unique_verified(vec![Some(1), Some(2)]), None);
    assert_eq!(unique_verified(vec![None::<u8>, None]), None);
}
#[cfg(windows)]
mod windows;

#[cfg(any(windows, test))]
fn choose_link<T>(
    default: Ipv4Addr,
    mut candidates: impl Iterator<Item = (Ipv4Addr, T)>,
) -> Option<(Ipv4Addr, T)> {
    let first = candidates.next()?;
    if first.0 == default {
        return Some(first);
    }
    let mut ambiguous = false;
    for candidate in candidates {
        if candidate.0 == default {
            return Some(candidate);
        }
        ambiguous = true;
    }
    (!ambiguous).then_some(first)
}

#[cfg(not(windows))]
pub(super) async fn identify(ip: Ipv4Addr, dorm: bool) -> Option<String> {
    let permit = DISCOVERY.try_acquire().ok()?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let interfaces = netdev::get_interfaces();
        let mut candidates = interfaces
            .iter()
            .filter(|i| i.is_up() && i.ipv4.iter().any(|a| a.addr() == ip));
        let selected = candidates.next()?;
        if candidates.next().is_some() || selected.is_tun() || !selected.is_physical() {
            return None;
        }
        let subnet = *selected.ipv4.iter().find(|a| a.addr() == ip)?;
        let target = if dorm {
            DORM
        } else {
            Ipv4Addr::new(1, 1, 1, 1)
        };
        let (gateway, mac) = next_hop(selected, ip, target)?;
        if source(target) != Some(ip) {
            return None;
        }
        fingerprint(&selected.name, subnet, gateway, mac)
    })
    .await
    .ok()
    .flatten()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn next_hop(selected: &Interface, ip: Ipv4Addr, _target: Ipv4Addr) -> Option<(Ipv4Addr, MacAddr)> {
    let gateway = selected.gateway.as_ref()?;
    let addr = single_gateway(selected.ipv4.first()?.addr(), ip, &gateway.ipv4)?;
    Some((addr, gateway.mac_addr))
}

#[cfg(any(not(any(target_os = "linux", windows)), test))]
fn single_gateway(first: Ipv4Addr, source: Ipv4Addr, gateways: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    match gateways {
        [gateway] if first == source => Some(*gateway),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn next_hop(selected: &Interface, _ip: Ipv4Addr, target: Ipv4Addr) -> Option<(Ipv4Addr, MacAddr)> {
    use std::fs::read_to_string;
    linux_neighbor(
        &selected.name,
        target,
        &read_to_string("/proc/net/route").ok()?,
        &read_to_string("/proc/net/arp").ok()?,
    )
}

// netdev's Linux map loses the device column when two links have a router
// at the same address. Join the kernel tables by *both* device and IPv4.
#[cfg(any(target_os = "linux", test))]
fn linux_neighbor(
    device: &str,
    target: Ipv4Addr,
    routes: &str,
    arp: &str,
) -> Option<(Ipv4Addr, MacAddr)> {
    let mut gateway = None;
    for line in routes.lines().skip(1) {
        let row: Vec<_> = line.split_whitespace().collect();
        if row.first() != Some(&device) {
            continue;
        }
        let field = |i: usize| u32::from_str_radix(row.get(i)?, 16).ok();
        let mask = field(7)?;
        if field(3)? & 1 == 0 || (u32::from_ne_bytes(target.octets()) & mask) != field(1)? {
            continue;
        }
        let next = Ipv4Addr::from(field(2)?.to_ne_bytes());
        // Do not guess between policy routes, on-link destinations or
        // multiple matching next hops on this adapter.
        if next.is_unspecified() || gateway.is_some_and(|prev| prev != next) {
            return None;
        }
        gateway = Some(next);
    }
    let gateway = gateway?;
    let mut mac = None;
    for line in arp.lines().skip(1) {
        let row: Vec<_> = line.split_whitespace().collect();
        if row.get(5) != Some(&device) || row[0].parse::<Ipv4Addr>().ok() != Some(gateway) {
            continue;
        }
        if mac.is_some() || u32::from_str_radix(row[2].trim_start_matches("0x"), 16).ok()? & 2 == 0
        {
            return None;
        }
        let parsed = MacAddr::from_hex_format(row[3]);
        if parsed.address() != row[3].to_ascii_lowercase() {
            return None;
        }
        mac = Some(parsed);
    }
    Some((gateway, mac?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_router_address_keeps_neighbors_separate() {
        let routes="Iface Destination Gateway Flags RefCnt Use Metric Mask\neth0 00000000 010114AC 0003 0 0 0 00000000\nwlan0 00000000 010114AC 0003 0 0 1 00000000";
        let arp="IP address HW type Flags HW address Mask Device\n172.20.1.1 0x1 0x2 02:00:00:00:00:01 * eth0\n172.20.1.1 0x1 0x2 02:00:00:00:00:02 * wlan0";
        for (device, last) in [("eth0", 1), ("wlan0", 2)] {
            let (_, mac) = linux_neighbor(device, DORM, routes, arp).unwrap();
            assert_eq!(mac.octets()[5], last);
        }
        assert!(linux_neighbor("eth0", DORM, routes, &arp.replace("eth0", "eth1")).is_none());
        let extra = format!("{routes}\neth0 00000000 020114AC 0003 0 0 1 00000000");
        assert!(linux_neighbor("eth0", DORM, &extra, arp).is_none());
    }

    #[test]
    fn prefers_physical_default_or_one_unambiguous_fallback() {
        let ethernet = Ipv4Addr::new(10, 0, 0, 2);
        let wifi = Ipv4Addr::new(10, 1, 0, 2);
        let tunnel = Ipv4Addr::new(100, 64, 0, 1);
        assert_eq!(
            choose_link(tunnel, [(ethernet, "ethernet")].into_iter()),
            Some((ethernet, "ethernet"))
        );
        assert_eq!(
            choose_link(tunnel, [(ethernet, 1), (wifi, 2)].into_iter()),
            None
        );
        assert_eq!(
            choose_link(wifi, [(ethernet, 1), (wifi, 2)].into_iter()),
            Some((wifi, 2))
        );
    }

    #[test]
    fn refuse_ambiguous_gateway_or_wrong_arp_source() {
        let ip = Ipv4Addr::new(172, 20, 1, 2);
        let a = Ipv4Addr::new(172, 20, 1, 1);
        let b = Ipv4Addr::new(172, 20, 1, 254);
        assert_eq!(single_gateway(ip, ip, &[a]), Some(a));
        assert_eq!(single_gateway(ip, ip, &[a, b]), None);
        assert_eq!(single_gateway(b, ip, &[a]), None);
    }
}
