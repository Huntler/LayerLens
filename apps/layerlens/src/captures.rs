//! What the SCENES page changes, kept in `scenes.toml` in the config folder: the values of the built-in scenes and the
//! imported captures (Gaussian splats, point clouds or textured meshes). The active capture is the CUSTOM scene; its file is copied to `splats/` beside it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use layerlens_render::settings::Manifest;
use layerlens_render::{Catalog, Splats};
use serde::{Deserialize, Serialize};

/// The id of the scene that shows the active capture.
pub const CUSTOM: &str = "custom";

type V3 = [f32; 3];

/// How a value is shown and changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A linear colour.
    Color,
    /// Lowest and highest value, step; all numbers of the value are the same.
    Mm(f32, f32, f32),
    /// A multiple of the scene's own value, up to this.
    Times(f32),
}

/// One value of a scene that can be changed.
pub struct Control {
    /// The scenes that have it.
    scenes: &'static [&'static str],
    /// Its name in the file.
    key: &'static str,
    /// Its name on the page.
    pub label: &'static str,
    /// How it is shown.
    pub kind: Kind,
    at: fn(&mut Manifest) -> &mut [f32],
}

/// `n` numbers of a row of `[params]` from column `from`.
fn param(m: &mut Manifest, row: usize, from: usize, n: usize) -> &mut [f32] {
    let rows = &mut m.params.values;
    rows.resize(rows.len().max(row + 1), Vec::new());
    let len = rows[row].len().max(from + n);
    rows[row].resize(len, 0.0);
    &mut rows[row][from..from + n]
}

const CONTROLS: &[Control] = &[
    Control { scenes: &["studio"], key: "desk", label: "DESK", kind: Kind::Color, at: |m| param(m, 0, 0, 3) },
    Control { scenes: &["studio"], key: "fade", label: "DESK FADES OVER", kind: Kind::Mm(50.0, 2000.0, 10.0), at: |m| param(m, 1, 0, 1) },
    Control { scenes: &["bed"], key: "width", label: "PLATE WIDTH", kind: Kind::Mm(80.0, 600.0, 1.0), at: |m| param(m, 0, 0, 1) },
    Control { scenes: &["bed"], key: "depth", label: "PLATE DEPTH", kind: Kind::Mm(80.0, 600.0, 1.0), at: |m| param(m, 0, 1, 1) },
    Control { scenes: &["bed"], key: "frame", label: "AROUND THE PLATE", kind: Kind::Color, at: |m| param(m, 1, 0, 3) },
    Control { scenes: &["studio", "bed", CUSTOM], key: "backdrop", label: "BACKDROP", kind: Kind::Color, at: |m| &mut m.colors.backdrop },
    Control { scenes: &["studio", "bed", CUSTOM], key: "key", label: "KEY LIGHT", kind: Kind::Times(4.0), at: |m| &mut m.light.key },
    Control {
        scenes: &["studio", "bed"],
        key: "light_distance",
        label: "LIGHT DISTANCE",
        kind: Kind::Mm(200.0, 3000.0, 10.0),
        at: |m| std::slice::from_mut(m.light.distance.get_or_insert(900.0)),
    },
    Control {
        scenes: &["studio", "bed"],
        key: "light_size",
        label: "LIGHT SIZE",
        kind: Kind::Mm(20.0, 1500.0, 10.0),
        at: |m| m.light.size.get_or_insert([500.0; 2]),
    },
];

impl Control {
    /// The value in `m`.
    pub fn get(&self, m: &Manifest) -> Vec<f32> {
        (self.at)(&mut m.clone()).to_vec()
    }

    /// Puts a value into `m`, if it fits; it comes from a file. `base` is the scene without changes.
    fn set(&self, m: &mut Manifest, base: &Manifest, value: &[f32]) {
        let to = (self.at)(m);
        if value.len() != to.len() || !value.iter().all(|v| v.is_finite()) {
            log::warn!("{}: {value:?} isn't a value for it", self.key);
            return;
        }
        for ((to, v), b) in to.iter_mut().zip(value).zip(self.get(base)) {
            *to = match self.kind {
                Kind::Color => v.clamp(0.0, 1.0),
                Kind::Mm(lo, hi, _) => v.clamp(lo, hi),
                Kind::Times(most) => v.clamp(0.0, most * b),
            };
        }
    }
}

/// The values of scene `id` that can be changed.
pub fn controls(id: &str) -> impl Iterator<Item = &'static Control> {
    CONTROLS.iter().filter(move |c| c.scenes.contains(&id))
}

/// Which way is up in a capture's own coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Up {
    /// As most captures come out of training.
    #[default]
    #[serde(rename = "-y")]
    MinusY,
    #[serde(rename = "y")]
    Y,
    #[serde(rename = "z")]
    Z,
}

impl Up {
    pub const ALL: [Up; 3] = [Up::MinusY, Up::Y, Up::Z];

    /// The rotation that makes up +z.
    fn rows(self) -> [V3; 3] {
        match self {
            Up::MinusY => [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
            Up::Y => [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
            Up::Z => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        }
    }
}

/// An imported capture and how it lies around the print.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capture {
    pub name: String,
    /// The file in `splats/`; no two captures have the same.
    pub file: String,
    pub up: Up,
    /// The point the print stands on when nothing is moved, and the width, both in the capture's units.
    pub anchor: V3,
    pub width: f32,
    /// How wide the capture is in the scene (mm).
    pub width_mm: f32,
    /// Degrees about the vertical, then the tilts about x and y.
    pub turn: V3,
    /// The print's foot relative to the anchor (mm): x, y and height.
    pub foot: V3,
}

impl Capture {
    pub const WIDTHS: (f32, f32) = (100.0, 50_000.0);
    pub const WIDTH: f32 = 2000.0;
    pub const TILT: f32 = 45.0;

    /// A capture as it first lies around the print.
    fn new(name: &str, file: &str, splats: &Splats) -> Capture {
        let mut c = Capture { name: name.into(), file: file.into(), width_mm: Capture::WIDTH, ..Default::default() };
        let frame = splats.frame();
        let up = frame.and_then(|f| Up::ALL.into_iter().find(|u| u.rows()[2] == f.up)).unwrap_or_default();
        c.stand_up(up, splats);
        if let Some(f) = frame {
            c.width_mm = c.width * f.mm;
        }
        c = c.checked();
        c
    }

    /// Takes another way up and looks for a place for the print.
    pub fn stand_up(&mut self, up: Up, splats: &Splats) {
        (self.anchor, self.width) = splats.stand(up.rows());
        (self.up, self.turn, self.foot) = (up, [0.0; 3], [0.0; 3]);
    }

    /// Changes the size; the print stays where it stands.
    pub fn resize(&mut self, width_mm: f32) {
        let k = width_mm / self.width_mm;
        self.width_mm = width_mm;
        self.foot = self.foot.map(|v| v * k);
    }

    /// The numbers of a file made safe.
    fn checked(mut self) -> Capture {
        let ok = |v: f32, d: f32| if v.is_finite() { v } else { d };
        self.anchor = self.anchor.map(|v| ok(v, 0.0));
        self.foot = self.foot.map(|v| ok(v, 0.0));
        self.turn = self.turn.map(|v| ok(v, 0.0));
        self.width = ok(self.width, 1.0).max(1e-6);
        self.width_mm = ok(self.width_mm, Capture::WIDTH).clamp(Capture::WIDTHS.0, Capture::WIDTHS.1);
        // Only a file in `splats/` itself.
        self.file = Path::new(&self.file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self
    }

    /// The matrix from millimetres around the print's foot to the capture's coordinates, for the shader.
    fn params(&self) -> Vec<Vec<f32>> {
        let [(sz, cz), (sx, cx), (sy, cy)] = self.turn.map(|d| d.to_radians().sin_cos());
        let tilt = times([[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]], [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]]);
        // From the capture to axes with z up, then the turn about the print.
        let level = times(tilt, self.up.rows());
        let world = times([[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]], level);
        let unit = self.width / self.width_mm;
        (0..3)
            .map(|i| {
                let foot: f32 = (0..3).map(|k| level[k][i] * self.foot[k]).sum();
                vec![world[0][i] * unit, world[1][i] * unit, world[2][i] * unit, self.anchor[i] + foot * unit]
            })
            .collect()
    }
}

fn times(a: [V3; 3], b: [V3; 3]) -> [V3; 3] {
    a.map(|r| [0, 1, 2].map(|j| r[0] * b[0][j] + r[1] * b[1][j] + r[2] * b[2][j]))
}

/// `scenes.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    /// The file of the capture CUSTOM shows.
    active: Option<String>,
    /// Changed values by scene and name.
    tuned: BTreeMap<String, BTreeMap<String, Vec<f32>>>,
    /// The imported captures. The page keeps one so far.
    capture: Vec<Capture>,
}

/// The settings of the scenes and the file behind them.
#[derive(Default)]
pub struct Scenes {
    file: Option<PathBuf>,
    stored: Stored,
    /// The scenes as they are without changes.
    base: BTreeMap<String, Manifest>,
    /// The splats of the active capture, once they are read.
    pub splats: Option<Arc<Splats>>,
    unsaved: bool,
}

impl Scenes {
    /// Reads `file`. A broken one is an error and will not be written over; a missing one changes nothing.
    pub fn open(file: PathBuf) -> (Scenes, Option<String>) {
        let read = match std::fs::read_to_string(&file) {
            Ok(text) => toml::from_str::<Stored>(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Stored::default()),
            Err(e) => Err(e.to_string()),
        };
        match read {
            Ok(mut stored) => {
                stored.capture = stored.capture.into_iter().map(Capture::checked).collect();
                (Scenes { file: Some(file), stored, ..Default::default() }, None)
            }
            Err(e) => (Scenes::default(), Some(format!("{}: {e}. Changes to the scenes won't be saved.", file.display()))),
        }
    }

    /// Writes the file if there is something new.
    pub fn save(&mut self) -> Result<(), String> {
        let (Some(file), true) = (&self.file, self.unsaved) else { return Ok(()) };
        self.unsaved = false;
        let text = toml::to_string_pretty(&self.stored).map_err(|e| e.to_string())?;
        file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(file, text)).map_err(|e| e.to_string())
    }

    /// Where the captures are kept, or `None` when nothing is saved.
    pub fn folder(&self) -> Option<PathBuf> {
        self.file.as_ref().map(|f| f.with_file_name("splats"))
    }

    /// The capture CUSTOM shows.
    pub fn active(&self) -> Option<&Capture> {
        self.stored.capture.iter().find(|c| Some(&c.file) == self.stored.active.as_ref())
    }

    /// The file of the active capture.
    pub fn active_file(&self) -> Option<PathBuf> {
        Some(self.folder()?.join(&self.active()?.file))
    }

    /// Changes how the active capture lies.
    pub fn place(&mut self, capture: Capture) {
        if let Some(c) = self.stored.capture.iter_mut().find(|c| c.file == capture.file) {
            *c = capture;
            self.unsaved = true;
        }
    }

    /// Takes a new capture in place of the last one, whose copy in `splats/` is deleted.
    pub fn import(&mut self, capture: Capture, splats: Arc<Splats>) {
        let old = std::mem::take(&mut self.stored.capture);
        self.delete(old.iter());
        self.stored.active = Some(capture.file.clone());
        self.stored.capture = vec![capture];
        self.splats = Some(splats);
        self.unsaved = true;
    }

    /// Forgets the active capture and deletes its copy in `splats/`.
    pub fn remove_active(&mut self) {
        let active = self.stored.active.take();
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.stored.capture).into_iter().partition(|c| Some(&c.file) == active.as_ref());
        self.stored.capture = kept;
        self.delete(gone.iter());
        self.splats = None;
        self.unsaved = true;
    }

    fn delete<'a>(&self, captures: impl Iterator<Item = &'a Capture>) {
        let Some(folder) = self.folder() else { return };
        for c in captures.filter(|c| !c.file.is_empty()) {
            if let Err(e) = std::fs::remove_file(folder.join(&c.file)) {
                log::warn!("couldn't delete the copy of {}: {e}", c.name);
            }
        }
    }

    /// Scene `id` without changes.
    pub fn base(&self, id: &str) -> Option<&Manifest> {
        self.base.get(id)
    }

    /// Whether a value of scene `id` was changed.
    pub fn is_tuned(&self, id: &str) -> bool {
        self.stored.tuned.contains_key(id)
    }

    /// Changes a value of scene `id`; its own value or `None` takes the change back.
    pub fn tune(&mut self, id: &str, control: &Control, value: Option<Vec<f32>>) {
        let own = self.base(id).map(|b| control.get(b));
        let values = self.stored.tuned.entry(id.to_string()).or_default();
        match value.filter(|v| Some(v) != own.as_ref()) {
            Some(v) => values.insert(control.key.to_string(), v),
            None => values.remove(control.key),
        };
        if values.is_empty() {
            self.stored.tuned.remove(id);
        }
        self.unsaved = true;
    }

    /// Takes all changes to scene `id` back.
    pub fn reset(&mut self, id: &str) {
        self.stored.tuned.remove(id);
        self.unsaved = true;
    }

    /// Puts the changes into the scenes it doesn't know yet, and CUSTOM beside them if there is a capture.
    pub fn apply(&mut self, catalog: &mut Catalog) {
        for def in catalog.all().to_vec() {
            if !self.base.contains_key(&def.id) {
                self.loaded(catalog, &def.id);
            }
        }
        match (self.active().is_some(), crate::scenes::custom()) {
            (true, Some(def)) => {
                self.base.insert(CUSTOM.into(), def.manifest.clone());
                catalog.insert((*def).clone());
                self.refresh(catalog, CUSTOM);
            }
            _ => catalog.remove(CUSTOM),
        }
    }

    /// Scene `id` was loaded from its folder: remembers it and puts its changes in.
    pub fn loaded(&mut self, catalog: &mut Catalog, id: &str) {
        let Some(def) = catalog.get(id) else { return };
        self.base.insert(id.to_string(), def.manifest.clone());
        if self.is_tuned(id) {
            self.refresh(catalog, id);
        }
    }

    /// Puts the changed values of scene `id` (and the capture of CUSTOM) into `catalog`.
    pub fn refresh(&self, catalog: &mut Catalog, id: &str) {
        let (Some(def), Some(base)) = (catalog.get(id), self.base(id)) else { return };
        let mut m = base.clone();
        for (key, value) in self.stored.tuned.get(id).into_iter().flatten() {
            if let Some(c) = controls(id).find(|c| c.key == key) {
                c.set(&mut m, base, value);
            }
        }
        if let (CUSTOM, Some(c)) = (id, self.active()) {
            m.params.values = c.params();
        }
        let def = def.with_manifest(m);
        let splats = self.splats.clone().filter(|_| id == CUSTOM);
        catalog.insert(match splats {
            Some(s) => def.with_splats(s),
            None => def,
        });
    }

    /// Reads the splats of the active capture right away and shows them, for the command line.
    pub fn load_active(&mut self, catalog: &mut Catalog) -> Result<(), String> {
        let file = self.active_file().ok_or("no capture is imported")?;
        self.splats = Some(Arc::new(read(&file)?));
        self.refresh(catalog, CUSTOM);
        Ok(())
    }
}

/// Reads the splats of a file.
pub fn read(file: &Path) -> Result<Splats, String> {
    std::fs::read(file).map_err(|e| e.to_string()).and_then(|b| Splats::from_file(&b)).map_err(|e| format!("{}: {e}", file.display()))
}

/// The file's name, or that of the folder it was trained in: trainers write `NAME/point_cloud/iteration_30000/point_cloud.ply`.
fn display_name(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let folders = file.ancestors().skip(1).filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    let generic = |n: &String| n == "point_cloud" || n.starts_with("iteration_");
    std::iter::once(stem.clone()).chain(folders).find(|n| !generic(n)).unwrap_or(stem)
}

/// Reads a capture to import and copies it into `folder`.
pub fn fetch(file: &Path, folder: &Path) -> Result<(Capture, Arc<Splats>), String> {
    let splats = read(file)?;
    let name = display_name(file);
    let ext = if splats.kind() == layerlens_render::Kind::Mesh { "fbx" } else { "ply" };
    let copy = (1..).map(|i| if i == 1 { format!("{name}.{ext}") } else { format!("{name}-{i}.{ext}") }).find(|f| !folder.join(f).exists());
    let copy = copy.unwrap_or_default();
    // In two steps, so a copy that fails halfway leaves the last capture alone.
    let half = folder.join("import.tmp");
    std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::copy(file, &half))
        .and_then(|_| std::fs::rename(&half, folder.join(&copy)))
        .map_err(|e| format!("couldn't copy {} to {}: {e}", file.display(), folder.display()))?;
    Ok((Capture::new(&name, &copy, &splats), Arc::new(splats)))
}

/// A small 3DGS file for tests: a level floor 2 units wide at y = 1 in a capture with y pointing down.
#[cfg(test)]
pub fn sample_ply() -> Vec<u8> {
    let names = ["x", "y", "z", "f_dc_0", "f_dc_1", "f_dc_2", "opacity", "scale_0", "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3"];
    let properties: String = names.iter().map(|n| format!("property float {n}\n")).collect();
    let mut out = format!("ply\nformat binary_little_endian 1.0\nelement vertex 1681\n{properties}end_header\n").into_bytes();
    for i in 0..1681 {
        let (x, z) = ((i % 41) as f32 * 0.05 - 1.0, (i / 41) as f32 * 0.05 - 1.0);
        let v = [x, 1.0, z, 1.0, -1.0, -1.0, 8.0, -3.0, -8.0, -3.0, 1.0, 0.0, 0.0, 0.0];
        out.extend(v.iter().flat_map(|v: &f32| v.to_le_bytes()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_finds_its_value() {
        let mut catalog = crate::scenes::builtin();
        let mut scenes = Scenes::default();
        scenes.stored.active = Some("x".into());
        scenes.stored.capture = vec![Capture { file: "x".into(), ..Default::default() }.checked()];
        scenes.apply(&mut catalog);
        for id in ["studio", "bed", CUSTOM] {
            let base = scenes.base(id).expect(id).clone();
            for c in controls(id) {
                let v = c.get(&base);
                let mut same = base.clone();
                c.set(&mut same, &base, &v);
                assert_eq!(same, base, "{id} {}: the default is in range and in the manifest", c.key);
                let other: Vec<f32> = v.iter().map(|v| v * 0.9).collect();
                scenes.tune(id, c, Some(other.clone()));
                scenes.refresh(&mut catalog, id);
                assert_eq!(c.get(&catalog.get(id).expect(id).manifest), other, "{id} {}", c.key);
                scenes.tune(id, c, Some(v));
                assert!(!scenes.is_tuned(id));
            }
        }
    }

    #[test]
    fn values_from_the_file_are_checked() {
        let dir = std::env::temp_dir().join(format!("layerlens-scenes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("scenes.toml");
        let text = "[tuned.bed]\nwidth = [99999.0]\ndepth = [nan]\nframe = [1.0]\nother = [1.0]\n[tuned.gone]\nx = [1.0]\n\
                    [[capture]]\nname = \"a\"\nfile = \"../../secret\"\nwidth_mm = 0.0\n";
        std::fs::write(&file, text).expect("write");
        let (mut scenes, error) = Scenes::open(file.clone());
        assert_eq!(error, None);
        let mut catalog = crate::scenes::builtin();
        scenes.apply(&mut catalog);
        assert_eq!(catalog.get("bed").expect("bed").manifest.params.values[0][..2], [600.0, 256.0]);
        assert_eq!((scenes.stored.capture[0].file.as_str(), scenes.stored.capture[0].width_mm), ("secret", Capture::WIDTHS.0));
        // A broken file is reported and stays as it is.
        std::fs::write(&file, "[tuned").expect("write");
        let (mut scenes, error) = Scenes::open(file.clone());
        assert!(error.is_some());
        scenes.reset("bed");
        scenes.save().expect("nothing to do");
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "[tuned");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_print_stands_where_it_is_put() {
        let mut c = Capture { width: 2.0, width_mm: 1000.0, anchor: [1.0, 2.0, 3.0], ..Default::default() };
        let at = |c: &Capture, p: V3| {
            let m = c.params();
            [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
        };
        let close = |a: V3, b: V3| assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-5), "{a:?} {b:?}");
        close(at(&c, [0.0; 3]), [1.0, 2.0, 3.0]);
        // 500 mm up is one unit against the capture's y axis.
        close(at(&c, [0.0, 0.0, 500.0]), [1.0, 1.0, 3.0]);
        c.foot = [100.0, 0.0, 50.0];
        let foot = at(&c, [0.0; 3]);
        close(foot, [1.2, 1.9, 3.0]);
        // Turning and resizing keep the print where it stands.
        c.turn[0] = 70.0;
        close(at(&c, [0.0; 3]), foot);
        c.resize(3000.0);
        close(at(&c, [0.0; 3]), foot);
    }
}
