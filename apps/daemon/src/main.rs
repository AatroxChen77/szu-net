use anyhow::Result;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use szu_auth::Outcome;
use szu_config::Settings;
use szu_core::{Decision, Policy, State};
use szu_network::{Kind, Probe};
use szu_storage::History;
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{sleep, timeout},
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Guard,
    Diagnostic,
    Manual,
}
enum Event {
    Probe(Probe, Mode),
    Login(Outcome, Mode),
}
// Attribution only. Never carry authorization or connectivity across a route change.
struct Attempt {
    id: i64,
    network: String,
    accepted: Option<u64>,
}
impl Attempt {
    fn valid(&self, ts: u64) -> bool {
        self.accepted.is_some_and(|at| ts >= at && ts - at <= 30)
    }
}
struct Guardian {
    dir: PathBuf,
    cfg: Settings,
    password: Option<String>,
    db: History,
    policy: Policy,
    jobs: JoinSet<Event>,
    #[cfg(windows)]
    refresh: JoinSet<()>,
    active: bool,
    state: State,
    detail: &'static str,
    next: Option<(u64, Mode)>,
    last: Option<u64>,
    latency: Option<u64>,
    diagnostics: Value,
    trusted: Vec<String>,
    network: Option<String>,
    detected: Option<String>,
    online_since: Option<u64>,
    last_confirmed_online: bool,
    sample: Option<(u64, State, Option<u64>, bool)>,
    automatic: Option<Attempt>,
    outage: Option<u64>,
    suspicious: bool,
}
// Separate file keeps config.toml readable by earlier versions during rollback.
fn load_trust(dir: &Path) -> Vec<String> {
    match std::fs::read_to_string(dir.join("teaching-trust.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Ok(data) => serde_json::from_str::<Vec<String>>(&data)
            .ok()
            .filter(|ids| {
                ids.len() <= 32
                    && ids
                        .iter()
                        .all(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            })
            .unwrap_or_else(|| vec![String::new()]),
        Err(_) => vec![String::new()],
    }
}
impl Guardian {
    fn new(dir: PathBuf, cfg: Settings, password: Option<String>, db: History) -> Self {
        let active = cfg.auto_guard && !cfg.stopped;
        let trusted = if dir.as_os_str().is_empty() {
            Vec::new()
        } else {
            load_trust(&dir)
        };
        Self {
            diagnostics: Value::Null,
            trusted,
            dir,
            cfg,
            password,
            db,
            policy: Policy::default(),
            jobs: JoinSet::new(),
            #[cfg(windows)]
            refresh: JoinSet::new(),
            active,
            state: if active {
                State::Initializing
            } else {
                State::Paused
            },
            detail: if active {
                "Starting"
            } else {
                "Monitoring paused"
            },
            next: active.then(|| (now(), Mode::Guard)),
            last: None,
            latency: None,
            network: None,
            detected: None,
            online_since: None,
            last_confirmed_online: false,
            sample: None,
            automatic: None,
            outage: None,
            suspicious: false,
        }
    }
    fn restore_guard(&mut self) -> Result<()> {
        if let Some(value) = self.db.checkpoint()? {
            let (guard, paused) = serde_json::from_str::<(szu_core::AuthGuard, bool)>(&value)?;
            self.policy = Policy::restore(guard, now());
            if paused {
                self.active = false;
                self.next = None;
                self.state = State::Paused;
                self.detail = "Monitoring paused";
            }
        }
        Ok(())
    }

    fn persist_guard(&self) -> Result<()> {
        self.persist_session(!self.active && self.cfg.auto_guard && !self.cfg.stopped)
    }

    fn persist_session(&self, paused: bool) -> Result<()> {
        self.db
            .save_checkpoint(&serde_json::to_string(&(self.policy.checkpoint(), paused))?)
    }

    async fn invalidate_network(&mut self, ts: u64) {
        let pending = self.automatic.take().filter(|a| a.valid(ts));
        self.cancel().await;
        self.automatic = pending;
        szu_network::invalidate_dns();
        self.network = None;
        self.diagnostics = Value::Null;
        self.detected = None;
        self.latency = None;
        self.last = None;
        if self.active {
            self.state = State::Initializing;
            self.detail = "Waiting for network to settle";
            self.next = Some((ts.saturating_add(2), Mode::Guard));
        } else {
            self.state = State::Paused;
            self.detail = "Monitoring paused";
        }
    }

    async fn heartbeat(&mut self, previous: u64, ts: u64) {
        if ts < previous || ts - previous > 6 {
            self.automatic = None;
            self.policy.clock_changed(previous, ts);
            self.invalidate_network(ts).await;
        }
    }

    fn snapshot(&self) -> Value {
        json!({"version":env!("CARGO_PKG_VERSION"),"state":self.state,"active":self.active,"remember":self.cfg.remember,
            "zone":self.detected.as_ref().unwrap_or(&self.cfg.zone),"config":self.cfg.public(),
            "username":self.cfg.username,"has_secret":self.password.is_some(),
            "configured":!self.cfg.username.is_empty() && self.password.is_some(),
            "diagnostics":self.diagnostics,"trusted_count":self.trusted.len(),"trusted":self.network.as_ref().is_some_and(|n|self.trusted.contains(n)),"network_id":self.network,"detail":self.detail,"last_check":self.last,
            "auth_retry_at":self.policy.retry_at(now()),"next_check":self.next.map(|v|v.0),"online_since":self.online_since,"latency_ms":self.latency})
    }
    fn set(&mut self, state: State, detail: &'static str) {
        self.state = state;
        self.detail = detail;
        if state != State::Checking {
            let name = format!("{state:?}");
            if self.db.record(now(), &name, detail).is_err() {
                tracing::warn!("Cannot record event");
            }
            tracing::info!(?state, detail);
        }
    }
    fn reset_coverage(&mut self) {
        self.sample = None;
        self.automatic = None;
        self.last_confirmed_online = false;
        self.outage = None;
        self.online_since = None;
    }
    fn sample(&mut self, ts: u64, state: State) {
        let online = state == State::Online;
        let down = matches!(state, State::AuthRequired | State::NoNetwork);
        if let Some((previous, prior, latency, dns)) = self.sample {
            if ts < previous || ts - previous > self.cfg.interval.max(60) + 15 {
                self.reset_coverage();
            } else {
                let kind = match prior {
                    State::Online => "online",
                    State::NoNetwork => "network",
                    State::AuthRequired => "portal",
                    State::DnsFailure => "dns",
                    _ if dns => "dns",
                    _ => "degraded",
                };
                let saved = self.db.interval(previous, ts, kind, latency, online);
                if saved.is_err() {
                    tracing::warn!("Cannot record coverage");
                }
                if down && self.outage.is_none() && self.last_confirmed_online {
                    self.outage = Some(ts);
                    let _ = self.db.outage(ts);
                }
            }
        }
        if online {
            self.online_since.get_or_insert(ts);
            if let Some(start) = self.outage.take() {
                let _ = self.db.recovered(start, ts);
            }
        } else {
            self.online_since = None;
        }
        if online || down {
            self.last_confirmed_online = online;
        }
        self.sample = Some((
            ts,
            state,
            self.latency,
            self.diagnostics["primary"] == "dns" && self.diagnostics["secondary"] == "dns",
        ));
    }
    async fn cancel(&mut self) {
        #[cfg(windows)]
        self.refresh.shutdown().await;
        self.jobs.shutdown().await;
        self.next = None;
        self.suspicious = false;
        self.reset_coverage();
    }
    fn check(&mut self, mode: Mode) {
        if !self.jobs.is_empty() {
            return;
        }
        self.next = None;
        #[cfg(windows)]
        self.refresh.abort_all();
        self.set(State::Checking, "Checking connectivity");
        let cfg = self.cfg.clone();
        self.jobs.spawn(async move {
            Event::Probe(
                if mode == Mode::Diagnostic {
                    szu_network::diagnose(&cfg.zone, Duration::from_secs(cfg.timeout)).await
                } else {
                    szu_network::probe(&cfg.zone, Duration::from_secs(cfg.timeout)).await
                },
                mode,
            )
        });
    }
    fn schedule(&mut self, decision: Decision, mode: Mode) {
        self.schedule_probe(decision, mode, None);
    }
    fn schedule_probe(
        &mut self,
        decision: Decision,
        mode: Mode,
        probe: Option<(State, &'static str)>,
    ) {
        let Decision::Wait(state, delay) = decision else {
            unreachable!()
        };
        let detail = match state {
            State::Online => "Internet reachable",
            State::AuthRequired => "Campus login required",
            State::OutsideCampus => "Campus network not confirmed",
            State::DnsFailure => "DNS lookup failed",
            State::NoNetwork => "No usable route",
            State::Degraded => "Probe results inconclusive",
            State::Backoff => "Retry cooling down",
            State::CredentialsInvalid => "Update account credentials",
            State::Verifying => "Login accepted, verifying connectivity",
            _ => "Waiting",
        };
        let detail = probe
            .filter(|(observed, _)| *observed == state)
            .map_or(detail, |(_, detail)| detail);
        self.set(state, detail);
        let delay = if state == State::OutsideCampus && self.cfg.zone == "teaching" {
            delay.min(60)
        } else if state == State::Backoff {
            delay.min(self.cfg.interval)
        } else {
            delay
        };
        self.next = if state == State::Verifying {
            Some((now() + delay, mode))
        } else if self.active {
            Some((now() + delay, Mode::Guard))
        } else {
            None
        };
    }
    fn event(&mut self, event: Event) {
        let old = self.policy.checkpoint();
        self.apply_event(event);
        if self.policy.checkpoint() != old
            && self.state != State::Authenticating
            && self.persist_guard().is_err()
        {
            tracing::warn!("Cannot persist authentication guard");
        }
    }
    fn apply_event(&mut self, event: Event) {
        let ts = now();
        match event {
            Event::Login(outcome, mode) => {
                if matches!(outcome, Outcome::Accepted) && mode == Mode::Guard {
                    if let Some(a) = self.automatic.as_mut() {
                        a.accepted = Some(ts);
                    }
                } else {
                    self.automatic = None;
                }
                let decision = match outcome {
                    Outcome::Accepted => self.policy.accepted(ts),
                    Outcome::Invalid => self.policy.invalid(self.cfg.interval),
                    Outcome::Transient => self.policy.failure(ts),
                    Outcome::Blocked | Outcome::AddressMismatch => {
                        Decision::Wait(State::Degraded, self.cfg.interval.min(60))
                    }
                };
                match outcome {
                    Outcome::Blocked => self.schedule_probe(
                        decision,
                        mode,
                        Some((State::Degraded, "Portal or route recheck failed")),
                    ),
                    Outcome::AddressMismatch => self.schedule_probe(
                        decision,
                        mode,
                        Some((State::Degraded, "Challenge rejected or address mismatch")),
                    ),
                    _ => self.schedule(decision, mode),
                }
            }
            Event::Probe(p, mode) => {
                self.last = Some(ts);
                if let Some(attempt) = self.automatic.take() {
                    if attempt.valid(ts)
                        && self.active
                        && p.network_id.as_ref() == Some(&attempt.network)
                        && mode == Mode::Guard
                        && p.kind == Kind::Online
                        && self.db.auto_verified(attempt.id, ts).is_err()
                    {
                        tracing::warn!("Cannot record verified recovery");
                    }
                }
                if self.network.is_some() && p.network_id.is_some() && self.network != p.network_id
                {
                    self.reset_coverage();
                }
                // Reattempt DNS after a fallback without polling the campus
                // session, changing the guard state, or triggering a login.
                #[cfg(windows)]
                if self.active
                    && mode == Mode::Guard
                    && p.kind == Kind::Online
                    && p.diagnostics["recent"] == true
                {
                    while self.refresh.try_join_next().is_some() {}
                    if self.refresh.is_empty() {
                        self.refresh.spawn(async {
                            sleep(Duration::from_secs(5)).await;
                            szu_network::refresh_external_dns().await;
                        });
                    }
                }
                self.diagnostics = p.diagnostics;
                self.network = p.network_id;
                self.latency = p.latency_ms;
                self.detected = p.zone;
                let state = match p.kind {
                    Kind::Online => State::Online,
                    Kind::NoNetwork => State::NoNetwork,
                    Kind::Degraded => State::Degraded,
                    Kind::DnsFailure => State::DnsFailure,
                    Kind::OutsideCampus => State::OutsideCampus,
                    Kind::AuthRequired => State::AuthRequired,
                };
                if self.active
                    && matches!(
                        state,
                        State::Online
                            | State::AuthRequired
                            | State::NoNetwork
                            | State::Degraded
                            | State::DnsFailure
                    )
                {
                    self.sample(ts, state);
                } else {
                    self.reset_coverage();
                }
                if self.active
                    && mode == Mode::Guard
                    && matches!(
                        state,
                        State::DnsFailure
                            | State::Degraded
                            | State::NoNetwork
                            | State::OutsideCampus
                    )
                    && !self.suspicious
                {
                    self.suspicious = true;
                    self.schedule_probe(
                        Decision::Wait(state, 5),
                        mode,
                        p.detail.map(|detail| (state, detail)),
                    );
                    return;
                }
                let recovering = self.suspicious || self.policy.retry_at(ts).is_some();
                self.suspicious = matches!(
                    state,
                    State::DnsFailure | State::Degraded | State::NoNetwork | State::OutsideCampus
                );
                let zone = self.detected.as_deref().unwrap_or_default();
                let untrusted = zone == "teaching"
                    && !self.trusted.is_empty()
                    && !self
                        .network
                        .as_ref()
                        .is_some_and(|n| self.trusted.contains(n));
                let reason = if state != State::AuthRequired {
                    p.detail
                } else if mode == Mode::Diagnostic {
                    Some("Diagnostic only; no sign-in")
                } else if untrusted {
                    Some("Teaching network not trusted")
                } else if self.password.is_none() {
                    Some("Set up your account first")
                } else if zone == "dorm" && self.cfg.dorm_network != self.network {
                    Some("Dorm approval required")
                } else {
                    p.detail
                };
                let allowed = !untrusted
                    && mode != Mode::Diagnostic
                    && self.password.is_some()
                    && self.network.is_some()
                    && (zone == "teaching"
                        || (zone == "dorm" && self.cfg.dorm_network == self.network));
                let mut interval = self.cfg.interval;
                if state == State::Online && (self.cfg.zone == "teaching" || zone == "teaching") {
                    interval = interval.min(if recovering { 15 } else { 60 });
                }
                match self.policy.observe(state, ts, interval, allowed) {
                    Decision::Login => {
                        let cfg = self.cfg.clone();
                        let zone = zone.to_owned();
                        let id = self.network.clone().unwrap();
                        let secret = self.password.clone().unwrap();
                        self.policy.reserve(ts, cfg.auth_timeout);
                        if self.persist_guard().is_err() {
                            self.schedule(Decision::Wait(State::Degraded, 30), mode);
                            self.detail = "Cannot persist authentication guard";
                            return;
                        }
                        if mode == Mode::Guard {
                            self.automatic = self
                                .db
                                .auto_start(ts)
                                .map(|row| Attempt {
                                    id: row,
                                    network: id.clone(),
                                    accepted: None,
                                })
                                .map_err(|_| tracing::warn!("Cannot record automatic attempt"))
                                .ok();
                        }
                        self.set(
                            State::Authenticating,
                            p.detail.unwrap_or("Campus authentication"),
                        );
                        self.jobs.spawn(async move {
                            Event::Login(
                                szu_auth::login(
                                    &zone,
                                    &cfg.username,
                                    &secret,
                                    &id,
                                    cfg.dorm_network.as_deref(),
                                    Duration::from_secs(cfg.auth_timeout),
                                )
                                .await,
                                mode,
                            )
                        });
                    }
                    wait => self.schedule_probe(wait, mode, reason.map(|detail| (state, detail))),
                }
            }
        }
    }
    async fn command(&mut self, r: Value) -> Result<Value, String> {
        let op = r["op"].as_str().ok_or("Missing operation")?;
        match op {
            "status" => {}
            "trust_teaching" | "clear_teaching_trust" => {
                if !self.jobs.is_empty() {
                    return Err("Check in progress".into());
                }
                let mut next = Vec::new();
                if op == "trust_teaching" {
                    let id = self
                        .network
                        .as_ref()
                        .filter(|id| {
                            r["network_id"].as_str() == Some(id.as_str())
                                && self.detected.as_deref() == Some("teaching")
                                && matches!(
                                    self.diagnostics["session"].as_str(),
                                    Some("online" | "offline")
                                )
                                && self.last.is_some_and(|t| now().saturating_sub(t) <= 300)
                        })
                        .ok_or("Verify this teaching network first")?;
                    next = self
                        .trusted
                        .iter()
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .collect();
                    if !next.contains(id) {
                        next.push(id.clone())
                    }
                    if next.len() > 32 {
                        return Err("Trusted network list full".into());
                    }
                }
                let tmp = self.dir.join("teaching-trust.tmp");
                std::fs::write(&tmp, json!(next).to_string())
                    .and_then(|_| std::fs::rename(tmp, self.dir.join("teaching-trust.json")))
                    .map_err(|_| "Cannot save preferences")?;
                self.trusted = next;
                if self.active {
                    self.next = Some((now(), Mode::Guard));
                }
            }
            "shutdown" => {
                self.cancel().await;
                return Ok(json!(true));
            }
            "pause" | "stop" | "resume" => {
                let mut cfg = self.cfg.clone();
                if op != "pause" {
                    cfg.stopped = op == "stop";
                    cfg.save(&self.dir)?;
                }
                self.cfg = cfg;
                self.cancel().await;
                self.active = op == "resume";
                if self.active {
                    self.check(Mode::Guard);
                } else {
                    self.set(State::Paused, "Monitoring paused");
                }
                self.persist_guard()
                    .map_err(|_| "Cannot persist authentication guard")?;
            }
            "check" | "doctor" | "login" => {
                if !self.jobs.is_empty() || self.state == State::Verifying {
                    return Err("Check in progress".into());
                }
                if op == "login" && self.password.is_none() {
                    return Err("Set up your account first".into());
                }
                self.check(if op == "login" {
                    Mode::Manual
                } else {
                    Mode::Diagnostic
                });
            }
            "configure" | "import" => {
                let old = self.cfg.clone();
                let dir = self.dir.clone();
                let network = self.network.clone();
                let session = self.password.clone();
                let imported = op == "import";
                let (cfg, pwd) = tokio::task::spawn_blocking(move || {
                    let request = if imported {
                        szu_config::import(Path::new(r["path"].as_str().ok_or("Missing path")?))?
                    } else {
                        r
                    };
                    old.update(&dir, &request, network.as_deref(), session)
                })
                .await
                .map_err(|_| "Credential store failed")??;
                if cfg.username != self.cfg.username || self.password != pwd {
                    self.policy = Policy::default();
                }
                self.cancel().await;
                if imported || cfg.auto_guard != self.cfg.auto_guard {
                    self.active = cfg.auto_guard;
                }
                self.cfg = cfg;
                self.password = pwd;
                self.detected = None;
                if self.active {
                    self.check(Mode::Guard);
                } else {
                    self.set(State::Paused, "Settings saved");
                }
                self.persist_guard()
                    .map_err(|_| "Cannot persist authentication guard")?;
            }
            "stats" => {
                let days = r["days"].as_u64().unwrap_or(7).clamp(1, 90);
                let end = r["to"]
                    .as_u64()
                    .map(|v| v.saturating_add(1))
                    .unwrap_or_else(now)
                    .min(now());
                let start = match r["from"].as_u64() {
                    Some(start) => start,
                    None => self
                        .db
                        .range_start(end, days)
                        .map_err(|_| "Invalid date range")?,
                };
                return self
                    .db
                    .stats_page(
                        start,
                        end,
                        r["page"].as_u64().unwrap_or(0).min(10000) as usize,
                    )
                    .map_err(|_| "Invalid range or history unavailable".into());
            }
            "logs" => {
                return self
                    .db
                    .logs(r["limit"].as_u64().unwrap_or(500), now())
                    .map_err(|_| "History unavailable".into())
            }
            "clear" => {
                self.db.clear().map_err(|_| "Cannot clear history")?;
                self.reset_coverage();
                return Ok(json!(true));
            }
            _ => return Err("Unknown operation".into()),
        }
        Ok(self.snapshot())
    }
}

type Request = (Value, oneshot::Sender<Value>);
async fn serve(mut listener: szu_platform::Listener, tx: mpsc::Sender<Request>) -> Result<()> {
    let mut peers = JoinSet::new();
    loop {
        tokio::select! {
            _=peers.join_next(),if !peers.is_empty()=>{},
            stream=listener.accept(),if peers.len()<32=>{
                let mut stream=stream?;
                let tx=tx.clone();
                peers.spawn(async move {
                    let Ok(Ok(mut frame))=timeout(Duration::from_secs(3),szu_ipc::read(&mut stream)).await else{return};
                    let response=if frame["v"]!=1 {json!({"v":1,"error":"Unsupported version"})} else{
                        let (reply,rx)=oneshot::channel();
                        if tx.send((frame["request"].take(),reply)).await.is_err(){return;}
                        let Ok(response)=rx.await else{return};
                        response
                    };
                    let _=timeout(Duration::from_secs(2),szu_ipc::write(&mut stream,&response)).await;
                });
            }
        }
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_target(false)
        .with_writer(std::io::stderr)
        .init();
    let listener = szu_platform::Listener::bind()?;
    #[cfg(windows)]
    szu_platform::monitor::record("daemon-start");
    let dir = szu_config::directory().map_err(anyhow::Error::msg)?;
    let mut cfg = Settings::load(&dir).map_err(anyhow::Error::msg)?;
    let (db, recovered) = History::open_guarded(&dir)?;
    if recovered {
        cfg.stopped = true;
        cfg.save(&dir).map_err(anyhow::Error::msg)?;
    }
    let password = cfg.password().unwrap_or_else(|_| {
        tracing::warn!("Credential unavailable");
        None
    });
    let mut g = Guardian::new(dir, cfg, password, db);
    g.restore_guard()?;
    if recovered {
        g.persist_guard()?;
        g.set(State::Paused, "History recovered; monitoring stopped");
    }
    let (tx, mut rx) = mpsc::channel(32);
    let mut server = tokio::spawn(serve(listener, tx));
    let (signal, mut changes) = mpsc::channel(1);
    tokio::spawn(szu_network::watch(signal));
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut previous = now();
    loop {
        let wait = g
            .next
            .map(|(t, _)| t.saturating_sub(now()))
            .unwrap_or(86400);
        tokio::select! {
            biased;
            _=tick.tick()=>{
                let t=now();
                g.heartbeat(previous,t).await;
                previous=t;
            }
            Some(())=changes.recv()=>{
                g.invalidate_network(now()).await;
            }
            _=tokio::signal::ctrl_c()=>{
                #[cfg(windows)]
                szu_platform::monitor::record("daemon-interrupt");
                break
            },
            result=&mut server=>{
                #[cfg(windows)]
                szu_platform::monitor::record("daemon-ipc-exit");
                return result?
            },
            Some(event)=g.jobs.join_next(),if !g.jobs.is_empty()=>{
                match event{Ok(e)=>g.event(e),Err(_)=>g.schedule(Decision::Wait(State::Degraded,30),Mode::Guard)}
            }
            _=sleep(Duration::from_secs(wait)),if g.next.is_some()=>{
                let (_,mode)=g.next.take().unwrap();
                g.check(mode);
            }
            Some((req,reply))=rx.recv()=>{
                let shutdown=req["op"]=="shutdown";
                let answer=match g.command(req).await{
                    Ok(data)=>json!({"v":1,"data":data}),
                    Err(error)=>json!({"v":1,"error":error})
                };
                let _=reply.send(answer);
                if shutdown {
                    #[cfg(windows)]
                    szu_platform::monitor::record("daemon-shutdown");
                    sleep(Duration::from_millis(100)).await;break;}
            }
        }
    }
    g.cancel().await;
    g.persist_session(false)?;
    #[cfg(windows)]
    szu_platform::monitor::record("daemon-stop");
    Ok(())
}

#[cfg(test)]
mod tests;
