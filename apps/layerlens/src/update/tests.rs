//! Where the update stands, from a server on this computer to the replaced program, and the clicks in the dialog.

use std::path::{Path, PathBuf};

use egui::{Pos2, Rect, Vec2};

use super::testing::Server;
use super::*;

fn repaint() -> Repaint {
    Arc::new(|| ())
}

/// Waits for a thread of the update.
fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A server with the release 9.0.0 of an AppImage, whose list of checksums is for `summed`.
fn server(summed: &[u8]) -> Server {
    let sums = format!("{}  LayerLens-9.0.0-x86_64.AppImage\n", fetch::sum(summed));
    Server::serving(|base| {
        let asset = |name: &str, path: &str, size| format!(r#"{{"name":"{name}","browser_download_url":"{base}{path}","size":{size}}}"#);
        let assets = [asset("LayerLens-9.0.0-x86_64.AppImage", "/download/image", 3), asset(fetch::SUMS, "/download/sums", sums.len())];
        let release = format!(r###"[{{"tag_name":"v9.0.0","body":"## New","assets":[{}]}}]"###, assets.join(","));
        vec![
            ("/repos/Huntler/LayerLens/releases".into(), release.into_bytes()),
            ("/repos/Huntler/layerlens-engine/tags".into(), br#"[{"name":"v9.5.0"}]"#.to_vec()),
            ("/raw/Huntler/LayerLens/v9.0.0/ENGINE_REV".into(), b"v9.0.0\n".to_vec()),
            ("/download/image".into(), b"new".to_vec()),
            ("/download/sums".into(), sums.into_bytes()),
        ]
    })
}

/// An AppImage in a folder, and a state that runs from it.
fn app_image(dir: &Path, server: &Server) -> (PathBuf, State) {
    let image = dir.join("LayerLens.AppImage");
    let exe = dir.join(".mount_x/usr/bin/layerlens");
    std::fs::create_dir_all(exe.parent().expect("a folder")).expect("made");
    std::fs::write(&exe, "program").expect("written");
    std::fs::write(&image, "old").expect("written");
    let facts = Facts { os: "linux", x86_64: true, exe, appimage: Some(image.clone()), appdir: Some(dir.join(".mount_x")) };
    let state = State { source: Source::test(&server.base), facts: Some(facts), ..State::default() };
    (image, state)
}

fn checked(state: &mut State, manual: bool, skipped: Option<&str>) -> bool {
    state.start_check(manual, repaint());
    let mut by_hand = false;
    wait("the look", || {
        by_hand = state.poll_check(skipped);
        state.check.is_none()
    });
    by_hand
}

fn installed(state: &mut State) {
    wait("the installation", || {
        state.poll_install();
        !matches!(state.phase, Phase::Working(_))
    });
}

#[test]
fn a_new_release_is_offered_downloaded_and_installed() {
    let server = server(b"new");
    let dir = tempfile::tempdir().expect("a folder");
    let (image, mut state) = app_image(dir.path(), &server);
    assert!(!checked(&mut state, false, None), "not asked for by hand");
    let Some(View::Offer(offer)) = state.view() else { panic!("no offer: {}", state.status) };
    assert_eq!((offer.size, offer.manual), (Some(3), None));
    assert_eq!(offer.engine, format!("{} → v9.0.0", ENGINE_REV.trim()));
    assert_eq!(offer.ahead.as_deref(), Some("Engine v9.5.0 is out. It comes with a later LayerLens version."));
    assert_eq!(std::fs::read_to_string(&image).expect("there"), "old", "nothing before the user agrees");
    assert_eq!(state.answer(Answer::Update, repaint()), Effect::None);
    installed(&mut state);
    assert!(matches!(state.phase, Phase::Waiting), "{}", state.status);
    assert_eq!(std::fs::read_to_string(&image).expect("there"), "new");
    assert!(state.restart(None).is_some() && state.take_restart().is_none(), "only once the window closes");
    assert!(state.cancel_restart());
    // The installed version is not offered again.
    checked(&mut state, true, None);
    assert!(!state.shows());
    assert_eq!(state.status.split(" Engine").next(), Some("Version 9.0.0 is installed. It runs from the next start."));
}

#[test]
fn a_failed_download_is_said_and_can_be_tried_again() {
    let server = server(b"odd");
    let dir = tempfile::tempdir().expect("a folder");
    let (image, mut state) = app_image(dir.path(), &server);
    checked(&mut state, false, None);
    for answer in [Answer::Update, Answer::Retry] {
        state.answer(answer, repaint());
        installed(&mut state);
        assert!(matches!(&state.phase, Phase::Failed(why) if why.contains("checksum")));
        assert_eq!(std::fs::read_to_string(&image).expect("there"), "old");
        assert_eq!(std::fs::read_dir(dir.path()).expect("listed").count(), 2, "the download is gone");
    }
    assert!(matches!(state.answer(Answer::OpenPage, repaint()), Effect::Open(page) if page.starts_with("https://github.com/")));
    state.answer(Answer::Later, repaint());
    assert!(!state.shows());
}

#[test]
fn a_skipped_version_stays_quiet_until_asked_for() {
    let server = server(b"new");
    let dir = tempfile::tempdir().expect("a folder");
    let (_, mut state) = app_image(dir.path(), &server);
    checked(&mut state, false, Some("9.0.0"));
    assert!(!state.shows() && state.status.starts_with("Version 9.0.0 is available."));
    assert!(checked(&mut state, true, Some("9.0.0")) && state.shows());
    assert_eq!(state.answer(Answer::Skip, repaint()), Effect::Skip("9.0.0".into()));
    assert!(!state.shows());
}

#[test]
fn without_a_known_installation_the_download_page_is_offered() {
    let server = server(b"new");
    let mut state = State { source: Source::test(&server.base), ..State::default() };
    checked(&mut state, false, None);
    let Some(View::Offer(offer)) = state.view() else { panic!("no offer") };
    assert_eq!((offer.size, offer.manual), (None, Some(Why::Unknown.text())));
    assert!(matches!(state.answer(Answer::OpenPage, repaint()), Effect::Open(_)));
    assert!(!state.shows());
}

#[test]
fn a_look_that_fails_is_only_said_when_asked_for() {
    let server = Server::start(Vec::new());
    let mut state = State { source: Source::test(&server.base), ..State::default() };
    checked(&mut state, false, None);
    assert_eq!((state.shows(), state.status.as_str()), (false, ""));
    checked(&mut state, true, None);
    assert_eq!(state.status, "Couldn't look for updates: GitHub answered with error 404.");
}

#[test]
fn the_engine_is_put_into_words() {
    let engine =
        |newest: &str, in_release: Option<&str>| Engine { newest: version_of(newest), in_release: in_release.map(str::to_string), failed: false };
    assert_eq!(engine_change("v0.1.0", Some("v0.1.0")), "unchanged");
    assert_eq!(engine_change("v0.1.0", Some("v0.2.0")), "v0.1.0 → v0.2.0");
    assert_eq!(engine_change("v0.1.0", None), "unknown");
    let ahead = |current, e: Engine, release| engine_ahead(current, &e, release).is_some();
    assert!(ahead("v0.1.0", engine("v0.2.0", None), false), "newer, and no release has it");
    assert!(!ahead("v0.1.0", engine("v0.2.0", Some("v0.2.0")), true), "the release brings it");
    assert!(ahead("v0.1.0", engine("v0.3.0", Some("v0.2.0")), true));
    assert!(!ahead("v0.1.0", engine("v0.3.0", None), true), "not known what the release brings");
    assert!(!ahead("main", engine("v0.3.0", None), false), "a branch can't be compared");
    assert!(!ahead("v0.1.0", engine("v0.1.0", None), false));
}

#[test]
fn a_cancelled_installation_does_not_restart() {
    let mut state = State::default();
    let done = |cancel: bool| {
        let job = Job::run_now("DOWNLOADING", |_, _| Ok(()));
        if cancel {
            job.cancel.cancel();
        }
        Phase::Working(job)
    };
    state.phase = done(true);
    state.poll_install();
    assert!(matches!(state.phase, Phase::Quiet));
    state.phase = done(false);
    state.poll_install();
    assert!(matches!(state.phase, Phase::Waiting));
    state.phase = Phase::Working(Job::run_now("DOWNLOADING", |_, _| Err("cancelled".into())));
    state.poll_install();
    assert!(matches!(state.phase, Phase::Quiet));
}

fn offer(manual: Option<&'static str>) -> Offer {
    let release = Release {
        version: Version::new(9, 0, 0),
        tag: "v9.0.0".into(),
        notes: "## New\n\n- Much".repeat(20),
        page: String::new(),
        assets: Vec::new(),
    };
    Offer {
        release,
        kind: Kind::Manual(Why::Unknown),
        running: Version::new(0, 1, 0),
        engine: "v0.1.0 → v0.2.0".into(),
        ahead: None,
        size: manual.is_none().then_some(31_400_000),
        manual,
    }
}

/// Draws the dialog for some frames with `events` in the last; gives its texts and the answer.
fn frame(ctx: &egui::Context, view: &View<'_>, events: Vec<egui::Event>) -> (Vec<(String, Rect)>, Option<Answer>) {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
            egui::Shape::Vec(all) => all.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 640.0));
    let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
    let mut answer = None;
    let output = ctx.run_ui(input, |ui| answer = dialog::popup(ui.ctx(), view));
    let mut texts = Vec::new();
    output.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
    output.drop_without_applying_deltas();
    (texts, answer)
}

/// Clicks the button with `label`.
fn press(view: &View<'_>, label: &str) -> Option<Answer> {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    let mut texts = Vec::new();
    for _ in 0..4 {
        texts = frame(&ctx, view, vec![]).0;
    }
    let (_, rect) = texts.iter().find(|t| t.0 == label).unwrap_or_else(|| panic!("no {label}"));
    assert!(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 640.0)).contains_rect(*rect), "{label} is on the screen");
    let pos = rect.center();
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let steps = [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]];
    steps.into_iter().fold(None, |got, events| got.or(frame(&ctx, view, events).1))
}

#[test]
fn the_dialog_gives_the_answers() {
    let ours = offer(None);
    for (label, answer) in [("UPDATE AND RESTART", Answer::Update), ("LATER", Answer::Later), ("SKIP THIS VERSION", Answer::Skip)] {
        assert_eq!(press(&View::Offer(&ours), label), Some(answer));
    }
    assert_eq!(press(&View::Offer(&offer(Some("No."))), "OPEN DOWNLOAD PAGE"), Some(Answer::OpenPage));
    let working = View::Working { stage: "DOWNLOADING".into(), fraction: 0.5, cancel: true };
    assert_eq!(press(&working, "CANCEL"), Some(Answer::Cancel));
    for (label, answer) in [("TRY AGAIN", Answer::Retry), ("OPEN DOWNLOAD PAGE", Answer::OpenPage), ("CLOSE", Answer::Later)] {
        assert_eq!(press(&View::Failed("No connection"), label), Some(answer));
    }
    assert_eq!(press(&View::Waiting, "RESTART LATER"), Some(Answer::Later));
}

#[test]
fn escape_puts_the_question_off_but_never_stops_the_work() {
    let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
    let ours = offer(None);
    let working = View::Working { stage: "INSTALLING".into(), fraction: 1.0, cancel: false };
    for (view, answer) in [(View::Offer(&ours), Some(Answer::Later)), (View::Failed("x"), Some(Answer::Later)), (working, None)] {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        for _ in 0..3 {
            frame(&ctx, &view, vec![]);
        }
        assert_eq!(frame(&ctx, &view, vec![esc.clone()]).1, answer);
    }
}
