//! Scheduling policy. Only a confirmed portal may produce an authentication permit.
use rand::Rng;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum State {
    Initializing,
    NoNetwork,
    Checking,
    Online,
    Degraded,
    DnsFailure,
    AuthRequired,
    Authenticating,
    Verifying,
    Backoff,
    CredentialsInvalid,
    OutsideCampus,
    Paused,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct AuthGuard {
    auth_failures: u32,
    locked: bool,
    retry_at: u64,
}

#[derive(Default)]
pub struct Policy {
    guard: AuthGuard,
    failures: u32,
    verifying: bool,
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Login,
    Wait(State, u64),
}

const MAX_COOLDOWN: u64 = 6 * 3600;

impl Policy {
    pub fn retry_at(&self, now: u64) -> Option<u64> {
        (self.guard.retry_at > now && !self.guard.locked).then_some(self.guard.retry_at)
    }
    pub fn restore(mut guard: AuthGuard, now: u64) -> Self {
        guard.retry_at = guard.retry_at.min(now.saturating_add(MAX_COOLDOWN));
        Self {
            guard,
            ..Self::default()
        }
    }
    pub fn checkpoint(&self) -> AuthGuard {
        self.guard
    }

    // Reserve before dispatch. Cancellation or a crash must not bypass cooldown.
    pub fn reserve(&mut self, now: u64, timeout: u64) {
        self.guard.retry_at = now.saturating_add(timeout + 15);
    }

    pub fn clock_changed(&mut self, previous: u64, now: u64) {
        if now < previous {
            let remaining = self
                .guard
                .retry_at
                .saturating_sub(previous)
                .min(MAX_COOLDOWN);
            self.guard.retry_at = now.saturating_add(remaining);
        }
    }

    pub fn observe(
        &mut self,
        observation: State,
        now: u64,
        interval: u64,
        allowed: bool,
    ) -> Decision {
        use State::*;
        let verifying = std::mem::take(&mut self.verifying);
        if observation == Online {
            self.guard.auth_failures = 0;
            self.failures = 0;
            // Recovered connectivity ends long failure backoff. Keep a short
            // hold-down so a flapping portal cannot generate rapid submissions.
            self.guard.retry_at = self.guard.retry_at.min(now.saturating_add(15));
            if self.guard.retry_at <= now {
                self.guard.retry_at = 0;
            }
            return Decision::Wait(Online, interval);
        }
        if observation != AuthRequired {
            let delay = match observation {
                OutsideCampus => interval,
                // Recheck connectivity independently of login cooldowns.
                DnsFailure | Degraded => self.failure_delay().min(interval.clamp(15, 60)),
                _ => self.failure_delay(),
            };
            return Decision::Wait(observation, delay);
        }
        if self.guard.locked {
            return Decision::Wait(CredentialsInvalid, interval);
        }
        if verifying {
            return self.failure(now);
        }
        if now < self.guard.retry_at {
            return Decision::Wait(Backoff, (self.guard.retry_at - now).min(900));
        }
        if allowed {
            Decision::Login
        } else {
            Decision::Wait(AuthRequired, interval)
        }
    }

    pub fn accepted(&mut self, now: u64) -> Decision {
        self.verifying = true;
        self.guard.retry_at = now.saturating_add(15);
        Decision::Wait(State::Verifying, 3)
    }

    pub fn invalid(&mut self, interval: u64) -> Decision {
        self.guard.locked = true;
        Decision::Wait(State::CredentialsInvalid, interval)
    }

    pub fn failure(&mut self, now: u64) -> Decision {
        self.guard.auth_failures = self.guard.auth_failures.saturating_add(1);
        let mut delay = self.failure_delay();
        delay = delay.max(match self.guard.auth_failures {
            0..=2 => 0,
            3..=5 => 300,
            6..=8 => 3600,
            9..=11 => 10800,
            _ => MAX_COOLDOWN,
        });
        self.guard.retry_at = now.saturating_add(delay);
        Decision::Wait(State::Backoff, delay.min(900))
    }

    fn failure_delay(&mut self) -> u64 {
        let base = match self.failures {
            0 => 15,
            1 => 30,
            2 => 60,
            3 => 120,
            4 => 300,
            5 => 600,
            _ => 900,
        };
        self.failures = self.failures.saturating_add(1);
        (base + rand::thread_rng().gen_range(0..=base / 10)).min(900)
    }
}

#[cfg(test)]
mod tests {
    use super::{Decision::*, State::*, *};
    #[test]
    fn december_outage_cannot_authorize() {
        let mut policy = Policy::default();
        for i in 0..249 {
            let state = if i < 153 { DnsFailure } else { Degraded };
            assert!(matches!(policy.observe(state, i*300, 60, true),Wait(s,1..=60) if s==state));
        }
    }
    #[test]
    fn credentials_block_and_diagnostic_only() {
        let mut policy = Policy::default();
        assert_eq!(
            policy.observe(AuthRequired, 0, 60, false),
            Wait(AuthRequired, 60)
        );
        policy.invalid(60);
        assert_eq!(
            policy.observe(AuthRequired, 100, 60, true),
            Wait(CredentialsInvalid, 60)
        );
    }
    #[test]
    fn must_verify_and_cool_down() {
        let mut policy = Policy::default();
        assert_eq!(policy.observe(AuthRequired, 0, 60, true), Login);
        assert_eq!(policy.accepted(0), Wait(Verifying, 3));
        assert!(matches!(
            policy.observe(AuthRequired, 3, 60, true),
            Wait(Backoff, 15..=16)
        ));
        assert!(matches!(
            policy.observe(AuthRequired, 4, 60, true),
            Wait(Backoff, _)
        ));
        assert_eq!(policy.observe(Online, 5, 60, true), Wait(Online, 60));
    }

    #[test]
    fn rollback_rebases_without_lifting_cooldown() {
        let mut p = Policy::default();
        p.reserve(1000, 10);
        p.clock_changed(1005, 100);
        assert_eq!(p.observe(AuthRequired, 100, 60, true), Wait(Backoff, 20));
        assert_eq!(p.observe(Online, 105, 60, true), Wait(Online, 60));
        assert_eq!(p.observe(AuthRequired, 110, 60, true), Wait(Backoff, 10));
        assert_eq!(p.observe(AuthRequired, 120, 60, true), Login);
    }

    #[test]
    fn repeated_crashes_keep_auth_failure_count() {
        let mut p = Policy::default();
        for t in [100, 200, 300] {
            p.failure(t);
            p = Policy::restore(p.checkpoint(), t);
        }
        assert_eq!(p.observe(AuthRequired, 301, 60, true), Wait(Backoff, 299));
    }

    #[test]
    fn recovery_shortens_long_cooldown() {
        let mut p = Policy::default();
        for t in 0..12 {
            p.failure(t);
        }
        assert_eq!(p.retry_at(12), Some(21611));
        p.observe(Online, 100, 60, true);
        assert_eq!(p.retry_at(100), Some(115));
        assert_eq!(p.observe(AuthRequired, 115, 60, true), Login);
    }
    #[test]
    fn fourteen_days_of_failing_portal_stay_bounded() {
        let mut p = Policy::default();
        let mut attempts = 0;
        let mut t = 0;
        while t < 14 * 86400 {
            match p.observe(AuthRequired, t, 60, true) {
                Login => {
                    attempts += 1;
                    p.failure(t);
                }
                Wait(Backoff, delay @ 1..=900) => t += delay,
                other => panic!("unexpected decision {other:?}"),
            }
        }
        assert!((55..=70).contains(&attempts), "{attempts} attempts");
    }
}
