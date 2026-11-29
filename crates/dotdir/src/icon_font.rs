//! Resolve package-local icon fonts into scalable outlines without registering
//! their family names globally (two installed themes can use the same name).
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::HashMap,
    fmt::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use ttf_parser::{Face, OutlineBuilder};

#[derive(Deserialize)]
pub(super) struct Font {
    pub id: String,
    src: Vec<Source>,
    pub size: Option<String>,
}

#[derive(Deserialize)]
struct Source {
    path: PathBuf,
}

impl Font {
    pub fn load(&self, root: &Path, base: &Path) -> Result<Vec<u8>> {
        let mut last_error = None;
        for source in &self.src {
            let read = || -> Result<Vec<u8>> {
                let path = super::confined_file(root, base, &source.path)?;
                ensure!(
                    path.metadata()?.len() <= 32 << 20,
                    "Icon font exceeds 32 MiB"
                );
                fontsan::process(&std::fs::read(&path)?)
                    .map_err(|e| anyhow::anyhow!("Invalid icon font {}: {e}", path.display()))
            };
            match read() {
                Ok(bytes) => return Ok(bytes),
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("No sources for font {}", self.id)))
    }
}

pub(super) fn character(s: &str) -> Option<char> {
    if let Some(hex) = s.strip_prefix('\\') {
        return char::from_u32(u32::from_str_radix(hex.trim_end(), 16).ok()?);
    }
    let mut chars = s.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

pub(super) fn scale(s: Option<&str>) -> Option<f32> {
    let text = s?.trim();
    let value = if let Some(px) = text.strip_suffix("px") {
        px.parse::<f32>().ok()? / 13.
    } else if let Some(em) = text.strip_suffix("em") {
        em.parse::<f32>().ok()?
    } else {
        text.strip_suffix('%')?.parse::<f32>().ok()? / 100.
    };
    (value.is_finite() && value > 0.).then_some(value)
}

#[derive(Default)]
struct Outline(String);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        write!(self.0, "M{x} {y}").unwrap();
    }
    fn line_to(&mut self, x: f32, y: f32) {
        write!(self.0, "L{x} {y}").unwrap();
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        write!(self.0, "Q{a} {b} {x} {y}").unwrap();
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        write!(self.0, "C{a} {b} {c} {d} {x} {y}").unwrap();
    }
    fn close(&mut self) {
        self.0.push('Z');
    }
}

pub(super) struct Glyphs<'a> {
    faces: HashMap<&'a str, (Face<'a>, f32)>,
    outlines: HashMap<(&'a str, char, u32), Arc<str>>,
}

impl<'a> Glyphs<'a> {
    pub fn new(fonts: &'a [(String, Vec<u8>, f32)]) -> Result<Self> {
        let mut faces = HashMap::new();
        for (id, bytes, size) in fonts {
            let face = Face::parse(bytes, 0).context("Reading icon glyph outlines")?;
            faces.insert(id.as_str(), (face, *size));
        }
        Ok(Self {
            faces,
            outlines: HashMap::new(),
        })
    }
    pub fn shape(&mut self, id: &str, ch: char, size: Option<f32>) -> Option<Arc<str>> {
        let (id, (face, default)) = self.faces.get_key_value(id)?;
        let size = size.unwrap_or(*default);
        let key = (*id, ch, size.to_bits());
        if let Some(shape) = self.outlines.get(&key) {
            return Some(shape.clone());
        }
        let glyph = face.glyph_index(ch)?;
        let mut path = Outline::default();
        face.outline_glyph(glyph, &mut path)?;
        let k = 100. * size / f32::from(face.units_per_em());
        let x = (100. - f32::from(face.glyph_hor_advance(glyph)?) * k) / 2.;
        let y = 50. + (f32::from(face.ascender()) + f32::from(face.descender())) * k / 2.;
        let shape: Arc<str> = format!(
            "<path transform='translate({x} {y}) scale({k} -{k})' d='{}'/>",
            path.0
        )
        .into();
        self.outlines.insert(key, shape.clone());
        Some(shape)
    }
}
