use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
struct Performance {
    seconds: i64,
    online: i64,
    times: Vec<i64>,
    attempts: i64,
    successes: i64,
}
fn latency(times: &mut [i64]) -> Value {
    if times.is_empty() {
        return Value::Null;
    }
    times.sort_unstable();
    json!({"count":times.len(),"mean":times.iter().sum::<i64>() as f64/times.len() as f64,
        "p95":times[(times.len()*95).div_ceil(100)-1]})
}
impl History {
    pub fn auto_start(&self, ts: u64) -> Result<i64> {
        self.0.execute(
            "INSERT INTO auto_log(ts,version) VALUES(?,?)",
            params![i64::try_from(ts)?, env!("CARGO_PKG_VERSION")],
        )?;
        Ok(self.0.last_insert_rowid())
    }
    pub fn auto_verified(&self, id: i64, ts: u64) -> Result<()> {
        self.0.execute(
            "UPDATE auto_log SET verified=? WHERE rowid=? AND ts<=?",
            params![i64::try_from(ts)?, id, i64::try_from(ts)?],
        )?;
        Ok(())
    }
    pub fn interval(
        &self,
        start: u64,
        stop: u64,
        kind: &str,
        ms: Option<u64>,
        recovered: bool,
    ) -> Result<()> {
        if stop <= start {
            return Ok(());
        }
        let tx = self.0.unchecked_transaction()?;
        match kind {
            "online" => self.span(start, stop, true)?,
            "network" | "portal" => self.span(start, stop, false)?,
            "dns" | "degraded" => self.uncertain(start, stop)?,
            _ => anyhow::bail!("Invalid measurement"),
        }
        tx.execute(
            "INSERT INTO quality VALUES(?,?,?,?,?,?)",
            params![
                i64::try_from(start)?,
                i64::try_from(stop)?,
                kind,
                ms.map(i64::try_from).transpose()?,
                env!("CARGO_PKG_VERSION"),
                recovered
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
    fn daily_latency(&self, start: i64, end: i64) -> Result<Value> {
        let mut stmt=self.0.prepare_cached("SELECT ms FROM quality WHERE start>=? AND start<? AND ms IS NOT NULL AND kind='online'")?;
        let mut times = stmt
            .query_map(params![start, end], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(latency(&mut times))
    }
    pub(super) fn analyze(
        &self,
        from: i64,
        to: i64,
        daily: &mut [Value],
        page: usize,
    ) -> Result<Value> {
        let mut versions = BTreeMap::<String, Performance>::new();
        let mut all = vec![];
        let mut issues: Vec<Value> = vec![];
        let mut stmt=self.0.prepare("SELECT start,stop,kind,ms,version,recovered FROM quality WHERE start>=?1-86415 AND start<?2 AND stop>?1 ORDER BY start")?;
        let mut rows = stmt.query(params![from, to])?;
        while let Some(row) = rows.next()? {
            let start: i64 = row.get(0)?;
            let stop: i64 = row.get(1)?;
            let kind: String = row.get(2)?;
            let version: String = row.get(4)?;
            let recovered = row.get::<_, bool>(5)? && stop <= to;
            let a = start.max(from);
            let b = stop.min(to);
            let v = versions.entry(version.clone()).or_default();
            v.seconds += b - a;
            if kind == "online" {
                v.online += b - a;
                if start >= from {
                    if let Some(ms) = row.get::<_, Option<i64>>(3)? {
                        v.times.push(ms);
                        all.push(ms)
                    }
                }
            } else if let Some(last) = issues
                .last_mut()
                .filter(|x| x["end"] == a && x["recovered"] == false && x["version"] == version)
            {
                last["end"] = json!(b);
                last["recovered"] = json!(recovered);
                if !last["causes"].as_array().unwrap().contains(&json!(kind)) {
                    last["causes"].as_array_mut().unwrap().push(json!(kind));
                }
            } else {
                issues.push(json!({"start":a,"end":b,"version":version,"causes":[kind],"recovered":recovered}));
            }
        }
        let mut attempts = 0;
        let mut successes = 0;
        let mut stmt=self.0.prepare("SELECT version,count(*),count(CASE WHEN verified<=?2 THEN 1 END) FROM auto_log WHERE ts>=?1 AND ts<?2 GROUP BY version")?;
        let mut rows = stmt.query(params![from, to])?;
        while let Some(row) = rows.next()? {
            let v = versions.entry(row.get(0)?).or_default();
            v.attempts = row.get(1)?;
            v.successes = row.get(2)?;
            attempts += v.attempts;
            successes += v.successes;
        }
        let versions:Vec<_>=versions.into_iter().map(|(name,mut v)|json!({"version":name,"monitored":v.seconds,"online":v.online,"latency":latency(&mut v.times),"attempts":v.attempts,"successes":v.successes})).collect();
        for d in daily {
            d["latency"] =
                self.daily_latency(d["start"].as_i64().unwrap(), d["end"].as_i64().unwrap())?;
        }
        // Compute missing coverage over the full selected range, not just the 24h strip.
        let mut cursor = from;
        let mut gaps = Vec::new();
        let mut longest = 0;
        let mut run = 0;
        let mut prev = -1;
        // One bucket per hour ending at the selected range's exclusive end.
        let first = (to - 86400).max(from);
        let mut slots = vec![[0i64; 3]; ((to - first + 3599) / 3600) as usize];
        let mut stmt=self.0.prepare("SELECT max(start,?1),min(stop,?2),online FROM spans WHERE stop>?1 AND start<?2 UNION ALL SELECT max(start,?1),min(stop,?2),2 FROM uncertain WHERE stop>?1 AND start<?2 ORDER BY 1")?;
        let mut rows = stmt.query(params![from, to])?;
        while let Some(row) = rows.next()? {
            let a: i64 = row.get(0)?;
            let b: i64 = row.get(1)?;
            if a - cursor >= 300 {
                gaps.push([cursor, a]);
            }
            cursor = cursor.max(b);
            let idx = usize::try_from(row.get::<_, i64>(2)?)?;
            run = if idx == 1 {
                b - a + if a == prev { run } else { 0 }
            } else {
                0
            };
            longest = longest.max(run);
            prev = b;
            let mut t = a.max(first);
            while t < b && idx < 3 {
                let i = (t - first) / 3600;
                let end = b.min(first + (i + 1) * 3600);
                slots[i as usize][idx] += end - t;
                t = end;
            }
        }
        if to - cursor >= 300 {
            gaps.push([cursor, to]);
        }
        let gap_count = gaps.len();
        gaps.reverse();
        gaps.truncate(10);
        let total = issues.len();
        let issues: Vec<_> = issues
            .into_iter()
            .rev()
            .skip(page.saturating_mul(100))
            .take(100)
            .collect();
        Ok(
            json!({"gap_count":gap_count,"gaps":gaps,"from":from,"to":to,"timeline_start":first,"timeline":slots,"longest":longest,"latency":latency(&mut all),"versions":versions,"auto_attempts":attempts,"auto_successes":successes,"issue_count":total,"issues":issues,"page":page}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incident_pages_do_not_duplicate_or_omit_intervals() {
        let db = History::open(Path::new(":memory:")).unwrap();
        for i in 0..105 {
            db.interval(i * 5, i * 5 + 2, "dns", None, true).unwrap();
        }
        let a = db.stats(0, 600).unwrap();
        let b = db.stats_page(0, 600, 1).unwrap();
        assert_eq!(a["quality"]["issue_count"], 105);
        assert_eq!(a["quality"]["issues"][99]["start"], 25);
        assert_eq!(b["quality"]["issues"][0]["start"], 20);
        assert_eq!(b["quality"]["issues"].as_array().unwrap().len(), 5);
    }
    #[test]
    fn quality_summary() {
        let db = History::open(Path::new(":memory:")).unwrap();
        for i in 1..=20 {
            db.interval((i - 1) * 60, i * 60, "online", Some(i), true)
                .unwrap();
        }
        db.interval(1200, 1210, "dns", Some(3000), false).unwrap();
        db.interval(1210, 1230, "portal", None, true).unwrap();
        db.interval(1300, 1310, "network", None, false).unwrap();
        let id = db.auto_start(1210).unwrap();
        db.auto_verified(id, 1230).unwrap();
        db.auto_start(1300).unwrap();
        let s = db.stats(0, 1400).unwrap();
        let q = &s["quality"];
        assert_eq!(q["latency"]["p95"], 19);
        assert_eq!(q["latency"]["mean"], 10.5);
        assert_eq!(q["longest"], 1200);
        assert_eq!(q["issue_count"], 2);
        assert_eq!(q["issues"][1]["causes"], json!(["dns", "portal"]));
        assert_eq!(q["issues"][1]["recovered"], true);
        assert_eq!(q["timeline"][0], json!([30, 1200, 10]));
        assert_eq!(q["auto_attempts"], 2);
        assert_eq!(q["auto_successes"], 1);
        assert_eq!(q["versions"][0]["monitored"], 1240);
        assert_eq!(
            db.stats(1205, 1220).unwrap()["quality"]["auto_successes"],
            0
        );
        db.clear().unwrap();
        assert_eq!(db.stats(0, 1400).unwrap()["quality"]["versions"], json!([]));
    }
}

#[test]
fn gaps_are_clipped_bounded_and_not_outages() {
    let db = History::open(Path::new(":memory:")).unwrap();
    db.span(90, 120, true).unwrap();
    db.uncertain(120, 150).unwrap();
    db.span(600, 700, false).unwrap();
    let q = db.stats(100, 1100).unwrap();
    assert_eq!(q["quality"]["gap_count"], 2);
    assert_eq!(q["quality"]["gaps"], json!([[700, 1100], [150, 600]]));
    assert_eq!(q["unknown_secs"], 850);
    assert_eq!(q["outages"], 0);
    assert_eq!(db.stats(500, 620).unwrap()["quality"]["gap_count"], 0);
    assert_eq!(
        db.stats(900, 1200).unwrap()["quality"]["gaps"],
        json!([[900, 1200]])
    );
}
