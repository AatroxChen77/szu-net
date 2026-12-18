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

static REQUESTS: Semaphore = Semaphore::const_new(2);

pub(super) async fn lookup(host: String, port: u16, index: u32) -> Option<Vec<SocketAddr>> {
    // Keep the permit in the synchronous worker even if Tokio times out.
    let permit = REQUESTS.try_acquire().ok()?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        query(&host, port, index)
    })
    .await
    .ok()
    .flatten()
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

fn query(host: &str, port: u16, index: u32) -> Option<Vec<SocketAddr>> {
    let name: Vec<u16> = host.encode_utf16().chain([0]).collect();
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
        pDnsServerList: ptr::null_mut(),
        InterfaceIndex: index,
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
    let mut record = records.0;
    // SAFETY: DNS API returned this linked list and Records retains it.
    while let Some(entry) = unsafe { record.as_ref() } {
        record = entry.pNext;
        if entry.wType == DNS_TYPE_A && entry.wDataLength == 4 {
            let ip = Ipv4Addr::from(unsafe { entry.Data.A.IpAddress }.to_ne_bytes());
            if !ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast() && !ip.is_broadcast()
            {
                addresses.push(SocketAddr::from((ip, port)));
            }
        }
    }
    (!addresses.is_empty()).then_some(addresses)
}
