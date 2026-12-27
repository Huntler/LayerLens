//! The settings that stay between starts: the size of the texts, how finely prints are built, the last files and
//! the tutorials that were seen. They are kept in a small TOML file, like the camera settings.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use layerlens_voxel::Resolution;
use serde::{Deserialize, Serialize};

/// How many files the list of recent ones keeps.
const RECENT: usize = 8;
/// The seconds of a day.
const DAY: u64 = 86_400;
/// The seconds of a month, rough; enough for words.
const MONTH: u64 = 30 * DAY;
/// The seconds of a year, rough; enough for words.
const YEAR: u64 = 365 * DAY;
/// A time as seconds since 1970.
type Stamp = u64;

/// How far the calibration wizard is: the page it is on, and the level chosen at each step, by step id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub page: usize,
    pub chosen: BTreeMap<String, usize>,
}

/// What the app remembers of the user and of the printer. A file that keeps less reads the rest as these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Every setting is shown, not only the usual ones.
    pub advanced: bool,
    /// The size of the texts and controls; 1 is normal.
    pub ui_scale: f32,
    /// The tutorials show up by themselves.
    pub tips: bool,
    /// The welcome question was answered.
    pub welcomed: bool,
    /// The tutorials that were read or thrown away, by id.
    pub seen: BTreeSet<String>,
    /// How finely prints are built: "draft", "standard", "hero" or a size in mm like "0.15".
    pub detail: String,
    /// How many samples the picture takes while you work: 16 is quick, 64 balanced, 256 the best.
    pub preview_samples: u32,
    /// The last files, the newest first.
    pub recent: Vec<PathBuf>,
    /// When the printer was last calibrated, in seconds since 1970.
    pub calibrated: Option<Stamp>,
    /// LayerLens looks for a new version at the start.
    pub updates: bool,
    /// A version the user does not want to hear about at the start.
    pub skipped_update: Option<String>,
    /// A calibration that is not finished.
    pub calibration: Option<Progress>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            advanced: false,
            ui_scale: 1.0,
            tips: true,
            welcomed: false,
            seen: BTreeSet::new(),
            detail: "standard".to_string(),
            preview_samples: 256,
            recent: Vec::new(),
            calibrated: None,
            updates: true,
            skipped_update: None,
            calibration: None,
        }
    }
}

impl Prefs {
    /// Notes a file that was opened: first in the list, only once, and not more than [`RECENT`] of them.
    pub fn opened(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(RECENT);
    }

    /// Drops a file from the list; one that is not in it is no trouble.
    pub fn forget(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
    }

    /// How finely prints are built. A text that names nothing gives the standard one.
    pub fn resolution(&self) -> Resolution {
        resolution_of(&self.detail)
    }

    /// Writes the resolution back into `detail`, so that the next start has the same one.
    pub fn set_resolution(&mut self, r: Resolution) {
        self.detail = match r {
            Resolution::Draft => "draft".into(),
            Resolution::Standard => "standard".into(),
            Resolution::Hero => "hero".into(),
            Resolution::Custom(size) if size.is_finite() => size.clamp(0.05, 1.0).to_string(),
            // A size that is no number is no better than a nonsense text.
            Resolution::Custom(_) => "standard".into(),
        };
    }

    /// The size of the texts and controls, kept inside what still works.
    pub fn scale(&self) -> f32 {
        if self.ui_scale.is_finite() { self.ui_scale.clamp(0.75, 2.0) } else { 1.0 }
    }
}

/// The settings and the file they live in.
#[derive(Default)]
pub struct Store {
    file: Option<PathBuf>,
    pub prefs: Prefs,
    /// The settings at the last write, to notice a change.
    saved: Prefs,
    /// There was no file yet when it was opened.
    fresh: bool,
}

impl Store {
    /// Reads `file`. A missing file gives the defaults; a broken one is kept beside it first, and the defaults
    /// take its place.
    pub fn open(file: PathBuf) -> Store {
        let fresh = !file.exists();
        let prefs = match read(&file) {
            Ok(prefs) => prefs,
            Err(problem) => {
                log::warn!("{problem}. Starting with the default settings.");
                keep_a_copy(&file);
                Prefs::default()
            }
        };
        Store { file: Some(file), prefs: prefs.clone(), saved: prefs, fresh }
    }

    /// Takes over the FAST PREVIEW switch that `camera.toml` of an older version kept: on means 16 samples. Only
    /// the first time, while there is no settings file yet.
    pub fn adopt_fast_preview(&mut self, fast: Option<bool>) {
        if std::mem::take(&mut self.fresh) && fast == Some(true) {
            self.prefs.preview_samples = 16;
        }
    }

    /// Writes the file when the settings changed since the last write.
    ///
    /// A failure is not tried again until the settings change: the same try would only show the same error.
    pub fn save(&mut self) -> Result<(), String> {
        let Some(file) = self.file.clone() else { return Ok(()) };
        if self.prefs == self.saved {
            return Ok(());
        }
        let result = write(&file, &self.prefs);
        self.saved = self.prefs.clone();
        result
    }
}

/// The time now, in seconds since 1970. A clock that is set before 1970 counts as now.
pub fn now() -> Stamp {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default()
}

/// How long ago `then` was, in words. A time in the future counts as today.
pub fn ago(then: Stamp, now: Stamp) -> String {
    let past = now.saturating_sub(then);
    if past < DAY {
        return "today".into();
    }
    if past < 2 * DAY {
        return "yesterday".into();
    }
    let (count, span) = if past < MONTH {
        (past / DAY, "day")
    } else if past < YEAR {
        (past / MONTH, "month")
    } else {
        (past / YEAR, "year")
    };
    let many = if count == 1 { "" } else { "s" };
    format!("{count} {span}{many} ago")
}

/// The resolution behind a `detail` text: the presets, a size in mm, or the standard one when nothing makes sense.
fn resolution_of(text: &str) -> Resolution {
    match text.trim().to_ascii_lowercase().as_str() {
        "draft" => Resolution::Draft,
        "hero" => Resolution::Hero,
        "standard" => Resolution::Standard,
        _ => text
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|size| size.is_finite())
            .map_or(Resolution::Standard, |size| Resolution::Custom(size.clamp(0.05, 1.0))),
    }
}

/// The settings of `file`, or the defaults when there is no file yet.
fn read(file: &Path) -> Result<Prefs, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Prefs::default()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// Writes `prefs` to `file` through a temporary file beside it, so that a broken write cannot lose the old one.
fn write(file: &Path, prefs: &Prefs) -> Result<(), String> {
    let text = toml::to_string_pretty(prefs).map_err(|e| e.to_string())?;
    let temp = beside(file, "tmp");
    let done = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&temp, &text));
    done.and_then(|()| std::fs::rename(&temp, file)).map_err(|e| e.to_string())
}

/// Keeps a settings file that no longer parses, so nothing is lost when a new one is written over it.
fn keep_a_copy(file: &Path) {
    let bad = beside(file, "bad");
    if let Err(e) = std::fs::copy(file, &bad) {
        log::warn!("Couldn't keep {} as {}: {e}.", file.display(), bad.display());
    }
}

/// `file` in the same folder with `ending` behind its name.
fn beside(file: &Path, ending: &str) -> PathBuf {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "settings".to_string());
    file.with_file_name(format!("{name}.{ending}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test; the test takes it away again.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("layerlens-prefs-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder in the temp dir");
        dir
    }

    /// Every setting set to something else than its default.
    fn full(dir: &Path) -> Prefs {
        let seen = |id: &str| id.to_string();
        let chosen = |id: &str, level: usize| (id.to_string(), level);
        Prefs {
            advanced: true,
            ui_scale: 1.5,
            tips: false,
            welcomed: true,
            seen: BTreeSet::from([seen("tips"), seen("welcome")]),
            detail: "0.15".into(),
            preview_samples: 16,
            recent: vec![dir.join("one.gcode"), dir.join("two.gcode")],
            calibrated: Some(1_700_000_000),
            updates: false,
            skipped_update: Some("0.2.0".into()),
            calibration: Some(Progress { page: 3, chosen: BTreeMap::from([chosen("walls", 2), chosen("flow", 4)]) }),
        }
    }

    #[test]
    fn everything_survives_the_file() {
        let dir = folder("roundtrip");
        let file = dir.join("settings.toml");
        let prefs = full(&dir);
        let mut store = Store::open(file.clone());
        store.prefs = prefs.clone();
        store.save().expect("the folder is there");
        let text = std::fs::read_to_string(&file).expect("written");
        // The plain values come before the tables, so the file reads back.
        assert!(text.find("detail = ").is_some_and(|d| text.find("[calibration]").is_some_and(|c| d < c)), "{text}");
        let again = Store::open(file.clone());
        assert_eq!(again.prefs, prefs);
        assert_eq!(again.prefs.resolution(), Resolution::Custom(0.15));
        assert_eq!(again.prefs.scale(), 1.5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_keeps_less_reads_the_rest_as_the_defaults() {
        let dir = folder("half");
        let file = dir.join("settings.toml");
        std::fs::write(&file, "advanced = true\n").expect("written");
        let prefs = Prefs { advanced: true, ..Prefs::default() };
        assert_eq!(Store::open(file).prefs, prefs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_of_an_older_version_looks_for_updates() {
        let older = "advanced = false\nwelcomed = true\nrecent = []\n[calibration]\npage = 1\n";
        let prefs: Prefs = toml::from_str(older).expect("read");
        assert!(prefs.updates && prefs.welcomed);
        assert_eq!(prefs.skipped_update, None);
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let mut store = Store::open(PathBuf::from("/nonexistent/layerlens-prefs/settings.toml"));
        assert_eq!(store.prefs, Prefs::default());
        assert!(store.prefs.tips && !store.prefs.welcomed && store.prefs.ui_scale == 1.0);
        assert!(store.save().is_ok(), "there is nothing to write");
    }

    #[test]
    fn a_broken_file_is_kept_aside_and_the_defaults_take_its_place() {
        let dir = folder("broken");
        let file = dir.join("settings.toml");
        let broken = "advanced = true\nbroken = \n";
        std::fs::write(&file, broken).expect("written");
        let mut store = Store::open(file.clone());
        assert_eq!(store.prefs, Prefs::default());
        let kept = dir.join("settings.toml.bad");
        assert_eq!(std::fs::read_to_string(&kept).expect("kept aside"), broken);
        // The change goes into the file, and the copy of the broken one stays.
        store.prefs.tips = false;
        store.save().expect("written");
        assert!(!Store::open(file.clone()).prefs.tips);
        assert_eq!(std::fs::read_to_string(&kept).expect("still there"), broken);
        assert!(!dir.join("settings.toml.tmp").exists(), "the temporary file was renamed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_old_fast_preview_is_taken_over_once() {
        let dir = folder("fast");
        let file = dir.join("settings.toml");
        let mut store = Store::open(file.clone());
        assert_eq!(store.prefs.preview_samples, 256);
        store.adopt_fast_preview(Some(true));
        assert_eq!(store.prefs.preview_samples, 16);
        store.save().expect("written");
        // The file is there now, so the old switch counts no more.
        let mut again = Store::open(file);
        again.prefs.preview_samples = 64;
        again.adopt_fast_preview(Some(true));
        assert_eq!(again.prefs.preview_samples, 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_recent_list_keeps_the_newest_first() {
        let path = |i: usize| PathBuf::from(format!("/tmp/layerlens-recent-{i}.gcode"));
        let mut prefs = Prefs::default();
        for i in 0..12 {
            prefs.opened(&path(i));
        }
        assert_eq!(prefs.recent, (4..12).rev().map(path).collect::<Vec<_>>(), "at most {RECENT}, newest first");
        prefs.opened(&path(3));
        assert_eq!(prefs.recent[0], path(3));
        assert_eq!(prefs.recent.iter().filter(|p| **p == path(3)).count(), 1, "no doubles");
        assert_eq!(prefs.recent.len(), RECENT);
        prefs.forget(&path(7));
        assert!(!prefs.recent.contains(&path(7)) && prefs.recent.len() == RECENT - 1);
        prefs.forget(&path(0));
        assert_eq!(prefs.recent.len(), RECENT - 1, "a file that is not in the list changes nothing");
    }

    #[test]
    fn ago_says_it_in_words() {
        let today = 1_700_000_000;
        let ago = |days: u64| super::ago(today - days * DAY, today);
        assert_eq!(ago(0), "today");
        assert_eq!(super::ago(today - 3600, today), "today");
        assert_eq!(super::ago(today + 60, today), "today", "a time in the future");
        assert_eq!(ago(1), "yesterday");
        assert_eq!(ago(2), "2 days ago");
        assert_eq!(ago(29), "29 days ago");
        assert_eq!(ago(30), "1 month ago");
        assert_eq!(ago(90), "3 months ago");
        assert_eq!(ago(364), "12 months ago");
        assert_eq!(ago(365), "1 year ago");
        assert_eq!(ago(730), "2 years ago");
        assert!(now() > today);
    }

    #[test]
    fn the_detail_names_the_resolution_both_ways() {
        let mut prefs = Prefs::default();
        assert_eq!(prefs.resolution(), Resolution::Standard);
        for (text, want) in [
            ("draft", Resolution::Draft),
            (" STANDARD ", Resolution::Standard),
            ("Hero", Resolution::Hero),
            ("0.15", Resolution::Custom(0.15)),
            ("3", Resolution::Custom(1.0)),
            ("0.001", Resolution::Custom(0.05)),
            ("nonsense", Resolution::Standard),
            ("nan", Resolution::Standard),
        ] {
            prefs.detail = text.into();
            assert_eq!(prefs.resolution(), want, "{text}");
        }
        for want in [Resolution::Draft, Resolution::Standard, Resolution::Hero, Resolution::Custom(0.2)] {
            prefs.set_resolution(want);
            assert_eq!(prefs.resolution(), want, "{}", prefs.detail);
        }
        prefs.set_resolution(Resolution::Custom(9.0));
        assert_eq!(prefs.resolution(), Resolution::Custom(1.0), "clamped");
        prefs.set_resolution(Resolution::Custom(f32::NAN));
        assert_eq!(prefs.resolution(), Resolution::Standard, "no size");
    }

    #[test]
    fn the_scale_stays_inside_what_works() {
        let scale = |ui_scale: f32| Prefs { ui_scale, ..Prefs::default() }.scale();
        assert_eq!(scale(1.0), 1.0);
        assert_eq!(scale(0.1), 0.75);
        assert_eq!(scale(9.0), 2.0);
        assert_eq!(scale(f32::NAN), 1.0);
        assert_eq!(scale(f32::INFINITY), 1.0);
    }
}
