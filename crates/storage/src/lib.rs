//! Bounded event history and sampled coverage. Time without observations stays unknown.
mod quality;
use anyhow::Result;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::path::Path;

pub struct History(Connection);
impl History {
    /// Only replace a corrupt database. Leave original files together for recovery.
    pub fn open_guarded(dir: &Path) -> Result<(Self, bool)> {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        let fallback = dir.join("history-recovered.sqlite");
        if !fallback.try_exists()? {
            match Self::open(&dir.join("history.sqlite")) {
                Ok(db) => return Ok((db, false)),
                Err(error) => {
                    if !matches!(
                        error
                            .downcast_ref::<rusqlite::Error>()
                            .and_then(|e| e.sqlite_error_code()),
                        Some(DatabaseCorrupt | NotADatabase)
                    ) {
                        return Err(error);
                    }
                }
            }
        }
        let db = Self::open(&fallback)?;
        let needs_stop = db.checkpoint()?.is_none();
        Ok((db, needs_stop))
    }
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        anyhow::ensure!(
            version <= 1,
            "Newer history database requires a newer Guardian"
        );
        db.execute_batch(
            "
        PRAGMA journal_mode=WAL;
        PRAGMA max_page_count=32768;
        PRAGMA journal_size_limit=4194304;
        PRAGMA busy_timeout=1500;
        CREATE TABLE IF NOT EXISTS events(
            ts INTEGER NOT NULL, state TEXT NOT NULL, detail TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS event_time ON events(ts);
        CREATE TABLE IF NOT EXISTS attempts(ts INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS attempt_time ON attempts(ts);
        CREATE TABLE IF NOT EXISTS faults(ts INTEGER NOT NULL, state TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS fault_time ON faults(ts);
        CREATE TABLE IF NOT EXISTS spans(
            start INTEGER NOT NULL, stop INTEGER NOT NULL, online INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS span_time ON spans(stop);
        CREATE TABLE IF NOT EXISTS quality(start INTEGER NOT NULL,stop INTEGER NOT NULL,kind TEXT NOT NULL,ms INTEGER,version TEXT NOT NULL,recovered INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS quality_start ON quality(start);
        CREATE TABLE IF NOT EXISTS auto_log(ts INTEGER NOT NULL,version TEXT NOT NULL,verified INTEGER);
        CREATE INDEX IF NOT EXISTS auto_time ON auto_log(ts);
        CREATE TABLE IF NOT EXISTS uncertain(start INTEGER NOT NULL,stop INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS uncertain_time ON uncertain(stop);
        CREATE TABLE IF NOT EXISTS incidents(
            ts INTEGER NOT NULL, recovered INTEGER);
        CREATE TABLE IF NOT EXISTS auth_guard(
            id INTEGER PRIMARY KEY CHECK(id=1), checkpoint TEXT NOT NULL);
        PRAGMA user_version=1;",
        )?;
        Ok(Self(db))
    }
    // This is operational state, independent of user-clearable event history.
    pub fn checkpoint(&self) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .0
            .query_row("SELECT checkpoint FROM auth_guard WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()?)
    }
    pub fn save_checkpoint(&self, guard: &str) -> Result<()> {
        self.0
            .execute("INSERT OR REPLACE INTO auth_guard VALUES(1,?)", [guard])?;
        Ok(())
    }
    pub fn record(&self, ts: u64, state: &str, detail: &str) -> Result<()> {
        let ts = i64::try_from(ts)?;
        let tx = self.0.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO events VALUES(?,?,?)",
            params![ts, state, detail],
        )?;
        if matches!(
            state,
            "DnsFailure" | "Degraded" | "NoNetwork" | "CredentialsInvalid"
        ) {
            tx.execute("INSERT INTO faults VALUES(?,?)", params![ts, state])?;
        }
        tx.execute(
            "DELETE FROM faults WHERE ts < ?",
            [ts.saturating_sub(90 * 86400)],
        )?;
        if state == "Authenticating" {
            tx.execute("INSERT INTO attempts VALUES(?)", [ts])?;
        }
        tx.execute(
            "DELETE FROM events WHERE ts < ?",
            [ts.saturating_sub(7 * 86400)],
        )?;
        tx.execute(
            "DELETE FROM attempts WHERE ts < ?",
            [ts.saturating_sub(90 * 86400)],
        )?;
        tx.execute(
            "DELETE FROM spans WHERE stop < ?",
            [ts.saturating_sub(90 * 86400)],
        )?;
        tx.execute(
            "DELETE FROM uncertain WHERE stop < ?",
            [ts.saturating_sub(90 * 86400)],
        )?;
        tx.execute(
            "DELETE FROM quality WHERE start < ?",
            [ts.saturating_sub(90 * 86400)],
        )?;
        tx.execute(
            "DELETE FROM auto_log WHERE ts < ?",
            [ts.saturating_sub(90 * 86400)],
        )?;
        tx.execute(
            "DELETE FROM incidents WHERE ts < ?",
            [ts.saturating_sub(90 * 86400)],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn span(&self, start: u64, stop: u64, online: bool) -> Result<()> {
        if stop > start {
            self.0.execute(
                "INSERT INTO spans VALUES(?,?,?)",
                params![i64::try_from(start)?, i64::try_from(stop)?, online],
            )?;
        }
        Ok(())
    }
    // Keep inconclusive probes out of the legacy boolean spans table so
    // older versions do not count them as confirmed outages after rollback.
    pub fn uncertain(&self, start: u64, stop: u64) -> Result<()> {
        if stop > start {
            self.0.execute(
                "INSERT INTO uncertain VALUES(?,?)",
                params![i64::try_from(start)?, i64::try_from(stop)?],
            )?;
        }
        Ok(())
    }
    pub fn outage(&self, ts: u64) -> Result<()> {
        self.0
            .execute("INSERT INTO incidents(ts) VALUES(?)", [i64::try_from(ts)?])?;
        Ok(())
    }
    pub fn recovered(&self, start: u64, now: u64) -> Result<()> {
        self.0.execute(
            "UPDATE incidents SET recovered=? WHERE ts=? AND recovered IS NULL",
            params![i64::try_from(now)?, i64::try_from(start)?],
        )?;
        Ok(())
    }
    pub fn logs(&self, limit: u64, now: u64) -> Result<Value> {
        let mut stmt = self.0.prepare(
            "SELECT ts,state,detail FROM events WHERE ts>=? ORDER BY rowid DESC LIMIT ?",
        )?;
        let items=stmt.query_map(params![i64::try_from(now.saturating_sub(7*86400))?,i64::try_from(limit.min(500))?],|r|
            Ok(json!({"ts":r.get::<_,i64>(0)?,"state":r.get::<_,String>(1)?,"detail":r.get::<_,String>(2)?})))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Value::Array(items))
    }
    pub fn clear(&self) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        tx.execute_batch(
            "DELETE FROM quality; DELETE FROM auto_log; DELETE FROM events; DELETE FROM attempts; DELETE FROM spans; DELETE FROM uncertain; DELETE FROM incidents; DELETE FROM faults;",
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn range_start(&self, to: u64, days: u64) -> Result<u64> {
        Ok(self
            .0
            .query_row(
                "SELECT unixepoch(?1,'unixepoch','localtime','start of day',?2,'utc')",
                params![
                    i64::try_from(to)?,
                    format!("-{} days", days.clamp(1, 90) - 1)
                ],
                |row| row.get::<_, i64>(0),
            )?
            .max(0)
            .try_into()?)
    }
    pub fn stats(&self, from: u64, to: u64) -> Result<Value> {
        self.stats_page(from, to, 0)
    }
    pub fn stats_page(&self, from: u64, to: u64, page: usize) -> Result<Value> {
        anyhow::ensure!(
            from <= to && to - from <= 90 * 86400 + 3600 && to < 253402300799,
            "Invalid date range"
        );
        let (from, to) = (i64::try_from(from)?, i64::try_from(to)?);
        let mut daily = vec![];
        let (mut online, mut known, mut outages, mut attempts) = (0i64, 0i64, 0i64, 0i64);
        let mut uncertain = 0;
        let mut day = from;
        while day < to {
            let midnight: i64 = self.0.query_row(
                "SELECT unixepoch(?,'unixepoch','localtime','start of day','+1 day','utc')",
                [day],
                |r| r.get(0),
            )?;
            anyhow::ensure!(midnight > day, "Invalid calendar boundary");
            let end = to.min(midnight);
            // Maximum configured probe interval (86400) plus daemon scheduling slack.
            // Bound the indexed stop range instead of rescanning 90 days for every date.
            let (covered, up): (i64, i64) = self.0.query_row(
                "SELECT coalesce(sum(min(stop,?2)-max(start,?1)),0),
                 coalesce(sum(online*(min(stop,?2)-max(start,?1))),0)
                 FROM spans WHERE stop>?1 AND stop<=?2+86415 AND start<?2",
                params![day, end],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let (label,n,m):(String,i64,i64)=self.0.query_row(
                "SELECT date(?1,'unixepoch','localtime'),(SELECT count(*) FROM incidents WHERE ts>=?1 AND ts<?2),
                 (SELECT count(*) FROM attempts WHERE ts>=?1 AND ts<?2)",
                params![day,end],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            let unclear:i64=self.0.query_row(
                "SELECT coalesce(sum(min(stop,?2)-max(start,?1)),0) FROM uncertain WHERE stop>?1 AND stop<=?2+86415 AND start<?2",
                params![day,end],|r|r.get(0))?;
            uncertain += unclear;
            known += covered;
            online += up;
            outages += n;
            attempts += m;
            daily.push(
                json!({"start":day,"end":end,"day":label,"online_secs":up,"known_secs":covered,"uncertain_secs":unclear,"unknown_secs":(end-day-covered-unclear).max(0),"outages":n,"attempts":m}),
            );
            day = end;
        }
        let mut faults = serde_json::Map::new();
        let mut stmt = self
            .0
            .prepare("SELECT state,count(*) FROM faults WHERE ts>=? AND ts<? GROUP BY state")?;
        let mut rows = stmt.query(params![from, to])?;
        while let Some(row) = rows.next()? {
            faults.insert(row.get(0)?, json!(row.get::<_, i64>(1)?));
        }
        let recovery: Option<f64> = self.0.query_row(
            "SELECT avg(recovered-ts) FROM incidents WHERE ts>=? AND recovered<=?",
            params![from, to],
            |r| r.get(0),
        )?;
        Ok(
            json!({"quality":self.analyze(from,to,&mut daily,page)?,"faults":faults,"online_secs":online,"known_secs":known,"uncertain_secs":uncertain,"unknown_secs":(to-from-known-uncertain).max(0),
            "outages":outages,"attempts":attempts,"avg_recovery_secs":recovery,"daily":daily}),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_damaged_history_and_refuse_unknown_schemas() {
        let dir = std::env::temp_dir().join(format!("szu-corrupt-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("history.sqlite");
        std::fs::write(&file, b"not a database").unwrap();
        let (db, repaired) = History::open_guarded(&dir).unwrap();
        assert!(repaired);
        assert_eq!(std::fs::read(&file).unwrap(), b"not a database");
        db.save_checkpoint("locked").unwrap();
        drop(db);
        let (db, repaired) = History::open_guarded(&dir).unwrap();
        assert!(!repaired);
        assert_eq!(db.checkpoint().unwrap().as_deref(), Some("locked"));
        drop(db);
        std::fs::remove_file(dir.join("history-recovered.sqlite")).unwrap();
        std::fs::remove_file(&file).unwrap();
        let db = Connection::open(&file).unwrap();
        db.execute_batch("PRAGMA user_version=99").unwrap();
        drop(db);
        assert!(History::open_guarded(&dir).is_err());
        assert!(!dir.join("history-recovered.sqlite").exists());
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn uncertain_time_splits_at_local_midnight_and_clears() {
        let db = History::open(Path::new(":memory:")).unwrap();
        let day = db.range_start(1_800_000_000, 1).unwrap();
        db.uncertain(day - 12, day + 10).unwrap();
        let s = db.stats(day - 5, day + 20).unwrap();
        assert_eq!(s["daily"][0]["uncertain_secs"], 5);
        assert_eq!(s["daily"][1]["uncertain_secs"], 10);
        assert_eq!(s["unknown_secs"], 10);
        assert_eq!(s["known_secs"], 0);
        assert_eq!(s["uncertain_secs"], 15);
        db.clear().unwrap();
        assert_eq!(db.stats(day - 5, day + 20).unwrap()["unknown_secs"], 25);
    }
    #[test]
    fn gaps_and_rollover() {
        let db = History::open(Path::new(":memory:")).unwrap();
        db.span(86390, 86420, true).unwrap();
        db.outage(86420).unwrap();
        db.span(86420, 86430, false).unwrap();
        db.recovered(86420, 86430).unwrap();
        db.record(86423, "Authenticating", "login").unwrap();
        let result = db.stats(86395, 86450).unwrap();
        assert_eq!(result["known_secs"], 35);
        let midnight = db.range_start(1_800_000_000, 1).unwrap();
        db.span(midnight - 5, midnight + 7, true).unwrap();
        db.record(midnight, "DnsFailure", "lookup failed").unwrap();
        let split = db.stats(midnight - 5, midnight + 7).unwrap();
        assert_eq!(split["daily"][0]["online_secs"], 5);
        assert_eq!(split["daily"][1]["online_secs"], 7);
        assert_eq!(split["faults"]["DnsFailure"], 1);
        assert_eq!(result["unknown_secs"], 20);
        assert_eq!(result["attempts"], 1);
        assert_eq!(result["avg_recovery_secs"], 10.0);
        db.clear().unwrap();
        assert_eq!(db.stats(86395, 86450).unwrap()["known_secs"], 0);
        assert!(db.stats(1, u64::MAX).is_err());
        assert!(db.record(u64::MAX, "Online", "").is_err());
    }
}
