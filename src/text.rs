//! Text rendering with a font compiled into the binary, so the app depends on
//! nothing but libSDL2 on the device (no SDL2_ttf, no font files).

use fontdue::{Font, FontSettings};
use sdl2::{
    pixels::{Color, PixelFormatEnum},
    rect::Rect,
    render::{BlendMode, Texture, TextureCreator, WindowCanvas},
    video::WindowContext,
};
use std::collections::HashMap;

static FONT: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");
const CACHE_LIMIT: usize = 256;

pub struct Text {
    font: Font,
    creator: TextureCreator<WindowContext>,
    /// White-on-transparent textures keyed by (string, pixel size); colour is
    /// applied at draw time.
    cache: HashMap<(String, u32), Texture>,
}

impl Text {
    pub fn new(creator: TextureCreator<WindowContext>) -> Self {
        let font = Font::from_bytes(FONT, FontSettings::default()).expect("bundled font is valid");
        Self { font, creator, cache: HashMap::new() }
    }

    pub fn width(&mut self, s: &str, px: u32) -> u32 {
        self.texture(s, px).map_or(0, |t| t.query().width)
    }

    /// Draws `s` with its top-left corner at (x, y).
    pub fn draw(&mut self, canvas: &mut WindowCanvas, s: &str, px: u32, color: Color, x: i32, y: i32) {
        if let Some(tex) = self.texture(s, px) {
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

    fn texture(&mut self, s: &str, px: u32) -> Option<&mut Texture> {
        let key = (s.to_owned(), px);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= CACHE_LIMIT {
                for (_, tex) in self.cache.drain() {
                    // SAFETY: the texture creator (and so the renderer) is still alive.
                    unsafe { tex.destroy() };
                }
            }
            let tex = self.render(s, px)?;
            self.cache.insert(key.clone(), tex);
        }
        self.cache.get_mut(&key)
    }

    fn render(&self, s: &str, px: u32) -> Option<Texture> {
        let size = px as f32;
        let line = self.font.horizontal_line_metrics(size)?;
        let ascent = line.ascent.ceil() as i32;
        let h = (line.ascent - line.descent).ceil() as i32;

        let glyphs: Vec<_> = s.chars().map(|c| self.font.rasterize(c, size)).collect();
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
