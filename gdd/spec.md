# System Specification

> Machine-readable, diff-friendly final state.
> Compare with `gdd/state.md` to see what remains: `diff gdd/spec.md gdd/state.md`
> **Rule**: every item here must be verifiable by a test or observable behavior.

> Populate from gdd/spec_template.md. All acceptance criteria here must be [x].

---

## 2. Functional Features

### F-01: Tile navigation from a configurable layout

**Actor**: Handheld user
**Preconditions**: `config.json` is valid; Home Assistant is reachable or a cached layout exists
**Trigger**: App start; d-pad, A, B, X, L1/R1 presses

**Behavior**:
1. On start the app downloads the layout from `layout_url`, validates it (§3.2–3.3) and saves it as `layout.cache.json` next to `config.json`.
2. The root folder is shown as a grid of 4 columns x 3 rows of tiles. Each tile is a rectangle of at least 228 x 180 px with 20 px rounded corners, showing an icon, a name and, for entity items, the current state.
3. The header shows the path of the open folder (for example `Home › Ground floor › Kitchen`) and, when a folder has more than 12 items, the page as `n/m`.
4. The d-pad moves the selection within the grid; moving past the left or right edge, or pressing L1/R1, changes page.
5. A on a folder tile opens it. B returns to the parent folder with the previously opened tile selected. B at the root exits; MENU exits from anywhere.
6. A on a control tile performs the action for its domain (BR-01). The tile shows the new state within 2 s of Home Assistant applying it.
7. A sensor tile shows the entity's state and unit (for example `21.4 °C`, `612 ppm`). A does nothing on it.
8. Tiles of entities in an active state (BR-03) are drawn with the accent background; unavailable or unknown entities are drawn dimmed with the label `unavailable`.
9. X downloads the layout again and refreshes all states. States also refresh every 5 s.

**Alternative flows**:
- `layout_url` is not set → the app shows the flat entity list.
- Download fails or the layout is invalid, cache exists → the cached layout is used and the footer shows ERR-01 or ERR-02.
- Download fails or the layout is invalid, no cache → a full-screen message shows ERR-01 or ERR-02; X retries.
- A on a control whose action is risky (BR-02) → the footer shows `Press A again to unlock` (or `open`); a second A within 3 s performs it, anything else cancels.
- An item references an entity Home Assistant does not report → the tile is shown dimmed as `unavailable` and A does nothing.
- An item has an unknown `type` or a control has an unsupported domain → that item is skipped and logged (ERR-03); the rest of the layout loads.
- A folder has no items → it opens to an empty grid with the text `Empty`.

**Postconditions**:
- After a successful download, `layout.cache.json` equals the downloaded layout.
- After a failed download or validation, `layout.cache.json` is unchanged.

**Acceptance Criteria**:
- [x] A layout with 3 levels of nested folders can be navigated down with A and back up with B, and the header path matches at every level.
- [x] A folder with 13 items shows 12 tiles on page `1/2` and 1 on page `2/2`.
- [x] Pressing A on a `light`, `switch`, `fan` or `input_boolean` tile toggles it, and the tile shows the new state within 2 s.
- [x] Pressing A on a `scene`, `script` or `button` tile runs it.
- [x] Pressing A once on a locked `lock` tile does not unlock it; a second A within 3 s does; after 3 s without a second press nothing happens.
- [x] Pressing A on an unlocked `lock` tile locks it without confirmation.
- [x] A sensor tile shows state and unit, and its value changes within 6 s of changing in Home Assistant.
- [x] With the layout host unreachable and a cache present, the app shows the cached layout within 6 s of start and the footer shows ERR-01.
- [x] A layout that is not valid JSON, or has `version` other than 1, never replaces the cache and produces ERR-02.
- [x] With `layout_url` absent, the flat entity list is shown.
- [x] All tile text and icons are legible in a `./build.sh shot` capture at 1024 x 768, with no text drawn outside its tile.
- [x] Icons are named with Home Assistant's `mdi:` names and drawn from an icon font embedded in the binary; the binary still depends only on libSDL2 and glibc.

---

## 3. Data Model

### 3.1 Entity: Config (`config.json`)

| Field | Type | Nullable | Constraints | Default |
|-------|------|----------|-------------|---------|
| layout_url | string | Yes | `http://` or `https://` URL, or a path starting with `/` that is resolved against `url` | NULL |

---

### 3.2 Entity: Layout (root of the layout JSON)

| Field | Type | Nullable | Constraints | Default |
|-------|------|----------|-------------|---------|
| version | integer | No | must be 1 | — |
| title | string | Yes | 1–40 characters | `"Home"` |
| items | array of Item | No | 0–200 entries | — |

---

### 3.3 Entity: Item

| Field | Type | Nullable | Constraints | Default |
|-------|------|----------|-------------|---------|
| type | string | No | `folder`, `control` or `sensor` | — |
| name | string | folder: No; others: Yes | 1–40 characters | entity's friendly name |
| icon | string | Yes | `mdi:<name>` | entity's icon in Home Assistant, else a default per type/domain |
| items | array of Item | folder: No | folder only; 0–200 entries | — |
| entity | string | control, sensor: No | control/sensor only; `<domain>.<object_id>` | — |

**Invariants**:
- Folders nest at most 8 levels deep.
- A `control` item's domain is one of those in BR-01.

Example:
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

Validation: on the handheld, after every download and before the cache is written.

---

## 5. Business Rules

| ID | Rule | Enforced In |
|----|------|-------------|
| BR-01 | Control action by domain: `light`, `switch`, `fan`, `input_boolean` → toggle; `scene`, `script` → turn on; `button`, `input_button` → press; `lock` → lock if unlocked, unlock if locked; `cover` → close if open, open if closed. | Handheld app |
| BR-02 | Unlocking a `lock` and opening a `cover` require a second A press within 3 s. Locking and closing never do. | Handheld app |
| BR-03 | Active states are `on`, `open`, `unlocked` and `playing`. | Handheld app |
| BR-04 | The cache is only ever overwritten by a layout that passed validation. | Handheld app |

---

## 9. External Interface Specifications

### 9.1 Layout host

| Property | Value |
|----------|-------|
| Auth method | None in v1 (`GET layout_url`) |
| Rate limits | One request at start and one per X press |
| Data exchanged | Receives the layout JSON (§3.2) |
| Failure behavior | Cached layout is used; see ERR-01 |
| Known gaps | Editing and hosting are specified separately (F-02) |

---

## 10. Error Catalog

| ID | Trigger | System Behavior | User-Visible Message |
|----|---------|-----------------|----------------------|
| ERR-01 | Layout download fails (network, timeout over 5 s, non-200) | Use cache if present | `Layout not updated — using saved copy` / `Cannot load layout: <reason>` |
| ERR-02 | Layout is not valid JSON or breaks §3.2–3.3 | Keep cache; use it if present | `Layout is invalid: <first problem>` |
| ERR-03 | Item with unknown `type` or unsupported control domain | Skip the item, log it | none |

---

## 11. Glossary

| Term | Definition |
|------|-----------|
| Control | An item that performs an action on one entity when A is pressed |
| Folder | An item that contains other items (a floor, a room, any group) |
| Layout | The JSON document describing the folder tree shown on the handheld |
| Sensor | An item that only displays one entity's state |
| Tile | The rounded rectangle representing one item in the grid |
