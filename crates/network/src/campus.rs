//! Only anonymous HTTPS reads may fail over. The login client reuses the
//! selected address set from this inspection, with the original TLS name.
use super::*;
use std::sync::OnceLock;

#[derive(Default)]
pub(super) struct Path {
    pub selected: OnceLock<Vec<SocketAddr>>,
    failure: OnceLock<&'static str>,
}

impl Path {
    pub fn reason(&self, flags: u8) -> &'static str {
        if let Some(reason) = self.failure.get() {
            return reason;
        }
        if flags & 32 != 0 {
            if flags & 64 != 0 {
                "virtual"
            } else {
                "dns"
            }
        } else if self.selected.get().is_some() {
            "resolved"
        } else {
            "unknown"
        }
    }
}

impl Route {
    pub(super) async fn campus_call<T, F: std::future::Future<Output = Option<T>>>(
        &self,
        limit: Duration,
        request: impl Fn(Client) -> F,
    ) -> Option<T> {
        let addresses = self.teaching_addresses(limit).await?;
        self.try_endpoints(addresses, limit, |peers| {
            let client = builder(self.ip, limit)
                .resolve_to_addrs(TEACHING_HOST, &peers)
                .build()
                .ok();
            let op = &request;
            async move { op(client?).await }
        })
        .await
    }

    async fn try_endpoints<T, F: std::future::Future<Output = Option<T>>>(
        &self,
        addresses: Vec<SocketAddr>,
        limit: Duration,
        request: impl Fn(Vec<SocketAddr>) -> F,
    ) -> Option<T> {
        let fallback = campus_endpoint(self.ip, self.interface)
            .filter(|addr| self.campus.selected.get().is_none() && !addresses.contains(addr));
        // The outer check also bounds DNS, fallback and portal discovery.
        let budget = if fallback.is_some() {
            (limit / 4).min(Duration::from_millis(500))
        } else {
            limit
        };
        let first = timeout(budget, request(addresses.clone())).await;
        if let Ok(Some(value)) = first {
            let _ = self.campus.selected.set(addresses);
            return Some(value);
        }
        let peer = fallback?;
        let _ = self.campus.failure.set(if first.is_err() {
            "timeout"
        } else {
            "transport"
        });
        self.flags.fetch_or(32, Ordering::Relaxed);
        let _ = self.campus.selected.set(vec![peer]);
        request(vec![peer]).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn route() -> Route {
        Route {
            ip: Ipv4Addr::new(172, 31, 71, 2),
            interface: Some(4),
            flags: AtomicU8::new(0),
            campus: Default::default(),
            #[cfg(windows)]
            dns: None,
            #[cfg(windows)]
            pool: Some(Ipv4Addr::new(28, 0, 0, 1)),
            #[cfg(windows)]
            tunnel: true,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stalled_and_refused_dns_targets_pin_recovered_peer() {
        for stalled in [true, false] {
            let r = route();
            let bad = "203.0.113.23:443".parse().unwrap();
            let good = campus_endpoint(r.ip, r.interface).unwrap();
            let limit = Duration::from_secs(3);
            let value = r
                .try_endpoints(vec![bad], limit, |peers| async move {
                    if peers == [bad] {
                        if stalled {
                            tokio::time::sleep(limit).await;
                        }
                        return None;
                    }
                    assert_eq!(peers, [good]);
                    Some(Session::Online)
                })
                .await;
            assert_eq!(value, Some(Session::Online));
            assert_eq!(r.teaching_addresses(limit).await.unwrap(), [good]);
            assert_eq!(
                r.campus.reason(r.flags.load(Ordering::Relaxed)),
                if stalled { "timeout" } else { "transport" }
            );
        }
    }

    #[tokio::test]
    async fn authoritative_responses_do_not_retry_or_switch_addresses() {
        for status in [
            Session::Mismatch,
            Session::Conflict,
            Session::Limited,
            Session::Unverified,
            Session::Offline,
        ] {
            let r = route();
            let resolved = "172.31.63.50:443".parse().unwrap();
            let value = r
                .try_endpoints(vec![resolved], Duration::from_secs(3), |peers| async move {
                    assert_eq!(peers, [resolved]);
                    Some(status)
                })
                .await;
            assert_eq!(value, Some(status));
            assert_eq!(r.flags.load(Ordering::Relaxed), 0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn filter_virtual_answers_only_on_matching_tunnels() {
        for (tun, peer) in [
            ("28.0.0.1", "28.0.1.23:443"),
            ("198.18.0.1", "198.19.1.1:443"),
            ("10.77.0.1", "10.77.0.8:443"),
        ] {
            let mut r = route();
            r.pool = Some(tun.parse().unwrap());
            let actual = "172.31.63.36:443".parse().unwrap();
            let virtual_ip = peer.parse().unwrap();
            for source in [1, 2] {
                assert_eq!(
                    r.filter(vec![virtual_ip, actual], source).unwrap(),
                    [actual]
                );
                assert!(r.filter(vec![virtual_ip], source).is_none());
            }
            assert_ne!(r.flags.load(Ordering::Relaxed) & 64, 0);
            assert!(r
                .filter(vec!["28.55.1.2:443".parse().unwrap()], 2)
                .is_some());
            r.pool = None;
            assert!(r
                .filter(vec!["28.0.1.23:443".parse().unwrap()], 2)
                .is_some());
        }
    }
}
