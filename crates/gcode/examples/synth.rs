//! Writes the synthetic fixtures: `cargo run -p layerlens-gcode --example synth -- out_dir`
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("four-colour.gcode"), layerlens_gcode::synth::four_colour_fixture()).expect("write");
    std::fs::write(dir.join("cylinder-20.gcode"), layerlens_gcode::synth::cylinder(20.0, 10.0, [128.0, 128.0])).expect("write");
    println!("wrote fixtures to {}", dir.display());
}
