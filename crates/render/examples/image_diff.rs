//! Mean / max ΔE2000 between PNG pairs (development): `image_diff a.png b.png [a2.png b2.png …]`
fn lab(p: &[u8]) -> [f32; 3] {
    layerlens_optics::linear_to_lab(layerlens_optics::srgb8_to_linear([p[0], p[1], p[2]]))
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    for pair in a.chunks(2) {
        let x = image::open(&pair[0]).expect("a").to_rgb8();
        let y = image::open(&pair[1]).expect("b").to_rgb8();
        let d: Vec<f32> = x.pixels().zip(y.pixels()).map(|(p, q)| layerlens_optics::delta_e2000(lab(&p.0), lab(&q.0))).collect();
        let same = x.pixels().zip(y.pixels()).filter(|(p, q)| p == q).count();
        println!(
            "{}: mean ΔE {:.3}, max {:.2}, identical pixels {:.1}%",
            pair[1],
            d.iter().sum::<f32>() / d.len() as f32,
            d.iter().copied().fold(0.0, f32::max),
            100.0 * same as f32 / d.len() as f32
        );
    }
}
