//! The typeset pages of the book setting: two facing pages of lorem ipsum in EB Garamond, rasterised at 12 px/mm
//! into a single-channel coverage texture.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

const FONT: &[u8] = include_bytes!("../../../assets/fonts/static/EBGaramond-400.ttf");

/// Texture resolution in pixels per mm.
pub const PX_PER_MM: f32 = 12.0;
/// One page: 128 × 196 mm.
pub const PAGE_W_MM: f32 = 128.0;
/// Page height in mm.
pub const PAGE_H_MM: f32 = 196.0;

const PT: f32 = 0.352_778; // mm per point

const WORDS: &[&str] = &[
    "lorem",
    "ipsum",
    "dolor",
    "sit",
    "amet",
    "consectetur",
    "adipiscing",
    "elit",
    "sed",
    "do",
    "eiusmod",
    "tempor",
    "incididunt",
    "ut",
    "labore",
    "et",
    "dolore",
    "magna",
    "aliqua",
    "enim",
    "ad",
    "minim",
    "veniam",
    "quis",
    "nostrud",
    "exercitation",
    "ullamco",
    "laboris",
    "nisi",
    "aliquip",
    "ex",
    "ea",
    "commodo",
    "consequat",
    "duis",
    "aute",
    "irure",
    "in",
    "reprehenderit",
    "voluptate",
    "velit",
    "esse",
    "cillum",
    "fugiat",
    "nulla",
    "pariatur",
    "excepteur",
    "sint",
    "occaecat",
    "cupidatat",
    "non",
    "proident",
    "sunt",
    "culpa",
    "qui",
    "officia",
    "deserunt",
    "mollit",
    "anim",
    "id",
    "est",
    "laborum",
    "curabitur",
    "pretium",
    "tincidunt",
    "lacus",
    "nunc",
    "gravida",
    "vehicula",
    "mauris",
    "varius",
    "porta",
    "quam",
    "felis",
    "sagittis",
    "viverra",
    "massa",
    "vitae",
    "morbi",
    "tristique",
    "senectus",
    "netus",
    "malesuada",
    "fames",
    "turpis",
    "egestas",
    "praesent",
    "semper",
    "feugiat",
    "nibh",
    "aliquam",
    "faucibus",
    "purus",
];

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

fn paragraph(rng: &mut Lcg) -> Vec<String> {
    let n = 40 + rng.next() % 70;
    let mut words = Vec::new();
    let mut cap = true;
    for i in 0..n {
        let mut w = WORDS[(rng.next() as usize) % WORDS.len()].to_string();
        if cap {
            let mut c = w.chars();
            w = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
            cap = false;
        }
        let end = i == n - 1;
        if end {
            w.push('.');
        } else if rng.next().is_multiple_of(11) {
            w.push('.');
            cap = true;
        } else if rng.next().is_multiple_of(9) {
            w.push(',');
        }
        words.push(w);
    }
    words
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Canvas {
    fn draw_glyph(&mut self, font: &FontRef<'_>, id: ab_glyph::GlyphId, scale: PxScale, x: f32, y: f32) {
        let g = id.with_scale_and_position(scale, point(x, y));
        if let Some(og) = font.outline_glyph(g) {
            let b = og.px_bounds();
            og.draw(|gx, gy, c| {
                let px = b.min.x as i64 + gx as i64;
                let py = b.min.y as i64 + gy as i64;
                if px >= 0 && py >= 0 && (px as usize) < self.w && (py as usize) < self.h {
                    let i = py as usize * self.w + px as usize;
                    let v = (c.clamp(0.0, 1.0) * 255.0) as u8;
                    self.px[i] = self.px[i].max(v);
                }
            });
        }
    }

    /// Draws a string with extra letter spacing (px), returns the advance.
    fn text(&mut self, font: &FontRef<'_>, s: &str, size_px: f32, x: f32, y: f32, tracking: f32) -> f32 {
        let scale = PxScale::from(size_px);
        let sf = font.as_scaled(scale);
        let mut cx = x;
        let mut prev = None;
        for ch in s.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                cx += sf.kern(p, id);
            }
            self.draw_glyph(font, id, scale, cx, y);
            cx += sf.h_advance(id) + tracking;
            prev = Some(id);
        }
        cx - x
    }
}

fn measure(font: &FontRef<'_>, s: &str, size_px: f32, tracking: f32) -> f32 {
    let sf = font.as_scaled(PxScale::from(size_px));
    let mut w = 0.0;
    let mut prev = None;
    for ch in s.chars() {
        let id = sf.glyph_id(ch);
        if let Some(p) = prev {
            w += sf.kern(p, id);
        }
        w += sf.h_advance(id) + tracking;
        prev = Some(id);
    }
    w
}

/// Small capitals: upper case at 75% size, letter-spaced.
fn small_caps(c: &mut Canvas, font: &FontRef<'_>, s: &str, size_px: f32, cx: f32, y: f32) {
    let sz = size_px * 0.78;
    let tracking = 0.16 * size_px;
    let w = measure(font, s, sz, tracking) - tracking;
    c.text(font, s, sz, cx - w * 0.5, y, tracking);
}

/// Renders both pages; returns (width, height, coverage). Texture x covers −128…128 mm, y covers the page from the
/// top (+98 mm) down.
pub fn typeset_pages() -> (u32, u32, Vec<u8>) {
    let w = (2.0 * PAGE_W_MM * PX_PER_MM) as usize;
    let h = (PAGE_H_MM * PX_PER_MM) as usize;
    let mut c = Canvas { w, h, px: vec![0; w * h] };
    let Ok(font) = FontRef::try_from_slice(FONT) else {
        return (w as u32, h as u32, c.px);
    };
    let mm = PX_PER_MM;
    let size = 10.5 * PT * mm;
    let lead = 13.5 * PT * mm;
    let em = size;
    let (top, bottom, inner, outer) = (24.0 * mm, 26.0 * mm, 18.0 * mm, 15.0 * mm);
    let mut rng = Lcg(0x5eed_1e55);
    for page in 0..2 {
        let page_x0 = page as f32 * PAGE_W_MM * mm;
        let (left, right) =
            if page == 0 { (page_x0 + outer, page_x0 + PAGE_W_MM * mm - inner) } else { (page_x0 + inner, page_x0 + PAGE_W_MM * mm - outer) };
        let width = right - left;
        // Running head and folio.
        let head = if page == 0 { "LOREM IPSUM" } else { "DOLOR SIT AMET" };
        small_caps(&mut c, &font, head, size, (left + right) * 0.5, 15.0 * mm);
        let folio = if page == 0 { "24" } else { "25" };
        let fw = measure(&font, folio, size, 0.0);
        c.text(&font, folio, size, (left + right) * 0.5 - fw * 0.5, PAGE_H_MM * mm - 14.0 * mm, 0.0);

        let space = measure(&font, " ", size, 0.0);
        let mut y = top + size * 0.8;
        let max_y = PAGE_H_MM * mm - bottom;
        'page: loop {
            let words = paragraph(&mut rng);
            let mut i = 0;
            let mut first = true;
            while i < words.len() {
                if y > max_y {
                    break 'page;
                }
                let indent = if first { em } else { 0.0 };
                // Greedy line fill.
                let mut line = Vec::new();
                let mut lw = 0.0;
                while i < words.len() {
                    let ww = measure(&font, &words[i], size, 0.0);
                    let need = if line.is_empty() { ww } else { lw + space + ww };
                    if !line.is_empty() && need > width - indent {
                        break;
                    }
                    lw = need;
                    line.push((words[i].as_str(), ww));
                    i += 1;
                }
                let last = i >= words.len();
                let gaps = line.len().saturating_sub(1) as f32;
                let words_w: f32 = line.iter().map(|(_, w)| w).sum();
                let gap = if last || gaps == 0.0 { space } else { (width - indent - words_w) / gaps };
                let mut x = left + indent;
                for (word, ww) in &line {
                    c.text(&font, word, size, x, y, 0.0);
                    x += ww + gap;
                }
                y += lead;
                first = false;
            }
        }
    }
    (w as u32, h as u32, c.px)
}

#[cfg(test)]
mod tests {
    #[test]
    fn pages_have_ink() {
        let (w, h, px) = super::typeset_pages();
        assert_eq!((w, h), (3072, 2352));
        let ink = px.iter().filter(|&&v| v > 128).count() as f32 / px.len() as f32;
        assert!(ink > 0.03 && ink < 0.3, "ink {ink}");
    }
}
