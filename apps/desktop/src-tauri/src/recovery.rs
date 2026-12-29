//! The tray may outlive its WebView's timers. Keep recovery independent of rendering.
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

static RECOVERY: Mutex<Recovery> = Mutex::const_new(Recovery {
    launches: 0,
    last: None,
    quitting: false,
});

struct Recovery {
    launches: u32,
    last: Option<Instant>,
    quitting: bool,
}

impl Recovery {
    fn reserve(&mut self, now: Instant) -> bool {
        if self.quitting {
            return false;
        }
        if let Some(last) = self.last {
            let elapsed = now.saturating_duration_since(last).as_secs();
            if elapsed >= 300 {
                self.launches = 0;
            }
            let delay = match self.launches {
                0 => 0,
                1 => 5,
                2 => 15,
                3 => 60,
                _ => 300,
            };
            if elapsed < delay {
                return false;
            }
        }
        self.launches = self.launches.saturating_add(1);
        self.last = Some(now);
        true
    }
}

async fn query() -> Result<Value, String> {
    szu_ipc::call(json!({"op":"status"})).await
}

pub async fn status() -> Result<Value, String> {
    let mut state = RECOVERY.lock().await;
    if state.quitting {
        return Err("Guardian unavailable".into());
    }
    let result = query().await;
    if result.as_ref().err().map(String::as_str) != Some("Guardian unavailable")
        || !state.reserve(Instant::now())
    {
        return result;
    }
    #[cfg(windows)]
    szu_ipc::monitor::record("daemon-unavailable-launch");
    szu_ipc::ensure_daemon()?;
    for _ in 0..15 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        match query().await {
            Err(e) if e == "Guardian unavailable" => continue,
            response => return response,
        }
    }
    result
}

pub async fn resume_after_failed_launch() {
    RECOVERY.lock().await.quitting = false;
}

pub async fn shutdown() -> Result<Value, String> {
    let mut state = RECOVERY.lock().await;
    let result = szu_ipc::call(json!({"op":"shutdown"})).await;
    state.quitting =
        result.is_ok() || result.as_ref().err().map(String::as_str) == Some("Guardian unavailable");
    result
}

#[cfg(windows)]
pub async fn supervise() {
    let mut last_check = Instant::now();
    loop {
        // Detect a dead daemon even while the WebView is hidden. reserve()
        // still bounds crash loops and disallows relaunch during quit/update.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let _ = status().await;
        if last_check.elapsed() >= Duration::from_secs(60) {
            szu_ipc::monitor::check_helper();
            last_check = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_run_resets_backoff_and_quitting_wins() {
        let mut r = Recovery {
            launches: 0,
            last: None,
            quitting: false,
        };
        let start = Instant::now();
        for at in [0, 5, 20, 80, 381, 386] {
            assert!(r.reserve(start + Duration::from_secs(at)));
        }
        r.quitting = true;
        assert!(!r.reserve(start + Duration::from_secs(1000)));
    }

    #[test]
    fn crash_loop_and_exit() {
        let mut r = Recovery {
            launches: 0,
            last: None,
            quitting: false,
        };
        let start = Instant::now();
        for t in 0..=400 {
            assert_eq!(
                r.reserve(start + Duration::from_secs(t)),
                matches!(t, 0 | 5 | 20 | 80 | 380 | 385 | 400)
            );
        }
        r.quitting = true;
        assert!(!r.reserve(start + Duration::from_secs(1000)));
    }
}
