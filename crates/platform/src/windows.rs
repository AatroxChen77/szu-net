use std::{ffi::c_void, io, mem, os::windows::io::AsRawHandle, ptr};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree, ERROR_PIPE_BUSY},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
        },
        GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES,
        TOKEN_QUERY, TOKEN_USER,
    },
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

pub trait Channel: AsyncRead + AsyncWrite + Unpin + Send {}
impl Channel for NamedPipeClient {}
impl Channel for NamedPipeServer {}
pub type Stream = Box<dyn Channel>;

struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

// SAFETY: caller supplies a live Windows SID. The API returns a LocalAlloc'd
// NUL-terminated ASCII SID string.
unsafe fn sid_string(sid: *mut c_void) -> io::Result<String> {
    let mut raw = ptr::null_mut();
    if ConvertSidToStringSidW(sid, &mut raw) == 0 {
        return Err(io::Error::last_os_error());
    }
    let _allocation = Local(raw.cast());
    let mut len = 0;
    while *raw.add(len) != 0 {
        len += 1;
    }
    Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
        raw, len,
    )))
}

fn current_sid() -> io::Result<String> {
    // Aligned storage for TOKEN_USER and the variable-length SID.
    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = [0usize; 128];
        let mut size = 0;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            storage.as_mut_ptr().cast(),
            mem::size_of_val(&storage) as u32,
            &mut size,
        );
        let error = io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(error);
        }
        sid_string((*storage.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

fn endpoint(sid: &str) -> String {
    let mut name = format!(r"\\.\pipe\szu-net-v2-{sid}");
    if cfg!(test) {
        name.push_str(&format!("-test-{}", std::process::id()));
    }
    name
}

pub async fn connect() -> io::Result<Stream> {
    let sid = current_sid()?;
    let mut options = ClientOptions::new();
    options.security_qos_flags(SECURITY_IDENTIFICATION);
    let mut retries = 10;
    let client = loop {
        match options.open(endpoint(&sid)) {
            Err(e) if retries > 0 && e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                retries -= 1;
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            result => break result?,
        }
    };
    // A different user could reserve the public pipe name before the daemon
    // starts. Authenticate the object owner before sending any request.
    unsafe {
        let mut owner = ptr::null_mut();
        let mut sd = ptr::null_mut();
        let code = GetSecurityInfo(
            client.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut sd,
        );
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let _allocation = Local(sd);
        if owner.is_null() || sid_string(owner)? != sid {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(Box::new(client))
}

fn create(sid: &str, first: bool) -> io::Result<NamedPipeServer> {
    let acl: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})\0")
        .encode_utf16()
        .collect();
    // Keep both the security attributes and descriptor alive through CreateNamedPipe.
    unsafe {
        let mut sd = ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let _allocation = Local(sd);
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(endpoint(sid), ptr::addr_of_mut!(attrs).cast())
    }
}

pub struct Listener {
    sid: String,
    next: NamedPipeServer,
}

impl Listener {
    pub fn bind() -> io::Result<Self> {
        let sid = current_sid()?;
        let next = create(&sid, true)?;
        Ok(Self { sid, next })
    }

    pub async fn accept(&mut self) -> io::Result<Stream> {
        self.next.connect().await?;
        let next = create(&self.sid, false)?;
        Ok(Box::new(mem::replace(&mut self.next, next)))
    }
}

// A redirected PowerShell pipeline waits for every inherited writer to close.
// Start the long-lived daemon without inheriting even non-standard handles.
pub fn launch_daemon(exe: &std::path::Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW,
    };
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: path is an absolute, NUL-terminated application name from current_exe.
    // Both structures permit zero initialization. No handles are inherited and
    // CreateProcessW writes the two owned handles only on success.
    unsafe {
        let mut startup: STARTUPINFOW = mem::zeroed();
        startup.cb = mem::size_of::<STARTUPINFOW>() as u32;
        let mut process: PROCESS_INFORMATION = mem::zeroed();
        if CreateProcessW(
            path.as_ptr(),
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            0,
            CREATE_NO_WINDOW,
            ptr::null(),
            ptr::null(),
            &startup,
            &mut process,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
    }
    Ok(())
}
