//! Downloading a package of a release, and making sure it is the one that was published.

use std::io::{Read, Write};
use std::path::Path;

use layerlens_gcode::{Cancel, Progress};
use sha2::{Digest, Sha256};
use tempfile::TempPath;

use super::check::{Asset, Release, Source, said};

/// The name of the file with the checksums of a release.
pub const SUMS: &str = "SHA256SUMS";
/// The longest list of checksums that is read.
const SUMS_LIMIT: u64 = 64 * 1024;
/// No package is as large as this.
const PACKAGE_LIMIT: u64 = 1 << 30;
/// The stage while the package comes in; the dialog can only cancel then and before.
pub const DOWNLOADING: &str = "DOWNLOADING";

/// The sum of `name` in a list as `sha256sum` writes it: `sum  name`, or `sum *name` for binary files.
pub fn sum_of(list: &str, name: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (sum, rest) = line.split_once(' ')?;
        let rest = rest.strip_prefix([' ', '*']).unwrap_or(rest);
        (rest.trim_end() == name && sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit())).then(|| sum.to_ascii_lowercase())
    })
}

/// The asset of the release with this name.
pub fn asset<'a>(release: &'a Release, name: &str) -> Option<&'a Asset> {
    release.assets.iter().find(|a| a.name == name)
}

/// The sums the package `name` must have, from the list of the release and from GitHub's own when it says one.
fn expected(source: &Source, release: &Release, package: &Asset) -> Result<Vec<String>, String> {
    let sums = asset(release, SUMS).ok_or("The release has no list of checksums")?;
    source.check_address(&sums.url)?;
    let mut body = source.downloader().get(&sums.url).call().map_err(said)?.into_body();
    let list = body.with_config().limit(SUMS_LIMIT).read_to_string().map_err(said)?;
    let sum = sum_of(&list, &package.name).ok_or_else(|| format!("The release has no checksum for {}", package.name))?;
    let github = package.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).map(str::to_ascii_lowercase);
    Ok([Some(sum), github].into_iter().flatten().collect())
}

/// Downloads `name` of `release` into a new file in `dir` and checks its size and checksum. Anything that goes
/// wrong takes the file away again. The file goes away with the returned path.
pub fn download(source: &Source, release: &Release, name: &str, dir: &Path, progress: &dyn Progress, cancel: &Cancel) -> Result<TempPath, String> {
    let package = asset(release, name).ok_or_else(|| format!("The release has no {name}"))?;
    source.check_address(&package.url)?;
    if package.size == 0 || package.size > PACKAGE_LIMIT {
        return Err(format!("The size of {name} makes no sense"));
    }
    progress.report(DOWNLOADING, 0.0);
    let sums = expected(source, release, package)?;
    // The ending stays: Windows only runs a setup that is called `.exe`.
    let ending = name.rsplit_once('.').map_or(String::new(), |(_, e)| format!(".{e}"));
    let mut file = tempfile::Builder::new()
        .prefix(".layerlens-update-")
        .suffix(&ending)
        .tempfile_in(dir)
        .map_err(|e| format!("Couldn't write to {}: {e}", dir.display()))?;
    let body = source.downloader().get(&package.url).call().map_err(said)?.into_body();
    let sum = copy(body.into_reader(), file.as_file_mut(), package.size, progress, cancel)?;
    progress.report("CHECKING", 1.0);
    if sums.iter().any(|s| *s != sum) {
        return Err(format!("The checksum of {name} is wrong, so it was thrown away"));
    }
    file.as_file().sync_all().map_err(|e| format!("Couldn't write the download: {e}"))?;
    Ok(file.into_temp_path())
}

/// Streams exactly `size` bytes into `file` and gives their SHA-256.
fn copy(mut from: impl Read, file: &mut impl Write, size: u64, progress: &dyn Progress, cancel: &Cancel) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        let n = from.read(&mut buffer).map_err(|e| format!("The download broke off ({e})"))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > size {
            return Err("The download is larger than announced".into());
        }
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n]).map_err(|e| format!("Couldn't write the download: {e}"))?;
        progress.report(DOWNLOADING, done as f32 / size as f32);
    }
    if done != size {
        return Err(format!("The download broke off after {done} of {size} bytes"));
    }
    Ok(hex(&hash.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of `bytes`, for the tests.
#[cfg(test)]
pub fn sum(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::testing::Server;

    struct Quiet;

    impl Progress for Quiet {
        fn report(&self, _: &str, _: f32) {}
    }

    const NAME: &str = "LayerLens-1.0.0-x86_64.AppImage";

    /// A release with one package of `body`, and the server that has it.
    fn served(body: &[u8], list: String, size: u64, digest: Option<String>) -> (Server, Release) {
        let body = body.to_vec();
        let server = Server::serving(|_| vec![("/download/p".into(), body), ("/download/s".into(), list.into_bytes())]);
        let one = |name: &str, path: &str, size, digest| Asset { name: name.into(), url: format!("{}{path}", server.base), size, digest };
        let assets = vec![one(NAME, "/download/p", size, digest), one(SUMS, "/download/s", 100, None)];
        let release = Release { version: "1.0.0".parse().expect("version"), tag: "v1.0.0".into(), notes: String::new(), page: String::new(), assets };
        (server, release)
    }

    fn try_it(body: &[u8], list: String, size: u64, digest: Option<String>, cancelled: bool) -> (Result<(), String>, usize) {
        let (server, release) = served(body, list, size, digest);
        let dir = tempfile::tempdir().expect("a folder");
        let cancel = Cancel::new();
        if cancelled {
            cancel.cancel();
        }
        let got = download(&Source::test(&server.base), &release, NAME, dir.path(), &Quiet, &cancel);
        let result = got.map(|p| assert_eq!(std::fs::read(&p).expect("there"), body));
        let left = std::fs::read_dir(dir.path()).expect("listed").count();
        (result, left)
    }

    #[test]
    fn a_good_package_is_kept_while_it_is_used() {
        let body = b"the new program".to_vec();
        let list = format!("{}  other\n{} *{NAME}\n", sum(b"x"), sum(&body));
        let digest = Some(format!("sha256:{}", sum(&body)));
        let (result, left) = try_it(&body, list, body.len() as u64, digest, false);
        assert_eq!((result, left), (Ok(()), 0), "the file goes away with its path");
    }

    #[test]
    fn a_wrong_package_leaves_nothing_behind() {
        let body = b"the new program".to_vec();
        let size = body.len() as u64;
        let good = format!("{}  {NAME}\n", sum(&body));
        let bad = format!("{}  {NAME}\n", sum(b"another"));
        for (list, size, digest, cancelled, why) in [
            (bad.clone(), size, None, false, "checksum"),
            (good.clone(), size, Some(format!("sha256:{}", sum(b"another"))), false, "checksum"),
            (String::new(), size, None, false, "no checksum for"),
            (good.clone(), size - 1, None, false, "larger than announced"),
            (good.clone(), size + 1, None, false, "broke off"),
            (good.clone(), size, None, true, "cancelled"),
        ] {
            let (result, left) = try_it(&body, list, size, digest, cancelled);
            let error = result.expect_err(why);
            assert!(error.contains(why), "{error}");
            assert_eq!(left, 0, "{why}");
        }
    }

    #[test]
    fn a_release_without_sums_or_from_elsewhere_is_refused() {
        let (server, mut release) = served(b"x", String::new(), 1, None);
        let source = Source::test(&server.base);
        let dir = tempfile::tempdir().expect("a folder");
        let try_it = |release: &Release| download(&source, release, NAME, dir.path(), &Quiet, &Cancel::new()).map(|_| ());
        let mut elsewhere = release.clone();
        elsewhere.assets[0].url = "https://example.com/p".into();
        assert!(try_it(&elsewhere).expect_err("refused").contains("not one of"));
        release.assets.pop();
        assert!(try_it(&release).expect_err("refused").contains("no list of checksums"));
        assert_eq!(std::fs::read_dir(dir.path()).expect("listed").count(), 0);
    }

    #[test]
    fn the_list_of_sums_is_read_in_both_forms() {
        let a = sum(b"a");
        let list = format!("{a}  one.zip\r\n{} *two.zip\nshort  three\n", a.to_uppercase());
        assert_eq!(sum_of(&list, "one.zip"), Some(a.clone()));
        assert_eq!(sum_of(&list, "two.zip"), Some(a));
        assert_eq!(sum_of(&list, "three"), None);
        assert_eq!(sum_of(&list, "zip"), None, "the name as a whole");
    }
}
