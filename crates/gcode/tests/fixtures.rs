//! Parser fixtures (§16 A1) on the demo files, and robustness against garbage input.

use std::path::PathBuf;

use layerlens_gcode::{self as gcode, Cancel, Options};

fn demo(name: &str) -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo_assets").join(name);
    p.exists().then_some(p)
}

fn header_volume(p: &gcode::Toolpaths) -> Option<f64> {
    let v = p.header.pairs.get("total filament volume [cm^3]")?;
    // Bambu labels this cm³ but writes mm³.
    Some(v.split(',').filter_map(|x| x.trim().parse::<f64>().ok()).sum())
}

#[test]
fn bambu_cube_and_benchy() {
    for name in ["cube-simple.gcode.3mf", "benchy-medium.gcode.3mf"] {
        let Some(path) = demo(name) else {
            eprintln!("skipping: {name} not found");
            continue;
        };
        let p = gcode::read_path(&path, &Options::default(), &(), &Cancel::new()).expect("read");
        assert_eq!(p.report.flavour, gcode::Flavour::Bambu);
        assert_eq!(Some(p.layers.len() as u32), p.header.layer_count, "{name}: layer count");
        let hv = header_volume(&p).expect("header volume");
        let err = (p.report.deposited_mm3 - hv).abs() / hv;
        assert!(err < 0.02, "{name}: deposited {:.0} vs header {hv:.0} ({:.1}%)", p.report.deposited_mm3, err * 100.0);
        assert!(p.bounds.min[0] > 0.0 && p.bounds.max[0] < 256.0 && p.bounds.min[1] > 0.0 && p.bounds.max[1] < 256.0, "{name}: on the bed");
        assert!(p.report.warnings.is_empty(), "{name}: {:?}", p.report.warnings);
    }
}

#[test]
fn bambu_multicolour_fox() {
    let Some(path) = demo("multi-color-big.gcode.3mf") else {
        eprintln!("skipping: fox not found");
        return;
    };
    let p = gcode::read_path(&path, &Options::default(), &(), &Cancel::new()).expect("read");
    assert_eq!(p.layers.len(), 401);
    assert_eq!(p.tools.len(), 4);
    assert_eq!(p.tools[1].color, Some([0xFF, 0x90, 0x16]));
    assert!(p.tools.iter().all(|t| t.used));
    // 4-colour AMS: the tool changes in the body (T0…T3).
    assert!(p.report.tool_changes > 600, "{}", p.report.tool_changes);
    assert!((p.bounds.max[2] - 80.2).abs() < 1e-3);
}

#[test]
fn synthetic_fixtures_roundtrip() {
    let g = gcode::synth::four_colour_fixture();
    let p = gcode::read_bytes(g.as_bytes(), &Options::default(), &(), &Cancel::new()).expect("read");
    assert_eq!(p.layers.len(), 6);
    assert_eq!(p.tools.len(), 4);
    let b = p.bounds;
    assert!((b.min[0] - 100.0).abs() < 0.01 && (b.max[0] - 220.0).abs() < 0.01);
    // Extruded volume equals the deposited volume for a clean file.
    assert!((p.report.deposited_mm3 / p.report.extruded_mm3 - 1.0).abs() < 0.02);
}

#[test]
fn garbage_never_panics() {
    let mut s: u64 = 0x1234_5678;
    let mut next = || {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (s >> 33) as u32
    };
    let words = [
        "G1",
        "G0",
        "G2",
        "G3",
        "X",
        "Y",
        "Z",
        "E",
        "F",
        "I",
        "J",
        "R",
        "-",
        ".",
        "9",
        "1e9",
        ";",
        "\n",
        " ",
        "T",
        "M600",
        "G91",
        "G92",
        ";LAYER_CHANGE",
        ";Z:",
        ";TYPE:",
        "NaN",
        "inf",
    ];
    for _ in 0..300 {
        let mut text = String::new();
        for _ in 0..(next() % 400) {
            text.push_str(words[(next() as usize) % words.len()]);
            if next() % 3 == 0 {
                text.push_str(&format!("{}", next() % 1000));
            }
        }
        let _ = gcode::read_bytes(text.as_bytes(), &Options::default(), &(), &Cancel::new());
        let raw: Vec<u8> = (0..(next() % 2000)).map(|_| next() as u8).collect();
        let _ = gcode::read_bytes(&raw, &Options::default(), &(), &Cancel::new());
    }
}
