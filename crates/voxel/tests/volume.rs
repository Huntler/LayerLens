//! Volume tests (§16 A2, A6) and determinism.

use std::path::PathBuf;

use layerlens_gcode::{self as gcode, Cancel, Options};
use layerlens_voxel::{self as voxel, Budget, Resolution};

fn demo(name: &str) -> Option<gcode::Toolpaths> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo_assets").join(name);
    if !p.exists() {
        eprintln!("skipping: {name} not found");
        return None;
    }
    Some(gcode::read_path(&p, &Options::default(), &(), &Cancel::new()).expect("read"))
}

/// A2: voxel volume vs extruded volume at Standard, within 5%.
#[test]
fn volume_matches_extrusion() {
    let g = gcode::synth::four_colour_fixture();
    let p = gcode::read_bytes(g.as_bytes(), &Options::default(), &(), &Cancel::new()).expect("read");
    let v = voxel::build(&p, Resolution::Standard, &Budget::unlimited(), &(), &Cancel::new()).expect("build");
    let err = (v.stats.volume_mm3 / p.report.deposited_mm3 - 1.0).abs();
    assert!(err < 0.05, "synthetic: {:.1}%", err * 100.0);
    if let Some(p) = demo("cube-simple.gcode.3mf") {
        let v = voxel::build(&p, Resolution::Standard, &Budget::unlimited(), &(), &Cancel::new()).expect("build");
        let err = (v.stats.volume_mm3 / p.report.deposited_mm3 - 1.0).abs();
        assert!(err < 0.05, "cube: {:.1}%", err * 100.0);
    }
}

/// Same input → bit-identical volume.
#[test]
fn deterministic() {
    let g = gcode::synth::cylinder(20.0, 5.0, [50.0, 50.0]);
    let p = gcode::read_bytes(g.as_bytes(), &Options::default(), &(), &Cancel::new()).expect("read");
    let a = voxel::build(&p, Resolution::Standard, &Budget::unlimited(), &(), &Cancel::new()).expect("a");
    let b = voxel::build(&p, Resolution::Standard, &Budget::unlimited(), &(), &Cancel::new()).expect("b");
    assert_eq!(a.attrs, b.attrs);
    assert_eq!(a.masks, b.masks);
    assert_eq!(a.brick_grid, b.brick_grid);
}

/// A6: on a device with 128 MB bindings the fox at Hero drops to a coarser preset with a message.
#[test]
fn memory_guard_downgrades() {
    let Some(p) = demo("multi-color-big.gcode.3mf") else { return };
    let budget = Budget::for_limits(256 << 20, 128 << 20);
    let v = voxel::build(&p, Resolution::Hero, &budget, &(), &Cancel::new()).expect("fits at a coarser preset");
    assert_ne!(v.resolution, Resolution::Hero);
    assert!(v.downgrade.is_some());
    assert!(v.stats.bytes <= budget.max_bytes);
    // Far too small: an error, never a panic.
    let tiny = Budget::for_limits(1 << 20, 1 << 20);
    assert!(matches!(voxel::build(&p, Resolution::Draft, &tiny, &(), &Cancel::new()), Err(voxel::Error::OutOfBudget { .. })));
}

/// Flags: a solid synthetic slab has tops, bottoms and walls where expected.
#[test]
fn classification() {
    let g = gcode::synth::four_colour_fixture();
    let p = gcode::read_bytes(g.as_bytes(), &Options::default(), &(), &Cancel::new()).expect("read");
    let v = voxel::build(&p, Resolution::Standard, &Budget::unlimited(), &(), &Cancel::new()).expect("build");
    let x = ((115.0 - v.origin[0]) / v.r) as i64;
    let y = ((120.0 - v.origin[1]) / v.r) as i64;
    let top = v.voxel(x, y, 5).expect("top voxel");
    assert!(top & voxel::TOP != 0 && top & voxel::WALL == 0);
    let bottom = v.voxel(x, y, 0).expect("bottom voxel");
    assert!(bottom & voxel::BOTTOM != 0);
    assert_eq!(voxel::decode(v.voxel(((205.0 - v.origin[0]) / v.r) as i64, y, 0).expect("red")).filament, 2);
}
