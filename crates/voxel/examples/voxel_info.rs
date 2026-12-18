//! Builds a volume and prints statistics: `cargo run --release --example voxel_info -- file [draft|standard|hero]`
use layerlens_gcode as gcode;
use layerlens_voxel as voxel;
fn main() {
    let mut a = std::env::args().skip(1);
    let path = a.next().expect("file");
    let res = a.next().and_then(|s| voxel::Resolution::parse(&s)).unwrap_or_default();
    let t = std::time::Instant::now();
    let opts = gcode::Options { width_from_e: std::env::var("WFE").is_ok(), ..Default::default() };
    let p = gcode::read_path(&path, &opts, &(), &gcode::Cancel::new()).expect("read");
    let tp = t.elapsed();
    let mut agg = std::collections::BTreeMap::new();
    for l in &p.layers {
        for s in &l.segments {
            let e = agg.entry(s.feature).or_insert((0f64, 0f64));
            e.0 += (s.width * s.length()) as f64;
            e.1 += s.length() as f64;
        }
    }
    for (f, (wl, l)) in &agg {
        println!("{f:?}: mean width {:.3} len {:.0}", wl / l, l);
    }
    let t = std::time::Instant::now();
    let v = voxel::build(&p, res, &voxel::Budget::unlimited(), &(), &gcode::Cancel::new()).expect("build");
    let tv = t.elapsed();
    let s = v.stats;
    println!("parse {tp:?} voxelise {tv:?} r {} dims {:?} bricks {:?}", v.r, v.dims, v.brick_dims);
    println!(
        "occupied {} core {} shell {} records {} core bricks {} bytes {} MB",
        s.occupied,
        s.core_voxels,
        s.shell,
        s.bricks,
        s.core_bricks,
        s.bytes >> 20
    );
    let est = voxel::estimate_bytes(&p, v.r);
    println!("estimate {} MB ({} voxels)", est.total >> 20, est.voxels);
    println!(
        "voxel volume {:.0} mm3 vs deposited {:.0} mm3 ({:+.1}%)",
        s.volume_mm3,
        p.report.deposited_mm3,
        (s.volume_mm3 / p.report.deposited_mm3 - 1.0) * 100.0
    );
}
