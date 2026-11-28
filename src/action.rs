//! What A does to an entity (BR-01), and the second press that risky actions
//! need first (BR-02). Pure; the commands are sent by `main.rs`.

use std::time::{Duration, Instant};

/// How long a risky action waits for its second A press.
pub const CONFIRM_WINDOW: Duration = Duration::from_secs(3);

/// The Home Assistant service that A calls on an entity.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Action {
    pub domain: &'static str,
    pub service: &'static str,
    /// True when the action needs a second A press (BR-02).
    pub risky: bool,
    /// What the action does, as the confirmation hint words it.
    pub verb: &'static str,
}

const fn safe(domain: &'static str, service: &'static str, verb: &'static str) -> Action {
    Action { domain, service, risky: false, verb }
}

const fn risky(domain: &'static str, service: &'static str, verb: &'static str) -> Action {
    Action { domain, service, risky: true, verb }
}

/// The action for the entity `entity_id` while it is in `state`. `None` for
/// domains that cannot be controlled, and for a lock or cover in a state
/// that says neither which way to go (`unavailable`, `jammed`, `opening`…).
pub fn for_entity(entity_id: &str, state: &str) -> Option<Action> {
    let domain = entity_id.split('.').next().unwrap_or("");
    Some(match (domain, state) {
        ("light" | "switch" | "fan" | "input_boolean", _) => safe("homeassistant", "toggle", "toggle"),
        ("scene" | "script", _) => safe("homeassistant", "turn_on", "run"),
        ("button", _) => safe("button", "press", "press"),
        ("input_button", _) => safe("input_button", "press", "press"),
        ("lock", "unlocked") => safe("lock", "lock", "lock"),
        ("lock", "locked") => risky("lock", "unlock", "unlock"),
        ("cover", "open") => safe("cover", "close_cover", "close"),
        ("cover", "closed") => risky("cover", "open_cover", "open"),
        _ => return None,
    })
}

struct Pending {
    entity: String,
    verb: &'static str,
    deadline: Instant,
}

/// The risky action that waits for its second A press, if any. The caller
/// passes the time in, and cancels on any input other than that press.
#[derive(Default)]
pub struct Confirm {
    pending: Option<Pending>,
}

impl Confirm {
    /// True while a press on `entity` would be the confirming one.
    pub fn waits_for(&self, entity: &str, now: Instant) -> bool {
        matches!(&self.pending, Some(p) if p.entity == entity && now < p.deadline)
    }

    /// A on `entity`, whose action is risky and does `verb`. Returns true
    /// when this is the second press in time, and the action is to be
    /// performed; otherwise the press only starts the wait for a second one.
    pub fn press(&mut self, entity: &str, verb: &'static str, now: Instant) -> bool {
        let confirmed = self.waits_for(entity, now);
        self.pending =
            (!confirmed).then(|| Pending { entity: entity.to_owned(), verb, deadline: now + CONFIRM_WINDOW });
        confirmed
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// Forgets a press whose time ran out; true when there was one.
    pub fn expire(&mut self, now: Instant) -> bool {
        let expired = matches!(&self.pending, Some(p) if now >= p.deadline);
        if expired {
            self.pending = None;
        }
        expired
    }

    /// When the wait for the second press ends.
    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(|p| p.deadline)
    }

    /// The footer hint while a second press is awaited.
    pub fn prompt(&self) -> Option<String> {
        self.pending.as_ref().map(|p| format!("Press A again to {}", p.verb))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(entity_id: &str, state: &str) -> Option<(&'static str, &'static str)> {
        for_entity(entity_id, state).map(|a| (a.domain, a.service))
    }

    #[test]
    fn toggled_domains_call_homeassistant_toggle_in_any_state() {
        for id in ["light.x", "switch.x", "fan.x", "input_boolean.x"] {
            for state in ["on", "off", "unavailable"] {
                assert_eq!(service(id, state), Some(("homeassistant", "toggle")), "{id} {state}");
            }
        }
    }

    #[test]
    fn scenes_and_scripts_are_turned_on() {
        assert_eq!(service("scene.movie_night", "2026-11-20T19:30:00+00:00"), Some(("homeassistant", "turn_on")));
        assert_eq!(service("script.good_night", "off"), Some(("homeassistant", "turn_on")));
    }

    #[test]
    fn buttons_are_pressed_in_their_own_domain() {
        assert_eq!(service("button.doorbell", "unknown"), Some(("button", "press")));
        assert_eq!(service("input_button.reset", "2026-11-20T19:30:00+00:00"), Some(("input_button", "press")));
    }

    #[test]
    fn lock_is_locked_when_unlocked_and_unlocked_when_locked() {
        assert_eq!(service("lock.front_door", "unlocked"), Some(("lock", "lock")));
        assert_eq!(service("lock.front_door", "locked"), Some(("lock", "unlock")));
    }

    #[test]
    fn cover_is_closed_when_open_and_opened_when_closed() {
        assert_eq!(service("cover.garage", "open"), Some(("cover", "close_cover")));
        assert_eq!(service("cover.garage", "closed"), Some(("cover", "open_cover")));
    }

    #[test]
    fn only_unlocking_and_opening_are_risky() {
        let cases = [
            ("light.x", "off"),
            ("switch.x", "on"),
            ("fan.x", "off"),
            ("input_boolean.x", "off"),
            ("scene.x", "x"),
            ("script.x", "off"),
            ("button.x", "x"),
            ("input_button.x", "x"),
            ("lock.x", "unlocked"),
            ("lock.x", "locked"),
            ("cover.x", "open"),
            ("cover.x", "closed"),
        ];
        let risky: Vec<_> = cases
            .into_iter()
            .filter_map(|(id, state)| for_entity(id, state).filter(|a| a.risky).map(|a| (id, state, a.verb)))
            .collect();
        assert_eq!(risky, [("lock.x", "locked", "unlock"), ("cover.x", "closed", "open")]);
    }

    #[test]
    fn nothing_for_sensors_and_other_domains() {
        for id in ["sensor.kitchen_co2", "binary_sensor.door", "media_player.tv", "climate.hall", "nodomain"] {
            assert_eq!(for_entity(id, "on"), None, "{id}");
        }
    }

    #[test]
    fn nothing_for_a_lock_or_cover_in_another_state() {
        for state in ["jammed", "locking", "unlocking", "unavailable", "unknown", ""] {
            assert_eq!(for_entity("lock.front_door", state), None, "{state}");
        }
        for state in ["opening", "closing", "unavailable", "unknown"] {
            assert_eq!(for_entity("cover.garage", state), None, "{state}");
        }
    }

    const LOCK: &str = "lock.front_door";

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn single_press_does_nothing_but_ask() {
        let start = Instant::now();
        let mut confirm = Confirm::default();
        assert_eq!(confirm.prompt(), None);
        assert!(!confirm.press(LOCK, "unlock", start));
        assert_eq!(confirm.prompt().as_deref(), Some("Press A again to unlock"));
        assert_eq!(confirm.deadline(), Some(start + CONFIRM_WINDOW));
        assert_eq!(CONFIRM_WINDOW, Duration::from_secs(3));
    }

    #[test]
    fn hint_names_what_the_second_press_does() {
        let mut confirm = Confirm::default();
        confirm.press("cover.garage", "open", Instant::now());
        assert_eq!(confirm.prompt().as_deref(), Some("Press A again to open"));
    }

    #[test]
    fn second_press_within_3_s_fires_once() {
        let start = Instant::now();
        let mut confirm = Confirm::default();
        assert!(!confirm.press(LOCK, "unlock", start));
        assert!(confirm.press(LOCK, "unlock", after(start, 2999)));
        assert_eq!(confirm.prompt(), None);
        // The next press is a first one again.
        assert!(!confirm.press(LOCK, "unlock", after(start, 3100)));
    }

    #[test]
    fn press_after_3_s_starts_over() {
        let start = Instant::now();
        let mut confirm = Confirm::default();
        assert!(!confirm.press(LOCK, "unlock", start));
        assert!(!confirm.press(LOCK, "unlock", after(start, 3001)));
        assert_eq!(confirm.deadline(), Some(after(start, 3001) + CONFIRM_WINDOW));
        assert!(confirm.press(LOCK, "unlock", after(start, 5000)));
    }

    #[test]
    fn deadline_clears_the_hint() {
        let start = Instant::now();
        let mut confirm = Confirm::default();
        assert!(!confirm.expire(start));
        confirm.press(LOCK, "unlock", start);
        assert!(!confirm.expire(after(start, 2999)));
        assert!(confirm.prompt().is_some());
        assert!(confirm.expire(after(start, 3000)));
        assert_eq!(confirm.prompt(), None);
        assert!(!confirm.expire(after(start, 3001)));
    }

    #[test]
    fn cancelling_makes_the_next_press_a_first_one() {
        let start = Instant::now();
        let mut confirm = Confirm::default();
        confirm.press(LOCK, "unlock", start);
        confirm.cancel();
        assert_eq!(confirm.prompt(), None);
        assert!(!confirm.press(LOCK, "unlock", after(start, 500)));
    }

    #[test]
    fn press_on_another_entity_starts_over_for_that_one() {
        let start = Instant::now();
        let mut confirm = Confirm::default();
        confirm.press(LOCK, "unlock", start);
        assert!(!confirm.press("cover.garage", "open", after(start, 500)));
        assert_eq!(confirm.prompt().as_deref(), Some("Press A again to open"));
        assert!(!confirm.waits_for(LOCK, after(start, 600)));
        assert!(confirm.waits_for("cover.garage", after(start, 600)));
    }
}
