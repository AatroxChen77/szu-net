//! One private stdin pipe per desktop session. No service or scheduled task.
//! The helper can restart only its own sibling, never a caller-provided path.
use std::{
    env, fs,
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{
        GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
        CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    },
};

const GENERATION: &str = "SZU_DESKTOP_RECOVERY_COUNT";
const DESKTOP: &str = "szu-net-desktop.exe";
static CHILD: Mutex<Option<Child>> = Mutex::new(None);

fn directory() -> io::Result<PathBuf> {
    let dir = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?)
        .join("org.szu-net.guardian");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn log_event(event: &str) -> io::Result<()> {
    let dir = directory()?;
    let path = dir.join("lifecycle.log");
    if path.metadata().is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = fs::rename(&path, dir.join("lifecycle.old.log"));
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let line = format!(
        "{} {} {} {}\n",
        ts,
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        event
    );
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

pub fn record(event: &'static str) {
    let _ = log_event(event);
}

fn spawn_helper() -> io::Result<Child> {
    let exe = env::current_exe()?;
    if exe.file_name() != Some(DESKTOP.as_ref()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // A new desktop session supersedes even a previous helper still in backoff.
    let marker = directory()?.join("desktop.session");
    let pid = std::process::id().to_string();
    if fs::read_to_string(&marker).is_ok_and(|old| old != pid) {
        record("previous-session-unclosed");
    }
    fs::write(marker, pid)?;
    let mut child = Command::new(exe.with_file_name("szu-net.exe"))
        .arg("watch-desktop")
        .arg(std::process::id().to_string())
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .as_mut()
        .ok_or(io::ErrorKind::BrokenPipe)?
        .write_all(b"W")?;
    Ok(child)
}

pub fn arm() {
    if let Ok(mut slot) = CHILD.lock() {
        if slot.is_none() {
            match spawn_helper() {
                Ok(child) => *slot = Some(child),
                Err(_) => record("monitor-unavailable"),
            }
        }
    }
}

// If only the helper exited, restart it on the next slow health tick.
// An empty slot after a planned exit must never be rearmed.
pub fn check_helper() {
    if let Ok(mut slot) = CHILD.lock() {
        if slot
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(Some(_))))
        {
            record("monitor-exited");
            if let Ok(child) = spawn_helper() {
                *slot = Some(child);
            }
        }
    }
}

pub fn disarm(reason: &'static str) {
    record(reason);
    if let Ok(mut slot) = CHILD.lock() {
        if let Ok(dir) = directory() {
            let _ = fs::remove_file(dir.join("desktop.session"));
        }
        if let Some(mut child) = slot.take() {
            if let Some(mut pipe) = child.stdin.take() {
                let _ = pipe.write_all(b"Q");
            }
            // Allow the CLI image to be replaced during upgrade.
            for _ in 0..40 {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn desktop_handle(pid: u32, expected: &Path) -> io::Result<OwnedHandle> {
    let mut buf = vec![0u16; 32768];
    let mut size = buf.len() as u32;
    // SAFETY: OpenProcess returns a new handle on success. Query writes no
    // more than size UTF-16 units and the owned handle stays alive throughout.
    unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = OwnedHandle::from_raw_handle(h);
        if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) == 0 {
            return Err(io::Error::last_os_error());
        }
        let image = PathBuf::from(std::ffi::OsString::from_wide(&buf[..size as usize]));
        if image != expected {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(handle)
    }
}

fn delay(code: u32, count: u8, uptime: Duration) -> Option<(u64, u8)> {
    if code == 0 {
        return None;
    }
    let n = if uptime >= Duration::from_secs(300) {
        0
    } else {
        count
    };
    [2, 10, 30].get(n as usize).map(|&secs| (secs, n + 1))
}

pub fn watch(pid: u32) -> io::Result<()> {
    let start = Instant::now();
    let exe = env::current_exe()?.with_file_name(DESKTOP);
    let handle = desktop_handle(pid, &exe)?;
    let mut input = io::stdin().lock();
    let mut byte = [0];
    input.read_exact(&mut byte)?;
    if byte != *b"W" {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let _ = log_event(&format!("monitor-ready desktop={pid}"));
    match input.read(&mut byte) {
        Ok(0) => {}
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {}
        Ok(_) => return Ok(()),
        Err(e) => return Err(e),
    }
    let mut code = 0;
    // SAFETY: this is the original process object even if Windows recycled its PID.
    unsafe {
        if WaitForSingleObject(handle.as_raw_handle(), 5000) != WAIT_OBJECT_0
            || GetExitCodeProcess(handle.as_raw_handle(), &mut code) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    let category = match code {
        0 => "desktop-normal",
        0xc0000005 | 0xc0000409 | 0xc0000374 | 0xc00000fd => "desktop-fault-code",
        _ => "desktop-unexpected",
    };
    let _ = log_event(&format!("{category} desktop={pid} exit=0x{code:08x}"));
    let marker = directory()?.join("desktop.session");
    let current = || fs::read_to_string(&marker).is_ok_and(|s| s == pid.to_string());
    if code == 0 && current() {
        let _ = fs::remove_file(&marker);
    }
    let count = env::var(GENERATION)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let Some((secs, next)) = delay(code, count, start.elapsed()) else {
        if code != 0 {
            record("desktop-restart-limit");
        }
        return Ok(());
    };
    std::thread::sleep(Duration::from_secs(secs));
    if !current() {
        record("restart-superseded");
        return Ok(());
    }
    if !exe.is_file() || !exe.with_file_name("szu-netd.exe").is_file() {
        return Ok(());
    }
    let child = Command::new(exe)
        .env(GENERATION, next.to_string())
        .arg("--recover")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _ = log_event(&format!(
        "desktop-restarted desktop={} attempt={next}",
        child.id()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn planned_exit_and_crash_budget() {
        assert_eq!(delay(0, 0, Duration::ZERO), None);
        assert_eq!(delay(1, 0, Duration::ZERO), Some((2, 1)));
        assert_eq!(delay(0xc0000005, 2, Duration::ZERO), Some((30, 3)));
        assert_eq!(delay(1, 3, Duration::from_secs(299)), None);
        assert_eq!(delay(1, 3, Duration::from_secs(300)), Some((2, 1)));
    }
}
