mod config;
mod ha;
mod text;

use sdl2::{
    event::Event,
    joystick::HatState,
    keyboard::Keycode,
    pixels::{Color, PixelFormatEnum},
    rect::Rect,
    render::WindowCanvas,
    surface::Surface,
};
use std::{
    env,
    time::{Duration, Instant},
};
use text::Text;

// Raw joystick button numbers of the TrimUI pad (tg5040 platform), matching
// what MinUI/NextUI use. The d-pad reports as hat 0.
const JOY_B: u8 = 0;
const JOY_A: u8 = 1;
const JOY_X: u8 = 3;
const JOY_L1: u8 = 4;
const JOY_R1: u8 = 5;
const JOY_MENU: u8 = 8;

const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_INTERVAL: Duration = Duration::from_millis(80);

const HEADER_H: i32 = 84;
const FOOTER_H: i32 = 60;
const ROW_H: i32 = 78;
const PAD: i32 = 28;
const TITLE_PX: u32 = 40;
const ROW_PX: u32 = 38;
const SMALL_PX: u32 = 28;

const BG: Color = Color::RGB(18, 20, 26);
const BAR: Color = Color::RGB(28, 32, 42);
const SELECTED: Color = Color::RGB(38, 84, 150);
const FG: Color = Color::RGB(236, 236, 240);
const DIM: Color = Color::RGB(140, 146, 162);
const ON: Color = Color::RGB(255, 200, 60);
const ERROR: Color = Color::RGB(240, 96, 96);

#[derive(Clone, Copy)]
enum Action {
    Up,
    Down,
    PageUp,
    PageDown,
    Activate,
    Refresh,
    Quit,
}

struct App {
    entities: Vec<ha::Entity>,
    selected: usize,
    top: usize,
    /// Rows that fit on screen.
    rows: usize,
    status: String,
    error: Option<String>,
    /// True once the first reply (or failure) from Home Assistant arrived.
    loaded: bool,
}

impl App {
    fn move_by(&mut self, delta: isize) {
        let last = self.entities.len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
        if self.selected < self.top {
            self.top = self.selected;
        } else if self.selected >= self.top + self.rows {
            self.top = self.selected + 1 - self.rows;
        }
    }

    fn apply(&mut self, update: ha::Update) {
        self.loaded = true;
        match update {
            ha::Update::States(entities) => {
                // Keep the cursor on the same entity even if the list changed.
                let current = self.entities.get(self.selected).map(|e| e.id.clone());
                self.entities = entities;
                if let Some(pos) = current.and_then(|id| self.entities.iter().position(|e| e.id == id)) {
                    self.selected = pos;
                }
                self.move_by(0);
                self.status = format!("{} entities", self.entities.len());
                self.error = None;
            }
            ha::Update::Error(message) => self.error = Some(message),
        }
    }
}

fn state_label(entity: &ha::Entity) -> (&str, Color) {
    let domain = entity.id.split('.').next().unwrap_or("");
    match (domain, entity.state.as_str()) {
        // Their state is just the time they last ran.
        ("scene" | "button" | "input_button", _) => ("run", DIM),
        (_, "on" | "open" | "unlocked" | "playing") => (entity.state.as_str(), ON),
        (_, "unavailable" | "unknown") => (entity.state.as_str(), ERROR),
        _ => (entity.state.as_str(), DIM),
    }
}

/// Greedy word wrap to `max_w` pixels.
fn wrap(text: &mut Text, s: &str, px: u32, max_w: u32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in s.split_whitespace() {
        let line = lines.last_mut().unwrap();
        let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if line.is_empty() || text.width(&candidate, px) <= max_w {
            *line = candidate;
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}

fn draw(canvas: &mut WindowCanvas, text: &mut Text, app: &App) -> Result<(), String> {
    let (w, h) = canvas.output_size()?;
    let (w, h) = (w as i32, h as i32);
    let center = |bar_h: i32, line_h: u32| (bar_h - line_h as i32) / 2;

    canvas.set_draw_color(BG);
    canvas.clear();

    // Header: title on the left, status on the right.
    canvas.set_draw_color(BAR);
    canvas.fill_rect(Rect::new(0, 0, w as u32, HEADER_H as u32))?;
    text.draw(canvas, "Home Assistant", TITLE_PX, FG, PAD, center(HEADER_H, text.line_height(TITLE_PX)));
    let status_w = text.width(&app.status, SMALL_PX) as i32;
    let status_y = center(HEADER_H, text.line_height(SMALL_PX));
    text.draw(canvas, &app.status, SMALL_PX, DIM, w - PAD - status_w, status_y);

    // Entity list.
    let row_text_y = center(ROW_H, text.line_height(ROW_PX));
    for (slot, (index, entity)) in app.entities.iter().enumerate().skip(app.top).take(app.rows).enumerate() {
        let y = HEADER_H + slot as i32 * ROW_H;
        if index == app.selected {
            canvas.set_draw_color(SELECTED);
            canvas.fill_rect(Rect::new(0, y, w as u32, ROW_H as u32))?;
        }
        let (label, color) = state_label(entity);
        let label_w = text.width(label, ROW_PX) as i32;
        text.draw(canvas, label, ROW_PX, color, w - PAD - label_w, y + row_text_y);

        // Clip long names so they never run into the state label.
        let name_w = (w - 3 * PAD - label_w).max(0) as u32;
        canvas.set_clip_rect(Rect::new(PAD, y, name_w, ROW_H as u32));
        text.draw(canvas, &entity.name, ROW_PX, FG, PAD, y + row_text_y);
        canvas.set_clip_rect(None);
    }

    // With nothing to list, use the body for the reason.
    if app.entities.is_empty() {
        let (message, color) = match &app.error {
            Some(e) => (e.as_str(), ERROR),
            None if app.loaded => ("No entities in the configured domains.", DIM),
            None => ("Connecting…", DIM),
        };
        let line_h = text.line_height(ROW_PX) as i32 + 8;
        for (i, line) in wrap(text, message, ROW_PX, (w - 2 * PAD) as u32).iter().enumerate() {
            text.draw(canvas, line, ROW_PX, color, PAD, HEADER_H + PAD + i as i32 * line_h);
        }
    }

    // Footer: button hints, or the latest error while a stale list is shown.
    canvas.set_draw_color(BAR);
    canvas.fill_rect(Rect::new(0, h - FOOTER_H, w as u32, FOOTER_H as u32))?;
    let (footer, color) = match &app.error {
        Some(e) if !app.entities.is_empty() => (e.as_str(), ERROR),
        _ => ("A  toggle      X  refresh      L1/R1  page      B  exit", DIM),
    };
    canvas.set_clip_rect(Rect::new(PAD, h - FOOTER_H, (w - 2 * PAD) as u32, FOOTER_H as u32));
    text.draw(canvas, footer, SMALL_PX, color, PAD, h - FOOTER_H + center(FOOTER_H, text.line_height(SMALL_PX)));
    canvas.set_clip_rect(None);

    canvas.present();
    Ok(())
}

fn save_screenshot(canvas: &WindowCanvas, path: &str) -> Result<(), String> {
    let (w, h) = canvas.output_size()?;
    let mut pixels = canvas.read_pixels(None, PixelFormatEnum::RGB24)?;
    let surface = Surface::from_data(&mut pixels, w, h, w * 3, PixelFormatEnum::RGB24)?;
    surface.save_bmp(path)
}

fn run() -> Result<(), String> {
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let joystick = sdl.joystick()?;

    let window = video.window("hhha", 1024, 768).build().map_err(|e| e.to_string())?;
    let mut canvas = window.into_canvas().build().map_err(|e| e.to_string())?;
    sdl.mouse().show_cursor(false);
    let mut text = Text::new(canvas.texture_creator());

    // Joysticks only deliver events while their handle is alive.
    let _pads: Vec<_> = (0..joystick.num_joysticks()?).filter_map(|i| joystick.open(i).ok()).collect();

    let (_, height) = canvas.output_size()?;
    let mut app = App {
        entities: Vec::new(),
        selected: 0,
        top: 0,
        rows: ((height as i32 - HEADER_H - FOOTER_H) / ROW_H).max(1) as usize,
        status: String::new(),
        error: None,
        loaded: false,
    };

    let link = match config::load() {
        Ok(cfg) => Some(ha::spawn(cfg)),
        Err(e) => {
            app.error = Some(e);
            None
        }
    };

    // Debug aid: render one frame after the first reply, save it and exit.
    let screenshot = env::var("HHHA_SCREENSHOT").ok();

    let mut events = sdl.event_pump()?;
    let mut held: Option<(Action, Instant)> = None;
    let mut dirty = true;

    'main: loop {
        // Sleep in SDL until there is input; wake periodically for updates
        // from the worker and for d-pad auto-repeat.
        let timeout_ms = if held.is_some() { 20 } else { 150 };
        let first = events.wait_event_timeout(timeout_ms);
        let mut actions = Vec::new();

        for event in first.into_iter().chain(events.poll_iter()) {
            match event {
                Event::Quit { .. } => break 'main,
                Event::Window { .. } => dirty = true,
                Event::KeyDown { keycode: Some(key), .. } => actions.extend(match key {
                    Keycode::Up => Some(Action::Up),
                    Keycode::Down => Some(Action::Down),
                    Keycode::PageUp | Keycode::Left => Some(Action::PageUp),
                    Keycode::PageDown | Keycode::Right => Some(Action::PageDown),
                    Keycode::Return | Keycode::Space => Some(Action::Activate),
                    Keycode::R => Some(Action::Refresh),
                    Keycode::Escape => Some(Action::Quit),
                    _ => None,
                }),
                Event::JoyButtonDown { button_idx, .. } => {
                    // Logged so unknown buttons can be identified from the device log.
                    println!("joy button {button_idx}");
                    actions.extend(match button_idx {
                        JOY_A => Some(Action::Activate),
                        JOY_X => Some(Action::Refresh),
                        JOY_L1 => Some(Action::PageUp),
                        JOY_R1 => Some(Action::PageDown),
                        JOY_B | JOY_MENU => Some(Action::Quit),
                        _ => None,
                    });
                }
                Event::JoyHatMotion { state, .. } => {
                    let action = match state {
                        HatState::Up => Some(Action::Up),
                        HatState::Down => Some(Action::Down),
                        HatState::Left => Some(Action::PageUp),
                        HatState::Right => Some(Action::PageDown),
                        _ => None,
                    };
                    actions.extend(action);
                    held = action.map(|a| (a, Instant::now() + REPEAT_DELAY));
                }
                _ => {}
            }
        }

        if let Some((action, due)) = &mut held {
            if Instant::now() >= *due {
                actions.push(*action);
                *due += REPEAT_INTERVAL;
            }
        }

        for action in actions {
            dirty = true;
            let page = app.rows as isize;
            match action {
                Action::Quit => break 'main,
                Action::Up => app.move_by(-1),
                Action::Down => app.move_by(1),
                Action::PageUp => app.move_by(-page),
                Action::PageDown => app.move_by(page),
                Action::Activate => {
                    if let (Some((tx, _)), Some(entity)) = (&link, app.entities.get(app.selected)) {
                        let _ = tx.send(ha::Cmd::Activate(entity.id.clone()));
                        app.status = "Sending…".into();
                    }
                }
                Action::Refresh => {
                    if let Some((tx, _)) = &link {
                        let _ = tx.send(ha::Cmd::Refresh);
                        app.status = "Refreshing…".into();
                    }
                }
            }
        }

        if let Some((_, rx)) = &link {
            for update in rx.try_iter() {
                app.apply(update);
                dirty = true;
            }
        }

        if dirty {
            draw(&mut canvas, &mut text, &app)?;
            dirty = false;
        }

        if let Some(path) = &screenshot {
            if app.loaded || link.is_none() {
                save_screenshot(&canvas, path)?;
                break;
            }
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("hhha: {e}");
        std::process::exit(1);
    }
}
