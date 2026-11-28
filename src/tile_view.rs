//! The tile grid of the open folder, and the full-screen message shown when
//! there is no layout to draw.

use crate::{
    ha::{self, Entity},
    icons,
    layout::{Item, Layout},
    nav::{self, COLS, ROWS},
    shapes::Shapes,
    text::{self, Text},
    theme::{BAR, BG, DIM, ERROR, FG, FOOTER_H, HEADER_H, PAD, SMALL_PX, TITLE_PX},
    App,
};
use sdl2::{pixels::Color, rect::Rect, render::WindowCanvas};
use std::collections::HashMap;

/// Between tiles and around the grid.
const GAP: i32 = 16;
const RADIUS: u32 = 20;
/// Space between a tile's edge and its content.
const TILE_PAD: i32 = 14;
/// Height kept free at the top of a tile for its icon.
const ICON_H: i32 = 56;
/// The icon's square. It starts `ICON_MARGIN` outside the tile's content
/// area, so that the shape, which the icon font draws with about that much
/// margin inside the square, lines up with the text below it.
const ICON_PX: u32 = 60;
const ICON_MARGIN: i32 = 4;
const NAME_PX: u32 = 30;
const NAME_LINES: usize = 2;
const STATE_PX: u32 = 28;
const PAGE_PX: u32 = 34;
const EMPTY_PX: u32 = 44;
const MESSAGE_PX: u32 = 38;
/// The selection ring: this far outside the tile, this thick.
const RING_GAP: i32 = 3;
const RING_W: i32 = 4;

const HINTS: &str = "A  open/toggle      B  back      X  reload";
const MESSAGE_HINTS: &str = "X  retry      B  exit";

/// (background, name, state line)
type Palette = (Color, Color, Color);
const PLAIN: Palette = (Color::RGB(42, 47, 61), FG, DIM);
const FOLDER: Palette = (Color::RGB(34, 54, 92), FG, Color::RGB(160, 176, 208));
const ACTIVE: Palette = (Color::RGB(244, 186, 58), Color::RGB(26, 22, 12), Color::RGB(84, 62, 10));
const DIMMED: Palette = (Color::RGB(29, 32, 41), Color::RGB(116, 122, 138), Color::RGB(116, 122, 138));

#[derive(Debug, PartialEq, Clone, Copy)]
enum Look {
    Plain,
    Folder,
    /// The entity is in an active state.
    Active,
    /// The entity is unavailable, unknown or not reported at all.
    Dimmed,
}

/// What one tile shows.
#[derive(Debug, PartialEq)]
struct Tile<'a> {
    name: &'a str,
    state: String,
    look: Look,
}

/// BR-03.
fn is_active(state: &str) -> bool {
    matches!(state, "on" | "open" | "unlocked" | "playing")
}

/// `loaded` is false until Home Assistant answered for the first time; until
/// then an entity without a state is not yet known to be unavailable.
fn tile<'a>(item: &'a Item, states: &HashMap<&str, &'a Entity>, loaded: bool) -> Tile<'a> {
    let (entity, name) = match item {
        Item::Folder { name, items, .. } => {
            let state = match items.len() {
                1 => "1 item".to_string(),
                n => format!("{n} items"),
            };
            return Tile { name, state, look: Look::Folder };
        }
        Item::Control { entity, name, .. }
        | Item::Sensor { entity, name, .. }
        | Item::Camera { entity, name, .. } => (entity, name),
    };
    let known = states.get(entity.as_str()).copied();
    // The item's own name, else the friendly name, else the entity id.
    let name = name.as_deref().or(known.map(|e| e.name.as_str())).unwrap_or(entity);
    let (state, look) = match known.map(|e| e.state.as_str()) {
        None if !loaded => (String::new(), Look::Plain),
        None | Some("unavailable" | "unknown") => ("unavailable".to_string(), Look::Dimmed),
        Some(state) if is_active(state) => (state.to_string(), Look::Active),
        // Their state is just the time they last ran.
        Some(_) if matches!(entity.split('.').next(), Some("scene" | "button" | "input_button")) => {
            (String::new(), Look::Plain)
        }
        Some(state) => (state.to_string(), Look::Plain),
    };
    // A sensor's value with its unit, e.g. `21.4 °C`.
    let unit = known.and_then(|e| e.unit.as_deref()).filter(|unit| !unit.is_empty());
    let is_sensor = matches!(item, Item::Sensor { .. });
    let state = if is_sensor { rounded(&state) } else { state };
    let state = match unit {
        Some(unit) if is_sensor && look != Look::Dimmed => format!("{state} {unit}"),
        _ => state,
    };
    Tile { name, state, look }
}

/// A decimal number rounded to one decimal place, without a trailing `.0`
/// (`28.7266` -> `28.7`, `1309.0` -> `1309`); anything else as it is.
fn rounded(state: &str) -> String {
    match state.parse::<f64>() {
        Ok(value) if state.contains('.') && value.is_finite() => {
            let text = format!("{value:.1}");
            let text = text.strip_suffix(".0").unwrap_or(&text);
            if text == "-0" { "0".to_string() } else { text.to_string() }
        }
        _ => state.to_string(),
    }
}

/// The icon of `item`: its own, else the entity's in Home Assistant, else the
/// default of its type or domain. A name the icon font does not have counts
/// as not given.
fn icon(item: &Item, states: &HashMap<&str, &Entity>) -> char {
    let (own, entity) = match item {
        Item::Folder { icon, .. } => (icon, None),
        Item::Control { entity, icon, .. }
        | Item::Sensor { entity, icon, .. }
        | Item::Camera { entity, icon, .. } => (icon, Some(entity.as_str())),
    };
    let known = entity.and_then(|id| states.get(id).copied());
    let default = match entity {
        None => icons::FOLDER,
        Some(id) => icons::default_for(id.split('.').next().unwrap_or(id), known.map_or("", |e| e.state.as_str())),
    };
    let given = [own.as_deref(), known.and_then(|e| e.icon.as_deref()), Some(default)];
    // A blank only if the table and the defaults ever disagree; a test says they do not.
    given.into_iter().flatten().find_map(icons::codepoint).unwrap_or(' ')
}

/// A header path that is too long, shortened from the left until `fits`:
/// leading names are replaced by `…`. The open folder's name is always kept.
fn shorten_path(names: &[&str], fits: impl Fn(&str) -> bool) -> String {
    let mut shortest = nav::join_path(names);
    for start in 1..names.len() {
        let mut parts = vec!["…"];
        parts.extend(&names[start..]);
        shortest = nav::join_path(&parts);
        if fits(&shortest) {
            break;
        }
    }
    shortest
}

pub fn center(outer: i32, inner: u32) -> i32 {
    (outer - inner as i32) / 2
}

/// Draws the header path `path`, the joined `names`, in the `path_w` pixels
/// after the left padding; shortened from the left when it is too long.
pub fn draw_path(canvas: &mut WindowCanvas, text: &mut Text, mut path: String, names: &[&str], path_w: i32) {
    let fits = |s: &str| text.width(s, TITLE_PX) as i32 <= path_w;
    if !fits(&path) {
        path = shorten_path(names, fits);
    }
    // A single name too long for the header loses its beginning.
    let overflow = (text.width(&path, TITLE_PX) as i32 - path_w).max(0);
    canvas.set_clip_rect(Rect::new(PAD, 0, path_w as u32, HEADER_H as u32));
    text.draw(canvas, &path, TITLE_PX, FG, PAD - overflow, center(HEADER_H, text.line_height(TITLE_PX)));
    canvas.set_clip_rect(None);
}

/// Draws `message`, wrapped, in the middle of the body of a `w` x `h` screen.
pub fn draw_lines(canvas: &mut WindowCanvas, text: &mut Text, message: &str, color: Color, w: i32, h: i32) {
    let line_h = text.line_height(MESSAGE_PX) as i32 + 8;
    let lines = text::wrap(message, (w - 4 * PAD) as u32, usize::MAX, |s| text.width(s, MESSAGE_PX));
    let top = HEADER_H + (h - HEADER_H - FOOTER_H - lines.len() as i32 * line_h).max(0) / 2;
    for (i, line) in lines.iter().enumerate() {
        let x = center(w, text.width(line, MESSAGE_PX));
        text.draw(canvas, line, MESSAGE_PX, color, x, top + i as i32 * line_h);
    }
}

/// Clears the screen and draws the header and footer bars with `footer` in
/// the footer.
fn frame(canvas: &mut WindowCanvas, text: &mut Text, footer: &str, color: Color) -> Result<(i32, i32), String> {
    let (w, h) = canvas.output_size()?;
    let (w, h) = (w as i32, h as i32);
    canvas.set_draw_color(BG);
    canvas.clear();
    canvas.set_draw_color(BAR);
    canvas.fill_rect(Rect::new(0, 0, w as u32, HEADER_H as u32))?;
    canvas.fill_rect(Rect::new(0, h - FOOTER_H, w as u32, FOOTER_H as u32))?;

    let footer = text::ellipsize(footer, (w - 2 * PAD) as u32, |s| text.width(s, SMALL_PX));
    text.draw(canvas, &footer, SMALL_PX, color, PAD, h - FOOTER_H + center(FOOTER_H, text.line_height(SMALL_PX)));
    Ok((w, h))
}

fn grow(rect: Rect, by: i32) -> Rect {
    Rect::new(rect.x() - by, rect.y() - by, rect.width() + 2 * by as u32, rect.height() + 2 * by as u32)
}

fn draw_tile(
    canvas: &mut WindowCanvas,
    text: &mut Text,
    shapes: &mut Shapes,
    rect: Rect,
    tile: &Tile,
    icon: char,
    selected: bool,
) {
    let (background, name_color, state_color) = match tile.look {
        Look::Plain => PLAIN,
        Look::Folder => FOLDER,
        Look::Active => ACTIVE,
        Look::Dimmed => DIMMED,
    };
    if selected {
        // A ring around the tile, set off from it by a strip of background.
        shapes.fill_rounded(canvas, grow(rect, RING_GAP + RING_W), RADIUS + (RING_GAP + RING_W) as u32, FG);
        shapes.fill_rounded(canvas, grow(rect, RING_GAP), RADIUS + RING_GAP as u32, BG);
    }
    shapes.fill_rounded(canvas, rect, RADIUS, background);

    let inner = grow(rect, -TILE_PAD);
    canvas.set_clip_rect(rect);
    text.draw_icon(canvas, icon, ICON_PX, name_color, inner.x() - ICON_MARGIN, inner.y() - ICON_MARGIN);

    // Whatever happens, no text leaves the tile.
    canvas.set_clip_rect(inner);
    let line_h = text.line_height(NAME_PX) as i32;
    let lines = text::wrap(tile.name, inner.width(), NAME_LINES, |s| text.width(s, NAME_PX));
    for (i, line) in lines.iter().enumerate() {
        text.draw(canvas, line, NAME_PX, name_color, inner.x(), inner.y() + ICON_H + i as i32 * line_h);
    }
    let state = text::ellipsize(&tile.state, inner.width(), |s| text.width(s, STATE_PX));
    let state_y = inner.bottom() - text.line_height(STATE_PX) as i32;
    text.draw(canvas, &state, STATE_PX, state_color, inner.x(), state_y);
    canvas.set_clip_rect(None);
}

/// Draws the open folder of `layout` as a grid of tiles.
pub fn draw(
    canvas: &mut WindowCanvas,
    text: &mut Text,
    shapes: &mut Shapes,
    app: &App,
    layout: &Layout,
) -> Result<(), String> {
    // Footer: the confirmation a risky action waits for, else why the layout
    // is not the latest one, else the latest error from Home Assistant, else
    // the button hints.
    let prompt = app.confirm.prompt();
    let (footer, color) = match (&prompt, &app.notice, &app.error) {
        (Some(prompt), _, _) => (prompt.as_str(), FG),
        (None, Some(notice), _) => (notice.as_str(), ERROR),
        (None, None, Some(error)) => (error.as_str(), ERROR),
        (None, None, None) => (HINTS, DIM),
    };
    let (w, h) = frame(canvas, text, footer, color)?;

    // Header: the page on the right, the path in the rest.
    let mut path_w = w - 2 * PAD;
    let pages = app.nav.page_count(layout);
    if pages > 1 {
        let page = format!("{}/{pages}", app.nav.page() + 1);
        let page_w = text.width(&page, PAGE_PX) as i32;
        text.draw(canvas, &page, PAGE_PX, FG, w - PAD - page_w, center(HEADER_H, text.line_height(PAGE_PX)));
        path_w -= page_w + PAD;
    }
    draw_path(canvas, text, app.nav.breadcrumb(layout), &app.nav.path_names(layout), path_w);

    let items = app.nav.current_items(layout);
    if items.is_empty() {
        let x = center(w, text.width("Empty", EMPTY_PX));
        let y = HEADER_H + center(h - HEADER_H - FOOTER_H, text.line_height(EMPTY_PX));
        text.draw(canvas, "Empty", EMPTY_PX, DIM, x, y);
    }

    // The grid fills the body, with a gap between tiles and around them.
    let (cols, rows) = (COLS as i32, ROWS as i32);
    let body_h = h - HEADER_H - FOOTER_H;
    let tile_w = (w - (cols + 1) * GAP) / cols;
    let tile_h = (body_h - (rows + 1) * GAP) / rows;
    let x0 = (w - cols * tile_w - (cols - 1) * GAP) / 2;
    let y0 = HEADER_H + (body_h - rows * tile_h - (rows - 1) * GAP) / 2;

    let states = ha::by_id(&app.entities);
    let range = app.nav.page_range(layout);
    for (slot, index) in range.enumerate() {
        let (col, row) = ((slot % COLS) as i32, (slot / COLS) as i32);
        let rect = Rect::new(x0 + col * (tile_w + GAP), y0 + row * (tile_h + GAP), tile_w as u32, tile_h as u32);
        let content = tile(&items[index], &states, app.loaded);
        let icon = icon(&items[index], &states);
        draw_tile(canvas, text, shapes, rect, &content, icon, index == app.nav.selected());
    }

    canvas.present();
    Ok(())
}

/// Draws `message` over the whole body, for when there is no layout to show.
pub fn draw_message(canvas: &mut WindowCanvas, text: &mut Text, message: &str, color: Color) -> Result<(), String> {
    let (w, h) = frame(canvas, text, MESSAGE_HINTS, DIM)?;
    text.draw(canvas, "Home Assistant", TITLE_PX, FG, PAD, center(HEADER_H, text.line_height(TITLE_PX)));
    draw_lines(canvas, text, message, color, w, h);

    canvas.present();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;

    fn entity(id: &str, name: &str, state: &str) -> Entity {
        Entity { id: id.into(), name: name.into(), state: state.into(), icon: None, unit: None }
    }

    fn glyph(name: &str) -> char {
        icons::codepoint(name).unwrap()
    }

    fn item(json: &str) -> Item {
        let doc = format!(r#"{{"version": 1, "items": [{json}]}}"#);
        layout::parse(&doc).unwrap().items.remove(0)
    }

    /// The tile of a control on `id` whose entity is in `state`.
    fn tile_in_state(id: &str, state: &str) -> (String, Look) {
        let entities = [entity(id, "Name", state)];
        let item = item(&format!(r#"{{"type": "control", "entity": "{id}"}}"#));
        let tile = tile(&item, &ha::by_id(&entities), true);
        (tile.state, tile.look)
    }

    #[test]
    fn active_states_get_the_accent_look() {
        for (id, state) in [("light.x", "on"), ("cover.x", "open"), ("lock.x", "unlocked")] {
            assert_eq!(tile_in_state(id, state), (state.to_string(), Look::Active));
        }
        let entities = [entity("media_player.tv", "TV", "playing")];
        let sensor = item(r#"{"type": "sensor", "entity": "media_player.tv"}"#);
        assert_eq!(tile(&sensor, &ha::by_id(&entities), true).look, Look::Active);
    }

    #[test]
    fn other_states_are_plain() {
        for (id, state) in [("light.x", "off"), ("cover.x", "closed"), ("lock.x", "locked"), ("fan.x", "idle")] {
            assert_eq!(tile_in_state(id, state), (state.to_string(), Look::Plain));
        }
    }

    #[test]
    fn unavailable_and_unknown_are_dimmed_and_labelled_unavailable() {
        for state in ["unavailable", "unknown"] {
            assert_eq!(tile_in_state("light.x", state), ("unavailable".to_string(), Look::Dimmed));
        }
    }

    #[test]
    fn entity_that_is_not_reported_is_unavailable_once_states_arrived() {
        let item = item(r#"{"type": "control", "entity": "light.gone"}"#);
        let none = HashMap::new();
        let expected = Tile { name: "light.gone", state: "unavailable".into(), look: Look::Dimmed };
        assert_eq!(tile(&item, &none, true), expected);
        // Before the first answer nothing is known about it yet.
        let waiting = Tile { name: "light.gone", state: String::new(), look: Look::Plain };
        assert_eq!(tile(&item, &none, false), waiting);
    }

    #[test]
    fn name_is_the_items_own_else_the_friendly_name() {
        let entities = [entity("light.kitchen", "Kitchen ceiling", "off")];
        let states = ha::by_id(&entities);
        let named = item(r#"{"type": "control", "entity": "light.kitchen", "name": "Ceiling"}"#);
        assert_eq!(tile(&named, &states, true).name, "Ceiling");
        let unnamed = item(r#"{"type": "sensor", "entity": "light.kitchen"}"#);
        assert_eq!(tile(&unnamed, &states, true).name, "Kitchen ceiling");
    }

    #[test]
    fn sensor_tile_shows_state_and_unit() {
        let with_unit = |id: &str, state: &str, unit: Option<&str>| {
            let mut entity = entity(id, "Name", state);
            entity.unit = unit.map(String::from);
            entity
        };
        let entities = [
            with_unit("sensor.temperature", "21.4", Some("°C")),
            with_unit("sensor.co2", "612", Some("ppm")),
            with_unit("sensor.washer", "idle", None),
            with_unit("sensor.blank_unit", "7", Some("")),
            with_unit("sensor.offline", "unavailable", Some("°C")),
        ];
        let states = ha::by_id(&entities);
        let shown = |kind: &str, id: &str| {
            tile(&item(&format!(r#"{{"type": "{kind}", "entity": "{id}"}}"#)), &states, true).state
        };

        assert_eq!(shown("sensor", "sensor.temperature"), "21.4 °C");
        assert_eq!(shown("sensor", "sensor.co2"), "612 ppm");
        // No unit: the state alone, without a trailing space.
        assert_eq!(shown("sensor", "sensor.washer"), "idle");
        assert_eq!(shown("sensor", "sensor.blank_unit"), "7");
        assert_eq!(shown("sensor", "sensor.offline"), "unavailable");
    }

    #[test]
    fn sensor_tile_rounds_decimals_to_one_place() {
        let shown = |state: &str| {
            let mut entity = entity("sensor.x", "Name", state);
            entity.unit = Some("°C".into());
            let entities = [entity];
            tile(&item(r#"{"type": "sensor", "entity": "sensor.x"}"#), &ha::by_id(&entities), true).state
        };
        assert_eq!(shown("28.726654052734375"), "28.7 °C");
        assert_eq!(shown("36.09466552734375"), "36.1 °C");
        assert_eq!(shown("1309.0"), "1309 °C");
        assert_eq!(shown("-0.04"), "0 °C");
        assert_eq!(shown("-3.25"), "-3.2 °C");
        // Whole numbers and text are shown as they are.
        assert_eq!(shown("612"), "612 °C");
        assert_eq!(shown("idle"), "idle °C");
        assert_eq!(shown("1.2.3"), "1.2.3 °C");
    }

    #[test]
    fn camera_tile_shows_name_and_state() {
        let mut porch = entity("camera.porch", "Porch camera", "12.345");
        porch.unit = Some("fps".into());
        let entities = [
            entity("camera.front_door", "Front door camera", "idle"),
            entity("camera.garden", "Garden camera", "streaming"),
            entity("camera.garage", "Garage camera", "unavailable"),
            porch,
        ];
        let states = ha::by_id(&entities);
        let camera = |fields: &str| item(&format!(r#"{{"type": "camera", {fields}}}"#));
        let plain = |name, state: &str| Tile { name, state: state.into(), look: Look::Plain };

        let unnamed = camera(r#""entity": "camera.front_door""#);
        assert_eq!(tile(&unnamed, &states, true), plain("Front door camera", "idle"));
        let named = camera(r#""entity": "camera.garden", "name": "Garden""#);
        assert_eq!(tile(&named, &states, true), plain("Garden", "streaming"));
        // The state as it is: no unit and no rounding.
        let porch = camera(r#""entity": "camera.porch""#);
        assert_eq!(tile(&porch, &states, true), plain("Porch camera", "12.345"));

        let dimmed = |name| Tile { name, state: "unavailable".into(), look: Look::Dimmed };
        let offline = camera(r#""entity": "camera.garage""#);
        assert_eq!(tile(&offline, &states, true), dimmed("Garage camera"));
        // Not reported by Home Assistant: the entity id, dimmed once states arrived.
        let gone = camera(r#""entity": "camera.gone""#);
        assert_eq!(tile(&gone, &states, true), dimmed("camera.gone"));
        assert_eq!(tile(&gone, &HashMap::new(), false), plain("camera.gone", ""));
    }

    #[test]
    fn camera_icon_is_its_own_else_the_entitys_else_a_camera() {
        let mut bell = entity("camera.doorbell", "Doorbell", "idle");
        bell.icon = Some("mdi:doorbell-video".into());
        let entities = [bell, entity("camera.front_door", "Front door", "idle")];
        let states = ha::by_id(&entities);
        let icon_of = |fields: &str| icon(&item(&format!(r#"{{"type": "camera", {fields}}}"#)), &states);

        assert_eq!(icon_of(r#""entity": "camera.doorbell", "icon": "mdi:webcam""#), glyph("mdi:webcam"));
        assert_eq!(icon_of(r#""entity": "camera.doorbell""#), glyph("mdi:doorbell-video"));
        assert_eq!(icon_of(r#""entity": "camera.front_door""#), glyph("mdi:cctv"));
        assert_eq!(icon_of(r#""entity": "camera.gone""#), glyph("mdi:cctv"));
    }

    #[test]
    fn run_only_entities_show_no_timestamp() {
        let (state, look) = tile_in_state("scene.movie_night", "2026-11-20T19:30:00+00:00");
        assert_eq!((state.as_str(), look), ("", Look::Plain));
        assert_eq!(tile_in_state("scene.x", "unavailable").1, Look::Dimmed);
    }

    #[test]
    fn icon_is_the_items_own_else_the_entitys_else_the_default() {
        let mut sofa = entity("light.living_room", "Living room", "on");
        sofa.icon = Some("mdi:sofa".into());
        let entities = [sofa, entity("light.kitchen", "Kitchen", "off")];
        let states = ha::by_id(&entities);
        let icon_of = |json: &str| icon(&item(json), &states);

        let own = r#"{"type": "control", "entity": "light.living_room", "icon": "mdi:movie-open"}"#;
        assert_eq!(icon_of(own), glyph("mdi:movie-open"));
        assert_eq!(icon_of(r#"{"type": "control", "entity": "light.living_room"}"#), glyph("mdi:sofa"));
        assert_eq!(icon_of(r#"{"type": "sensor", "entity": "light.living_room"}"#), glyph("mdi:sofa"));
        assert_eq!(icon_of(r#"{"type": "control", "entity": "light.kitchen"}"#), glyph("mdi:lightbulb"));
        // Not reported by Home Assistant: still the domain's icon.
        assert_eq!(icon_of(r#"{"type": "control", "entity": "fan.gone"}"#), glyph("mdi:fan"));
        assert_eq!(icon_of(r#"{"type": "sensor", "entity": "sensor.outside"}"#), glyph("mdi:eye"));
    }

    #[test]
    fn folder_icon_is_its_own_else_a_folder() {
        let states = HashMap::new();
        let own = r#"{"type": "folder", "name": "Room", "icon": "mdi:sofa", "items": []}"#;
        assert_eq!(icon(&item(own), &states), glyph("mdi:sofa"));
        let plain = r#"{"type": "folder", "name": "Room", "items": []}"#;
        assert_eq!(icon(&item(plain), &states), glyph("mdi:folder"));
    }

    #[test]
    fn unknown_icon_names_fall_through() {
        let mut odd = entity("light.kitchen", "Kitchen", "off");
        odd.icon = Some("phu:custom-lamp".into());
        let mut sofa = entity("light.living_room", "Living room", "on");
        sofa.icon = Some("mdi:sofa".into());
        let entities = [odd, sofa];
        let states = ha::by_id(&entities);
        let icon_of = |json: &str| icon(&item(json), &states);

        // Neither the item's nor the entity's icon exists: the default.
        let unknown = r#"{"type": "control", "entity": "light.kitchen", "icon": "mdi:no-such-icon"}"#;
        assert_eq!(icon_of(unknown), glyph("mdi:lightbulb"));
        assert_eq!(icon_of(r#"{"type": "control", "entity": "light.kitchen"}"#), glyph("mdi:lightbulb"));
        // The item's does not exist, the entity's does.
        let unknown = r#"{"type": "control", "entity": "light.living_room", "icon": "mdi:no-such-icon"}"#;
        assert_eq!(icon_of(unknown), glyph("mdi:sofa"));
        let folder = r#"{"type": "folder", "name": "Room", "icon": "mdi:no-such-icon", "items": []}"#;
        assert_eq!(icon_of(folder), glyph("mdi:folder"));
    }

    #[test]
    fn lock_and_cover_defaults_follow_the_state() {
        let entities = [
            entity("lock.front", "Front door", "unlocked"),
            entity("lock.back", "Back door", "locked"),
            entity("cover.garage", "Garage", "open"),
            entity("cover.blind", "Blind", "closed"),
        ];
        let states = ha::by_id(&entities);
        let icon_of = |id: &str| icon(&item(&format!(r#"{{"type": "control", "entity": "{id}"}}"#)), &states);

        assert_eq!(icon_of("lock.front"), glyph("mdi:lock-open"));
        assert_eq!(icon_of("lock.back"), glyph("mdi:lock"));
        assert_eq!(icon_of("cover.garage"), glyph("mdi:window-shutter-open"));
        assert_eq!(icon_of("cover.blind"), glyph("mdi:window-shutter"));
    }

    #[test]
    fn folder_tile_counts_its_items() {
        let states = HashMap::new();
        let folder = |items: &str| item(&format!(r#"{{"type": "folder", "name": "Room", "items": [{items}]}}"#));
        let light = r#"{"type": "control", "entity": "light.x"}"#;
        let expected = |state: &str| Tile { name: "Room", state: state.into(), look: Look::Folder };

        assert_eq!(tile(&folder(""), &states, true), expected("0 items"));
        assert_eq!(tile(&folder(light), &states, true), expected("1 item"));
        assert_eq!(tile(&folder(&format!("{light},{light}")), &states, false), expected("2 items"));
    }

    #[test]
    fn path_is_shortened_from_the_left() {
        let names = ["Home", "Ground floor", "Kitchen", "Pantry"];
        let fits = |max: usize| move |s: &str| s.chars().count() <= max;

        assert_eq!(shorten_path(&names, fits(36)), "… › Ground floor › Kitchen › Pantry");
        assert_eq!(shorten_path(&names, fits(20)), "… › Kitchen › Pantry");
        assert_eq!(shorten_path(&names, fits(12)), "… › Pantry");
        // Nothing fits: the open folder is still named.
        assert_eq!(shorten_path(&names, fits(3)), "… › Pantry");
        assert_eq!(shorten_path(&["Home"], fits(1)), "Home");
    }
}
