//! Importing and exporting filaments: reading library files, comparing what they hold with the library
//! and the popup that decides on the conflicts. The file format is the library file's TOML.

use std::path::Path;

use egui::{Color32, Frame, Sense, Stroke, Ui, Vec2};
use layerlens_optics::{Filament, Library};

use crate::theme::{self, Type, m, tok};

/// One imported filament that the library already knows under the same name but with other values.
pub struct Conflict {
    /// The place of the filament in the library.
    pub index: usize,
    /// The filament from the imported file.
    pub import: Filament,
    /// The decision: true replaces the library's filament, false keeps it.
    pub overwrite: bool,
}

/// What an import holds against a library: the filaments it adds, the conflicts to decide on and
/// the filaments that are already there with the same values (nothing to decide).
pub struct Import {
    /// Filaments the library does not know.
    pub new: Vec<Filament>,
    /// Filaments the library knows under the same name but with other values.
    pub conflicts: Vec<Conflict>,
    /// Filaments that are in the library with the same values (their source aside).
    pub same: usize,
}

/// Reads the filaments of a library file. The values come from outside, so they are checked: the name is
/// trimmed and must not be empty, the TD must be a number and is clamped to 0.1…100 mm. A name that occurs
/// twice in the file counts as the last one.
pub fn read(path: &Path) -> Result<Vec<Filament>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lib = Library::from_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out: Vec<Filament> = Vec::new();
    for mut f in lib.filaments {
        f.name = f.name.trim().to_string();
        if f.name.is_empty() {
            return Err(format!("{}: a filament has no name.", path.display()));
        }
        if !f.td_mm.is_finite() {
            return Err(format!("{}: {} has a TD that is no number.", path.display(), f.name));
        }
        f.td_mm = f.td_mm.clamp(0.1, 100.0);
        match out.iter_mut().position(|x| x.name == f.name) {
            Some(k) => out[k] = f,
            None => out.push(f),
        }
    }
    if out.is_empty() {
        return Err(format!("{}: no filaments in it.", path.display()));
    }
    Ok(out)
}

/// Splits `imported` against the library: a filament exists when the library has one with the same name
/// (an exact match, as everywhere else in the app). Same colour, TD, surface and estimate count as `same`;
/// other values are a conflict; an unknown name is new.
pub fn compare(library: &Library, imported: Vec<Filament>) -> Import {
    let mut new = Vec::new();
    let mut conflicts = Vec::new();
    let mut same = 0;
    for f in imported {
        match library.filaments.iter().position(|x| x.name == f.name) {
            None => new.push(f),
            Some(index) => {
                let own = &library.filaments[index];
                if own.color == f.color && own.td_mm == f.td_mm && own.surface == f.surface && own.td_estimated == f.td_estimated {
                    same += 1;
                } else {
                    conflicts.push(Conflict { index, import: f, overwrite: false });
                }
            }
        }
    }
    Import { new, conflicts, same }
}

impl Import {
    /// Puts the decisions into the library: the new filaments at the end, the overwritten ones in their
    /// place, the kept ones untouched. Imported filaments come from the user. Returns (added, overwritten).
    pub fn apply(self, library: &mut Library) -> (usize, usize) {
        let Import { new, conflicts, .. } = self;
        let mut overwritten = 0;
        for c in conflicts {
            if c.overwrite {
                let mut f = c.import;
                f.source = Some("user".into());
                library.filaments[c.index] = f;
                overwritten += 1;
            }
        }
        let added = new.len();
        for mut f in new {
            f.source = Some("user".into());
            library.filaments.push(f);
        }
        (added, overwritten)
    }
}

/// "3 of the 10 imported filaments are in the library with other values.", with the right singular.
fn summary(n: usize, total: usize) -> String {
    let what = if total == 1 { "filament" } else { "filaments" };
    let verb = if n == 1 { "is" } else { "are" };
    format!("{n} of the {total} imported {what} {verb} in the library with other values.")
}

/// The conflict popup. `Some(true)`: IMPORT pressed, `Some(false)`: CANCEL, Escape or a click beside it,
/// `None`: still open. The decisions live in `import` until IMPORT is pressed.
pub fn popup(ctx: &egui::Context, library: &Library, import: &mut Import) -> Option<bool> {
    let frame = Frame::NONE.fill(tok::BG).stroke(Stroke::new(1.0, tok::LINE_STRONG)).inner_margin(egui::Margin::same(m::MARGIN as i8));
    let mut decision = None;
    let resp = egui::Modal::new(egui::Id::unique("filaments-import")).frame(frame).show(ctx, |ui| {
        ui.set_width(640.0 - 2.0 * m::MARGIN);
        decision = content(ui, library, import);
    });
    if let Some(d) = decision {
        return Some(d);
    }
    if resp.should_close() {
        return Some(false);
    }
    None
}

/// The popup's content: title, summary, KEEP ALL / OVERWRITE ALL, one row per conflict and IMPORT / CANCEL.
/// Returns the decision when one of the two bottom buttons is pressed.
fn content(ui: &mut Ui, library: &Library, import: &mut Import) -> Option<bool> {
    theme::label(ui, "ALREADY IN THE LIBRARY", Type::Label, tok::INK_STRONG);
    ui.add_space(6.0);
    let total = import.conflicts.len() + import.new.len() + import.same;
    theme::label(ui, &summary(import.conflicts.len(), total), Type::Body, tok::MUTED);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if theme::button(ui, "KEEP ALL", false, true, 0.0).clicked() {
            for c in &mut import.conflicts {
                c.overwrite = false;
            }
        }
        if theme::button(ui, "OVERWRITE ALL", false, true, 0.0).clicked() {
            for c in &mut import.conflicts {
                c.overwrite = true;
            }
        }
    });
    ui.add_space(10.0);
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        for (i, c) in import.conflicts.iter_mut().enumerate() {
            ui.push_id(i, |ui| row(ui, library, c));
        }
    });
    ui.add_space(10.0);
    let mut decision = None;
    ui.horizontal(|ui| {
        if theme::button(ui, "IMPORT", true, true, 0.0).clicked() {
            decision = Some(true);
        }
        if theme::button(ui, "CANCEL", false, true, 0.0).clicked() {
            decision = Some(false);
        }
    });
    decision
}

/// One conflict row: the name, the library's and the import's swatch with their TD, and the decision.
fn row(ui: &mut Ui, library: &Library, c: &mut Conflict) {
    let own = &library.filaments[c.index];
    let name = theme::truncated(ui, &c.import.name, Type::Body, ui.available_width());
    theme::label(ui, &name, Type::Body, tok::INK);
    ui.add_space(4.0);
    // Two halves, so that each side stands above its own cell.
    ui.columns(2, |cols| {
        for (ui, (caption, f)) in cols.iter_mut().zip([("LIBRARY", own), ("IMPORT", &c.import)]) {
            theme::hud(ui, caption, tok::FAINT);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                theme::swatch(ui, r, Color32::from_rgb(f.color[0], f.color[1], f.color[2]));
                theme::label(ui, &format!("TD {:.2} · {}", f.td_mm, f.surface.label()), Type::Hud, tok::MUTED);
            });
        }
    });
    ui.add_space(6.0);
    if let Some(k) = theme::cells(ui, &["KEEP", "OVERWRITE"], Some(if c.overwrite { 1 } else { 0 }), true) {
        c.overwrite = k == 1;
    }
    ui.add_space(10.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, Rect};
    use layerlens_optics::Surface;

    fn fil(name: &str, color: [u8; 3], td: f32) -> Filament {
        Filament { name: name.into(), color, td_mm: td, surface: Surface::Basic, td_estimated: false, source: Some("library".into()) }
    }

    /// Writes `text` to a temp file with the name `name` and runs `f` with its path; the file goes away after.
    fn with_file<T>(name: &str, text: &str, f: impl FnOnce(&Path) -> T) -> T {
        let path = std::env::temp_dir().join(format!("layerlens-test-{name}.toml"));
        std::fs::write(&path, text).unwrap();
        let out = f(&path);
        let _ = std::fs::remove_file(&path);
        out
    }

    #[test]
    fn compare_splits_new_conflicts_and_same() {
        let library = Library { filaments: vec![fil("A", [10, 10, 10], 2.0), fil("B", [20, 20, 20], 3.0)] };
        let imported = vec![
            fil("A", [10, 10, 10], 2.0), // the same values, only another source: nothing to decide
            fil("A", [10, 10, 10], 9.0), // same name, other TD: a conflict
            fil("B", [20, 20, 20], 3.0),
            fil("C", [30, 30, 30], 1.0), // unknown name: new
        ];
        let imp = compare(&library, imported);
        assert_eq!(imp.new.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["C"]);
        assert_eq!(imp.conflicts.len(), 1);
        assert_eq!(imp.conflicts[0].index, 0);
        assert_eq!(imp.conflicts[0].import.td_mm, 9.0);
        assert!(!imp.conflicts[0].overwrite);
        assert_eq!(imp.same, 2);
    }

    #[test]
    fn apply_keeps_and_overwrites_in_place_and_adds_at_the_end() {
        let mut library = Library { filaments: vec![fil("A", [10, 10, 10], 2.0), fil("B", [20, 20, 20], 3.0)] };
        let imp = Import {
            new: vec![fil("C", [30, 30, 30], 1.0), fil("D", [40, 40, 40], 1.5)],
            conflicts: vec![
                Conflict { index: 0, import: fil("A", [10, 10, 10], 9.0), overwrite: true },
                Conflict { index: 1, import: fil("B", [20, 20, 20], 9.0), overwrite: false },
            ],
            same: 0,
        };
        let (added, overwritten) = imp.apply(&mut library);
        assert_eq!((added, overwritten), (2, 1));
        assert_eq!(library.filaments.len(), 4);
        assert_eq!(library.filaments[0].td_mm, 9.0); // overwritten in its place
        assert_eq!(library.filaments[0].source.as_deref(), Some("user"));
        assert_eq!(library.filaments[1].td_mm, 3.0); // kept
        assert_eq!(library.filaments[2].name, "C");
        assert_eq!(library.filaments[3].source.as_deref(), Some("user"));
    }

    #[test]
    fn read_checks_the_values() {
        with_file("ok", "[[filament]]\nname = \"A\"\ncolor = \"#FF0000\"\ntd_mm = 3.0\n", |p| {
            assert_eq!(read(p).unwrap()[0].td_mm, 3.0);
        });
        with_file("empty-name", "[[filament]]\nname = \"   \"\ncolor = \"#FF0000\"\ntd_mm = 3.0\n", |p| {
            assert!(read(p).is_err());
        });
        with_file("nan", "[[filament]]\nname = \"A\"\ncolor = \"#FF0000\"\ntd_mm = nan\n", |p| assert!(read(p).is_err()));
        with_file("none", "# nothing here\n", |p| assert!(read(p).is_err()));
        with_file("broken", "[[filament\nname = ", |p| assert!(read(p).is_err()));
        assert!(read(Path::new("/nonexistent/layerlens-test.toml")).is_err());
    }

    #[test]
    fn read_clamps_the_td_and_takes_the_last_of_two_equal_names() {
        let text = "[[filament]]\nname = \"A\"\ncolor = \"#FF0000\"\ntd_mm = 500.0\n\n\
                    [[filament]]\nname = \"  A  \"\ncolor = \"#00FF00\"\ntd_mm = 2.0\n\n\
                    [[filament]]\nname = \"B\"\ncolor = \"#0000FF\"\ntd_mm = 1.0\n";
        with_file("clamp", text, |p| {
            let fs = read(p).unwrap();
            assert_eq!(fs.len(), 2);
            assert_eq!(fs[0].name, "A");
            assert_eq!(fs[0].td_mm, 2.0); // the trimmed name matches the first one, so the last counts
            assert_eq!(fs[0].color, [0, 255, 0]);
            assert_eq!(fs[1].name, "B");
        });
        with_file("clamp2", "[[filament]]\nname = \"A\"\ncolor = \"#FF0000\"\ntd_mm = 500.0\n", |p| {
            assert_eq!(read(p).unwrap()[0].td_mm, 100.0);
        });
    }

    #[test]
    fn an_export_reads_back_the_same() {
        let lib = Library { filaments: vec![fil("One", [10, 20, 30], 2.5), fil("Two", [200, 100, 50], 21.0)] };
        let path = std::env::temp_dir().join("layerlens-test-roundtrip.toml");
        lib.save(&path).unwrap();
        let fs = read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(fs, lib.filaments);
    }

    /// Runs one frame of the popup with `events`.
    fn frame(ctx: &egui::Context, screen: Rect, events: Vec<egui::Event>, library: &Library, import: &mut Import) -> Option<bool> {
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut decision = None;
        // The popup draws its own centred area, so the root ui stays empty.
        ctx.run_ui(input, |_ui| decision = popup(ctx, library, import)).drop_without_applying_deltas();
        decision
    }

    #[test]
    fn the_popup_decides_one_row_at_a_time() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let library = Library { filaments: vec![fil("One", [10, 10, 10], 1.0), fil("Two", [20, 20, 20], 2.0)] };
        let mut import = Import {
            new: Vec::new(),
            conflicts: vec![
                Conflict { index: 0, import: fil("One", [10, 10, 10], 9.0), overwrite: false },
                Conflict { index: 1, import: fil("Two", [20, 20, 20], 9.0), overwrite: false },
            ],
            same: 0,
        };
        // The modal is centred on the screen and the decision cells fill their row, so at x = 800 only the
        // OVERWRITE half of a row's cells is clickable. Press there at every height and see which row decides.
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 900.0));
        let mut found = false;
        for step in 1..220 {
            let y = step as f32 * 4.0;
            let pos = Pos2::new(800.0, y);
            let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for events in [vec![egui::Event::PointerMoved(pos)], vec![press(true)], vec![press(false)]] {
                // A click beside the modal closes it (Some(false)), but the popup is drawn again on the next frame.
                if let Some(true) = frame(&ctx, screen, events, &library, &mut import) {
                    panic!("a click at y = {y} pressed IMPORT");
                }
            }
            if import.conflicts.iter().any(|c| c.overwrite) {
                assert_eq!(import.conflicts.iter().filter(|c| c.overwrite).count(), 1, "only the clicked row changes");
                found = true;
                break;
            }
        }
        assert!(found, "no OVERWRITE cell found");
    }
}
