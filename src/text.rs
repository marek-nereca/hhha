//! Text and icon rendering with the fonts compiled into the binary, so the app
//! depends on nothing but libSDL2 on the device (no SDL2_ttf, no font files).

use fontdue::{Font, FontSettings};
use sdl2::{
    pixels::{Color, PixelFormatEnum},
    rect::Rect,
    render::{BlendMode, Texture, TextureCreator, WindowCanvas},
    video::WindowContext,
};
use std::collections::HashMap;

static FONT: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");
/// Material Design Icons; `icons.rs` maps their names to its characters.
static ICON_FONT: &[u8] = include_bytes!("../assets/materialdesignicons-webfont.ttf");
const CACHE_LIMIT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Face {
    Text,
    Icons,
}

pub struct Text {
    font: Font,
    icons: Font,
    creator: TextureCreator<WindowContext>,
    /// White-on-transparent textures keyed by (font, string, pixel size);
    /// colour is applied at draw time.
    cache: HashMap<(Face, String, u32), Texture>,
}

/// Greedy word wrap to `max_w` pixels, as measured by `measure`. A word wider
/// than a line is split. Text that needs more than `max_lines` lines is cut
/// there and ends with `…`.
pub fn wrap(s: &str, max_w: u32, max_lines: usize, measure: impl Fn(&str) -> u32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if measure(&candidate) <= max_w {
            line = candidate;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        let mut rest = word;
        while measure(rest) > max_w {
            // The longest prefix that fits, but at least one character.
            let cut = rest
                .char_indices()
                .map(|(i, c)| i + c.len_utf8())
                .take_while(|&end| measure(&rest[..end]) <= max_w)
                .last()
                .unwrap_or_else(|| rest.chars().next().map_or(rest.len(), char::len_utf8));
            lines.push(rest[..cut].to_owned());
            rest = &rest[cut..];
        }
        line = rest.to_owned();
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            *last = shorten(last, max_w, true, &measure);
        }
    }
    lines
}

/// `s` if it fits in `max_w` pixels, otherwise its beginning followed by `…`.
pub fn ellipsize(s: &str, max_w: u32, measure: impl Fn(&str) -> u32) -> String {
    shorten(s, max_w, false, &measure)
}

/// Ends `s` with `…` when `force` is set or it is wider than `max_w`, dropping
/// as many trailing characters as needed for the result to fit.
fn shorten(s: &str, max_w: u32, force: bool, measure: &impl Fn(&str) -> u32) -> String {
    if !force && measure(s) <= max_w {
        return s.to_owned();
    }
    let mut kept = s;
    loop {
        let candidate = format!("{}…", kept.trim_end());
        match kept.char_indices().next_back() {
            Some((last, _)) if measure(&candidate) > max_w => kept = &kept[..last],
            _ => return candidate,
        }
    }
}

impl Text {
    pub fn new(creator: TextureCreator<WindowContext>) -> Self {
        let font = Font::from_bytes(FONT, FontSettings::default()).expect("bundled font is valid");
        let icons = Font::from_bytes(ICON_FONT, FontSettings::default()).expect("bundled icon font is valid");
        Self { font, icons, creator, cache: HashMap::new() }
    }

    /// Width `s` is drawn with, measured without rendering it.
    pub fn width(&self, s: &str, px: u32) -> u32 {
        let size = px as f32;
        s.chars().map(|c| self.font.metrics(c, size).advance_width).sum::<f32>().ceil() as u32
    }

    /// Draws `s` with its top-left corner at (x, y).
    pub fn draw(&mut self, canvas: &mut WindowCanvas, s: &str, px: u32, color: Color, x: i32, y: i32) {
        self.draw_face(canvas, Face::Text, s, px, color, x, y);
    }

    /// Draws the icon font's `glyph` (see `icons::codepoint`) in the square of
    /// `px` pixels with its top-left corner at (x, y). Like the icons' own
    /// 24-unit grid, the square includes the margin most icons keep around
    /// their shape.
    pub fn draw_icon(&mut self, canvas: &mut WindowCanvas, glyph: char, px: u32, color: Color, x: i32, y: i32) {
        self.draw_face(canvas, Face::Icons, glyph.encode_utf8(&mut [0; 4]), px, color, x, y);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_face(&mut self, canvas: &mut WindowCanvas, face: Face, s: &str, px: u32, color: Color, x: i32, y: i32) {
        if let Some(tex) = self.texture(face, s, px) {
            let q = tex.query();
            tex.set_color_mod(color.r, color.g, color.b);
            let _ = canvas.copy(tex, None, Rect::new(x, y, q.width, q.height));
        }
    }

    /// Height of a line of text at this size.
    pub fn line_height(&self, px: u32) -> u32 {
        self.font
            .horizontal_line_metrics(px as f32)
            .map_or(px, |m| (m.ascent - m.descent).ceil() as u32)
    }

    fn texture(&mut self, face: Face, s: &str, px: u32) -> Option<&mut Texture> {
        let key = (face, s.to_owned(), px);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= CACHE_LIMIT {
                for (_, tex) in self.cache.drain() {
                    // SAFETY: the texture creator (and so the renderer) is still alive.
                    unsafe { tex.destroy() };
                }
            }
            let tex = self.render(face, s, px)?;
            self.cache.insert(key.clone(), tex);
        }
        self.cache.get_mut(&key)
    }

    fn render(&self, face: Face, s: &str, px: u32) -> Option<Texture> {
        let font = match face {
            Face::Text => &self.font,
            Face::Icons => &self.icons,
        };
        let size = px as f32;
        let line = font.horizontal_line_metrics(size)?;
        let ascent = line.ascent.ceil() as i32;
        let h = (line.ascent - line.descent).ceil() as i32;

        let glyphs: Vec<_> = s.chars().map(|c| font.rasterize(c, size)).collect();
        let w = glyphs.iter().map(|(m, _)| m.advance_width).sum::<f32>().ceil() as i32;
        if w <= 0 || h <= 0 {
            return None;
        }

        // RGBA, white everywhere, glyph coverage in the alpha channel.
        let mut buf = [255u8, 255, 255, 0].repeat((w * h) as usize);

        let mut pen = 0.0f32;
        for (m, coverage) in &glyphs {
            let gx = pen.round() as i32 + m.xmin;
            let gy = ascent - m.ymin - m.height as i32;
            for row in 0..m.height {
                for col in 0..m.width {
                    let (x, y) = (gx + col as i32, gy + row as i32);
                    if x < 0 || y < 0 || x >= w || y >= h {
                        continue;
                    }
                    let alpha = &mut buf[((y * w + x) * 4 + 3) as usize];
                    *alpha = (*alpha).max(coverage[row * m.width + col]);
                }
            }
            pen += m.advance_width;
        }

        let mut tex = self
            .creator
            .create_texture_static(PixelFormatEnum::RGBA32, w as u32, h as u32)
            .ok()?;
        tex.update(None, &buf, (w * 4) as usize).ok()?;
        tex.set_blend_mode(BlendMode::Blend);
        Some(tex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons;

    #[test]
    fn icon_font_has_a_square_glyph_for_the_default_icons() {
        let font = Font::from_bytes(ICON_FONT, FontSettings::default()).unwrap();
        // `draw_icon` promises a square of the pixel size.
        let line = font.horizontal_line_metrics(60.0).unwrap();
        assert_eq!((line.ascent - line.descent).ceil(), 60.0);
        for name in [icons::FOLDER, icons::SENSOR, icons::default_for("light", "on")] {
            let glyph = icons::codepoint(name).unwrap();
            assert_ne!(font.lookup_glyph_index(glyph), 0, "{name}");
            let (metrics, coverage) = font.rasterize(glyph, 60.0);
            assert_eq!(metrics.advance_width.ceil(), 60.0, "{name}");
            assert!(metrics.width <= 60 && metrics.height <= 60, "{name}");
            assert!(coverage.iter().any(|&c| c == 255), "{name}");
        }
    }

    /// Ten pixels per character.
    fn chars(s: &str) -> u32 {
        s.chars().count() as u32 * 10
    }

    #[test]
    fn wrap_breaks_between_words() {
        assert_eq!(wrap("Garden pump", 200, 2, chars), ["Garden pump"]);
        assert_eq!(wrap("Obývačka – hlavné svetlo", 130, 2, chars), ["Obývačka –", "hlavné svetlo"]);
        assert_eq!(wrap("  a   b  ", 100, 2, chars), ["a b"]);
        assert!(wrap("", 100, 2, chars).is_empty());
    }

    #[test]
    fn wrap_ends_cut_text_with_an_ellipsis_that_fits() {
        let lines = wrap("Bedroom lamp with a very long friendly name", 120, 2, chars);
        assert_eq!(lines, ["Bedroom lamp", "with a very…"]);
        assert!(lines.iter().all(|line| chars(line) <= 120));
        // The ellipsis replaces characters when the last line is already full.
        assert_eq!(wrap("aaaa bbbb cccc", 40, 2, chars), ["aaaa", "bbb…"]);
    }

    #[test]
    fn wrap_splits_a_word_wider_than_the_line() {
        assert_eq!(wrap("ab řřřřřřřř", 50, 9, chars), ["ab", "řřřřř", "řřř"]);
        assert_eq!(wrap("abcdefghij", 30, 2, chars), ["abc", "de…"]);
        // Never loops when not even one character fits.
        assert_eq!(wrap("abc", 5, 9, chars), ["a", "b", "c"]);
    }

    #[test]
    fn ellipsize_only_shortens_what_does_not_fit() {
        assert_eq!(ellipsize("unavailable", 110, chars), "unavailable");
        assert_eq!(ellipsize("unavailable", 100, chars), "unavailab…");
        assert_eq!(ellipsize("two words", 40, chars), "two…");
        assert_eq!(ellipsize("abc", 0, chars), "…");
    }
}
