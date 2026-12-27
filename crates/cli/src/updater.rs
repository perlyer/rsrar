//! Shared release & auto-update checker (`latest.json` + GitHub Releases API) for CLI and GUI.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::time::Duration;

use rsrar_core::CoreError;
use rsrar_os_integration::is_distro_packaged;
use serde::{Deserialize, Serialize};

/// Canonical GitHub `owner/repo` slug.
pub const DEFAULT_GITHUB_REPO: &str = "perlyer/rsrar";
/// Canonical GitHub repository URL.
pub const DEFAULT_GITHUB_URL: &str = "https://github.com/perlyer/rsrar";
/// Default Tauri v2 static updater manifest URL for stable releases.
pub const DEFAULT_STABLE_MANIFEST_URL: &str =
    "https://github.com/perlyer/rsrar/releases/latest/download/latest.json";

/// Structured result of checking for a newer `rsrar` release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseUpdateReport {
    /// `"up_to_date"`, `"available"`, `"managed_by_distro"`, or `"error"`.
    pub status: String,
    pub current_version: String,
    pub latest_version: String,
    pub channel: String,
    pub download_url: Option<String>,
    pub signature: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct StaticManifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    pub_date: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    platforms: HashMap<String, ManifestPlatform>,
}

#[derive(Debug, Deserialize)]
struct ManifestPlatform {
    url: String,
    signature: String,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseItem {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
}

/// Returns the current Tauri updater platform key (e.g. `"darwin-aarch64"`, `"linux-x86_64"`).
#[must_use]
pub fn current_updater_target() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let arch = std::env::consts::ARCH;
    format!("{os}-{arch}")
}

/// Strips a leading `v` or `V` prefix from a version tag.
#[must_use]
pub fn normalize_version_tag(raw: &str) -> &str {
    raw.trim()
        .strip_prefix('v')
        .or_else(|| raw.trim().strip_prefix('V'))
        .unwrap_or_else(|| raw.trim())
}

fn parse_semver_parts(raw: &str) -> Option<([u64; 3], Option<&str>)> {
    let clean = normalize_version_tag(raw);
    let without_build = clean.split('+').next().unwrap_or(clean);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    let mut nums = [0u64; 3];
    let mut count = 0usize;
    for seg in core.split('.') {
        let slot = nums.get_mut(count)?;
        *slot = seg.parse::<u64>().ok()?;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    Some((nums, pre))
}

/// Compares two semantic version strings (`"0.1.0"` < `"0.2.0-beta.1"` < `"0.2.0"`).
#[must_use]
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let (Some((na, pa)), Some((nb, pb))) = (parse_semver_parts(a), parse_semver_parts(b)) else {
        return normalize_version_tag(a).cmp(normalize_version_tag(b));
    };
    match na.cmp(&nb) {
        Ordering::Equal => match (pa, pb) {
            (None, None) => Ordering::Equal,
            // Stable release is newer than a pre-release of the same X.Y.Z
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(x), Some(y)) => compare_prerelease(x, y),
        },
        ord => ord,
    }
}

/// Compares SemVer 2.0.0 dot-separated prerelease identifiers (`beta.2 < beta.10`).
fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut ia = a.split('.');
    let mut ib = b.split('.');
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(sa), Some(sb)) => {
                let ord = match (sa.parse::<u64>(), sb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na.cmp(&nb),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => sa.cmp(sb),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Returns `true` if `candidate` is strictly newer than `current`.
#[must_use]
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    compare_versions(current, candidate) == Ordering::Less
}

/// Checks for updates using an explicit/env manifest endpoint or GitHub Releases.
///
/// Honors `RSRAR_PACKAGED_BY_DISTRO=1` (ADR 0006) and `RSRAR_UPDATER_ENDPOINT`.
pub fn check_for_updates(
    current_version: &str,
    channel: &str,
    endpoint_override: Option<&str>,
) -> Result<ReleaseUpdateReport, CoreError> {
    let current = normalize_version_tag(current_version).to_owned();
    let norm_channel = if channel == "beta" { "beta" } else { "stable" };

    if is_distro_packaged() {
        return Ok(ReleaseUpdateReport {
            status: "managed_by_distro".to_owned(),
            current_version: current.clone(),
            latest_version: current,
            channel: norm_channel.to_owned(),
            download_url: None,
            signature: None,
            notes: None,
            pub_date: None,
            message:
                "Updates are managed by your system package manager (RSRAR_PACKAGED_BY_DISTRO=1)"
                    .to_owned(),
        });
    }

    let env_ep = std::env::var("RSRAR_UPDATER_ENDPOINT")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let custom_ep = endpoint_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(env_ep.as_deref());

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(format!("rsrar/{current}"))
        .build()
        .map_err(|e| CoreError::Network(format!("HTTP client init failed: {e}")))?;

    if let Some(ep) = custom_ep {
        return fetch_manifest_report(&client, ep, &current, norm_channel);
    }

    if norm_channel == "stable"
        && let Ok(report) =
            fetch_manifest_report(&client, DEFAULT_STABLE_MANIFEST_URL, &current, norm_channel)
    {
        return Ok(report);
    }

    fetch_github_releases_report(&client, DEFAULT_GITHUB_REPO, &current, norm_channel)
}

fn fetch_manifest_report(
    client: &reqwest::blocking::Client,
    url: &str,
    current: &str,
    channel: &str,
) -> Result<ReleaseUpdateReport, CoreError> {
    let resp = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .map_err(|e| CoreError::Network(format!("manifest request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(CoreError::Network(format!(
            "manifest endpoint returned HTTP {}",
            resp.status()
        )));
    }
    let raw_body = resp
        .text()
        .map_err(|e| CoreError::Network(format!("manifest read failed: {e}")))?;
    let manifest: StaticManifest = serde_json::from_str(&raw_body)
        .map_err(|e| CoreError::CorruptData(format!("invalid updater manifest JSON: {e}")))?;

    let latest = normalize_version_tag(&manifest.version).to_owned();
    let target = current_updater_target();
    let plat = manifest.platforms.get(&target);
    let download_url = plat.map(|p| p.url.clone()).or(manifest.url);
    let signature = plat.map(|p| p.signature.clone()).or(manifest.signature);

    if is_newer_version(current, &latest) {
        Ok(ReleaseUpdateReport {
            status: "available".to_owned(),
            current_version: current.to_owned(),
            latest_version: latest.clone(),
            channel: channel.to_owned(),
            download_url,
            signature,
            notes: manifest.notes,
            pub_date: manifest.pub_date,
            message: format!("Update v{latest} is available (current v{current})"),
        })
    } else {
        Ok(ReleaseUpdateReport {
            status: "up_to_date".to_owned(),
            current_version: current.to_owned(),
            latest_version: latest,
            channel: channel.to_owned(),
            download_url,
            signature,
            notes: manifest.notes,
            pub_date: manifest.pub_date,
            message: format!("You are running the latest version v{current}"),
        })
    }
}

fn fetch_github_releases_report(
    client: &reqwest::blocking::Client,
    repo: &str,
    current: &str,
    channel: &str,
) -> Result<ReleaseUpdateReport, CoreError> {
    let api_url = format!("https://api.github.com/repos/{repo}/releases?per_page=10");
    let resp = client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| CoreError::Network(format!("GitHub Releases request failed: {e}")))?;

    if resp.status().as_u16() == 404 {
        return Ok(ReleaseUpdateReport {
            status: "up_to_date".to_owned(),
            current_version: current.to_owned(),
            latest_version: current.to_owned(),
            channel: channel.to_owned(),
            download_url: None,
            signature: None,
            notes: None,
            pub_date: None,
            message: format!("You are running the latest version v{current}"),
        });
    }
    if !resp.status().is_success() {
        return Err(CoreError::Network(format!(
            "GitHub API returned HTTP {}",
            resp.status()
        )));
    }

    let raw_body = resp
        .text()
        .map_err(|e| CoreError::Network(format!("GitHub API read failed: {e}")))?;
    let releases: Vec<GithubReleaseItem> = serde_json::from_str(&raw_body)
        .map_err(|e| CoreError::CorruptData(format!("invalid GitHub Releases JSON: {e}")))?;

    let chosen = releases
        .into_iter()
        .filter(|r| !r.draft && (channel == "beta" || !r.prerelease))
        .max_by(|a, b| compare_versions(&a.tag_name, &b.tag_name));

    let Some(rel) = chosen else {
        return Ok(ReleaseUpdateReport {
            status: "up_to_date".to_owned(),
            current_version: current.to_owned(),
            latest_version: current.to_owned(),
            channel: channel.to_owned(),
            download_url: None,
            signature: None,
            notes: None,
            pub_date: None,
            message: format!("You are running the latest version v{current}"),
        });
    };

    let latest = normalize_version_tag(&rel.tag_name).to_owned();
    if is_newer_version(current, &latest) {
        Ok(ReleaseUpdateReport {
            status: "available".to_owned(),
            current_version: current.to_owned(),
            latest_version: latest.clone(),
            channel: channel.to_owned(),
            download_url: rel.html_url,
            signature: None,
            notes: rel.body,
            pub_date: rel.published_at,
            message: format!("Update v{latest} is available (current v{current})"),
        })
    } else {
        Ok(ReleaseUpdateReport {
            status: "up_to_date".to_owned(),
            current_version: current.to_owned(),
            latest_version: latest,
            channel: channel.to_owned(),
            download_url: rel.html_url,
            signature: None,
            notes: rel.body,
            pub_date: rel.published_at,
            message: format!("You are running the latest version v{current}"),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    #[test]
    fn semver_comparison_handles_prereleases_and_v_prefix() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "0.2.0-beta.1"));
        assert!(is_newer_version("0.2.0-beta.1", "0.2.0"));
        assert!(is_newer_version("0.2.0-beta.2", "0.2.0-beta.10"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
    }

    #[test]
    fn check_for_updates_parses_static_latest_json_manifest() {
        let target = current_updater_target();
        let body = serde_json::json!({
            "version": "v0.2.0",
            "notes": "Security and UI polish",
            "pub_date": "2026-12-25T20:00:00Z",
            "platforms": {
                target.clone(): {
                    "signature": "dW50cnVzdGVkIGNvbW1lbnQ6IHRlc3Q=",
                    "url": "https://github.com/perlyer/rsrar/releases/download/v0.2.0/rsrar.app.tar.gz"
                }
            }
        })
        .to_string();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let body_clone = body.clone();
        let srv = thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut req = [0u8; 1024];
                    let _ = stream.read(&mut req);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body_clone.len(),
                        body_clone
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let endpoint = format!("http://{addr}/latest.json");
        let avail = check_for_updates("0.1.0", "stable", Some(&endpoint)).unwrap();
        assert_eq!(avail.status, "available");
        assert_eq!(avail.latest_version, "0.2.0");
        assert!(avail.download_url.unwrap().ends_with("rsrar.app.tar.gz"));
        assert!(avail.signature.is_some());

        let current = check_for_updates("0.2.0", "stable", Some(&endpoint)).unwrap();
        assert_eq!(current.status, "up_to_date");
        assert_eq!(current.latest_version, "0.2.0");

        let _ = srv.join();
    }
}
