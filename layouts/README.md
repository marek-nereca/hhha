# Shared example layouts

These files are the contract for BR-07: the handheld (`src/layout.rs`) and the
Home Assistant integration must accept every file in `valid/` and reject every
file in `invalid/`. Both test suites read this directory. Later work may add
files, but must not change the verdict of an existing one.

## Rules (spec §3.2–3.3)

- The document is a JSON object. Keys not named below are ignored.
- `version` is required and is the integer `1` (`1.0` and `"1"` are rejected).
- `title` is optional; a string of 1–40 characters. Default `"Home"`.
- `items` is required at the root and in every folder; an array of at most 200
  entries. Every entry is a JSON object with a string `type`.
- `folder`: `name` and `items` are required. Folders nest at most 8 deep
  (a folder in the root `items` is level 1).
- `control`, `sensor`, `camera`: `entity` is required and has the form
  `<domain>.<object_id>`: exactly one `.`, both parts non-empty and made of
  `a-z`, `0-9` and `_`.
- `camera`: the entity's domain must be `camera`; any other domain is an
  error at the path of `entity` (a wrong `control` domain is only skipped, a
  wrong `camera` domain is not).
- `name` is a string of 1–40 characters; `icon` is a string `mdi:<name>` with
  a non-empty name.
- Lengths are counted in Unicode characters (code points), not bytes.
- An optional field (`title`, `icon`, `name` outside folders) set to `null` is
  the same as leaving it out.
- Not errors (ERR-03): an item with any other `type`, and a `control` whose
  domain is not one of `light`, `switch`, `fan`, `input_boolean`, `scene`,
  `script`, `button`, `input_button`, `lock`, `cover` (BR-01). The handheld
  drops such an item and logs it; the integration reports a warning. The
  fields of an unknown-`type` item are not checked.

Problems are reported as `<path>: <message>`, with paths like
`items[0].items[2].entity`. A missing field is reported at the path the field
would have; a folder that is nested too deep is reported at the path of that
folder. Problems of the document itself (not JSON, not an object) use the
path `layout`. The handheld reports the first problem in document order.

## valid/

- `example.json` — the example from spec §3.3.
- `empty-root.json` — `items: []` at the root is allowed.
- `nested-8-deep.json` — 8 levels of folders, the maximum.
- `folder-13-items.json` — a folder with 13 items (more than one page of 12).
- `unknown-type.json` — an item with an unknown `type` (`gauge`) is skipped, its sibling stays (ERR-03).
- `unsupported-control-domain.json` — a `control` on `sensor.x` is skipped, the `sensor` on the same entity stays (ERR-03).
- `optional-fields.json` — `title`, `icon` and `name` present.
- `null-optional-fields.json` — `title`, `icon` and `name` set to `null` count as absent.
- `house.json` — a house with floors, rooms (folders three levels deep) and an empty folder, using the entity ids of `tools/mock_ha.py`; the Hallway has a lock, a cover, a button and sensors with and without a unit; `light.pantry` and `sensor.hallway_humidity` are ones the mock does not report; the root ends with the camera `camera.front_door`.
- `camera.json` — a `camera` item in the root without `name` and `icon`, and one in a folder with both.

## invalid/

- `not-json.json` — the document is not valid JSON.
- `version-2.json` — `version` must be 1. Path: `version`.
- `missing-version.json` — `version` is required. Path: `version`.
- `missing-items.json` — root `items` is required. Path: `items`.
- `folder-without-name.json` — a folder needs `name`. Path: `items[0].items[1].name`.
- `folder-without-items.json` — a folder needs `items`. Path: `items[0].items`.
- `control-without-entity.json` — a control needs `entity`. Path: `items[0].entity`.
- `bad-entity-id.json` — `entity` must be `<domain>.<object_id>`. Path: `items[0].entity`.
- `name-too-long.json` — `name` of 41 characters. Path: `items[0].name`.
- `title-empty.json` — `title` of 0 characters. Path: `title`.
- `icon-without-mdi-prefix.json` — `icon` must start with `mdi:`. Path: `items[0].icon`.
- `nested-9-deep.json` — 9 levels of folders. Path: `items[0]` repeated 9 times, joined with `.` (the ninth folder).
- `too-many-items.json` — 201 entries in the root `items`. Path: `items`.
- `camera-wrong-domain.json` — a camera on `light.kitchen`; its entity must be of the `camera` domain. Path: `items[0].entity`.
- `camera-without-entity.json` — a camera needs `entity`. Path: `items[0].entity`.
