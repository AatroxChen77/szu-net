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

#[derive(Default)]
pub struct Policy {
    auth_failures: u32,
    failures: u32,
    locked: bool,
    retry_at: u64,
    verifying: bool,
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Login,
    Wait(State, u64),
}

impl Policy {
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
            self.auth_failures = 0;
            self.failures = 0;
            self.retry_at = 0;
            return Decision::Wait(Online, interval);
        }
        if observation != AuthRequired {
            let delay = match observation {
                OutsideCampus => interval,
                _ => self.failure_delay(),
            };
            return Decision::Wait(observation, delay);
        }
        if self.locked {
            return Decision::Wait(CredentialsInvalid, interval);
        }
        if verifying {
            return self.failure(now);
        }
        if now < self.retry_at {
            return Decision::Wait(Backoff, self.retry_at - now);
        }
        if allowed {
            Decision::Login
        } else {
            Decision::Wait(AuthRequired, interval)
        }
    }

    pub fn accepted(&mut self, now: u64) -> Decision {
        self.verifying = true;
        self.retry_at = now + 3;
        Decision::Wait(State::Verifying, 3)
    }

    pub fn invalid(&mut self, interval: u64) -> Decision {
        self.locked = true;
        Decision::Wait(State::CredentialsInvalid, interval)
    }

    pub fn failure(&mut self, now: u64) -> Decision {
        self.auth_failures = self.auth_failures.saturating_add(1);
        let mut delay = self.failure_delay();
        if self.auth_failures >= 3 {
            delay = delay.max(300);
        }
        self.retry_at = now + delay;
        Decision::Wait(State::Backoff, delay)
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
            assert!(matches!(policy.observe(state, i*300, 60, true),Wait(s,1..=900) if s==state));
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
}
