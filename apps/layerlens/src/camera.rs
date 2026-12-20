//! The camera settings and the selected scene, kept in a file so that they stay for the next print and the next start.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::lens::LensScene;

/// What is kept. Of `scene` only the setting, camera, light and output are filled in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub png_metadata: Option<bool>,
    pub fast_preview: Option<bool>,
    pub scene: LensScene,
}

/// The kept settings and the file behind them.
#[derive(Debug, Default)]
pub struct Keeper {
    file: Option<PathBuf>,
    /// The user's last settings, or `None` before the first change.
    pub kept: Option<Kept>,
    /// The settings at the last look, to notice changes.
    seen: Kept,
    unsaved: bool,
    /// A `.lens` scene is open: its settings belong to it.
    pub paused: bool,
}

impl Keeper {
    /// Reads `file`; a missing or bad one counts as nothing kept yet.
    pub fn open(file: PathBuf) -> Keeper {
        let kept = read(&file).unwrap_or_else(|e| {
            log::warn!("{}: {e}. Starting with the default camera.", file.display());
            None
        });
        Keeper { file: Some(file), kept, ..Default::default() }
    }

    /// Takes `now` as given by the app, not changed by the user.
    pub fn start_from(&mut self, now: Kept) {
        self.seen = now;
    }

    /// Keeps `now` if the user changed something since the last call.
    pub fn note(&mut self, now: Kept) {
        if self.seen == now {
            return;
        }
        if !self.paused {
            self.kept = Some(now.clone());
            self.unsaved = true;
        }
        self.seen = now;
    }

    /// Writes the file if there is something new.
    pub fn save(&mut self) -> Result<(), String> {
        let (Some(file), Some(kept), true) = (&self.file, &self.kept, self.unsaved) else { return Ok(()) };
        self.unsaved = false;
        let text = toml::to_string_pretty(kept).map_err(|e| e.to_string())?;
        file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(file, text)).map_err(|e| e.to_string())
    }
}

fn read(file: &Path) -> Result<Option<Kept>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => toml::from_str(&text).map(Some).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
