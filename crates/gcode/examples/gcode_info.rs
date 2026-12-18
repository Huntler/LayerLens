//! Prints a summary of a G-code file: `cargo run --release --example gcode_info -- file.gcode.3mf`
fn main() {
    let path = std::env::args().nth(1).expect("usage: gcode_info <file>");
    let t = std::time::Instant::now();
    let p = layerlens_gcode::read_path(&path, &Default::default(), &(), &layerlens_gcode::Cancel::new()).expect("read");
    let r = p.report();
    println!("parsed in {:?}", t.elapsed());
    println!(
        "flavour {:?} lines {} moves {} segments {} layers {} (header {:?})",
        r.flavour,
        r.lines,
        r.moves,
        r.segments,
        p.layers.len(),
        r.header_layer_count
    );
    println!("bounds {:?}\nmodel  {:?}", p.bounds, p.model_bounds);
    println!("extruded {:.0} mm3, deposited {:.0} mm3, est widths {}", r.extruded_mm3, r.deposited_mm3, r.estimated_widths);
    println!("tools {:?}", p.tools);
    println!("nozzle {} fil {} bed {:?}", p.header.nozzle_diameter, p.header.filament_diameter, p.header.bed_type);
    println!("first layers: {:?}", p.layers.iter().take(3).map(|l| (l.z_top, l.height, l.segments.len())).collect::<Vec<_>>());
    println!("last layer: {:?}", p.layers.last().map(|l| (l.z_top, l.height, l.segments.len())));
    println!(
        "warnings {:?}\nunknown cmds {:?}\nunknown features {:?}",
        r.warnings,
        r.unknown_commands.iter().take(12).collect::<Vec<_>>(),
        r.unknown_features
    );
    let mut per = std::collections::BTreeMap::new();
    for l in &p.layers {
        for s in &l.segments {
            *per.entry(s.feature).or_insert(0usize) += 1;
        }
    }
    println!("features {per:?}");
}
