//! Filled rounded rectangles without SDL2_gfx: an anti-aliased white mask
//! texture per size, drawn with colour modulation (as `text.rs` does glyphs).

use sdl2::{
    pixels::{Color, PixelFormatEnum},
    rect::Rect,
    render::{BlendMode, Texture, TextureCreator, WindowCanvas},
    video::WindowContext,
};
use std::collections::HashMap;

pub struct Shapes {
    creator: TextureCreator<WindowContext>,
    /// Masks keyed by (width, height, radius). The views use a handful of
    /// sizes, so nothing is ever evicted.
    cache: HashMap<(u32, u32, u32), Texture>,
}

/// How much of the pixel (x, y) a `w` x `h` rounded rectangle covers, 0–255.
fn coverage(x: u32, y: u32, w: u32, h: u32, radius: u32) -> u8 {
    let r = radius.min(w / 2).min(h / 2) as f32;
    if r == 0.0 {
        return 255;
    }
    // Distance from the pixel centre to the rectangle shrunk by the radius.
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let dx = px - px.clamp(r, w as f32 - r);
    let dy = py - py.clamp(r, h as f32 - r);
    let distance = (dx * dx + dy * dy).sqrt();
    ((r - distance + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// RGBA pixels: white everywhere, the shape in the alpha channel.
fn mask(w: u32, h: u32, radius: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            buf.extend([255, 255, 255, coverage(x, y, w, h, radius)]);
        }
    }
    buf
}

impl Shapes {
    pub fn new(creator: TextureCreator<WindowContext>) -> Self {
        Self { creator, cache: HashMap::new() }
    }

    /// Fills `rect` with `color`, its corners rounded by `radius` pixels.
    pub fn fill_rounded(&mut self, canvas: &mut WindowCanvas, rect: Rect, radius: u32, color: Color) {
        let key = (rect.width(), rect.height(), radius);
        if !self.cache.contains_key(&key) {
            let Some(tex) = self.render(key) else { return };
            self.cache.insert(key, tex);
        }
        if let Some(tex) = self.cache.get_mut(&key) {
            tex.set_color_mod(color.r, color.g, color.b);
            let _ = canvas.copy(tex, None, rect);
        }
    }

    fn render(&self, (w, h, radius): (u32, u32, u32)) -> Option<Texture> {
        let mut tex = self.creator.create_texture_static(PixelFormatEnum::RGBA32, w, h).ok()?;
        tex.update(None, &mask(w, h, radius), (w * 4) as usize).ok()?;
        tex.set_blend_mode(BlendMode::Blend);
        Some(tex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_cut_and_the_rest_is_filled() {
        let (w, h, r) = (236, 186, 20);
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(coverage(x, y, w, h, r), 0, "corner {x},{y}");
        }
        for (x, y) in [(w / 2, h / 2), (w / 2, 0), (0, h / 2), (w - 1, h / 2), (w / 2, h - 1), (r, r)] {
            assert_eq!(coverage(x, y, w, h, r), 255, "inside {x},{y}");
        }
    }

    #[test]
    fn corner_edge_is_anti_aliased_and_symmetric() {
        let (w, h, r) = (236, 186, 20);
        let partial = (0..r).filter(|&x| !matches!(coverage(x, 2, w, h, r), 0 | 255)).count();
        assert!(partial >= 1);
        for y in 0..r {
            for x in 0..r {
                let a = coverage(x, y, w, h, r);
                assert_eq!(a, coverage(w - 1 - x, y, w, h, r));
                assert_eq!(a, coverage(x, h - 1 - y, w, h, r));
            }
        }
    }

    #[test]
    fn radius_is_limited_to_half_the_shorter_side() {
        // A 10 x 10 square with a huge radius is a disc, not garbage.
        assert_eq!(coverage(5, 5, 10, 10, 100), 255);
        assert_eq!(coverage(0, 0, 10, 10, 100), 0);
        assert_eq!(coverage(3, 3, 8, 8, 0), 255);
        assert_eq!(coverage(0, 0, 8, 8, 0), 255);
    }

    #[test]
    fn mask_is_white_rgba_of_the_right_size() {
        let buf = mask(8, 6, 2);
        assert_eq!(buf.len(), 8 * 6 * 4);
        assert!(buf.chunks(4).all(|p| p[..3] == [255, 255, 255]));
    }
}
