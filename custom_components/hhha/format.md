# hhha layout format (version 1)

The layout is one JSON document. It decides what the hhha handheld remote
shows: a tree of folders whose tiles display and control Home Assistant
entities. The handheld is a small device with a d-pad and a few buttons, no
keyboard and no touch screen, so the layout is edited here, not on the device.

## How the handheld shows it

- The root and every folder are shown as a grid of 4 columns x 3 rows:
  12 tiles per page. Items appear in array order, left to right, top to
  bottom. A folder with more than 12 items gets more pages (L1/R1 change
  page), so put what is used most in the first 12.
- Each item is one tile with an icon, a name and, for entities, the current
  state. Tiles are small: keep names short.
- The header shows the path of the open folder, for example
  `Home › Ground floor › Kitchen`. The first part is the layout's `title`.
- The A button opens a folder, operates a control or opens a camera's live
  picture; B goes back up.
- The handheld downloads the layout when it starts and when X is pressed.

## The document

| Field | Type | Required | Rules |
|-------|------|----------|-------|
| `version` | integer | yes | must be `1` (not `1.0`, not `"1"`) |
| `title` | string | no | 1–40 characters; default `Home` |
| `items` | array of items | yes | at most 200 entries; may be empty |

## Items

Every item is a JSON object with a string `type`: `folder`, `control`,
`sensor` or `camera`.

| Field | Type | Used by | Rules |
|-------|------|---------|-------|
| `type` | string | all | `folder`, `control`, `sensor` or `camera` |
| `name` | string | all | 1–40 characters. Required for a folder. Optional for a control, sensor or camera: default is the entity's friendly name |
| `icon` | string | all | optional; `mdi:<name>`, a Material Design Icons name as used in Home Assistant, for example `mdi:sofa`. Default: the entity's icon in Home Assistant, else one chosen by type and domain |
| `items` | array of items | folder | required for a folder (may be empty); at most 200 entries |
| `entity` | string | control, sensor, camera | required; an entity id `<domain>.<object_id>` made of `a-z`, `0-9` and `_`, for example `light.kitchen`. For a camera the domain must be `camera` |

- `folder` — a group (a floor, a room, anything). Folders may contain
  folders, at most 8 levels deep; a folder directly in the root `items` is
  level 1. An empty folder opens to the text `Empty`.
- `control` — pressing A acts on the entity. Only the domains below work.
- `sensor` — shows the entity's state and unit (for example `21.4 °C`);
  pressing A does nothing. Any domain is allowed, so use `sensor` to display
  an entity that `control` does not support (`climate`, `binary_sensor`,
  `media_player`, `person`, ...).
- `camera` — the tile shows the camera's state (for example `idle` or
  `streaming`), not a picture; pressing A opens the camera's live picture
  on the whole screen and B closes it. Only `camera.*` entities are allowed:
  a `camera` item on an entity of any other domain is an error. For example
  `{ "type": "camera", "entity": "camera.front_door", "name": "Front door" }`.

### What a control does, by domain

| Domain | Pressing A |
|--------|------------|
| `light`, `switch`, `fan`, `input_boolean` | toggles it |
| `scene`, `script` | turns it on (runs it) |
| `button`, `input_button` | presses it |
| `lock` | locks it if unlocked, unlocks it if locked |
| `cover` | closes it if open, opens it if closed |

Unlocking a lock and opening a cover ask for a second A press within 3 s;
locking and closing happen at once. A tile is highlighted while its entity is
`on`, `open`, `unlocked` or `playing`.

## Other rules

- Lengths are counted in characters, not bytes.
- `title`, `icon`, and `name` outside folders may be `null`, which is the same
  as leaving them out.
- Keys not listed here are ignored.
- The same entity may appear in several places.

## Errors and warnings

Each problem is reported as `{path, message}`; the path points into the
document, for example `items[0].items[2].entity`. A missing field is reported
at the path it would have.

Errors mean the layout breaks a rule above. A layout with any error is not
saved; fix every error and send the whole layout again.

Warnings never block a save:

- `unknown entity` — Home Assistant has no entity with that id. The tile is
  shown dimmed as `unavailable`. Usually a typo: look the id up with
  `list_entities`.
- `control domain ... is not supported` — the handheld leaves this item out.
  Make it a `sensor`, or use an entity of a supported domain.
- `unknown type` — the handheld leaves this item out.

## Example

```json
{
  "version": 1,
  "items": [
    { "type": "folder", "name": "Ground floor", "icon": "mdi:home-floor-0", "items": [
      { "type": "folder", "name": "Kitchen", "items": [
        { "type": "control", "entity": "light.kitchen" },
        { "type": "control", "entity": "scene.cooking", "name": "Cooking" },
        { "type": "sensor", "entity": "sensor.kitchen_co2", "name": "CO2" }
      ]},
      { "type": "control", "entity": "lock.front_door" }
    ]}
  ]
}
```
