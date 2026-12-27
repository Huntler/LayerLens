//! What GitHub says: the newest LayerLens release and the newest engine.

use std::sync::Arc;
use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// The engine this program was built with: a tag like `v0.1.0-rc.1`, or the name of a branch.
pub const ENGINE_REV: &str = include_str!("../../../../ENGINE_REV");
/// The longest answer of the API that is read.
const LIMIT: u64 = 4 * 1024 * 1024;
/// So long a connection may take to open.
const CONNECT: Duration = Duration::from_secs(10);
/// So long a whole question to GitHub may take.
const REQUEST: Duration = Duration::from_secs(15);
/// So long a download may take in all.
const DOWNLOAD: Duration = Duration::from_secs(30 * 60);
/// So long a download may bring nothing before it is given up.
const STALL: Duration = Duration::from_secs(30);

/// Where the updates come from. The real app only ever uses [`Source::github`]; other places are for the tests.
#[derive(Clone, Debug)]
pub struct Source {
    /// The start of the API, without a slash at the end.
    api: String,
    /// The start of the raw files.
    raw: String,
    /// What the address of every package must begin with.
    downloads: String,
    https_only: bool,
}

/// A file of a release.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Asset {
    pub name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
    pub size: u64,
    /// `sha256:…`, when GitHub knows it.
    #[serde(default)]
    pub digest: Option<String>,
}

/// A release of LayerLens that is newer than this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    pub notes: String,
    /// Its page, for the browser.
    pub page: String,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct RawTag {
    name: String,
}

/// What is known about the engine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Engine {
    /// The highest version the engine has a tag for.
    pub newest: Option<Version>,
    /// What the `ENGINE_REV` of the new release says.
    pub in_release: Option<String>,
    /// The engine could not be asked.
    pub failed: bool,
}

/// The version behind a tag like `v0.1.0-rc.2`.
pub fn version_of(tag: &str) -> Option<Version> {
    Version::parse(tag.trim().strip_prefix('v')?).ok()
}

/// Whether `candidate` may be offered to someone who has `running`: a stable version only gets stable ones.
fn counts(candidate: &Version, running: Option<&Version>) -> bool {
    candidate.pre.is_empty() || running.is_none_or(|r| !r.pre.is_empty())
}

/// The highest of `items` by the precedence of their versions, among those that count for `running`.
fn highest<T>(items: impl IntoIterator<Item = (Version, T)>, running: Option<&Version>) -> Option<(Version, T)> {
    items.into_iter().filter(|(v, _)| counts(v, running)).max_by(|a, b| a.0.cmp_precedence(&b.0))
}

/// Whether `a` is newer than `b`.
pub fn newer(a: &Version, b: &Version) -> bool {
    a.cmp_precedence(b).is_gt()
}

impl Source {
    pub fn github() -> Source {
        Source {
            api: "https://api.github.com".into(),
            raw: "https://raw.githubusercontent.com".into(),
            downloads: "https://github.com/Huntler/LayerLens/releases/download/".into(),
            https_only: true,
        }
    }

    /// A server of a test, on this computer.
    #[cfg(test)]
    pub fn test(base: &str) -> Source {
        Source { api: base.into(), raw: format!("{base}/raw"), downloads: format!("{base}/download/"), https_only: false }
    }

    /// The page with all releases, for the browser.
    pub fn releases_page() -> &'static str {
        "https://github.com/Huntler/LayerLens/releases"
    }

    /// An agent that says who it is, and nothing about the user or the computer.
    fn agent(&self, total: Duration, stall: Option<Duration>) -> ureq::Agent {
        // rustls calls `ring` deprecated for its lack of post-quantum keys. GitHub does not ask for them, and the
        // other provider needs more tools to build on Windows.
        #[expect(deprecated)]
        let ring = Arc::new(rustls::crypto::ring::default_provider());
        let tls = ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(ring).build();
        ureq::Agent::config_builder()
            .user_agent(concat!("LayerLens/", env!("CARGO_PKG_VERSION")))
            .tls_config(tls)
            .https_only(self.https_only)
            .timeout_connect(Some(CONNECT))
            .timeout_global(Some(total))
            .timeout_per_read(stall)
            .build()
            .new_agent()
    }

    /// The agent for the packages: no short end, but a stalled connection ends.
    pub fn downloader(&self) -> ureq::Agent {
        self.agent(DOWNLOAD, Some(STALL))
    }

    /// Refuses an address that is not one of our releases.
    pub fn check_address(&self, url: &str) -> Result<(), String> {
        if url.starts_with(&self.downloads) && !url.contains("..") {
            return Ok(());
        }
        Err(format!("The download address {url} is not one of LayerLens's releases"))
    }

    fn text(&self, url: &str) -> Result<String, String> {
        let agent = self.agent(REQUEST, None);
        let response = agent.get(url).header("Accept", "application/vnd.github+json").call().map_err(said)?;
        let mut body = response.into_body();
        body.with_config().limit(LIMIT).read_to_string().map_err(said)
    }

    fn json<T: DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        serde_json::from_str(&self.text(url)?).map_err(|e| format!("GitHub's answer can't be read: {e}"))
    }

    /// The newest release after `running`, if there is one.
    pub fn newer_release(&self, running: &Version) -> Result<Option<Release>, String> {
        let list: Vec<RawRelease> = self.json(&format!("{}/repos/Huntler/LayerLens/releases?per_page=30", self.api))?;
        let tagged = list.into_iter().filter(|r| !r.draft).filter_map(|r| Some((version_of(&r.tag_name)?, r)));
        let found = highest(tagged, Some(running)).filter(|(v, _)| newer(v, running));
        Ok(found.map(|(version, r)| {
            let page = if r.html_url.starts_with("https://github.com/") { r.html_url } else { Source::releases_page().into() };
            Release { version, tag: r.tag_name, notes: r.body.unwrap_or_default(), page, assets: r.assets }
        }))
    }

    /// The engine's newest tag, and the engine of the release `tag`. Nothing here is an error: what is not known
    /// stays unknown.
    pub fn engine(&self, current: &str, tag: Option<&str>) -> Engine {
        let tags: Result<Vec<RawTag>, String> = self.json(&format!("{}/repos/Huntler/layerlens-engine/tags?per_page=100", self.api));
        let failed = tags.is_err();
        let versions = tags.unwrap_or_else(|e| {
            log::warn!("Couldn't ask for the engine: {e}.");
            Vec::new()
        });
        let current = version_of(current);
        let newest = highest(versions.into_iter().filter_map(|t| Some((version_of(&t.name)?, ()))), current.as_ref()).map(|v| v.0);
        let in_release = tag.and_then(|tag| {
            let text = self.text(&format!("{}/Huntler/LayerLens/{tag}/ENGINE_REV", self.raw));
            text.inspect_err(|e| log::warn!("Couldn't read the engine of {tag}: {e}.")).ok().map(|t| t.trim().to_string())
        });
        Engine { newest, in_release: in_release.filter(|t| !t.is_empty() && t.len() < 100), failed }
    }
}

/// What went wrong with a request, in plain words.
pub fn said(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(403 | 429) => "GitHub takes only so many questions in an hour. Try again later".into(),
        ureq::Error::StatusCode(code) => format!("GitHub answered with error {code}"),
        other => format!("No connection to GitHub ({other})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::testing::{Server, release_json};

    fn v(text: &str) -> Version {
        Version::parse(text).expect("a version")
    }

    fn found(list: &[String], running: &str) -> Option<String> {
        let server = Server::start(vec![("/repos/Huntler/LayerLens/releases", format!("[{}]", list.join(",")).into_bytes())]);
        let release = Source::test(&server.base).newer_release(&v(running)).expect("an answer");
        release.map(|r| r.version.to_string())
    }

    #[test]
    fn the_highest_newer_version_is_chosen() {
        let list = [
            release_json("v0.1.0-rc.9", false),
            release_json("v0.1.0-rc.10", false),
            release_json("v0.1.0-rc.2", false),
            release_json("v9.0.0", true),
            release_json("nightly", false),
            release_json("0.5.0", false),
        ];
        assert_eq!(found(&list, "0.1.0-rc.2"), Some("0.1.0-rc.10".into()), "rc.10 is after rc.9; drafts and junk do not count");
        assert_eq!(found(&list, "0.1.0-rc.10"), None, "the same version");
        assert_eq!(found(&list, "0.2.0"), None, "older than this");
        assert_eq!(found(&[], "0.1.0"), None);
    }

    #[test]
    fn a_stable_version_gets_only_stable_ones() {
        let list = [release_json("v0.2.0-rc.1", false), release_json("v0.1.1", false)];
        assert_eq!(found(&list, "0.1.0"), Some("0.1.1".into()));
        assert_eq!(found(&list, "0.1.0-rc.1"), Some("0.2.0-rc.1".into()));
        assert_eq!(found(&[release_json("v0.1.0", false)], "0.1.0-rc.3"), Some("0.1.0".into()), "the final one after its candidates");
    }

    #[test]
    fn an_error_of_github_is_said() {
        let server = Server::start(Vec::new());
        let error = Source::test(&server.base).newer_release(&v("0.1.0")).expect_err("404");
        assert_eq!(error, "GitHub answered with error 404");
    }

    #[test]
    fn the_engine_is_asked_for_its_tags_and_for_the_release() {
        let tags = br#"[{"name":"v0.1.0-rc.1"},{"name":"v0.1.0-rc.3"},{"name":"old"},{"name":"v0.1.0-rc.2"}]"#;
        let server = Server::start(vec![
            ("/repos/Huntler/layerlens-engine/tags", tags.to_vec()),
            ("/raw/Huntler/LayerLens/v0.1.0-rc.3/ENGINE_REV", b"v0.1.0-rc.2\n".to_vec()),
        ]);
        let source = Source::test(&server.base);
        let engine = source.engine("v0.1.0-rc.1", Some("v0.1.0-rc.3"));
        assert_eq!(engine, Engine { newest: Some(v("0.1.0-rc.3")), in_release: Some("v0.1.0-rc.2".into()), failed: false });
        // A branch instead of a version is no trouble.
        assert_eq!(source.engine("main", None).newest, Some(v("0.1.0-rc.3")));
        assert_eq!(source.engine("v0.1.0", None).newest, None, "a stable engine only counts stable ones");
        let nothing = Server::start(Vec::new());
        let engine = Source::test(&nothing.base).engine("v0.1.0-rc.1", Some("v0.1.0-rc.3"));
        assert_eq!(engine, Engine { failed: true, ..Engine::default() });
    }

    #[test]
    fn only_addresses_of_our_releases_are_taken() {
        let source = Source::github();
        let ok = "https://github.com/Huntler/LayerLens/releases/download/v1.0.0/SHA256SUMS";
        assert!(source.check_address(ok).is_ok());
        for bad in [
            "http://github.com/Huntler/LayerLens/releases/download/v1/a",
            "https://github.com/Someone/LayerLens/releases/download/v1/a",
            "https://github.com/Huntler/LayerLens/releases/download/../../../../evil/a",
            "https://example.com/a",
        ] {
            assert!(source.check_address(bad).is_err(), "{bad}");
        }
        assert!(source.https_only);
    }

    #[test]
    fn the_engine_of_this_build_is_the_one_of_the_file() {
        assert!(!ENGINE_REV.trim().is_empty());
    }
}
