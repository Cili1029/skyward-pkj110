use super::{APPS_PER_PAGE, App, Lang, Screen, State};
use crate::{Canvas, Rgba};
use std::sync::Arc;

/// Identifies the page of installed packages to look up in the background.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppThawRequest {
    pub generation: u64,
    pub lang: Lang,
    pub packages: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppThawMetadata {
    package: String,
    pub(crate) label: Option<String>,
    icon: Option<AppIcon>,
}

impl AppThawMetadata {
    /// The package this label and icon belong to, which the UI also shows.
    pub fn package(&self) -> &str {
        &self.package
    }

    /// The name the app gives itself in the language it was read in.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// Build these on the worker so decoding a launcher icon never holds up touch input.
    pub fn new(package: String, label: Option<String>, png: Option<&[u8]>) -> Self {
        // Keep resource text within one line. The independent package ID remains
        // visible even if the label is missing, excessively long or misleading.
        let label = label.and_then(|s| {
            let clean: String = s.trim().chars().filter(|&ch| {
                !ch.is_control() && !matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            }).take(100).collect();
            (!clean.trim().is_empty() && clean != package).then_some(clean)
        });
        Self { package, label, icon: png.and_then(AppIcon::decode) }
    }

    pub(crate) fn draw_icon(&self, c: &mut Canvas, x: f32, y: f32, side: f32) -> bool {
        if let Some(icon) = &self.icon {
            icon.draw(c, x, y, side);
            true
        } else {
            false
        }
    }
}

impl State {
    pub(super) fn clear_thaw_metadata(&mut self) {
        self.app_thaw_generation = self.app_thaw_generation.wrapping_add(1);
        self.app_thaw_metadata.clear();
        self.app_thaw_metadata_lang = None;
    }

    pub(crate) fn thaw_metadata(&self, package: &str) -> Option<&AppThawMetadata> {
        if self.app_thaw_metadata_lang != Some(self.lang) { return None; }
        self.app_thaw_metadata.iter().find(|m| m.package == package)
    }
}

impl App {
    pub fn app_thaw_request(&self) -> Option<AppThawRequest> {
        if !matches!(self.screen(), Screen::AppThaw | Screen::AppThawConfirm)
            || !self.state.app_thaw_available || !self.state.data.storage_open() { return None; }
        let list = self.state.app_thaw_list.as_ref()?.as_ref().ok()?;
        let start = self.state.app_thaw_page.checked_mul(APPS_PER_PAGE)?;
        let page = list.get(start..)?.iter().take(APPS_PER_PAGE);
        if page.len() == 0 { return None; }
        Some(AppThawRequest {
            generation: self.state.app_thaw_generation, lang: self.state.lang, packages: page.cloned().collect(),
        })
    }

    pub fn set_app_thaw_metadata(&mut self, request: &AppThawRequest, metadata: Vec<AppThawMetadata>) {
        if self.app_thaw_request().as_ref() != Some(request) { return; }
        self.state.app_thaw_metadata = metadata.into_iter().filter(|m| request.packages.contains(&m.package)).take(APPS_PER_PAGE).collect();
        self.state.app_thaw_metadata_lang = Some(request.lang);
        self.refresh();
    }
}

/// Only display-sized pixels survive the background read, including when
/// the original resource is a much larger launcher asset.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AppIcon {
    w: u32,
    h: u32,
    pixels: Arc<[Rgba]>,
}

impl AppIcon {
    fn decode(png: &[u8]) -> Option<Self> {
        const MAX_SIDE: u32 = 1024;
        const MAX_BYTES: usize = 4 * 1024 * 1024;
        const THUMB: u32 = 112; // 28 dp at this phone's density.
        if png.len() > MAX_BYTES { return None; }
        let mut decoder = png::Decoder::new_with_limits(png, png::Limits { bytes: 8 * 1024 * 1024 });
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        // Check dimensions before the decoder allocates scanlines or output.
        let header = decoder.read_header_info().ok()?;
        let (sw, sh) = (header.width, header.height);
        if sw == 0 || sh == 0 || sw.max(sh) > MAX_SIDE { return None; }
        let mut reader = decoder.read_info().ok()?;
        if reader.info().animation_control.is_some() || reader.output_buffer_size() > MAX_BYTES { return None; }
        let mut data = vec![0; reader.output_buffer_size()];
        let frame = reader.next_frame(&mut data).ok()?;
        if frame.width != sw || frame.height != sh || frame.bit_depth != png::BitDepth::Eight { return None; }
        let channels = frame.color_type.samples();
        if !(1..=4).contains(&channels) || frame.color_type == png::ColorType::Indexed { return None; }
        let largest = sw.max(sh);
        let fit = |n: u32| ((n * largest.min(THUMB) + largest / 2) / largest).max(1);
        let (w, h) = (fit(sw), fit(sh));
        let mut pixels = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = ((2 * x + 1) * sw / (2 * w), (2 * y + 1) * sh / (2 * h));
                let offset = (sy * sw + sx) as usize * channels;
                let color = match data.get(offset..offset + channels)? {
                    &[r, g, b, a] => Rgba { r, g, b, a },
                    &[r, g, b] => Rgba::rgb(r, g, b),
                    &[v, a] => Rgba::rgb(v, v, v).with_alpha(a),
                    &[v] => Rgba::rgb(v, v, v),
                    _ => return None,
                };
                pixels.push(color);
            }
        }
        Some(Self { w, h, pixels: pixels.into() })
    }

    fn draw(&self, canvas: &mut Canvas, x: f32, y: f32, side: f32) {
        let scale = side / self.w.max(self.h) as f32;
        let w = (self.w as f32 * scale).round().max(1.0) as i32;
        let h = (self.h as f32 * scale).round().max(1.0) as i32;
        let left = (x + (side - w as f32) / 2.0).round() as i32;
        let top = (y + (side - h as f32) / 2.0).round() as i32;
        let (cols, rows) = (canvas.cols(), canvas.held());
        for dy in top.max(rows.start as i32)..(top + h).min(rows.end as i32) {
            let row = ((dy - top) as u32 * self.h / h as u32 * self.w) as usize;
            for dx in left.max(cols.start as i32)..(left + w).min(cols.end as i32) {
                let col = (dx - left) as u32 * self.w / w as u32;
                canvas.blend(dx, dy, self.pixels[row + col as usize], 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, testing::*};

    #[test]
    fn outdated_results_do_not_replace_the_current_apps() {
        let mut app = App::new(Screen::AppThaw, W, H, PPD);
        app.state.app_thaw_available = true;
        app.state.data = crate::app::Data::Open;
        let packages: Vec<_> = (0..10).map(|n| format!("app.test.p{n}")).collect();
        let item = || AppThawMetadata::new(packages[0].clone(), Some("计算器".into()), None);
        app.set_thaw_apps(Some(Ok(packages.clone())));
        let first = app.app_thaw_request().unwrap();
        assert_eq!(first.packages, packages[..8]);
        app.act(Action::AppThawPage(1), 0);
        assert_eq!(app.app_thaw_request().unwrap().packages, packages[8..]);
        app.act(Action::AppThawPage(0), 1);
        app.set_app_thaw_metadata(&first, vec![item()]);
        assert!(app.state.thaw_metadata(&packages[0]).is_none());
        let revisit = app.app_thaw_request().unwrap();
        app.set_thaw_apps(Some(Ok(packages.clone())));
        app.set_app_thaw_metadata(&revisit, vec![item()]);
        assert!(app.state.thaw_metadata(&packages[0]).is_none());
        let refreshed = app.app_thaw_request().unwrap();
        app.set_app_thaw_metadata(&refreshed, vec![item()]);
        assert_eq!(app.state.thaw_metadata(&packages[0]).unwrap().label.as_deref(), Some("计算器"));
        app.state.lang = Lang::En;
        app.set_app_thaw_metadata(&refreshed, vec![item()]);
        assert!(app.state.thaw_metadata(&packages[0]).is_none());
        let pending = app.app_thaw_request().unwrap();
        app.act(Action::PickAppThaw(0), 2);
        assert_eq!(app.app_thaw_request().as_ref(), Some(&pending));
        app.set_app_thaw_metadata(&pending, vec![item()]);
        assert_eq!(app.state.thaw_metadata(&packages[0]).unwrap().label.as_deref(), Some("计算器"));
        app.state.data = crate::app::Data::Closed;
        assert!(app.app_thaw_request().is_none(), "a stale list cannot start an APK read while locked");
    }

    #[test]
    fn png_is_bounded_and_preserves_shape_and_transparency_in_partial_draws() {
        let encode = |width, height, data: &[u8]| {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Rgba);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(data).unwrap();
            writer.finish().unwrap();
            bytes
        };
        assert!(AppIcon::decode(b"broken").is_none());
        assert!(AppIcon::decode(&encode(1025, 1, &[0; 1025 * 4])).is_none());
        let png = encode(2, 1, &[255, 0, 0, 255, 255, 255, 255, 0]);
        let icon = AppIcon::decode(&png).unwrap();
        let bg = Rgba::rgb(0, 0, 127);
        let mut canvas = Canvas::band(8, 8, 3..4, 3..5, bg);
        icon.draw(&mut canvas, 0.0, 0.0, 8.0);
        assert_eq!(canvas.data, [255, 0, 0, 255, 0, 0, 127, 255]);
        let mut top = Canvas::band(8, 8, 0..1, 3..4, bg);
        icon.draw(&mut top, 0.0, 0.0, 8.0);
        assert_eq!(top.data, [0, 0, 127, 255]);
    }
}
