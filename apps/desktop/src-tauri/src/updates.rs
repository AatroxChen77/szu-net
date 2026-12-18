//! User-initiated, read-only checks. Never execute release assets or accept remote URLs.
use semver::Version;
use serde_json::Value;
use std::time::Duration;

fn newer(releases: &Value, current: &Version) -> Result<Option<String>, String> {
    let entries = releases.as_array().ok_or("Invalid release list")?;
    Ok(entries
        .iter()
        .filter(|item| item["draft"] == false)
        .filter(|item| !current.pre.is_empty() || item["prerelease"] == false)
        .filter_map(|item| item["tag_name"].as_str())
        .filter_map(|tag| Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok())
        .filter(|v| !current.pre.is_empty() || v.pre.is_empty())
        .filter(|v| v.cmp_precedence(current).is_gt())
        .max()
        .map(|v| v.to_string()))
}

#[tauri::command]
pub async fn check_updates() -> Result<Option<String>, String> {
    const ERROR: &str = "Update check failed";
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("SZU-Network-Guardian")
        .build()
        .map_err(|_| ERROR)?;
    let mut response = client
        .get("https://api.github.com/repos/AatroxChen77/szu-net/releases?per_page=30")
        .send()
        .await
        .map_err(|_| ERROR)?;
    if !response.status().is_success() {
        return Err(ERROR.into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ERROR)? {
        if body.len() + chunk.len() > 2 * 1024 * 1024 {
            return Err(ERROR.into());
        }
        body.extend_from_slice(&chunk);
    }
    let releases = serde_json::from_slice(&body).map_err(|_| ERROR)?;
    newer(
        &releases,
        &Version::parse(env!("CARGO_PKG_VERSION")).map_err(|_| ERROR)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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
