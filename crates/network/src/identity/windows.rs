use super::{choose_link, TeachingLink, TeachingSelection};
use netdev::ipnet::Ipv4Net;
use sha2::{Digest, Sha256};
use std::{mem::size_of, net::Ipv4Addr, ptr};
use windows_sys::Win32::{
    Foundation::ERROR_BUFFER_OVERFLOW,
    NetworkManagement::{
        IpHelper::{
            GetAdaptersAddresses, GetIfEntry2, GAA_FLAG_INCLUDE_GATEWAYS, IP_ADAPTER_ADDRESSES_LH,
            MIB_IF_ROW2,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock::{IpDadStatePreferred, AF_INET, SOCKADDR_IN, SOCKET_ADDRESS},
};

fn read_ipv4(address: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
    if address.iSockaddrLength < size_of::<SOCKADDR_IN>() as i32 {
        return None;
    }
    // SAFETY: Windows supplies a socket address inside the live adapter buffer.
    let addr = unsafe { address.lpSockaddr.cast::<SOCKADDR_IN>().as_ref()? };
    if addr.sin_family != AF_INET {
        return None;
    }
    Some(Ipv4Addr::from(
        unsafe { addr.sin_addr.S_un.S_addr }.to_ne_bytes(),
    ))
}

pub(super) fn teaching_link(default: Ipv4Addr) -> Option<TeachingSelection> {
    // GetAdaptersAddresses returns an aligned buffer with linked lists of IPv4
    // addresses and gateways. Unlike router discovery it does not send ARP.
    let mut bytes = 15 * 1024;
    for _ in 0..3 {
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(size_of::<u64>())];
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: first points at the aligned allocation and bytes is at most
        // its capacity. Only successful results are traversed below.
        let result = unsafe {
            GetAdaptersAddresses(
                AF_INET.into(),
                GAA_FLAG_INCLUDE_GATEWAYS,
                ptr::null(),
                first,
                &mut bytes,
            )
        };
        if result == ERROR_BUFFER_OVERFLOW && bytes <= 1024 * 1024 {
            continue;
        }
        if result != 0 {
            return None;
        }
        // SAFETY: all nodes and their linked lists are owned by buffer until
        // collection completes and no pointer escapes this function.
        let mut current = first;
        let mut candidates = Vec::new();
        let mut default_virtual = false;
        while let Some(adapter) = unsafe { current.as_ref() } {
            current = adapter.Next;
            if adapter.OperStatus != IfOperStatusUp {
                continue;
            }
            let index = unsafe { adapter.Anonymous1.Anonymous.IfIndex };
            // SAFETY: the index is from the OS IPv4 table. GetIfEntry2 can
            // fill the initialized C struct without retaining its pointer.
            let hardware = unsafe {
                let mut row: MIB_IF_ROW2 = std::mem::zeroed();
                row.InterfaceIndex = index;
                const HARDWARE_INTERFACE: u8 = 1;
                (GetIfEntry2(&mut row) == 0)
                    .then_some(row.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE != 0)
            };
            if hardware != Some(true) {
                if hardware == Some(false) {
                    let mut entry = adapter.FirstUnicastAddress;
                    while let Some(unicast) = unsafe { entry.as_ref() } {
                        if read_ipv4(&unicast.Address) == Some(default) {
                            default_virtual = true;
                            break;
                        }
                        entry = unicast.Next;
                    }
                }
                continue;
            }
            let Some(gateway) = (unsafe { adapter.FirstGatewayAddress.as_ref() }) else {
                continue;
            };
            if !gateway.Next.is_null() {
                continue;
            }
            let Some(gateway) = read_ipv4(&gateway.Address).filter(|ip| !ip.is_unspecified())
            else {
                continue;
            };
            let mut address = adapter.FirstUnicastAddress;
            while let Some(unicast) = unsafe { address.as_ref() } {
                address = unicast.Next;
                if unicast.DadState != IpDadStatePreferred {
                    continue;
                }
                let Some(ip) = read_ipv4(&unicast.Address) else {
                    continue;
                };
                if ip.is_link_local() || ip.is_loopback() || ip.is_unspecified() {
                    continue;
                }
                let Ok(subnet) = Ipv4Net::new(ip, unicast.OnLinkPrefixLength) else {
                    continue;
                };
                if subnet.contains(&gateway) {
                    let luid = unsafe { adapter.Luid.Value };
                    let identity = format!("teaching|{luid}|{subnet}|{gateway}");
                    candidates.push((
                        ip,
                        TeachingLink {
                            ip,
                            index,
                            id: format!("{:x}", Sha256::digest(identity)),
                        },
                    ));
                }
            }
        }
        return Some(TeachingSelection {
            link: choose_link(default, candidates.into_iter()).map(|(_, link)| link),
            default_virtual,
        });
    }
    None
}
