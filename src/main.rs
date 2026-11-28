mod action;
mod cache;
mod config;
mod ha;
mod icons;
mod layout;
mod list_view;
mod nav;
mod shapes;
mod text;
mod theme;
mod tile_view;

use action::Confirm;
use layout::{Item, Layout};
use nav::{Dir, Nav};
use sdl2::{
    event::Event,
    joystick::HatState,
    keyboard::Keycode,
    pixels::PixelFormatEnum,
    render::WindowCanvas,
    surface::Surface,
};
use shapes::Shapes;
use std::{
    collections::HashMap,
    env,
    sync::mpsc::Sender,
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
/// How long a toggled tile shows the state it was switched to while Home
/// Assistant still reports the old one (a Hue room group follows its bulbs
/// late). After that the tile shows what Home Assistant says.
const EXPECT_WINDOW: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
enum Action {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Activate,
    Refresh,
    /// B: up one folder; exits where there is nothing to go back to.
    Back,
    Quit,
}

impl Action {
    /// The action of a button as named in `HHHA_KEYS`.
    fn from_name(name: &str) -> Option<Action> {
        Some(match name {
            "up" => Action::Up,
            "down" => Action::Down,
            "left" => Action::Left,
            "right" => Action::Right,
            "l1" => Action::PageUp,
            "r1" => Action::PageDown,
            "a" => Action::Activate,
            "x" => Action::Refresh,
            "b" => Action::Back,
            "menu" => Action::Quit,
            _ => return None,
        })
    }
}

struct App {
    /// What Home Assistant reported last: the entities of the flat list in
    /// display order, or those the layout refers to.
    entities: Vec<ha::Entity>,
    /// Flat list: the selected row.
    selected: usize,
    top: usize,
    /// Rows that fit on screen.
    rows: usize,
    status: String,
    error: Option<String>,
    /// True when `layout_url` is set: tiles are shown, never the flat list.
    layout_mode: bool,
    /// The tile layout, when `layout_url` is set and a layout could be loaded.
    layout: Option<Layout>,
    /// The open folder and selected tile of `layout`.
    nav: Nav,
    /// Why the layout is missing or not the latest one.
    notice: Option<String>,
    /// True once the first reply (or failure) from Home Assistant arrived.
    loaded: bool,
    /// The risky action waiting for its second A press (BR-02).
    confirm: Confirm,
    /// Entities just toggled: the state A switched them to, shown at once and
    /// until Home Assistant reports it or the time given here.
    expected: HashMap<String, (String, Instant)>,
}

impl App {
    /// An app that has heard nothing yet, with `rows` rows in the flat list.
    fn new(rows: usize) -> App {
        App {
            entities: Vec::new(),
            selected: 0,
            top: 0,
            rows,
            status: String::new(),
            error: None,
            layout_mode: false,
            layout: None,
            nav: Nav::default(),
            notice: None,
            loaded: false,
            confirm: Confirm::default(),
            expected: HashMap::new(),
        }
    }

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
        match update {
            ha::Update::Layout { layout, notice } => {
                match (&self.layout, &layout) {
                    (Some(old), Some(new)) => self.nav.retarget(old, new),
                    _ => self.nav = Nav::default(),
                }
                self.layout = layout;
                self.notice = notice;
            }
            ha::Update::States(entities) => {
                self.loaded = true;
                // Keep the cursor on the same entity even if the list changed.
                let current = self.entities.get(self.selected).map(|e| e.id.clone());
                self.entities = entities;
                self.keep_expected(Instant::now());
                if let Some(pos) = current.and_then(|id| self.entities.iter().position(|e| e.id == id)) {
                    self.selected = pos;
                }
                self.move_by(0);
                self.status = format!("{} entities", self.entities.len());
                self.error = None;
            }
            ha::Update::Error(message) => {
                self.loaded = true;
                self.expected.clear();
                self.error = Some(message);
            }
        }
    }

    /// A on the entity `id`: sends the action for its domain and state
    /// (BR-01), a risky one only on the second press (BR-02). Nothing happens
    /// for an entity Home Assistant does not report or that has no action.
    /// Returns true when a command was sent.
    fn activate(&mut self, id: &str, now: Instant, tx: Option<&Sender<ha::Cmd>>) -> bool {
        // Whatever was asked before, only a second press on `id` keeps it.
        let confirming = self.confirm.waits_for(id, now);
        let state = self.entities.iter().find(|e| e.id == id).map(|e| e.state.as_str());
        let Some(action) = state.and_then(|state| action::for_entity(id, state)) else {
            self.confirm.cancel();
            return false;
        };
        if action.risky {
            if !self.confirm.press(id, action.verb, now) {
                return false;
            }
        } else {
            self.confirm.cancel();
            // The entity changed state since the first press: what the user
            // confirmed is no longer what A would do.
            if confirming {
                return false;
            }
        }
        let cmd = ha::Cmd::Activate { entity: id.to_owned(), domain: action.domain, service: action.service };
        let sent = tx.is_some_and(|tx| tx.send(cmd).is_ok());
        if sent && action.service == "toggle" {
            self.expect_toggled(id, now);
        }
        sent
    }

    /// Shows the entity `id`, just toggled, as switched over without waiting
    /// for Home Assistant. Only for plain on/off states.
    fn expect_toggled(&mut self, id: &str, now: Instant) {
        let Some(entity) = self.entities.iter_mut().find(|e| e.id == id) else { return };
        let flipped = match entity.state.as_str() {
            "on" => "off",
            "off" => "on",
            _ => return,
        };
        entity.state = flipped.to_string();
        self.expected.insert(id.to_owned(), (flipped.to_string(), now + EXPECT_WINDOW));
    }

    /// After new states arrived: an expectation Home Assistant now confirms,
    /// or whose time is up, is dropped; the others still override the state.
    fn keep_expected(&mut self, now: Instant) {
        let entities = &mut self.entities;
        self.expected.retain(|id, (state, until)| {
            match entities.iter_mut().find(|e| &e.id == id) {
                Some(entity) if entity.state != *state && now < *until && matches!(entity.state.as_str(), "on" | "off") => {
                    entity.state = state.clone();
                    true
                }
                _ => false,
            }
        });
    }

    /// Carries out one input action at the time `now`; commands for Home
    /// Assistant go to `tx`. Returns false when the app should exit.
    fn handle(&mut self, action: Action, tx: Option<&Sender<ha::Cmd>>, now: Instant) -> bool {
        let send = |cmd| {
            if let Some(tx) = tx {
                let _ = tx.send(cmd);
            }
            tx.is_some()
        };
        // Any input other than the second A cancels a pending confirmation.
        if !matches!(action, Action::Activate) {
            self.confirm.cancel();
        }
        match action {
            Action::Quit => return false,
            Action::Refresh => {
                if send(ha::Cmd::Reload) {
                    self.status = "Refreshing…".into();
                }
                return true;
            }
            _ => {}
        }

        if let Some(layout) = &self.layout {
            match action {
                Action::Up => self.nav.move_dir(layout, Dir::Up),
                Action::Down => self.nav.move_dir(layout, Dir::Down),
                Action::Left => self.nav.move_dir(layout, Dir::Left),
                Action::Right => self.nav.move_dir(layout, Dir::Right),
                Action::PageUp => self.nav.page_by(layout, -1),
                Action::PageDown => self.nav.page_by(layout, 1),
                Action::Activate => {
                    // A on a folder opens it; on a control it runs the
                    // action of its domain. Sensors do nothing.
                    match self.nav.enter(layout) {
                        Some(Item::Control { entity, .. }) => {
                            let entity = entity.clone();
                            self.activate(&entity, now, tx);
                        }
                        _ => self.confirm.cancel(),
                    }
                }
                Action::Back => return self.nav.back(),
                Action::Refresh | Action::Quit => {}
            }
        } else if self.layout_mode {
            // The full-screen message: nothing to move in.
            return !matches!(action, Action::Back);
        } else {
            let page = self.rows as isize;
            match action {
                Action::Up => self.move_by(-1),
                Action::Down => self.move_by(1),
                Action::Left | Action::PageUp => self.move_by(-page),
                Action::Right | Action::PageDown => self.move_by(page),
                Action::Activate => {
                    match self.entities.get(self.selected).map(|e| e.id.clone()) {
                        Some(id) => {
                            if self.activate(&id, now, tx) {
                                self.status = "Sending…".into();
                            }
                        }
                        None => self.confirm.cancel(),
                    }
                }
                Action::Back => return false,
                Action::Refresh | Action::Quit => {}
            }
        }
        true
    }
}

/// Draws the view that fits the state: tiles when there is a layout, the
/// reason when there should be one but is not, the flat list otherwise.
fn draw(canvas: &mut WindowCanvas, text: &mut Text, shapes: &mut Shapes, app: &App) -> Result<(), String> {
    match (&app.layout, &app.notice) {
        (Some(layout), _) => tile_view::draw(canvas, text, shapes, app, layout),
        (None, Some(notice)) if app.layout_mode => tile_view::draw_message(canvas, text, notice, theme::ERROR),
        (None, None) if app.layout_mode => tile_view::draw_message(canvas, text, "Connecting…", theme::DIM),
        (None, _) => list_view::draw(canvas, text, app),
    }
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
    let mut shapes = Shapes::new(canvas.texture_creator());

    // Joysticks only deliver events while their handle is alive.
    let _pads: Vec<_> = (0..joystick.num_joysticks()?).filter_map(|i| joystick.open(i).ok()).collect();

    let (_, height) = canvas.output_size()?;
    let mut app = App::new(list_view::rows(height));

    let link = match config::load() {
        Ok(cfg) => {
            app.layout_mode = cfg.layout_url.is_some();
            Some(ha::spawn(cfg, config::dir()))
        }
        Err(e) => {
            app.error = Some(e);
            None
        }
    };

    // Debug aids, both acting once the first reply from Home Assistant (or
    // its failure) arrived:
    // HHHA_KEYS=down,a,right  presses these buttons, in order. Names: up,
    //     down, left, right, a, b, x, l1, r1, menu. Used to reach a screen
    //     deeper in the layout before a screenshot.
    // HHHA_SCREENSHOT=out.bmp  saves the frame drawn after that and exits.
    let screenshot = env::var("HHHA_SCREENSHOT").ok();
    let mut replay: Option<Vec<Action>> = env::var("HHHA_KEYS").ok().map(|keys| {
        let names = keys.split(',').map(str::trim).filter(|name| !name.is_empty());
        names
            .filter_map(|name| {
                let action = Action::from_name(&name.to_ascii_lowercase());
                if action.is_none() {
                    eprintln!("HHHA_KEYS: unknown button `{name}`");
                }
                action
            })
            .collect()
    });

    let mut events = sdl.event_pump()?;
    let mut held: Option<(Action, Instant)> = None;
    let mut dirty = true;

    'main: loop {
        // Sleep in SDL until there is input; wake periodically for updates
        // from the worker and for d-pad auto-repeat, and when a pending
        // confirmation runs out, to take its hint off the footer.
        let mut timeout_ms = if held.is_some() { 20 } else { 150 };
        if let Some(deadline) = app.confirm.deadline() {
            let left = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
            timeout_ms = timeout_ms.min(left + 1);
        }
        let first = events.wait_event_timeout(timeout_ms);
        let mut actions = Vec::new();

        for event in first.into_iter().chain(events.poll_iter()) {
            match event {
                Event::Quit { .. } => break 'main,
                Event::Window { .. } => dirty = true,
                Event::KeyDown { keycode: Some(key), .. } => actions.extend(match key {
                    Keycode::Up => Some(Action::Up),
                    Keycode::Down => Some(Action::Down),
                    Keycode::Left => Some(Action::Left),
                    Keycode::Right => Some(Action::Right),
                    Keycode::PageUp => Some(Action::PageUp),
                    Keycode::PageDown => Some(Action::PageDown),
                    Keycode::Return | Keycode::Space => Some(Action::Activate),
                    Keycode::R => Some(Action::Refresh),
                    Keycode::Backspace => Some(Action::Back),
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
                        JOY_B => Some(Action::Back),
                        JOY_MENU => Some(Action::Quit),
                        _ => None,
                    });
                }
                Event::JoyHatMotion { state, .. } => {
                    let action = match state {
                        HatState::Up => Some(Action::Up),
                        HatState::Down => Some(Action::Down),
                        HatState::Left => Some(Action::Left),
                        HatState::Right => Some(Action::Right),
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

        if let Some((_, rx)) = &link {
            for update in rx.try_iter() {
                app.apply(update);
                dirty = true;
            }
        }

        let ready = app.loaded || link.is_none();
        if ready {
            actions.extend(replay.take().unwrap_or_default());
        }

        let now = Instant::now();
        if app.confirm.expire(now) {
            dirty = true;
        }
        for action in actions {
            dirty = true;
            if !app.handle(action, link.as_ref().map(|(tx, _)| tx), now) {
                break 'main;
            }
        }

        if dirty {
            draw(&mut canvas, &mut text, &mut shapes, &app)?;
            dirty = false;
        }

        if let Some(path) = &screenshot {
            if ready {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Receiver};

    /// Tiles in a row: a locked lock, an unlocked one, a closed cover, a
    /// light, a sensor on the light, a light Home Assistant does not report,
    /// a jammed lock.
    const LAYOUT: &str = r#"{"version": 1, "items": [
        {"type": "control", "entity": "lock.front"},
        {"type": "control", "entity": "lock.back"},
        {"type": "control", "entity": "cover.garage"},
        {"type": "control", "entity": "light.kitchen"},
        {"type": "sensor", "entity": "light.kitchen"},
        {"type": "control", "entity": "light.gone"},
        {"type": "control", "entity": "lock.cellar"}
    ]}"#;
    const STATES: [(&str, &str); 5] = [
        ("lock.front", "locked"),
        ("lock.back", "unlocked"),
        ("cover.garage", "closed"),
        ("light.kitchen", "off"),
        ("lock.cellar", "jammed"),
    ];

    fn entities(states: &[(&str, &str)]) -> Vec<ha::Entity> {
        let entity = |&(id, state): &(&str, &str)| ha::Entity {
            id: id.into(),
            name: id.into(),
            state: state.into(),
            icon: None,
            unit: None,
        };
        states.iter().map(entity).collect()
    }

    /// An app showing `LAYOUT` with tile `selected` selected, the channel its
    /// commands arrive on, and the time of its inputs.
    struct Bench {
        app: App,
        tx: Sender<ha::Cmd>,
        rx: Receiver<ha::Cmd>,
        start: Instant,
    }

    impl Bench {
        fn tiles(selected: usize) -> Bench {
            let mut bench = Bench::list(selected);
            bench.app.layout_mode = true;
            bench.app.layout = Some(layout::parse(LAYOUT).unwrap());
            for _ in 0..selected / nav::COLS {
                bench.press(Action::Down, 0);
            }
            for _ in 0..selected % nav::COLS {
                bench.press(Action::Right, 0);
            }
            assert_eq!(bench.app.nav.selected(), selected);
            bench
        }

        /// The flat list of the same entities with row `selected` selected.
        fn list(selected: usize) -> Bench {
            let (tx, rx) = mpsc::channel();
            let mut app = App::new(8);
            app.apply(ha::Update::States(entities(&STATES)));
            app.selected = selected;
            Bench { app, tx, rx, start: Instant::now() }
        }

        /// `action` at `ms` after the start; the service calls it sent.
        fn press(&mut self, action: Action, ms: u64) -> Vec<(String, &'static str, &'static str)> {
            let now = self.start + Duration::from_millis(ms);
            self.app.confirm.expire(now);
            assert!(self.app.handle(action, Some(&self.tx), now));
            let sent = self.rx.try_iter().filter_map(|cmd| match cmd {
                ha::Cmd::Activate { entity, domain, service } => Some((entity, domain, service)),
                _ => None,
            });
            sent.collect()
        }

        fn a(&mut self, ms: u64) -> Vec<(String, &'static str, &'static str)> {
            self.press(Action::Activate, ms)
        }

        fn footer(&self) -> Option<String> {
            self.app.confirm.prompt()
        }
    }

    fn call(entity: &str, domain: &'static str, service: &'static str) -> Vec<(String, &'static str, &'static str)> {
        vec![(entity.to_string(), domain, service)]
    }

    fn state_of(app: &App, id: &str) -> String {
        app.entities.iter().find(|e| e.id == id).unwrap().state.clone()
    }

    #[test]
    fn toggled_tile_shows_the_new_state_at_once_and_until_home_assistant_agrees() {
        let mut bench = Bench::tiles(3);
        let at = |ms| bench.start + Duration::from_millis(ms);
        let (late, confirmed, never) = (at(1000), at(2000), at(9000));
        assert_eq!(bench.a(0), call("light.kitchen", "homeassistant", "toggle"));
        assert_eq!(state_of(&bench.app, "light.kitchen"), "on");

        // Home Assistant still reports the old state: the tile stays switched.
        bench.app.entities = entities(&STATES);
        bench.app.keep_expected(late);
        assert_eq!(state_of(&bench.app, "light.kitchen"), "on");

        // It reports the new one: nothing is expected any more.
        bench.app.entities = entities(&[("light.kitchen", "on")]);
        bench.app.keep_expected(confirmed);
        assert_eq!(state_of(&bench.app, "light.kitchen"), "on");
        assert!(bench.app.expected.is_empty());

        // A toggle Home Assistant never follows is shown only for a while.
        assert_eq!(bench.a(3000), call("light.kitchen", "homeassistant", "toggle"));
        assert_eq!(state_of(&bench.app, "light.kitchen"), "off");
        bench.app.entities = entities(&[("light.kitchen", "on")]);
        bench.app.keep_expected(never);
        assert_eq!(state_of(&bench.app, "light.kitchen"), "on");
        assert!(bench.app.expected.is_empty());
    }

    #[test]
    fn lock_keeps_its_reported_state_until_home_assistant_changes_it() {
        let mut bench = Bench::tiles(1);
        assert_eq!(bench.a(0), call("lock.back", "lock", "lock"));
        assert_eq!(state_of(&bench.app, "lock.back"), "unlocked");
        assert!(bench.app.expected.is_empty());
    }

    #[test]
    fn locked_lock_unlocks_on_the_second_a_within_3_s() {
        let mut bench = Bench::tiles(0);
        assert_eq!(bench.a(0), []);
        assert_eq!(bench.footer().as_deref(), Some("Press A again to unlock"));
        assert_eq!(bench.a(2900), call("lock.front", "lock", "unlock"));
        assert_eq!(bench.footer(), None);
    }

    #[test]
    fn second_a_after_3_s_only_asks_again() {
        let mut bench = Bench::tiles(0);
        assert_eq!(bench.a(0), []);
        assert_eq!(bench.a(3100), []);
        assert_eq!(bench.footer().as_deref(), Some("Press A again to unlock"));
        assert_eq!(bench.a(4000), call("lock.front", "lock", "unlock"));
    }

    #[test]
    fn unlocked_lock_locks_at_once() {
        let mut bench = Bench::tiles(1);
        assert_eq!(bench.a(0), call("lock.back", "lock", "lock"));
        assert_eq!(bench.footer(), None);
    }

    #[test]
    fn closed_cover_opens_on_the_second_a() {
        let mut bench = Bench::tiles(2);
        assert_eq!(bench.a(0), []);
        assert_eq!(bench.footer().as_deref(), Some("Press A again to open"));
        assert_eq!(bench.a(500), call("cover.garage", "cover", "open_cover"));
    }

    #[test]
    fn light_toggles_at_once() {
        let mut bench = Bench::tiles(3);
        assert_eq!(bench.a(0), call("light.kitchen", "homeassistant", "toggle"));
    }

    #[test]
    fn a_does_nothing_on_a_sensor_an_unreported_entity_or_a_jammed_lock() {
        for selected in [4, 5, 6] {
            let mut bench = Bench::tiles(selected);
            assert_eq!(bench.a(0), [], "tile {selected}");
            assert_eq!(bench.a(100), [], "tile {selected}");
            assert_eq!(bench.footer(), None, "tile {selected}");
        }
    }

    #[test]
    fn any_other_input_cancels_the_confirmation() {
        for other in [Action::Right, Action::Down, Action::Up, Action::PageDown, Action::Refresh] {
            let mut bench = Bench::tiles(0);
            assert_eq!(bench.a(0), []);
            bench.press(other, 100);
            assert_eq!(bench.footer(), None);
            // Back on the lock, A is a first press again.
            bench.app.nav = Nav::default();
            assert_eq!(bench.a(200), []);
            assert_eq!(bench.footer().as_deref(), Some("Press A again to unlock"));
        }
    }

    #[test]
    fn a_on_another_tile_does_not_confirm_the_first() {
        let mut bench = Bench::tiles(0);
        assert_eq!(bench.a(0), []);
        bench.press(Action::Right, 100);
        bench.press(Action::Right, 100);
        // The cover asks for itself; the lock is forgotten.
        assert_eq!(bench.a(200), []);
        assert_eq!(bench.footer().as_deref(), Some("Press A again to open"));
        bench.press(Action::Left, 300);
        bench.press(Action::Left, 300);
        assert_eq!(bench.a(400), []);
    }

    #[test]
    fn lock_that_got_unlocked_meanwhile_is_not_locked_by_the_second_a() {
        let mut bench = Bench::tiles(0);
        assert_eq!(bench.a(0), []);
        let mut states = STATES;
        states[0].1 = "unlocked";
        bench.app.apply(ha::Update::States(entities(&states)));
        assert_eq!(bench.a(500), []);
        assert_eq!(bench.footer(), None);
        // A fresh press does what the tile now shows.
        assert_eq!(bench.a(1000), call("lock.front", "lock", "lock"));
    }

    #[test]
    fn flat_list_uses_the_same_actions_and_confirmation() {
        let mut bench = Bench::list(3);
        assert_eq!(bench.a(0), call("light.kitchen", "homeassistant", "toggle"));
        assert_eq!(bench.app.status, "Sending…");

        let mut bench = Bench::list(2);
        assert_eq!(bench.a(0), []);
        assert_eq!(bench.footer().as_deref(), Some("Press A again to open"));
        bench.press(Action::Down, 100);
        bench.press(Action::Up, 200);
        assert_eq!(bench.a(300), []);
        assert_eq!(bench.a(400), call("cover.garage", "cover", "open_cover"));
    }
}
