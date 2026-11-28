# F-03: Camera item in the layout format (handheld + integration)

**Spec reference**: §2 / F-03 (behaviour 1, alternative flows 4–5), §3.3, BR-07
**Gap type**: Full gap — both validators treat `camera` as an unknown type today (accepted, skipped with ERR-03 / a warning)
**Acceptance criteria** (from gdd/spec.md):
- [x] `set_layout` and the handheld both accept `{"type": "camera", "entity": "camera.front_door"}` and both reject a `camera` item with entity `light.kitchen` (shared example layouts, BR-07).
- [x] `get_layout`'s format text describes the `camera` type.

Also delivers F-03 behaviour 1 (the tile) and the alternative flow "entity not reported → dimmed `unavailable`, A does nothing".

---

## Implementation Steps

1. **Shared examples** — `layouts/valid/`, `layouts/invalid/`, `layouts/README.md`
   - Add `layouts/valid/camera.json` (a camera item at the root and one in a folder, with and without `name` / `icon`).
   - Add `layouts/invalid/camera-wrong-domain.json` (`{"type": "camera", "entity": "light.kitchen"}`) and `layouts/invalid/camera-without-entity.json`.
   - Add a camera item to `layouts/valid/house.json` (it is the layout used for captures) with entity `camera.front_door`.
   - Describe the rule in `layouts/README.md`.

2. **Handheld model and validation** — `src/layout.rs`
   - Add `Item::Camera { entity: String, name: Option<String>, icon: Option<String> }`.
   - In `item()` (the `"control" | "sensor"` arm, about line 185): handle `"camera"`; `entity` required and well formed as for the others; domain other than `camera` is a format error with the item's path (`items[0].entity: …`), not a skip.
   - `Layout::entity_ids()` includes camera entities, so their state is fetched.

3. **Handheld tile** — `src/tile_view.rs`, `src/icons.rs`, `src/main.rs`
   - `tile()` in `src/tile_view.rs`: a camera item shows its name (item name, else friendly name, else entity id) and the entity's state; unknown / unavailable entity → dimmed `unavailable`, like the other entity items. No unit, no rounding.
   - `src/icons.rs`: default icon for a camera item (`mdi:cctv`; check it exists in `assets/mdi-codepoints.txt`), used when neither the item nor the entity has one.
   - `src/main.rs` (`Action::Activate`, `self.nav.enter(layout)` match): A on a camera item does nothing for now and cancels a pending confirmation (the view is task F03-camera-view). Fix every other exhaustive `match` on `Item`.

4. **Integration validation** — `custom_components/hhha/validation.py`
   - In the item check (about line 173): `camera` needs `entity` (same id rule), domain must be `camera` → error `{path}.entity` otherwise; unknown entity → the usual warning (BR-06). Error wording close to the handheld's.

5. **Format text and tool descriptions** — `custom_components/hhha/format.md`, `custom_components/hhha/tools.py`
   - `format.md`: add `camera` to the type table and the type list (lines 32–48), say that A opens a live picture, that only `camera.*` entities are allowed, and add one to the example.
   - `tools.py`: update any description that enumerates the item types.

6. **Version** — `custom_components/hhha/manifest.json`
   - `"version": "0.2.0"`.

## Tests

- `src/layout.rs` tests: the shared-directory tests (`VALID_DIR` / `INVALID_DIR`, about line 210) pick the new files up; add unit cases for the error path of a wrong-domain camera and for `entity_ids()`.
- `src/tile_view.rs` tests: camera tile name / state / dimmed when unknown.
- `src/main.rs` tests (`Bench`): A on a camera tile sends no command.
- `ha/tests/test_validation.py`: the shared-directory tests pick the new files up; add cases for path and message of the wrong-domain error and for the unknown-entity warning.
- `ha/tests/test_tools.py`: `get_layout`'s `format` mentions `camera`; `set_layout` accepts the valid example and rejects the wrong-domain one.
- Run: `./build.sh run cargo test --release`, `./build.sh check`, `./build.sh ha-test`.

## Dependencies

None. First task.

**Cross-component touchpoints**:
- `layouts/valid/*.json`, `layouts/invalid/*.json` — read by `src/layout.rs` tests and `ha/tests/test_validation.py`; owned by this task.
- `layouts/valid/house.json` — also used by `tools/mock_ha.py --layout` captures and by the ignored tests in `src/ha.rs` / `src/main.rs`; check none of them count items of the root page (adding a tile may move a paging assertion — if so, put the camera in a folder instead of changing the assertion).
- `tools/mock_ha.py` `STATES` — add `camera.front_door` (`idle`) so the tile is not dimmed in captures; owned by this task. Task F03-camera-stream adds the camera endpoints.
- `README.md`, `CLAUDE.md` — orchestrator only.

## Notes

- Today `layouts/valid/unknown-type.json` documents that unknown types are accepted and skipped; that stays true for other types.
- A layout with a camera item saved by the new integration is ignored by an old handheld build (ERR-03), and the other way round an old integration only warns. No ordering constraint between the two sides.
