use super::*;
fn fixture() -> Guardian {
    let cfg = Settings {
        username: "fixture".into(),
        ..Settings::default()
    };
    Guardian::new(
        PathBuf::new(),
        cfg,
        Some("dummy-only".into()),
        History::open(Path::new(":memory:")).unwrap(),
    )
}

fn observation(kind: Kind, mode: Mode) -> Event {
    Event::Probe(
        Probe {
            diagnostics: Value::Null,
            access: None,
            kind,
            zone: Some("dorm".into()),
            network_id: Some("f".repeat(64)),
            latency_ms: Some(100),
            detail: None,
        },
        mode,
    )
}

#[tokio::test]
async fn replay_outage_and_pause() {
    let mut g = fixture();
    g.active = true;
    for i in 0..249 {
        let state = if i < 153 {
            Kind::DnsFailure
        } else {
            Kind::Degraded
        };
        g.event(observation(state, Mode::Guard));
        assert!(g.jobs.is_empty());
    }
    assert_eq!(g.db.stats(now() - 86400, now() + 1).unwrap()["attempts"], 0);
    let response = g.command(json!({"op":"pause"})).await.unwrap();
    assert_eq!(response["state"], "Paused");
    assert!(!response.to_string().contains("dummy-only"));
    assert!(g.next.is_none());
}
#[tokio::test]
async fn dorm_consent_and_diagnostic_gates() {
    let mut g = fixture();
    g.event(observation(Kind::AuthRequired, Mode::Manual));
    assert_eq!(g.state, State::AuthRequired);
    assert!(g.jobs.is_empty());
    g.cfg.dorm_network = g.network.clone();
    g.event(observation(Kind::AuthRequired, Mode::Diagnostic));
    assert!(g.jobs.is_empty());
    g.event(Event::Login(Outcome::Accepted, Mode::Guard));
    assert_eq!(g.state, State::Verifying);
    g.event(observation(Kind::AuthRequired, Mode::Guard));
    assert_eq!(g.state, State::Backoff);
    g.event(observation(Kind::Online, Mode::Diagnostic));
    assert_eq!(g.state, State::Online);
}
#[tokio::test]
async fn cancellation_discards_pending_jobs() {
    let mut g = fixture();
    g.jobs.spawn(std::future::pending());
    g.check(Mode::Diagnostic);
    assert_eq!(g.jobs.len(), 1);
    g.command(json!({"op":"pause"})).await.unwrap();
    assert!(g.jobs.is_empty());
    assert!(g.command(json!({"op":"unknown"})).await.is_err());
}
#[test]
fn recovery_and_suspend_gap() {
    let mut g = fixture();
    g.sample(100, State::Online);
    g.sample(110, State::NoNetwork);
    g.sample(132, State::Online);
    g.sample(500, State::Online);
    let s = g.db.stats(100, 500).unwrap();
    assert_eq!(s["outages"], 1);
    assert_eq!(s["avg_recovery_secs"], 22.0);
    assert_eq!(s["unknown_secs"], 368);
}

#[tokio::test]
async fn resume_discards_completed_probe_and_coverage() {
    let mut g = fixture();
    g.active = true;
    g.event(observation(Kind::Online, Mode::Guard));
    g.jobs
        .spawn(async { observation(Kind::AuthRequired, Mode::Guard) });
    tokio::task::yield_now().await;
    g.heartbeat(100, 3700).await;
    assert!(g.jobs.is_empty());
    assert_eq!(g.next.map(|v| v.0), Some(3702));
    assert_eq!(g.state, State::Initializing);
    assert!(g.sample.is_none() && g.online_since.is_none() && g.network.is_none());
    g.invalidate_network(3701).await;
    assert_eq!(g.next.map(|v| v.0), Some(3703));
    assert_eq!(g.db.stats(100, 3703).unwrap()["attempts"], 0);
}

#[tokio::test]
async fn paused_network_change_never_starts_guard() {
    let mut g = fixture();
    g.jobs.spawn(std::future::pending());
    g.heartbeat(100, 90).await;
    assert!(g.jobs.is_empty() && g.next.is_none());
    assert_eq!(g.state, State::Paused);
    for ts in 90..1090 {
        g.invalidate_network(ts).await;
    }
    assert!(!g.active && g.next.is_none());
}

#[tokio::test]
async fn crash_preserves_pause_invalid_lock_and_clear_does_not_unlock() {
    let mut g = fixture();
    g.cfg.auto_guard = true;
    g.active = true;
    g.event(Event::Login(Outcome::Invalid, Mode::Guard));
    g.command(json!({"op":"pause"})).await.unwrap();
    g.command(json!({"op":"clear"})).await.unwrap();
    let mut restarted = Guardian::new(PathBuf::new(), g.cfg, g.password, g.db);
    restarted.restore_guard().unwrap();
    assert!(!restarted.active && restarted.next.is_none());
    assert_eq!(
        restarted
            .policy
            .observe(State::AuthRequired, now(), 60, true),
        Decision::Wait(State::CredentialsInvalid, 60)
    );
    restarted.persist_session(false).unwrap();
    let mut clean = Guardian::new(
        PathBuf::new(),
        restarted.cfg,
        restarted.password,
        restarted.db,
    );
    clean.restore_guard().unwrap();
    assert!(clean.active);
    assert_eq!(
        clean.policy.observe(State::AuthRequired, now(), 60, true),
        Decision::Wait(State::CredentialsInvalid, 60)
    );
}

#[tokio::test]
async fn guardian_blocks_when_checkpoint_is_unreadable() {
    let mut g = fixture();
    g.db.save_checkpoint("bad data").unwrap();
    assert!(g.restore_guard().is_err());
}

#[tokio::test]
async fn cancellation_keeps_reserved_cooldown() {
    let mut g = fixture();
    g.cfg.dorm_network = Some("f".repeat(64));
    g.active = true;
    // On a current-thread runtime the job cannot run before cancellation.
    g.event(observation(Kind::AuthRequired, Mode::Guard));
    assert_eq!(g.state, State::Authenticating);
    let checkpoint = g.db.checkpoint().unwrap().unwrap();
    assert!(!checkpoint.contains("dummy-only") && !checkpoint.contains("fixture"));
    g.invalidate_network(now()).await;
    g.event(observation(Kind::AuthRequired, Mode::Guard));
    assert_eq!(g.state, State::Backoff);
    assert!(g.jobs.is_empty());
    let mut restarted = Guardian::new(PathBuf::new(), g.cfg, g.password, g.db);
    restarted.restore_guard().unwrap();
    restarted.event(observation(Kind::AuthRequired, Mode::Guard));
    assert_eq!(restarted.state, State::Backoff);
    assert!(restarted.jobs.is_empty());
}

#[tokio::test]
async fn teaching_rechecks_unknown_redirect_and_records_session_evidence() {
    let mut g = fixture();
    g.active = true;
    g.cfg.zone = "teaching".into();
    g.cfg.interval = 300;
    for _ in 0..2 {
        g.event(observation(Kind::OutsideCampus, Mode::Guard));
    }
    assert!(g.next.unwrap().0 <= now() + 60);
    assert!(g.jobs.is_empty());
    let mut event = observation(Kind::AuthRequired, Mode::Guard);
    let Event::Probe(p, _) = &mut event else {
        unreachable!()
    };
    p.zone = Some("teaching".into());
    p.detail = Some("Teaching session offline and physical address verified");
    g.event(event);
    assert_eq!(g.state, State::Authenticating);
    assert_eq!(
        g.detail,
        "Teaching session offline and physical address verified"
    );
    g.jobs.abort_all();
}

#[tokio::test]
async fn untrusted_network_blocks_login_and_stale_approval() {
    let mut g = fixture();
    g.active = true;
    g.trusted.push("a".repeat(64));
    let mut event = observation(Kind::AuthRequired, Mode::Guard);
    let Event::Probe(p, _) = &mut event else {
        unreachable!()
    };
    p.zone = Some("teaching".into());
    p.diagnostics = json!({"session":"offline"});
    g.event(event);
    assert!(g.jobs.is_empty());
    assert_eq!(g.detail, "Teaching network not trusted");
    assert!(g
        .command(json!({"op":"trust_teaching","network_id":"b".repeat(64)}))
        .await
        .is_err());
    assert_eq!(g.trusted.len(), 1);
}

#[tokio::test]
async fn teaching_cadence_recovers_without_overriding_pause_or_short_intervals() {
    let mut g = fixture();
    g.active = true;
    g.cfg.zone = "teaching".into();
    g.cfg.interval = 300;
    g.event(observation(Kind::Online, Mode::Guard));
    assert!(g.next.unwrap().0 <= now() + 60);
    g.event(observation(Kind::DnsFailure, Mode::Guard));
    assert!(g.next.unwrap().0 <= now() + 5);
    g.event(observation(Kind::Online, Mode::Guard));
    assert!(g.next.unwrap().0 <= now() + 15);
    g.cfg.interval = 10;
    g.event(observation(Kind::Online, Mode::Guard));
    assert!(g.next.unwrap().0 <= now() + 10);
    g.active = false;
    g.event(observation(Kind::Online, Mode::Diagnostic));
    assert!(g.next.is_none());
}

#[cfg(windows)]
#[tokio::test]
async fn dns_refresh_is_bounded_and_cancelled_on_pause() {
    let mut g = fixture();
    g.active = true;
    let fallback = |mode| {
        let mut event = observation(Kind::Online, mode);
        if let Event::Probe(p, _) = &mut event {
            p.diagnostics =
                json!({"recent":true,"primary":"ok","internet":true,"session":"online"});
        }
        event
    };
    g.event(fallback(Mode::Diagnostic));
    assert!(g.refresh.is_empty());
    g.event(fallback(Mode::Guard));
    g.event(fallback(Mode::Guard));
    assert_eq!(g.refresh.len(), 1);
    assert_eq!(g.state, State::Online);
    assert!(g.jobs.is_empty());
    g.command(json!({"op":"pause"})).await.unwrap();
    assert!(g.refresh.is_empty());
    assert_eq!(g.db.stats(now() - 60, now() + 1).unwrap()["attempts"], 0);
}

#[tokio::test]
async fn long_dns_outage_rechecks_until_verified_offline() {
    let mut g = fixture();
    g.active = true;
    g.cfg.zone = "teaching".into();
    g.cfg.interval = 300;
    for kind in [Kind::Degraded, Kind::DnsFailure] {
        for _ in 0..12 {
            g.event(observation(kind, Mode::Guard));
            assert!(g.next.unwrap().0 <= now() + 60);
            assert!(g.jobs.is_empty());
        }
    }
    let mut event = observation(Kind::AuthRequired, Mode::Guard);
    let Event::Probe(p, _) = &mut event else {
        unreachable!()
    };
    p.zone = Some("teaching".into());
    p.diagnostics = json!({"campus_fallback":true,"session":"offline"});
    g.event(event);
    assert_eq!(g.state, State::Authenticating);
    g.jobs.abort_all();
}

#[test]
fn uncertain_probes_are_neither_outages_nor_gaps() {
    let mut g = fixture();
    for (ts, state) in [
        (100, State::Online),
        (160, State::DnsFailure),
        (165, State::Degraded),
        (180, State::Online),
    ] {
        g.sample(ts, state);
    }
    let s = g.db.stats(100, 180).unwrap();
    assert_eq!(s["online_secs"], 60);
    assert_eq!(s["uncertain_secs"], 20);
    assert_eq!(s["unknown_secs"], 0);
    assert_eq!(s["outages"], 0);
    g.sample(190, State::Degraded);
    g.sample(200, State::AuthRequired);
    g.sample(215, State::Online);
    let s = g.db.stats(180, 215).unwrap();
    assert_eq!(s["outages"], 1);
    assert_eq!(s["avg_recovery_secs"], 15.0);
    assert_eq!(s["uncertain_secs"], 10);
    g.sample(220, State::DnsFailure);
    g.sample(900, State::Online);
    assert_eq!(g.db.stats(220, 900).unwrap()["unknown_secs"], 680);
}

#[tokio::test]
async fn automatic_success_requires_accepted_and_verified_on_same_network() {
    for (mode, changed, success) in [
        (Mode::Guard, false, 1),
        (Mode::Guard, true, 0),
        (Mode::Manual, false, 0),
    ] {
        let mut g = fixture();
        g.active = true;
        g.cfg.dorm_network = Some("f".repeat(64));
        g.event(observation(Kind::AuthRequired, mode));
        g.jobs.abort_all();
        g.event(Event::Login(Outcome::Accepted, mode));
        let mut check = observation(Kind::Online, mode);
        if changed {
            if let Event::Probe(p, _) = &mut check {
                p.network_id = Some("d".repeat(64));
            }
        }
        g.event(check);
        let s = g.db.stats(now() - 60, now() + 1).unwrap();
        assert_eq!(
            s["quality"]["auto_attempts"],
            u64::from(mode == Mode::Guard)
        );
        assert_eq!(s["quality"]["auto_successes"], success);
    }
}

#[tokio::test]
async fn route_churn_preserves_only_accepted_same_link_verification() {
    for case in [
        "reconnected",
        "changed",
        "paused",
        "expired",
        "pending",
        "failed",
        "stale",
    ] {
        let mut g = fixture();
        g.active = true;
        g.cfg.dorm_network = Some("f".repeat(64));
        g.event(observation(Kind::AuthRequired, Mode::Guard));
        g.jobs.abort_all();
        if case != "pending" {
            g.event(Event::Login(
                if case == "failed" {
                    Outcome::Transient
                } else {
                    Outcome::Accepted
                },
                Mode::Guard,
            ));
        }
        let ts = now();
        g.invalidate_network(ts).await;
        g.invalidate_network(ts + 1).await;
        if case == "paused" {
            g.command(json!({"op":"pause"})).await.unwrap();
        }
        if case == "expired" {
            g.invalidate_network(ts + 90).await;
        }
        if case == "stale" {
            g.event(observation(Kind::AuthRequired, Mode::Diagnostic));
        }
        let mut check = observation(Kind::Online, Mode::Guard);
        if case == "changed" {
            if let Event::Probe(p, _) = &mut check {
                p.network_id = Some("a".repeat(64));
            }
        }
        g.event(check);
        let s = g.db.stats(ts - 60, ts + 2).unwrap();
        assert_eq!(
            s["quality"]["auto_successes"],
            u64::from(case == "reconnected"),
            "{case}"
        );
    }
}
