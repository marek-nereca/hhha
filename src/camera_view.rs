//! The camera view (F-03): the picture of one camera over the whole screen,
//! opened with A on a camera tile and closed with B.
//!
//! [`View`] is its state, without SDL: the frame source (`camera.rs`), the
//! last picture, the ERR-06 text, and the rule for a picture that stopped
//! updating. [`Picture`] and [`draw`] put it on screen.
//!
//! Where the picture goes: [`fit`] places it in the whole screen, not in the
//! body between header and footer. A 16:9 picture on the 1024 x 768 screen is
//! then 1024 x 576 with a black bar of 96 px above and below it, and the
//! header (84 px) and the footer (60 px) lie inside those bars, so nothing of
//! the picture is covered. A taller picture (4:3 fills the screen) has the
//! header and footer drawn over its top and bottom edge, see-through.

use crate::{
    camera::{self, Camera},
    nav,
    text::Text,
    theme::{BAR, BG, DIM, ERROR, FOOTER_H, HEADER_H, PAD, SMALL_PX},
    tile_view,
};
use sdl2::{
    pixels::{Color, PixelFormatEnum},
    rect::Rect,
    render::{BlendMode, Texture, TextureCreator, WindowCanvas},
    video::WindowContext,
};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// A picture older than this is reported as not updating, and the source is
/// opened again; then again each time this long passes without a picture.
pub const STALE_AFTER: Duration = Duration::from_secs(10);

const CONNECTING: &str = "Connecting…";
const HINTS: &str = "B  back";
const ERROR_HINTS: &str = "X  retry      B  back";
const STALE: &str = "Picture is not updating";
/// How much of the picture the header and footer bars hide where they lie
/// over it (0 = nothing, 255 = all).
const BAR_ALPHA: u8 = 200;

/// Numbers the pictures, so that [`Picture`] knows which one it holds.
static SERIAL: AtomicU64 = AtomicU64::new(1);

/// Where camera pictures are fetched from: the Home Assistant of
/// `config.json` and its token. Deliberately without `Debug`: the token must
/// not end up in a log line.
pub struct Link {
    url: String,
    token: String,
}

impl Link {
    pub fn new(url: &str, token: &str) -> Link {
        Link { url: url.to_owned(), token: token.to_owned() }
    }

    fn open(&self, entity: &str) -> Camera {
        camera::open(&self.url, &self.token, entity)
    }
}

/// A decoded picture: `width * height` pixels of 3 bytes (R, G, B).
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    /// Differs for every picture received.
    pub serial: u64,
}

/// The open camera view.
pub struct View {
    entity: String,
    name: String,
    /// The running frame source; `None` once it failed, or without a `Link`.
    source: Option<Camera>,
    frame: Option<Frame>,
    /// When the last picture arrived or the source was last opened.
    waiting_since: Instant,
    /// The picture on screen stopped updating.
    stale: bool,
    /// The ERR-06 text, when no picture could be fetched at all.
    error: Option<String>,
}

fn connect(link: Option<&Link>, entity: &str) -> Option<Camera> {
    link.map(|link| link.open(entity))
}

impl View {
    /// Opens the view on the camera `entity`, shown as `name`, and starts
    /// fetching its pictures from `link`. This is the first camera request
    /// (SC-05); dropping the view ends them.
    pub fn open(link: Option<&Link>, entity: &str, name: &str, now: Instant) -> View {
        eprintln!("camera: {entity}: view opened");
        View {
            entity: entity.to_owned(),
            name: name.to_owned(),
            source: connect(link, entity),
            frame: None,
            waiting_since: now,
            stale: false,
            error: None,
        }
    }

    /// X: ends the source and opens a new one. A picture already shown stays.
    pub fn retry(&mut self, link: Option<&Link>, now: Instant) {
        eprintln!("camera: {}: retry", self.entity);
        self.reopen(link, now);
        self.error = None;
    }

    fn reopen(&mut self, link: Option<&Link>, now: Instant) {
        // The old source first, so that its connection is on its way out.
        self.source = None;
        self.source = connect(link, &self.entity);
        self.waiting_since = now;
    }

    /// Called on every pass of the event loop: takes what the source has and
    /// applies the rule for a picture that stopped updating. True when the
    /// view has to be drawn again.
    pub fn tick(&mut self, link: Option<&Link>, now: Instant) -> bool {
        let mut changed = false;
        if let Some(event) = self.source.as_ref().and_then(Camera::poll) {
            changed = self.take(event, now);
        }
        if self.overdue(now) {
            eprintln!("camera: {}: picture is not updating, connecting again", self.entity);
            changed |= !self.stale;
            self.stale = true;
            self.reopen(link, now);
        }
        changed
    }

    /// Applies one event of the source. True when the view changed.
    fn take(&mut self, event: camera::Event, now: Instant) -> bool {
        match event {
            camera::Event::Frame { width, height, rgb } => {
                let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
                self.frame = Some(Frame { width, height, rgb, serial });
                self.waiting_since = now;
                self.stale = false;
                self.error = None;
            }
            camera::Event::Failed(reason) => {
                // The source has ended.
                self.source = None;
                if self.frame.is_some() {
                    // A picture is on screen: it stays, marked as not
                    // updating, and `tick` connects again later.
                    self.stale = true;
                } else {
                    self.error = Some(format!("Cannot show camera: {reason}"));
                }
            }
        }
        true
    }

    /// A picture is shown and none came for `STALE_AFTER`.
    fn overdue(&self, now: Instant) -> bool {
        self.frame.is_some() && now.saturating_duration_since(self.waiting_since) >= STALE_AFTER
    }

    #[cfg(test)]
    pub fn entity(&self) -> &str {
        &self.entity
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[cfg(test)]
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// A picture or the failure arrived: there is more to see than
    /// `Connecting…`.
    pub fn settled(&self) -> bool {
        self.frame.is_some() || self.error.is_some()
    }

    /// The footer's text and colour.
    fn footer(&self) -> (&'static str, Color) {
        match (&self.error, self.stale) {
            (Some(_), _) => (ERROR_HINTS, DIM),
            (None, true) => (STALE, ERROR),
            (None, false) => (HINTS, DIM),
        }
    }
}

/// The largest rectangle with the proportions of a `frame_w` x `frame_h`
/// picture inside an area of `area_w` x `area_h` at (0, 0), centred.
pub fn fit(frame_w: u32, frame_h: u32, area_w: u32, area_h: u32) -> Rect {
    if frame_w == 0 || frame_h == 0 {
        return Rect::new(0, 0, area_w, area_h);
    }
    let (fw, fh, aw, ah) = (u64::from(frame_w), u64::from(frame_h), u64::from(area_w), u64::from(area_h));
    // Wider than the area: full width, bars above and below; else at the sides.
    let (w, h) = if fw * ah >= fh * aw {
        (aw, (aw * fh + fw / 2) / fw)
    } else {
        ((ah * fw + fh / 2) / fh, ah)
    };
    let (w, h) = (w.clamp(1, aw.max(1)) as u32, h.clamp(1, ah.max(1)) as u32);
    Rect::new((area_w.saturating_sub(w) / 2) as i32, (area_h.saturating_sub(h) / 2) as i32, w, h)
}

/// The texture the camera picture is drawn from.
pub struct Picture {
    creator: TextureCreator<WindowContext>,
    texture: Option<Texture>,
    /// The serial of the frame in the texture.
    holds: u64,
}

impl Picture {
    pub fn new(creator: TextureCreator<WindowContext>) -> Self {
        Picture { creator, texture: None, holds: 0 }
    }

    /// Draws `frame` into `to`, uploading it first if it is a new one.
    fn show(&mut self, canvas: &mut WindowCanvas, frame: &Frame, to: Rect) -> Result<(), String> {
        let fits = self.texture.as_ref().is_some_and(|texture| {
            let query = texture.query();
            (query.width, query.height) == (frame.width, frame.height)
        });
        if !fits {
            self.release();
        }
        let texture = match &mut self.texture {
            Some(texture) => texture,
            none => {
                // Smoothed when scaled; the hint counts when a texture is
                // made, so it is set for this one only.
                sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "1");
                let made = self.creator.create_texture_streaming(PixelFormatEnum::RGB24, frame.width, frame.height);
                sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "0");
                none.insert(made.map_err(|e| e.to_string())?)
            }
        };
        if self.holds != frame.serial {
            texture.update(None, &frame.rgb, frame.width as usize * 3).map_err(|e| e.to_string())?;
            self.holds = frame.serial;
        }
        canvas.copy(texture, None, to)
    }

    /// Frees the texture; called while no camera view is open.
    pub fn release(&mut self) {
        self.holds = 0;
        if let Some(texture) = self.texture.take() {
            // SAFETY: the texture was made by `self.creator`, whose renderer
            // is alive, and this was its only handle.
            unsafe { texture.destroy() };
        }
    }
}

/// Draws the camera view. `path` is the header path: the names of the open
/// folders and the camera's name.
pub fn draw(
    canvas: &mut WindowCanvas,
    text: &mut Text,
    picture: &mut Picture,
    view: &View,
    path: &[&str],
) -> Result<(), String> {
    let (w, h) = canvas.output_size()?;
    match view.frame().filter(|frame| frame.width > 0 && frame.height > 0) {
        Some(frame) => {
            canvas.set_draw_color(Color::RGB(0, 0, 0));
            canvas.clear();
            picture.show(canvas, frame, fit(frame.width, frame.height, w, h))?;
        }
        None => {
            picture.release();
            canvas.set_draw_color(BG);
            canvas.clear();
        }
    }
    let (w, h) = (w as i32, h as i32);

    // The bars let a picture that reaches under them show through.
    canvas.set_blend_mode(BlendMode::Blend);
    canvas.set_draw_color(Color::RGBA(BAR.r, BAR.g, BAR.b, BAR_ALPHA));
    canvas.fill_rect(Rect::new(0, 0, w as u32, HEADER_H as u32))?;
    canvas.fill_rect(Rect::new(0, h - FOOTER_H, w as u32, FOOTER_H as u32))?;
    canvas.set_blend_mode(BlendMode::None);

    tile_view::draw_path(canvas, text, nav::join_path(path), path, w - 2 * PAD);
    let (footer, color) = view.footer();
    let footer_y = h - FOOTER_H + tile_view::center(FOOTER_H, text.line_height(SMALL_PX));
    text.draw(canvas, footer, SMALL_PX, color, PAD, footer_y);

    if view.frame().is_none() {
        match view.error() {
            Some(error) => tile_view::draw_lines(canvas, text, error, ERROR, w, h),
            None => tile_view::draw_lines(canvas, text, CONNECTING, DIM, w, h),
        }
    }

    canvas.present();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> camera::Event {
        camera::Event::Frame { width: 2, height: 1, rgb: vec![0; 6] }
    }

    fn failed() -> camera::Event {
        camera::Event::Failed("Home Assistant returned HTTP 404".into())
    }

    /// A view without a source, opened at the returned time.
    fn view() -> (View, Instant) {
        let start = Instant::now();
        (View::open(None, "camera.front_door", "Front door camera", start), start)
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn a_1920_x_1080_frame_is_1024_x_576_centred() {
        assert_eq!(fit(1920, 1080, 1024, 768), Rect::new(0, 96, 1024, 576));
        assert_eq!(fit(1280, 720, 1024, 768), Rect::new(0, 96, 1024, 576));
        // A small picture is enlarged the same way.
        assert_eq!(fit(320, 180, 1024, 768), Rect::new(0, 96, 1024, 576));
    }

    #[test]
    fn a_4_to_3_frame_fills_the_screen() {
        assert_eq!(fit(640, 480, 1024, 768), Rect::new(0, 0, 1024, 768));
        assert_eq!(fit(2048, 1536, 1024, 768), Rect::new(0, 0, 1024, 768));
    }

    #[test]
    fn a_portrait_frame_gets_side_bars() {
        assert_eq!(fit(1080, 1920, 1024, 768), Rect::new(296, 0, 432, 768));
        assert_eq!(fit(768, 768, 1024, 768), Rect::new(128, 0, 768, 768));
    }

    #[test]
    fn the_picture_never_leaves_the_area() {
        for (fw, fh) in [(1920, 1080), (1, 5000), (5000, 1), (3, 2), (1023, 767), (1025, 769), (4096, 4096)] {
            let rect = fit(fw, fh, 1024, 768);
            assert!(rect.x() >= 0 && rect.y() >= 0, "{fw}x{fh}: {rect:?}");
            assert!(rect.right() <= 1024 && rect.bottom() <= 768, "{fw}x{fh}: {rect:?}");
            // It touches two opposite edges of the area.
            assert!(rect.width() == 1024 || rect.height() == 768, "{fw}x{fh}: {rect:?}");
        }
    }

    #[test]
    fn zero_sizes_do_not_panic() {
        for (fw, fh, aw, ah) in [(0, 0, 1024, 768), (1920, 0, 1024, 768), (0, 1080, 1024, 768)] {
            let rect = fit(fw, fh, aw, ah);
            assert!(rect.right() <= 1024 && rect.bottom() <= 768);
        }
        fit(1920, 1080, 0, 0);
        fit(1920, 1080, 0, 768);
        fit(1920, 1080, 1024, 0);
        fit(0, 0, 0, 0);
    }

    #[test]
    fn the_view_connects_until_a_frame_or_the_failure_arrives() {
        let (mut view, start) = view();
        assert!(!view.settled());
        assert_eq!(view.footer(), (HINTS, DIM));
        assert_eq!((view.entity(), view.name()), ("camera.front_door", "Front door camera"));
        // Without a picture nothing is overdue, however long it takes.
        assert!(!view.tick(None, start + secs(60)));
        assert!(!view.is_stale());

        assert!(view.take(frame(), start + secs(61)));
        assert!(view.settled());
        let shown = view.frame().unwrap();
        assert_eq!((shown.width, shown.height, shown.rgb.len()), (2, 1, 6));
        assert_eq!(view.footer(), (HINTS, DIM));
    }

    #[test]
    fn every_frame_gets_a_serial_of_its_own() {
        let (mut view, start) = view();
        view.take(frame(), start);
        let first = view.frame().unwrap().serial;
        view.take(frame(), start);
        assert_ne!(view.frame().unwrap().serial, first);
        assert_ne!(first, 0);
    }

    #[test]
    fn a_failure_before_any_frame_is_err_06_and_x_retries() {
        let (mut view, start) = view();
        assert!(view.take(failed(), start + secs(1)));
        assert_eq!(view.error(), Some("Cannot show camera: Home Assistant returned HTTP 404"));
        assert!(view.settled());
        assert!(view.frame().is_none());
        assert_eq!(view.footer(), (ERROR_HINTS, DIM));
        // The error stays until X.
        assert!(!view.tick(None, start + secs(30)));
        assert!(view.error().is_some());

        view.retry(None, start + secs(31));
        assert_eq!(view.error(), None);
        assert!(!view.settled());
        assert_eq!(view.footer(), (HINTS, DIM));
        // A frame after the retry is shown.
        view.take(frame(), start + secs(32));
        assert!(view.frame().is_some() && view.error().is_none());
    }

    #[test]
    fn no_frame_for_10_s_is_reported_until_the_next_frame() {
        let (mut view, start) = view();
        view.take(frame(), start);
        assert!(!view.tick(None, start + Duration::from_millis(9900)));
        assert!(!view.is_stale());

        assert!(view.tick(None, start + secs(10)));
        assert!(view.is_stale());
        assert_eq!(view.footer(), (STALE, ERROR));
        // The picture stays on screen, and it is not an error.
        assert!(view.frame().is_some() && view.error().is_none());
        // Reported once; the source is opened again only 10 s later.
        assert!(!view.tick(None, start + secs(11)));
        assert!(!view.overdue(start + secs(19)));
        assert!(view.overdue(start + secs(20)));
        assert!(!view.tick(None, start + secs(20)));
        assert!(view.is_stale());

        assert!(view.take(frame(), start + secs(21)));
        assert!(!view.is_stale());
        assert_eq!(view.footer(), (HINTS, DIM));
        assert!(!view.tick(None, start + secs(30)));
        assert!(view.tick(None, start + secs(31)));
    }

    #[test]
    fn a_failure_while_a_picture_is_shown_keeps_the_picture() {
        let (mut view, start) = view();
        view.take(frame(), start);
        assert!(view.take(failed(), start + secs(1)));
        assert!(view.frame().is_some());
        assert_eq!(view.error(), None);
        assert_eq!(view.footer(), (STALE, ERROR));
        // Connecting again waits for the usual time.
        assert!(!view.overdue(start + secs(9)));
        assert!(view.overdue(start + secs(10)));
    }

    #[test]
    fn x_on_a_shown_picture_keeps_it_and_starts_the_wait_again() {
        let (mut view, start) = view();
        view.take(frame(), start);
        view.retry(None, start + secs(8));
        assert!(view.frame().is_some());
        assert!(!view.tick(None, start + secs(17)));
        assert!(view.tick(None, start + secs(18)));
    }
}
