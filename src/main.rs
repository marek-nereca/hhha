mod action;
mod cache;
mod camera;
mod camera_view;
mod config;
mod ha;
mod icons;
mod layout;
mod list_view;
mod mjpeg;
mod nav;
mod shapes;
mod text;
mod theme;
mod tile_view;

use action::Confirm;
use camera_view::Picture;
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
/// Longest sleep of the loop while a camera view is open, so that a new
/// picture is shown promptly. Without a view the loop sleeps as before.
const CAMERA_WAIT_MS: u32 = 30;
/// How long `HHHA_SCREENSHOT` waits for an open camera view to show a
/// picture or its failure, unless `HHHA_SCREENSHOT_WAIT` says otherwise.
const SCREENSHOT_WAIT_MS: u64 = 8000;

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
    /// The open camera view (F-03). While it is open it takes all input.
    camera: Option<camera_view::View>,
    /// What a camera view fetches its pictures with; `None` without a config.
    camera_link: Option<camera_view::Link>,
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
            camera: None,
            camera_link: None,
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

    /// A on the camera tile of `entity`: opens the camera view, unless Home
    /// Assistant does not report the entity or reports it as unavailable.
    /// `name` is the tile's own name, if it has one.
    fn open_camera(&mut self, entity: &str, name: Option<&str>, now: Instant) {
        let known = self.entities.iter().find(|e| e.id == entity);
        let Some(known) = known.filter(|e| !matches!(e.state.as_str(), "unavailable" | "unknown")) else {
            return;
        };
        let name = name.unwrap_or(&known.name);
        self.camera = Some(camera_view::View::open(self.camera_link.as_ref(), entity, name, now));
    }

    /// Takes what the open camera view's source delivered. True when the
    /// view has to be drawn again; false without a view.
    fn poll_camera(&mut self, now: Instant) -> bool {
        match &mut self.camera {
            Some(view) => view.tick(self.camera_link.as_ref(), now),
            None => false,
        }
    }

    /// Carries out one input action at the time `now`; commands for Home
    /// Assistant go to `tx`. Returns false when the app should exit.
    fn handle(&mut self, action: Action, tx: Option<&Sender<ha::Cmd>>, now: Instant) -> bool {
        // The camera view: B closes it, which ends its requests; X connects
        // again; MENU exits. Nothing else is acted on, and the folder and
        // selection behind the view stay as they are.
        if let Some(view) = &mut self.camera {
            match action {
                Action::Quit => return false,
                Action::Back => self.camera = None,
                Action::Refresh => view.retry(self.camera_link.as_ref(), now),
                _ => {}
            }
            return true;
        }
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
                    // action of its domain; on a camera it opens the camera
                    // view. Sensors do nothing.
                    match self.nav.enter(layout) {
                        Some(Item::Control { entity, .. }) => {
                            let entity = entity.clone();
                            self.activate(&entity, now, tx);
                        }
                        Some(Item::Camera { entity, name, .. }) => {
                            let (entity, name) = (entity.clone(), name.clone());
                            self.confirm.cancel();
                            self.open_camera(&entity, name.as_deref(), now);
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

/// Draws the view that fits the state: the camera view when one is open,
/// else tiles when there is a layout, the reason when there should be one
/// but is not, the flat list otherwise.
fn draw(
    canvas: &mut WindowCanvas,
    text: &mut Text,
    shapes: &mut Shapes,
    picture: &mut Picture,
    app: &App,
) -> Result<(), String> {
    if let Some(view) = &app.camera {
        // The path of the folder the tile is in, ending in the camera's name.
        let mut path = app.layout.as_ref().map(|layout| app.nav.path_names(layout)).unwrap_or_default();
        path.push(view.name());
        return camera_view::draw(canvas, text, picture, view, &path);
    }
    picture.release();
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
    let mut picture = Picture::new(canvas.texture_creator());

    // Joysticks only deliver events while their handle is alive.
    let _pads: Vec<_> = (0..joystick.num_joysticks()?).filter_map(|i| joystick.open(i).ok()).collect();

    let (_, height) = canvas.output_size()?;
    let mut app = App::new(list_view::rows(height));

    let link = match config::load() {
        Ok(cfg) => {
            app.layout_mode = cfg.layout_url.is_some();
            app.camera_link = Some(camera_view::Link::new(&cfg.url, &cfg.token));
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
    //     When the buttons opened a camera view, it first waits for the
    //     view's first picture or its failure, at most
    //     HHHA_SCREENSHOT_WAIT milliseconds (default 8000; 0 captures
    //     `Connecting…`).
    let screenshot = env::var("HHHA_SCREENSHOT").ok();
    let screenshot_wait = env::var("HHHA_SCREENSHOT_WAIT").ok().and_then(|ms| ms.trim().parse().ok());
    let screenshot_wait = Duration::from_millis(screenshot_wait.unwrap_or(SCREENSHOT_WAIT_MS));
    let mut screenshot_due: Option<Instant> = None;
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
        if app.camera.is_some() {
            timeout_ms = timeout_ms.min(CAMERA_WAIT_MS);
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

        if app.poll_camera(Instant::now()) {
            dirty = true;
        }

        // The capture is due once Home Assistant answered and an open camera
        // view has something to show, or waited long enough for it.
        let mut capture = false;
        if screenshot.is_some() && ready {
            let due = *screenshot_due.get_or_insert(now + screenshot_wait);
            capture = app.camera.as_ref().is_none_or(|view| view.settled()) || Instant::now() >= due;
        }

        if dirty || capture {
            draw(&mut canvas, &mut text, &mut shapes, &mut picture, &app)?;
            dirty = false;
        }

        if let (Some(path), true) = (&screenshot, capture) {
            save_screenshot(&canvas, path)?;
            break;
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
    use camera::tests::{get, Mock, SNAPSHOT, STREAM};
    use camera_view::{Link, View};
    use std::{
        net::TcpListener,
        sync::mpsc::{self, Receiver},
        thread,
    };

    /// Tiles in a row: a locked lock, an unlocked one, a closed cover, a
    /// light, a sensor on the light, a light Home Assistant does not report,
    /// a jammed lock, a camera, a camera Home Assistant does not report.
    const LAYOUT: &str = r#"{"version": 1, "items": [
        {"type": "control", "entity": "lock.front"},
        {"type": "control", "entity": "lock.back"},
        {"type": "control", "entity": "cover.garage"},
        {"type": "control", "entity": "light.kitchen"},
        {"type": "sensor", "entity": "light.kitchen"},
        {"type": "control", "entity": "light.gone"},
        {"type": "control", "entity": "lock.cellar"},
        {"type": "camera", "entity": "camera.front_door"},
        {"type": "camera", "entity": "camera.gone"}
    ]}"#;
    const STATES: [(&str, &str); 6] = [
        ("lock.front", "locked"),
        ("lock.back", "unlocked"),
        ("cover.garage", "closed"),
        ("light.kitchen", "off"),
        ("lock.cellar", "jammed"),
        ("camera.front_door", "idle"),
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

        /// The camera tile selected, with camera views fetching from `url`.
        fn camera(url: &str) -> Bench {
            let mut bench = Bench::tiles(CAMERA_TILE);
            bench.app.camera_link = Some(Link::new(url, "secret-token"));
            bench
        }

        fn view(&self) -> &View {
            self.app.camera.as_ref().expect("no camera view is open")
        }

        /// Does what the event loop does for an open camera view, until
        /// `done` says so or `limit` has passed; whether `done` did.
        fn wait(&mut self, limit: Duration, done: impl Fn(&View) -> bool) -> bool {
            let deadline = Instant::now() + limit;
            loop {
                self.app.poll_camera(Instant::now());
                if self.app.camera.as_ref().is_some_and(&done) {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }

        /// Waits up to `limit` for a picture other than the one with the
        /// serial `after`; its serial and background colour.
        fn next_frame(&mut self, after: u64, limit: Duration) -> Option<(u64, [u8; 3])> {
            let new = |view: &View| view.frame().is_some_and(|frame| frame.serial != after);
            if !self.wait(limit, new) {
                return None;
            }
            let frame = self.view().frame()?;
            // A pixel of the fixtures' background, which differs between them.
            let at = (300 * frame.width as usize + 960) * 3;
            Some((frame.serial, [frame.rgb[at], frame.rgb[at + 1], frame.rgb[at + 2]]))
        }

        /// Every command sent since the last look, of any kind.
        fn sent(&self) -> usize {
            self.rx.try_iter().count()
        }
    }

    /// The tile of `camera.front_door` in `LAYOUT`, and that of a camera
    /// Home Assistant does not report.
    const CAMERA_TILE: usize = 7;
    const GONE_CAMERA_TILE: usize = 8;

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
    fn a_on_a_camera_sends_nothing() {
        for selected in [7, 8] {
            let mut bench = Bench::tiles(selected);
            assert_eq!(bench.a(0), [], "tile {selected}");
            assert_eq!(bench.a(100), [], "tile {selected}");
            assert_eq!(bench.footer(), None, "tile {selected}");
            // Still on the tile, in the same folder.
            assert_eq!(bench.app.nav.selected(), selected);
            assert!(bench.app.expected.is_empty());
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

    #[test]
    fn a_on_a_camera_tile_opens_the_view_and_b_closes_it() {
        // On the second row of the grid, with a lock waiting for its second A.
        let mut bench = Bench::tiles(0);
        assert_eq!(bench.a(0), []);
        for _ in 0..CAMERA_TILE / nav::COLS {
            bench.press(Action::Down, 100);
        }
        for _ in 0..CAMERA_TILE % nav::COLS {
            bench.press(Action::Right, 100);
        }
        let page = bench.app.nav.page();
        assert!(bench.app.camera.is_none());

        assert_eq!(bench.a(200), []);
        assert_eq!(bench.view().entity(), "camera.front_door");
        // The entity's name, as the tile has none of its own.
        assert_eq!(bench.view().name(), "camera.front_door");
        assert!(!bench.view().settled());
        assert_eq!(bench.footer(), None);

        // B closes the view only: the app goes on, in the same folder, with
        // the camera tile selected.
        bench.press(Action::Back, 300);
        assert!(bench.app.camera.is_none());
        assert_eq!(bench.app.nav.selected(), CAMERA_TILE);
        assert_eq!(bench.app.nav.page(), page);
        assert_eq!(bench.sent(), 0);
        // And the next B is the tile view's again: at the root it exits.
        assert!(!bench.app.handle(Action::Back, Some(&bench.tx), bench.start));
    }

    #[test]
    fn camera_view_is_named_by_the_tile_else_by_the_entity() {
        let named = r#"{"version": 1, "items": [
            {"type": "folder", "name": "Outside", "items": [
                {"type": "camera", "entity": "camera.front_door", "name": "Door"},
                {"type": "camera", "entity": "camera.front_door"}
            ]}
        ]}"#;
        let mut bench = Bench::tiles(0);
        bench.app.layout = Some(layout::parse(named).unwrap());
        let mut states = entities(&STATES);
        states.iter_mut().find(|e| e.id == "camera.front_door").unwrap().name = "Front door camera".into();
        bench.app.apply(ha::Update::States(states));

        bench.a(0);
        bench.a(100);
        assert_eq!(bench.view().name(), "Door");
        bench.press(Action::Back, 200);
        bench.press(Action::Right, 300);
        bench.a(400);
        assert_eq!(bench.view().name(), "Front door camera");
        // Still in the folder the tile is in.
        assert_eq!(bench.app.nav.breadcrumb(bench.app.layout.as_ref().unwrap()), "Home › Outside");
    }

    #[test]
    fn a_on_a_camera_that_is_not_available_does_nothing() {
        let mut bench = Bench::tiles(GONE_CAMERA_TILE);
        assert_eq!(bench.a(0), []);
        assert!(bench.app.camera.is_none());

        for state in ["unavailable", "unknown"] {
            let mut bench = Bench::tiles(CAMERA_TILE);
            let mut states = STATES;
            states[5] = ("camera.front_door", state);
            bench.app.apply(ha::Update::States(entities(&states)));
            assert_eq!(bench.a(0), [], "{state}");
            assert!(bench.app.camera.is_none(), "{state}");
            assert_eq!(bench.app.nav.selected(), CAMERA_TILE);
        }
    }

    #[test]
    fn other_inputs_are_ignored_while_the_camera_view_is_open() {
        let ignored = [
            Action::Up,
            Action::Down,
            Action::Left,
            Action::Right,
            Action::PageUp,
            Action::PageDown,
            Action::Activate,
            Action::Refresh,
        ];
        for action in ignored {
            let mut bench = Bench::tiles(CAMERA_TILE);
            bench.a(0);
            bench.press(action, 100);
            assert!(bench.app.camera.is_some());
            assert_eq!(bench.app.nav.selected(), CAMERA_TILE);
            // Not even X reaches Home Assistant: in the view it is "retry".
            assert_eq!(bench.sent(), 0);
            assert_eq!(bench.app.status, "6 entities");
        }
        // MENU exits from the view as from anywhere.
        let mut bench = Bench::tiles(CAMERA_TILE);
        bench.a(0);
        assert!(!bench.app.handle(Action::Quit, Some(&bench.tx), bench.start));
    }

    /// Nothing listens on the port, so this needs no server.
    #[test]
    fn x_in_the_camera_view_connects_again() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut bench = Bench::camera(&format!("http://127.0.0.1:{port}"));
        let error = Some("Cannot show camera: cannot reach Home Assistant (Connection Failed)");
        bench.a(0);
        assert!(bench.wait(Duration::from_secs(5), |view| view.settled()));
        assert_eq!(bench.view().error(), error);

        // X: back to `Connecting…`, then the same answer from a new attempt.
        bench.press(Action::Refresh, 100);
        assert_eq!(bench.view().error(), None);
        assert!(!bench.view().settled());
        assert!(bench.wait(Duration::from_secs(5), |view| view.settled()));
        assert_eq!(bench.view().error(), error);
        assert_eq!(bench.sent(), 0);
    }

    // The tests below start their own `tools/mock_ha.py` on a free port, so
    // they need python3. They drive the view as the event loop does.

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn camera_view_shows_a_first_frame_within_3_s_of_a() {
        let mock = Mock::start("view-stream", "stream");
        let mut bench = Bench::camera(&mock.url);
        // No camera request while no view is open (SC-05).
        thread::sleep(Duration::from_millis(300));
        assert_eq!(mock.recorded(), [] as [&str; 0]);

        let started = Instant::now();
        bench.a(0);
        assert!(bench.wait(Duration::from_secs(3), |view| view.frame().is_some()), "no frame within 3 s");
        assert!(started.elapsed() < Duration::from_secs(3));
        let frame = bench.view().frame().unwrap();
        assert_eq!((frame.width, frame.height, frame.rgb.len()), (1920, 1080, 1920 * 1080 * 3));
        // Where the 1024 x 768 screen shows it.
        let shown = camera_view::fit(frame.width, frame.height, 1024, 768);
        assert_eq!((shown.x(), shown.y(), shown.width(), shown.height()), (0, 96, 1024, 576));

        // The pictures keep coming, each a different one.
        let (mut serial, mut before) = bench.next_frame(0, Duration::ZERO).unwrap();
        for _ in 0..5 {
            let (next, background) = bench.next_frame(serial, Duration::from_secs(1)).expect("the stream stopped");
            assert_ne!(background, before);
            (serial, before) = (next, background);
        }
        assert_eq!(bench.view().error(), None);
        assert!(!bench.view().is_stale());
        assert_eq!(mock.recorded(), [get(STREAM)]);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn camera_view_on_snapshots_shows_a_frame_within_7_s_and_a_new_one_every_2_s() {
        let mock = Mock::start("view-snapshot-only", "snapshot-only");
        let mut bench = Bench::camera(&mock.url);
        let started = Instant::now();
        bench.a(0);
        let (mut serial, mut before) = bench.next_frame(0, Duration::from_secs(7)).expect("no frame within 7 s");
        assert!(started.elapsed() < Duration::from_secs(7));

        for _ in 0..4 {
            let asked = Instant::now();
            let (next, background) = bench.next_frame(serial, Duration::from_secs(2)).expect("no new frame in 2 s");
            assert!(asked.elapsed() < Duration::from_secs(2));
            assert_ne!(background, before);
            (serial, before) = (next, background);
        }
        assert!(!bench.view().is_stale());
        let recorded = mock.recorded();
        assert_eq!(recorded[0], get(STREAM));
        assert!(recorded[1..].iter().all(|line| *line == get(SNAPSHOT)), "{recorded:?}");
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn b_closes_the_stream_within_2_s_and_no_camera_request_follows() {
        let mock = Mock::start("view-close", "stream");
        let mut bench = Bench::camera(&mock.url);
        bench.a(0);
        assert!(bench.wait(Duration::from_secs(3), |view| view.frame().is_some()));

        let closed = Instant::now();
        bench.press(Action::Back, 100);
        assert!(bench.app.camera.is_none());
        assert!(mock.wait_for(&format!("CLOSE {STREAM}"), Duration::from_secs(2)), "not closed within 2 s");
        assert!(closed.elapsed() < Duration::from_secs(2));

        // The loop goes on for a while, with inputs that do not open a view.
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            assert!(!bench.app.poll_camera(Instant::now()));
            bench.press(Action::Left, 200);
            bench.press(Action::Right, 200);
            thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(mock.recorded(), [get(STREAM), format!("CLOSE {STREAM}")]);
        assert_eq!(bench.app.nav.selected(), CAMERA_TILE);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn without_stream_and_snapshot_the_view_shows_err_06_and_x_retries() {
        let mock = Mock::start("view-none", "none");
        let mut bench = Bench::camera(&mock.url);
        let error = Some("Cannot show camera: Home Assistant returned HTTP 404");
        bench.a(0);
        assert!(bench.wait(Duration::from_secs(3), |view| view.settled()));
        assert_eq!(bench.view().error(), error);
        assert!(bench.view().frame().is_none());
        // It stays in the view, and asks no more.
        assert!(!bench.wait(Duration::from_secs(2), |view| view.error().is_none()));
        assert_eq!(mock.recorded(), [get(STREAM), get(SNAPSHOT)]);

        bench.press(Action::Refresh, 100);
        assert_eq!(bench.view().error(), None);
        assert!(bench.wait(Duration::from_secs(3), |view| view.settled()));
        assert_eq!(bench.view().error(), error);
        assert_eq!(mock.recorded(), [get(STREAM), get(SNAPSHOT), get(STREAM), get(SNAPSHOT)]);
        // No request carried the token anywhere but in its header, and B
        // still goes back.
        bench.press(Action::Back, 200);
        assert!(bench.app.camera.is_none());
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn a_corrupt_frame_between_good_ones_does_not_close_the_view() {
        let mock = Mock::start("view-corrupt", "corrupt");
        let mut bench = Bench::camera(&mock.url);
        let started = Instant::now();
        bench.a(0);
        // Every second part of this stream is not a picture.
        let (mut serial, mut before) = bench.next_frame(0, Duration::from_secs(3)).expect("no frame within 3 s");
        for _ in 0..5 {
            let (next, background) = bench.next_frame(serial, Duration::from_secs(3)).expect("no next good frame");
            assert_ne!(background, before);
            (serial, before) = (next, background);
            assert_eq!(bench.view().error(), None);
            assert!(!bench.view().is_stale());
        }
        // Six good pictures took eleven parts, all from the one stream.
        assert!(started.elapsed() > Duration::from_secs(1));
        assert_eq!(mock.recorded(), [get(STREAM)]);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3); takes about 25 s"]
    fn a_picture_that_stops_updating_is_reported_and_comes_back() {
        let mut mock = Mock::start("view-stale", "stream");
        let mut bench = Bench::camera(&mock.url);
        bench.a(0);
        let (serial, _) = bench.next_frame(0, Duration::from_secs(3)).expect("no frame within 3 s");

        // Home Assistant goes away: after 10 s without a picture the view
        // says so, and keeps the last one.
        mock.stop();
        let stopped = Instant::now();
        let (serial, _) = bench.next_frame(serial, Duration::from_millis(300)).unwrap_or((serial, [0; 3]));
        assert!(!bench.wait(Duration::from_secs(9), |view| view.is_stale()), "reported too early");
        assert!(bench.wait(Duration::from_secs(2), |view| view.is_stale()), "not reported after 10 s");
        assert!(stopped.elapsed() >= Duration::from_millis(9500));
        assert_eq!(bench.view().frame().map(|frame| frame.serial), Some(serial));
        assert_eq!(bench.view().error(), None);

        // The view connected again and found nothing; that changes nothing.
        assert!(!bench.wait(Duration::from_secs(2), |view| !view.is_stale() || view.error().is_some()));

        // It is back: the next attempt, at most 10 s later, brings a picture
        // and the message goes.
        mock.restart();
        assert!(bench.next_frame(serial, Duration::from_secs(12)).is_some(), "no picture after the restart");
        assert!(!bench.view().is_stale());
        assert_eq!(bench.view().error(), None);
    }
}
