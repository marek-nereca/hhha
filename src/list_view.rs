//! The flat entity list, shown when `layout_url` is not set.

use crate::{
    ha,
    text::{self, Text},
    theme::{BAR, BG, DIM, ERROR, FG, FOOTER_H, HEADER_H, PAD, SMALL_PX, TITLE_PX},
    App,
};
use sdl2::{pixels::Color, rect::Rect, render::WindowCanvas};

const ROW_H: i32 = 78;
const ROW_PX: u32 = 38;

const SELECTED: Color = Color::RGB(38, 84, 150);
const ON: Color = Color::RGB(255, 200, 60);

/// Rows that fit on a screen of this height.
pub fn rows(height: u32) -> usize {
    ((height as i32 - HEADER_H - FOOTER_H) / ROW_H).max(1) as usize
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

pub fn draw(canvas: &mut WindowCanvas, text: &mut Text, app: &App) -> Result<(), String> {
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
        let lines = text::wrap(message, (w - 2 * PAD) as u32, usize::MAX, |s| text.width(s, ROW_PX));
        for (i, line) in lines.iter().enumerate() {
            text.draw(canvas, line, ROW_PX, color, PAD, HEADER_H + PAD + i as i32 * line_h);
        }
    }

    // Footer: the confirmation a risky action waits for, else the latest
    // error while a stale list is shown, else the layout notice, else the
    // button hints.
    canvas.set_draw_color(BAR);
    canvas.fill_rect(Rect::new(0, h - FOOTER_H, w as u32, FOOTER_H as u32))?;
    let prompt = app.confirm.prompt();
    let (footer, color) = match (&prompt, &app.error, &app.notice) {
        (Some(prompt), _, _) => (prompt.as_str(), FG),
        (None, Some(e), _) if !app.entities.is_empty() => (e.as_str(), ERROR),
        (None, _, Some(notice)) => (notice.as_str(), ERROR),
        _ => ("A  toggle      X  refresh      L1/R1  page      B  exit", DIM),
    };
    canvas.set_clip_rect(Rect::new(PAD, h - FOOTER_H, (w - 2 * PAD) as u32, FOOTER_H as u32));
    text.draw(canvas, footer, SMALL_PX, color, PAD, h - FOOTER_H + center(FOOTER_H, text.line_height(SMALL_PX)));
    canvas.set_clip_rect(None);

    canvas.present();
    Ok(())
}
