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
1. On start the app downloads the layout from `layout_url`, sending the Home Assistant token as a Bearer header when the URL has the same origin as `url`, validates it (§3.2–3.3) and saves it as `layout.cache.json` next to `config.json`.
2. The root folder is shown as a grid of 4 columns x 3 rows of tiles. Each tile is a rectangle of at least 228 x 180 px with 20 px rounded corners, showing an icon, a name and, for entity items, the current state.
3. The header shows the path of the open folder (for example `Home › Ground floor › Kitchen`) and, when a folder has more than 12 items, the page as `n/m`.
4. The d-pad moves the selection within the grid; moving past the left or right edge, or pressing L1/R1, changes page.
5. A on a folder tile opens it. B returns to the parent folder with the previously opened tile selected. B at the root exits; MENU exits from anywhere.
6. A on a control tile performs the action for its domain (BR-01). The tile shows the new state within 2 s of Home Assistant applying it. A toggled tile that is `on` or `off` shows the other state at once; if Home Assistant has not reported that state within 5 s, the tile shows what Home Assistant reports.
7. A sensor tile shows the entity's state and unit (for example `21.4 °C`, `612 ppm`). A decimal value is rounded to one decimal place and a trailing `.0` is dropped (`28.7266` shows as `28.7`, `1309.0` as `1309`). A does nothing on it.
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
- [x] A layout download from a URL with the same origin as `url` carries the `Authorization` header; a download from a different origin does not.
- [x] Icons are named with Home Assistant's `mdi:` names and drawn from an icon font embedded in the binary; the binary still depends only on libSDL2 and glibc.

---

### F-02: Layout storage and agent editing in Home Assistant

**Actor**: An AI agent (Claude) connected through Home Assistant's official MCP Server integration; the handheld as reader
**Preconditions**: The `hhha` custom integration is installed and set up; for editing, its tool API is selected in the MCP Server integration
**Trigger**: An agent calls one of the tools in §4.2; the handheld requests §4.1

**Behavior**:
1. The integration stores one layout in Home Assistant's own storage and serves it at `GET /api/hhha/layout` to authenticated callers.
2. `list_entities` returns every entity in Home Assistant with its id, name, domain, area, floor and unit, whether or not it is exposed to Assist.
3. `get_layout` returns the stored layout, its revision number and a description of the layout format.
4. `validate_layout` checks a layout against §3.2–3.3 and the entity registry and returns errors and warnings without saving.
5. `set_layout` validates the same way; with no errors it saves the layout as a new revision and returns the revision number and any warnings.
6. `restore_layout` makes an earlier revision the current one, as a new revision.

**Alternative flows**:
- `set_layout` with format errors → nothing is saved; every error is returned with the path of the offending item (for example `items[0].items[2].entity`) and the rule it breaks.
- A layout references an entity Home Assistant does not know → warning `unknown entity`; the layout is still saved.
- `get_layout` or `GET /api/hhha/layout` before any layout was saved → ERR-04.
- `restore_layout` with a revision that is not kept → ERR-05; the current layout is unchanged.

**Postconditions**:
- After a successful `set_layout` or `restore_layout`, `GET /api/hhha/layout` returns exactly that layout.
- After a rejected `set_layout`, the stored layout and revision are unchanged.

**Acceptance Criteria**:
- [x] With the integration's API selected in the MCP Server integration, an MCP client lists the five tools of §4.2.
- [x] `set_layout` with the example layout from §3.3 succeeds, and `GET /api/hhha/layout` then returns it byte-equivalent as JSON.
- [x] `set_layout` with `version` 2, a missing folder `name`, or folders nested 9 deep saves nothing and returns one error per problem, each with a path.
- [x] `set_layout` naming a non-existent entity saves the layout and returns exactly one warning for that entity.
- [x] `GET /api/hhha/layout` without a valid token returns 401; with one and no saved layout returns 404.
- [x] After 11 successful saves, revisions 2 to 11 can be restored and revision 1 returns ERR-05.
- [x] The stored layout survives a Home Assistant restart.
- [x] A layout accepted by `set_layout` is accepted by the handheld's validation, and one rejected by the handheld is rejected by `set_layout` (verified with a shared set of example layouts).
- [x] `list_entities` includes an entity that is not exposed to Assist.

---

### F-03: Camera view

**Actor**: Handheld user
**Preconditions**: A layout is loaded and contains a `camera` item; Home Assistant is reachable
**Trigger**: A on a camera tile

**Behavior**:
1. A `camera` item is shown as a tile with an icon, its name and the camera's state (for example `idle`, `streaming`). No picture is fetched for the tile.
2. A on the tile opens the camera view: the picture fills the screen, scaled to fit with its aspect ratio kept and black bars where needed. The header shows the path ending in the camera's name.
3. The app requests `GET /api/camera_proxy_stream/<entity>` with the Bearer token and draws each JPEG frame as it arrives.
4. If the stream cannot be opened or delivers no frame within 5 s, the app requests `GET /api/camera_proxy/<entity>` once per second instead and draws each snapshot.
5. Until the first frame arrives the view shows `Connecting…`.
6. B closes the view and returns to the folder with the camera tile selected. MENU exits the app.
7. While the view is closed, no camera request is made. Closing the view ends the stream within 2 s.

**Alternative flows**:
- Neither the stream nor the snapshot delivers a frame → the view shows ERR-06; X retries; B goes back.
- A frame cannot be decoded → it is skipped and logged; the last good frame stays on screen.
- Frames stop arriving for 10 s after at least one was shown → the footer shows `Picture is not updating`; the app reconnects (step 3) and the message clears on the next frame.
- The entity is not reported by Home Assistant → the tile is dimmed as `unavailable` and A does nothing.
- A `camera` item whose entity is not of the `camera` domain → format error (§3.3).

**Postconditions**:
- After B, no connection to a camera endpoint remains open.

**Acceptance Criteria**:
- [x] A on a camera tile shows a first frame within 3 s against a test server that streams MJPEG.
- [x] Against a server that offers only snapshots, the view shows a frame within 7 s and replaces it at least every 2 s.
- [x] A 1920 x 1080 frame is drawn 1024 px wide and 576 px high, centred, with nothing outside the screen.
- [x] After B, the test server sees the stream connection closed within 2 s and receives no further camera requests.
- [x] With both endpoints returning 404, the view shows ERR-06 and X retries.
- [x] A corrupt frame between two good ones does not close the view; the next good frame is shown.
- [x] `set_layout` and the handheld both accept `{"type": "camera", "entity": "camera.front_door"}` and both reject a `camera` item with entity `light.kitchen` (shared example layouts, BR-07).
- [x] `get_layout`'s format text describes the `camera` type.
- [x] With the camera view implemented, the binary still depends only on libSDL2 and glibc.
- [x] On the Brick, a camera view of a real camera is legible in a `./build.sh shot` capture.

---

### F-04: Layout access from any Home Assistant client

**Actor**: An AI agent connected to Home Assistant by any route (the official MCP Server integration, the community ha-mcp server, or any client that can call services); the handheld as reader
**Preconditions**: The `hhha` integration is installed and set up
**Trigger**: An agent lists or calls a `hhha.*` service, searches entities, or calls a §4.2 tool

**Behavior**:
1. The integration registers the services `hhha.list_entities`, `hhha.get_layout`, `hhha.validate_layout`, `hhha.set_layout` and `hhha.restore_layout` (§4.3). They take the same arguments and return, as service response data, the same objects as the §4.2 tools.
2. The tools and the services share one implementation (BR-08). A save through either one creates the next revision in the same history (§3.4), and either one can restore it.
3. Every service description starts with what hhha is ("Layout of the hhha handheld remote (Handheld Home Assistant): a tree of folders shown as tiles on a TrimUI Brick"), then says what the service does and that `hhha.get_layout` returns the full format description. Every field has a description.
4. The integration creates a device named `Handheld Home Assistant` with one sensor, `sensor.hhha_layout`, named `Handheld Home Assistant layout` (§3.5). Its state is the current revision; its attributes give the time of the last save, item and folder counts, and a `how_to_edit` text naming the services and the MCP tools.
5. The sensor updates within 1 s after a save or restore made through either route.
6. Users of the official MCP Server see the same five tools, with the same names, descriptions and results. The handheld and `GET /api/hhha/layout` do not change.
7. The README opens with what the integration is and is not (no editor, no settings screen, no device entities besides the status sensor), how the layout is edited, and the two ways an agent reaches it. `AGENTS.md` at the repo root is a short guide for AI coding sessions working on the code.

**Alternative flows**:
- No layout saved → the sensor's state is `unknown`; `hhha.get_layout` returns the same `No layout saved` result as the tool (ERR-04), including `format`.
- `hhha.restore_layout` with a revision that is not kept → same result as the tool (ERR-05); nothing changes.
- `hhha.set_layout` with format errors → `{saved: false, errors, warnings}` as response data; nothing is saved (BR-05).
- `hhha.set_layout` or `hhha.restore_layout` called without asking for a response → the save still happens. The read services refuse to run unless a response is requested.

**Postconditions**:
- After a save or restore through either route, `GET /api/hhha/layout`, the tool `get_layout`, the service `hhha.get_layout` and `sensor.hhha_layout` all report the same revision.

**Acceptance Criteria**:
- [x] Home Assistant's service list contains the five `hhha.*` services, each with a description that names hhha and the handheld, and a description for every field.
- [x] For the same input, each service returns the same JSON as its §4.2 tool, checked for the §3.3 example layout, the invalid layouts in `layouts/invalid/`, an unknown entity, no saved layout, and an unknown revision.
- [x] A layout saved with the tool `set_layout` can be read with `hhha.get_layout` at the same revision and restored with `hhha.restore_layout`, and the reverse.
- [x] After setup, `sensor.hhha_layout` exists on the device `Handheld Home Assistant`; its state is `unknown` before the first save, equals the current revision within 1 s of every save or restore, and keeps its value across a Home Assistant restart.
- [x] An entity search for `hhha` and one for `Handheld Home Assistant` both return `sensor.hhha_layout`.
- [x] The existing §4.2 tool tests and §4.1 endpoint tests pass with unchanged assertions.
- [x] In a Claude session connected only through ha-mcp, "put the kitchen lights in a Kitchen folder on my handheld" saves a new revision and pressing X on the handheld shows the folder; "undo that" restores the previous revision.
- [x] The same two requests succeed in a session connected only through the official MCP Server.
- [x] The README's first section states what the integration is and is not, how the layout is edited, and both access routes; `AGENTS.md` exists at the repo root and links to `CLAUDE.md` for commands and rules.

---

## 3. Data Model

### 3.1 Entity: Config (`config.json`)

| Field | Type | Nullable | Constraints | Default |
|-------|------|----------|-------------|---------|
| layout_url | string | Yes | `http://` or `https://` URL, or a path starting with `/` that is resolved against `url`; recommended value `/api/hhha/layout` | NULL |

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
| type | string | No | `folder`, `control`, `sensor` or `camera` | — |
| name | string | folder: No; others: Yes | 1–40 characters | entity's friendly name |
| icon | string | Yes | `mdi:<name>` | entity's icon in Home Assistant, else a default per type/domain |
| items | array of Item | folder: No | folder only; 0–200 entries | — |
| entity | string | control, sensor, camera: No | control/sensor/camera only; `<domain>.<object_id>` | — |

**Invariants**:
- Folders nest at most 8 levels deep.
- A `control` item's domain is one of those in BR-01.
- A `camera` item's entity has the domain `camera`.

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

### 3.4 Entity: Stored layout (Home Assistant storage)

| Field | Type | Nullable | Constraints | Default |
|-------|------|----------|-------------|---------|
| revision | integer | No | starts at 1, increases by 1 per save | — |
| saved_at | timestamp (UTC) | No | — | time of save |
| layout | Layout (§3.2) | No | passed validation | — |

**Invariants**:
- At most the 10 most recent revisions are kept.
- The current layout is the highest revision.

---

### 3.5 Entity: Layout status sensor (`sensor.hhha_layout`)

| Field | Type | Nullable | Constraints | Default |
|-------|------|----------|-------------|---------|
| state | integer | Yes | current revision (§3.4); `unknown` when none is saved | `unknown` |
| saved_at | timestamp (UTC) | Yes | `saved_at` of the current revision | null |
| items | integer | Yes | number of items in the layout, at all levels | null |
| folders | integer | Yes | number of folder items | null |
| how_to_edit | string | No | names the `hhha.*` services and the MCP Server tools; says that `hhha.get_layout` returns the format | fixed text |

**Invariants**:
- It holds no layout content; the layout is read with `hhha.get_layout`, keeping large attributes out of the recorder.

---

## 4. API Specification

### 4.1 GET /api/hhha/layout

**Auth**: Required (Home Assistant Bearer token)

**Response 200**: the current layout (§3.2).

**Error responses**:

| Status | Condition | Body |
|--------|-----------|------|
| 401 | missing or invalid token | Home Assistant's standard response |
| 404 | no layout saved | `{"message": "No layout saved"}` |

**Side effects**: none.

---

### 4.2 Agent tools (exposed through the official MCP Server integration)

| Tool | Arguments | Returns | Saves |
|------|-----------|---------|-------|
| `list_entities` | `domain?`, `area?` | list of `{entity_id, name, domain, area, floor, unit}` | No |
| `get_layout` | — | `{revision, layout, format}` | No |
| `validate_layout` | `layout` | `{valid, errors[], warnings[]}` | No |
| `set_layout` | `layout` | `{saved, revision, errors[], warnings[]}` | Yes |
| `restore_layout` | `revision` | `{saved, revision}` | Yes |

Each error and warning is `{path, message}`.

---

### 4.3 Home Assistant services (domain `hhha`)

| Service | Fields | Response | Saves |
|---------|--------|----------|-------|
| `hhha.list_entities` | `domain?`, `area?` | as tool `list_entities` | No (response required) |
| `hhha.get_layout` | — | as tool `get_layout` | No (response required) |
| `hhha.validate_layout` | `layout` (object or JSON string) | as tool `validate_layout` | No (response required) |
| `hhha.set_layout` | `layout` (object or JSON string) | as tool `set_layout` | Yes (response optional) |
| `hhha.restore_layout` | `revision` | as tool `restore_layout` | Yes (response optional) |

**Auth**: any authenticated Home Assistant user, the same as the tools.

---

## 5. Business Rules

| ID | Rule | Enforced In |
|----|------|-------------|
| BR-01 | Control action by domain: `light`, `switch`, `fan`, `input_boolean` → toggle; `scene`, `script` → turn on; `button`, `input_button` → press; `lock` → lock if unlocked, unlock if locked; `cover` → close if open, open if closed. | Handheld app |
| BR-02 | Unlocking a `lock` and opening a `cover` require a second A press within 3 s. Locking and closing never do. | Handheld app |
| BR-03 | Active states are `on`, `open`, `unlocked` and `playing`. | Handheld app |
| BR-04 | The cache is only ever overwritten by a layout that passed validation. | Handheld app |
| BR-05 | A layout with any format error is never stored. | HA integration |
| BR-06 | An unknown entity is a warning and never blocks a save. | HA integration |
| BR-07 | The handheld and the integration accept exactly the same set of layouts. | Shared example layouts run by both test suites |
| BR-08 | The §4.2 tools and the §4.3 services run the same code: same validation, same revision history, same results. | HA integration (one implementation, both registered) |

---

## 8. System Constraints

| ID | Constraint | Rationale |
|----|------------|-----------|
| SC-01 | The project ships no MCP server of its own; agents reach the layout through Home Assistant, via the official MCP Server integration (§4.2) or the integration's services (§4.3). | One less service to run and secure; works with any Home Assistant client |
| SC-02 | One layout per Home Assistant installation in v1. | Scope |
| SC-03 | Editing must work with no skill or plugin installed on the client; tool and service descriptions, `get_layout`'s format text and validation errors carry all needed knowledge. | Works from any client; nothing to keep in sync |
| SC-04 | The camera view shows JPEG frames only; no HLS or WebRTC video and no audio. | A video decoder would break the rule that the binary depends only on libSDL2 and glibc |
| SC-05 | Camera frames are requested only while a camera view is open. | Battery |

---

## 9. External Interface Specifications

### 9.1 Layout host

| Property | Value |
|----------|-------|
| Auth method | Home Assistant Bearer token for URLs with the same origin as `url`, none otherwise (`GET layout_url`) |
| Rate limits | One request at start and one per X press |
| Data exchanged | Receives the layout JSON (§3.2) |
| Failure behavior | Cached layout is used; see ERR-01 |

---

### 9.2 Home Assistant MCP Server integration

| Property | Value |
|----------|-------|
| Auth method | Home Assistant's own (handled by that integration) |
| Data exchanged | Exposes the tools of §4.2 to MCP clients |
| Failure behavior | If it is not installed or our API is not selected, editing is unavailable; the handheld keeps working from the stored layout |
| Known gaps | Reachable only where Home Assistant is reachable (tailnet in the current setup) |

---

### 9.3 Home Assistant camera proxy

| Property | Value |
|----------|-------|
| Auth method | Home Assistant Bearer token |
| Rate limits | One open stream, or one snapshot request per second, and only while a camera view is open (SC-05) |
| Data exchanged | Receives an MJPEG stream (`GET /api/camera_proxy_stream/<entity>`) or one JPEG (`GET /api/camera_proxy/<entity>`) |
| Failure behavior | Stream falls back to snapshots; with neither, see ERR-06 |

---

### 9.4 Home Assistant service API

| Property | Value |
|----------|-------|
| Auth method | Home Assistant's own |
| Data exchanged | §4.3 services with response data; clients such as ha-mcp list them (with descriptions) and call them with a response requested |
| Failure behavior | A client that cannot read service responses can still save but cannot read the layout; the MCP Server route remains |

---

## 10. Error Catalog

| ID | Trigger | System Behavior | User-Visible Message |
|----|---------|-----------------|----------------------|
| ERR-01 | Layout download fails (network, timeout over 5 s, non-200 including 401 and 404) | Use cache if present | `Layout not updated — using saved copy` / `Cannot load layout: <reason>` |
| ERR-02 | Layout is not valid JSON or breaks §3.2–3.3 | Keep cache; use it if present | `Layout is invalid: <first problem>` |
| ERR-03 | Item with unknown `type` or unsupported control domain | Skip the item, log it | none |
| ERR-04 | Layout requested before any was saved | 404 / tool error | `No layout saved` |
| ERR-05 | `restore_layout` with a revision not kept | Nothing changes | `Revision <n> is not available` |
| ERR-06 | No camera frame can be fetched from the stream or the snapshot endpoint | Stay in the camera view; X retries | `Cannot show camera: <reason>` |

---

## 11. Glossary

| Term | Definition |
|------|-----------|
| Camera | An item that opens a live picture of one camera entity |
| Control | An item that performs an action on one entity when A is pressed |
| Folder | An item that contains other items (a floor, a room, any group) |
| Layout | The JSON document describing the folder tree shown on the handheld |
| Sensor | An item that only displays one entity's state |
| Status sensor | `sensor.hhha_layout`: shows the current layout revision so the integration is visible and searchable in Home Assistant |
| Tile | The rounded rectangle representing one item in the grid |
