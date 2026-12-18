#[macro_use(tr_static)]
extern crate dotdir_i18n;
dotdir_i18n::catalog!("ru", "zh-CN");

include!("../../viewer_main.rs");
use base64::{Engine, engine::general_purpose::STANDARD};
use tiny_skia::*;
struct Outline(PathBuilder);
impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to(a, b, x, y)
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(a, b, c, d, x, y)
    }
    fn close(&mut self) {
        self.0.close()
    }
}
fn view(path: &std::path::Path, page: usize, request: &Value) -> Result<Value> {
    ensure!(path.metadata()?.len() <= 128 << 20, "Font exceeds 128 MiB");
    let raw = std::fs::read(path)?;
    let data = match raw.get(..4) {
        Some(b"wOFF") | Some(b"wOF2") => {
            ensure!(
                raw.len() >= 20 && u32::from_be_bytes(raw[16..20].try_into()?) <= 128 << 20,
                "Invalid web font size"
            );
            if raw.starts_with(b"wOFF") {
                oxifont_webfont::decode_woff1(&raw)?
            } else {
                oxifont_webfont::decode_woff2(&raw)?
            }
        }
        _ => raw,
    };
    let count = ttf_parser::fonts_in_collection(&data).unwrap_or(1);
    let face = ttf_parser::Face::parse(&data, page as u32)
        .map_err(|e| anyhow::anyhow!("Cannot open font: {e:?}"))?;
    let name = face
        .names()
        .into_iter()
        .filter(|n| n.name_id == ttf_parser::name_id::FULL_NAME)
        .find_map(|n| n.to_string())
        .unwrap_or_else(|| tr_static!("main-view-font").into());
    let mut canvas = Pixmap::new(1600, 1000).unwrap();
    canvas.fill(Color::from_rgba8(249, 247, 240, 255));
    let mut paint = Paint::default();
    paint.set_color_rgba8(28, 34, 46, 255);
    let mut draw = |id, x: f32, y: f32, size: f32| {
        let scale = size / face.units_per_em() as f32;
        let mut outline = Outline(PathBuilder::new());
        face.outline_glyph(id, &mut outline);
        if let Some(path) = outline.0.finish() {
            canvas.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::from_row(scale, 0., 0., -scale, x, y),
                None,
            );
        }
        face.glyph_hor_advance(id).unwrap_or_default() as f32 * scale
    };
    let sample = request["sample"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(tr_static!("main-view-the-quick-brown-fox-jumps-over"));
    for (text, size, y) in [
        ("Aa Gg 123", 180., 210.),
        (sample, 60., 345.),
        ("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 68., 480.),
        ("abcdefghijklmnopqrstuvwxyz", 68., 585.),
        ("0123456789   ! ? & @ # % + = ", 68., 690.),
    ] {
        let mut x = 68.;
        for c in text.chars().take(128) {
            if x > 1490. {
                break;
            }
            x += draw(
                face.glyph_index(c).unwrap_or(ttf_parser::GlyphId(0)),
                x,
                y,
                size,
            );
        }
    }
    for i in 0..face.number_of_glyphs().min(48) {
        draw(
            ttf_parser::GlyphId(i),
            72. + (i % 24) as f32 * 61.,
            830. + (i / 24) as f32 * 86.,
            48.,
        );
    }
    Ok(
        json!({"title":format!("{name} · {} glyphs · Face {} of {count}",face.number_of_glyphs(),page+1),"more":page+1<count as usize,"png":STANDARD.encode(canvas.encode_png()?)}),
    )
}
