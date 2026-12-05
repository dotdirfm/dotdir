include!("../../viewer_main.rs");
use base64::{Engine, engine::general_purpose::STANDARD};
fn view(path: &Path, page: usize, _: &Value) -> Result<Value> {
    ensure!(path.metadata()?.len() <= 512 << 20, "PDF exceeds 512 MiB");
    let pdf = hayro::hayro_syntax::Pdf::new(std::fs::read(path)?)
        .map_err(|e| anyhow::anyhow!("Cannot open PDF: {e:?}"))?;
    let pages = pdf.pages();
    let item = pages.get(page).context("Page unavailable")?;
    let (w, h) = item.render_dimensions();
    ensure!(
        w.is_finite() && h.is_finite() && w > 0. && h > 0.,
        "Invalid page dimensions"
    );
    let scale = 2400. / w.max(h);
    ensure!(
        w * scale >= 1. && h * scale >= 1.,
        "Unsupported page dimensions"
    );
    let image = hayro::render(
        item,
        &hayro::RenderCache::new(),
        &Default::default(),
        &Default::default(),
        &hayro::PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        },
    );
    Ok(
        json!({"title":format!("Page {} of {}",page+1,pages.len()),"more":page+1<pages.len(),"png":STANDARD.encode(image.into_png()?) }),
    )
}
