//! Discovery is anonymous. Only a canonical version crosses the IPC boundary.
//! Nothing in release text or a remote URL can select a download host.
use quick_xml::{events::Event, Reader};
use reqwest::{header::HeaderMap, Client, Response};
use semver::Version;
use serde_json::Value;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const ATOM: &str = "https://github.com/AatroxChen77/szu-net/releases.atom";
const LATEST: &str = "https://github.com/AatroxChen77/szu-net/releases/latest";
const RELEASES: &str = "https://github.com/AatroxChen77/szu-net/releases";
const API: &str = "https://api.github.com/repos/AatroxChen77/szu-net/releases?per_page=30";
const ERROR: &str = "Update check failed";
const LIMITED: &str = "Update rate limited";
const MAX: usize = 2 * 1024 * 1024;
type Update = Result<Option<String>, String>;

fn version(tag: &str) -> Option<Version> {
    let raw = tag.strip_prefix('v')?;
    if raw.len() > 96 {
        return None;
    }
    Version::parse(raw).ok().filter(|v| v.build.is_empty())
}
fn choose(versions: impl Iterator<Item = Version>, current: &Version) -> Option<String> {
    versions
        .filter(|v| !current.pre.is_empty() || v.pre.is_empty())
        .filter(|v| v.cmp_precedence(current).is_gt())
        .max()
        .map(|v| v.to_string())
}
fn newer(releases: &Value, current: &Version) -> Update {
    let entries = releases.as_array().ok_or(ERROR)?;
    let mut versions = Vec::new();
    for entry in entries {
        if entry["draft"].as_bool().ok_or(ERROR)? {
            continue;
        }
        if entry["prerelease"].as_bool().ok_or(ERROR)? && current.pre.is_empty() {
            continue;
        }
        if let Some(v) = version(entry["tag_name"].as_str().ok_or(ERROR)?) {
            versions.push(v)
        }
    }
    Ok(choose(versions.into_iter(), current))
}

fn release_link(link: &str) -> Option<Version> {
    version(link.strip_prefix(RELEASES)?.strip_prefix("/tag/")?)
}

// GitHub's Atom feed contains previews and has no trustworthy stable-channel
// flag. Read only direct entry links, never markup in a release description.
fn preview(body: &[u8], current: &Version) -> Result<Vec<Version>, String> {
    if current.pre.is_empty() {
        return Err(ERROR.into());
    }
    let mut reader = Reader::from_str(std::str::from_utf8(body).map_err(|_| ERROR)?);
    reader.config_mut().expand_empty_elements = true;
    let mut depth = 0;
    let mut root = false;
    let mut entry = false;
    let mut versions = Vec::new();
    loop {
        match reader.read_event().map_err(|_| ERROR)? {
            Event::Start(e) => {
                depth += 1;
                match depth {
                    1 => {
                        if root
                            || e.name().as_ref() != "feed"
                            || e.try_get_attribute("xmlns")
                                .map_err(|_| ERROR)?
                                .is_none_or(|a| a.value.as_ref() != "http://www.w3.org/2005/Atom")
                        {
                            return Err(ERROR.into());
                        }
                        root = true;
                    }
                    2 => entry = e.name().as_ref() == "entry",
                    3 if entry && e.name().as_ref() == "link" => {
                        if e.try_get_attribute("rel")
                            .map_err(|_| ERROR)?
                            .is_some_and(|a| a.value.as_ref() == "alternate")
                        {
                            let href = e
                                .try_get_attribute("href")
                                .map_err(|_| ERROR)?
                                .ok_or(ERROR)?;
                            if let Some(v) = release_link(&href.value) {
                                versions.push(v);
                            }
                        }
                    }
                    33.. => return Err(ERROR.into()),
                    _ => {}
                }
            }
            Event::End(_) => depth -= 1,
            Event::DocType(_) => return Err(ERROR.into()),
            Event::Eof => break,
            _ => {}
        }
    }
    if depth != 0 || versions.is_empty() {
        return Err(ERROR.into());
    }
    versions.retain(|v| v.cmp_precedence(current).is_gt());
    versions.sort_unstable_by(|a, b| b.cmp(a));
    versions.dedup();
    Ok(versions)
}

// Retry one transport failure on the public site. Never retry HTTP
// denials, throttling responses, or REST requests in the same check.
async fn web_request(
    client: &Client,
    method: reqwest::Method,
    url: &str,
) -> reqwest::Result<Response> {
    let first = client
        .request(method.clone(), url)
        .timeout(Duration::from_secs(5))
        .send()
        .await;
    if first.is_err() {
        tokio::time::sleep(Duration::from_millis(250)).await;
        return client
            .request(method, url)
            .timeout(Duration::from_secs(5))
            .send()
            .await;
    }
    first
}

// Releases.atom can expose a bare Git tag hours before the signed assets exist.
// Probe only fixed repository paths. The actual installation still verifies bytes.
async fn published(client: &Client, candidates: Vec<Version>, base: &str) -> Update {
    let truncated = candidates.len() > 3;
    for v in candidates.into_iter().take(3) {
        let mut ready = true;
        for suffix in [".sig", ""] {
            let url =
                format!("{base}/download/v{v}/SZU-Guardian-{v}-windows-x64-setup.exe{suffix}");
            let res = web_request(client, reqwest::Method::HEAD, &url)
                .await
                .map_err(|_| ERROR)?;
            if rate_limited(&res) {
                return Err(LIMITED.into());
            }
            if res.status() == 404 {
                ready = false;
                break;
            }
            let asset = res
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with("https://release-assets.githubusercontent.com/"));
            if res.status() != 200 && !(res.status().is_redirection() && asset) {
                return Err(ERROR.into());
            }
        }
        if ready {
            return Ok(Some(v.to_string()));
        }
    }
    if truncated {
        return Err(ERROR.into());
    }
    Ok(None)
}

fn stable(location: &str, current: &Version) -> Update {
    // No published stable release yet.
    if location == RELEASES {
        return Ok(None);
    }
    let v = release_link(location)
        .filter(|v| v.pre.is_empty())
        .ok_or(ERROR)?;
    Ok(choose(std::iter::once(v), current))
}

pub(super) fn rate_limited(response: &Response) -> bool {
    let headers = response.headers();
    response.status() == 429
        || (response.status() == 403
            && (headers.contains_key("retry-after")
                || headers
                    .get("x-ratelimit-remaining")
                    .is_some_and(|n| n == "0")))
}

fn delay(headers: &HeaderMap, now: u64) -> Duration {
    let seconds = |name: &str| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();
    let reset = seconds("x-ratelimit-reset")
        .unwrap_or(0)
        .saturating_sub(now);
    Duration::from_secs(
        reset
            .max(seconds("retry-after").unwrap_or(0))
            .clamp(60, 86400),
    )
}
async fn read(mut response: Response) -> Result<Vec<u8>, String> {
    if response.status() != 200 || response.content_length().is_some_and(|n| n > MAX as u64) {
        return Err(ERROR.into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ERROR)? {
        if chunk.len() > MAX - body.len() {
            return Err(ERROR.into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[derive(Default)]
struct Discovery {
    // Independent cooldowns, so an exhausted REST quota never suppresses Atom.
    blocked: [Option<Instant>; 2],
    last: Option<(Instant, Option<String>)>,
}
static DISCOVERY: Mutex<Discovery> = Mutex::const_new(Discovery {
    blocked: [None, None],
    last: None,
});

impl Discovery {
    async fn lookup(&mut self, client: &Client, current: &Version, urls: [&str; 2]) -> Update {
        self.lookup_with_assets(client, current, urls, RELEASES)
            .await
    }
    async fn lookup_with_assets(
        &mut self,
        client: &Client,
        current: &Version,
        urls: [&str; 2],
        base: &str,
    ) -> Update {
        let mut limited = false;
        for (i, url) in urls.into_iter().enumerate() {
            if self.blocked[i].is_some_and(|until| until > Instant::now()) {
                limited = true;
                continue;
            }
            let response = if i == 0 {
                web_request(client, reqwest::Method::GET, url).await
            } else {
                client.get(url).send().await
            };
            let Ok(response) = response else {
                continue;
            };
            if rate_limited(&response) {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                self.blocked[i] = Some(Instant::now() + delay(response.headers(), now));
                limited = true;
                continue;
            }
            let result = if i == 0 && current.pre.is_empty() {
                if !response.status().is_redirection() {
                    continue;
                }
                let Some(location) = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                else {
                    continue;
                };
                stable(location, current)
            } else {
                let Ok(body) = read(response).await else {
                    continue;
                };
                if i == 0 {
                    let Ok(candidates) = preview(&body, current) else {
                        continue;
                    };
                    match tokio::time::timeout(
                        Duration::from_secs(12),
                        published(client, candidates, base),
                    )
                    .await
                    {
                        Ok(Err(e)) if e == LIMITED => {
                            self.blocked[i] = Some(Instant::now() + Duration::from_secs(60));
                            limited = true;
                            continue;
                        }
                        Ok(result) => result,
                        Err(_) => continue,
                    }
                } else {
                    let Ok(json) = serde_json::from_slice(&body) else {
                        continue;
                    };
                    newer(&json, current)
                }
            };
            if result.is_ok() {
                return result;
            }
        }
        Err(if limited { LIMITED } else { ERROR }.into())
    }
    fn recent(&self, now: Instant, install: Option<&str>) -> Option<Option<String>> {
        let (at, value) = self.last.as_ref()?;
        // A button click can reuse only the exact release observed by this
        // backend, never an arbitrary version restored from WebView storage.
        let ttl = match install {
            Some(target) if value.as_deref() == Some(target) => 300,
            Some(_) => return None,
            None => 10,
        };
        (now.saturating_duration_since(*at) < Duration::from_secs(ttl)).then(|| value.clone())
    }
}

fn client() -> Result<Client, String> {
    Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("SZU-Network-Guardian")
        .build()
        .map_err(|_| ERROR.into())
}
async fn discover(target: Option<&str>) -> Update {
    let mut state = DISCOVERY.lock().await;
    if let Some(hit) = state.recent(Instant::now(), target) {
        return Ok(hit);
    }
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|_| ERROR)?;
    let source = if current.pre.is_empty() { LATEST } else { ATOM };
    state.last = None;
    let result = state.lookup(&client()?, &current, [source, API]).await?;
    state.last = Some((Instant::now(), result.clone()));
    Ok(result)
}
#[tauri::command]
pub async fn check_updates() -> Update {
    discover(None).await
}
pub async fn confirm(target: &str) -> Result<(), String> {
    if discover(Some(target)).await?.as_deref() != Some(target) {
        return Err("Release changed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn feed(entries: &str) -> String {
        format!(r#"<feed xmlns="http://www.w3.org/2005/Atom">{entries}</feed>"#)
    }
    fn entry(tag: &str) -> String {
        format!(r#"<entry><link rel="alternate" href="{RELEASES}/tag/{tag}"/></entry>"#)
    }
    #[test]
    fn atom_selects_only_real_entries_and_preserves_channels() {
        let current = Version::parse("2.0.0-beta.8").unwrap();
        let body = feed(&format!(
            r#"{}{}{}<entry><content><link rel="alternate" href="{RELEASES}/tag/v99.0.0"/></content></entry>"#,
            entry("v2.0.0-beta.10"),
            entry("v2.0.0-beta.9"),
            entry("v1.0.0")
        ));
        assert_eq!(
            preview(body.as_bytes(), &current).unwrap()[0].to_string(),
            "2.0.0-beta.10"
        );
        assert!(preview(body.as_bytes(), &Version::new(1, 0, 0)).is_err());
        assert!(stable(&format!("{RELEASES}/tag/v2.0.0-beta.10"), &current).is_err());
        assert_eq!(
            stable(&format!("{RELEASES}/tag/v2.0.0"), &current)
                .unwrap()
                .as_deref(),
            Some("2.0.0")
        );
        assert!(stable("https://example.org/tag/v9.9.9", &current).is_err());
        assert_eq!(stable(RELEASES, &current), Ok(None));
        assert_eq!(
            preview(feed(&entry("v1.0.0")).as_bytes(), &current),
            Ok(vec![])
        );
    }
    #[test]
    fn malformed_feeds_cannot_report_up_to_date() {
        let current = Version::parse("2.0.0-beta.7").unwrap();
        for bad in [
            "<html>login</html>".into(),
            feed(""),
            feed(&entry("v2.0.0/extra")),
            feed(&entry("v2.1.0+build")),
            feed(&entry("v9.0.0")).replace("AatroxChen77", "other"),
            feed(&entry("v9.0.0")).replace("</feed>", ""),
            format!("<!DOCTYPE feed>{}", feed(&entry("v9.0.0"))),
        ] {
            assert!(preview(bad.as_bytes(), &current).is_err());
        }
    }
    #[test]
    fn cached_confirmation_expires_and_is_bound_to_the_observed_version() {
        let at = Instant::now();
        let v = "2.0.0-beta.8";
        let state = Discovery {
            last: Some((at, Some(v.into()))),
            ..Default::default()
        };
        assert!(state.recent(at, None).is_some());
        assert!(state.recent(at + Duration::from_secs(10), None).is_none());
        assert_eq!(
            state.recent(at + Duration::from_secs(299), Some(v)),
            Some(Some(v.into()))
        );
        assert!(state
            .recent(at + Duration::from_secs(300), Some(v))
            .is_none());
        assert!(state.recent(at, Some("9.0.0")).is_none());
    }

    #[test]
    fn cooldown_honors_reset_and_retry_after_without_overflow() {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-reset", "300".parse().unwrap());
        headers.insert("retry-after", "90".parse().unwrap());
        assert_eq!(delay(&headers, 100), Duration::from_secs(200));
        assert_eq!(delay(&headers, 301), Duration::from_secs(90));
        headers.insert("retry-after", "not a time".parse().unwrap());
        assert_eq!(delay(&headers, 301), Duration::from_secs(60));
    }

    #[tokio::test]
    async fn plain_denial_and_truncated_metadata_are_not_quota_errors() {
        let denied = serve("403 Forbidden", "", "denied");
        let html = serve("200 OK", "", "<html>");
        let mut state = Discovery::default();
        assert_eq!(
            state
                .lookup(&local(), &"2.0.0-beta.7".parse().unwrap(), [&denied, &html])
                .await,
            Err(ERROR.into())
        );
        assert_eq!(state.blocked, [None, None]);
    }

    fn serve(status: &str, headers: &str, body: &str) -> String {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        let reply = format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        );
        std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut buf = [0; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(reply.as_bytes());
        });
        url
    }
    fn local() -> Client {
        Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }
    fn assets(statuses: Vec<u16>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for status in statuses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0; 2048];
                let n = stream.read(&mut buf).unwrap();
                assert!(buf[..n].starts_with(b"HEAD /download/v"));
                write!(stream,"HTTP/1.1 {status} Status\r\nContent-Length: 0\r\nConnection: close\r\nLocation: https://release-assets.githubusercontent.com/example\r\n\r\n").unwrap();
            }
        });
        url
    }
    #[tokio::test]
    async fn skip_bare_tags_and_partial_uploads() {
        let candidates = vec![Version::new(3, 0, 0), Version::new(2, 0, 0)];
        for statuses in [vec![404, 302, 302], vec![302, 404, 302, 302]] {
            assert_eq!(
                published(&local(), candidates.clone(), &assets(statuses)).await,
                Ok(Some("2.0.0".into()))
            );
        }
        assert_eq!(
            published(&local(), candidates.clone(), &assets(vec![404, 404])).await,
            Ok(None)
        );
        assert!(published(&local(), candidates, &assets(vec![503]))
            .await
            .is_err());
    }
    #[tokio::test]
    async fn rate_limited_rest_does_not_block_preview_or_retry_rest() {
        for status in ["403 Forbidden", "429 Too Many Requests"] {
            let mut state = Discovery::default();
            let current = Version::parse("2.0.0-beta.7").unwrap();
            let bad = serve("200 OK", "", "<html>not a feed</html>");
            let api = serve(status, "Retry-After: 150\r\n", "");
            assert_eq!(
                state.lookup(&local(), &current, [&bad, &api]).await,
                Err(LIMITED.into())
            );
            assert!(state.blocked[1].unwrap() > Instant::now() + Duration::from_secs(140));
            let ok = serve("200 OK", "", &feed(&entry("v2.0.0-beta.8")));
            assert_eq!(
                state
                    .lookup_with_assets(&local(), &current, [&ok, &api], &assets(vec![302, 302]))
                    .await,
                Ok(Some("2.0.0-beta.8".into()))
            );
        }
    }
    #[tokio::test]
    async fn rest_recovers_from_bad_atom_and_honors_stable_channel() {
        for (current, want) in [("2.0.0-beta.6", Some("2.0.0-beta.8")), ("1.0.0", None)] {
            let web = serve("503 Unavailable", "", "");
            let api = serve(
                "200 OK",
                "",
                r#"[{"draft":false,"prerelease":true,"tag_name":"v2.0.0-beta.8"}]"#,
            );
            assert_eq!(
                Discovery::default()
                    .lookup(&local(), &current.parse().unwrap(), [&web, &api])
                    .await
                    .unwrap()
                    .as_deref(),
                want
            );
        }
    }
    #[tokio::test]
    #[ignore = "read-only public preview lookup without REST or credentials"]
    async fn live_anonymous_atom() {
        let mut state = Discovery::default();
        state.blocked[1] = Some(Instant::now() + Duration::from_secs(60));
        let version = state
            .lookup(
                &client().unwrap(),
                &"2.0.0-beta.7".parse().unwrap(),
                [ATOM, API],
            )
            .await
            .unwrap()
            .unwrap();
        eprintln!("Public feed from beta.7 selected {version}");
        assert!(Version::parse(&version).unwrap() >= "2.0.0-beta.8".parse().unwrap());
    }

    #[test]
    fn beta_does_not_downgrade_or_leak_to_stable() {
        let releases = json!([{"tag_name":"v2.0.0-beta.1","prerelease":true,"draft":false},{"tag_name":"v2.0.0-alpha.11","prerelease":true,"draft":false}]);
        for (version, expected) in [
            ("2.0.0-alpha.9", Some("2.0.0-beta.1")),
            ("2.0.0-beta.1", None),
            ("1.0.0", None),
        ] {
            assert_eq!(
                newer(&releases, &version.parse().unwrap())
                    .unwrap()
                    .as_deref(),
                expected
            );
        }
    }
    #[test]
    fn release_channels_and_semantic_order() {
        let items = json!([
          {"tag_name":"v2.0.0-alpha.10","draft":false,"prerelease":true},
          {"tag_name":"v2.0.0-alpha.9","draft":false,"prerelease":true},
          {"tag_name":"v9.0.0","draft":true,"prerelease":false},
          {"tag_name":"v20.0.0/other","draft":false,"prerelease":false},
          {"tag_name":"v1.2.0","draft":false,"prerelease":false}
        ]);
        for (current, expected) in [
            ("2.0.0-alpha.3", Some("2.0.0-alpha.10")),
            ("1.0.0", Some("1.2.0")),
            ("1.2.0", None),
        ] {
            assert_eq!(
                newer(&items, &current.parse().unwrap()).unwrap().as_deref(),
                expected
            );
        }
        assert!(newer(&json!({}), &Version::new(1, 0, 0)).is_err());
    }
}
