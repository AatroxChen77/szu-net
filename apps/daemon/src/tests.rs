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
            kind,
            zone: Some("dorm".into()),
            network_id: Some("f".repeat(64)),
            latency_ms: Some(100),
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
    g.sample(100, true);
    g.sample(110, false);
    g.sample(132, true);
    g.sample(500, true);
    let s = g.db.stats(100, 500).unwrap();
    assert_eq!(s["outages"], 1);
    assert_eq!(s["avg_recovery_secs"], 22.0);
    assert_eq!(s["unknown_secs"], 368);
}
