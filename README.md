# hhha — Handheld Home Assistant

A Home Assistant remote control for the TrimUI Brick (NextUI / MinUI).
It lists your lights, switches, fans, covers, helpers, scenes and scripts and
lets you toggle them with the A button.

## What it is

hhha has two parts:

- **The handheld app** for the TrimUI Brick. It shows your Home Assistant
  entities as tiles in folders, or as a flat list without a layout.
- **The Home Assistant integration** `custom_components/hhha`. It stores the
  tile layout and serves it to the handheld.

What the integration is not: it has no layout editor, no settings screen and
nothing to configure. It adds no device entities besides one status sensor,
`sensor.hhha_layout`.

How the layout is edited: you ask an AI agent, and the agent changes the
layout through Home Assistant. Home Assistant checks every save and refuses a
broken layout. It keeps the 10 most recent revisions, so any change can be
undone. The handheld loads the new layout when you press X.

How an agent reaches the layout, two ways:

- **The official MCP Server integration**, with the "HHHA layout" API
  selected. The agent gets the tools `list_entities`, `get_layout`,
  `validate_layout`, `set_layout` and `restore_layout`.
- **The `hhha.*` services** (`hhha.list_entities`, `hhha.get_layout`, ...),
  for any client that can call Home Assistant services with a response, for
  example the community ha-mcp server.

Both ways behave the same and share one revision history: a change made
through one can be undone through the other.

To find it in Home Assistant, look for `sensor.hhha_layout` ("Handheld Home
Assistant layout"). Its state is the current revision, its `saved_at`
attribute says when the layout last changed, and its `how_to_edit` attribute
explains the services to an agent that finds it.

Needs integration version 0.3.0 or later.

## Build

Requires only Docker.

    ./build.sh image   # once
    ./build.sh pak     # produces dist/HHHA.pak.zip

## Install

1. Unzip `dist/HHHA.pak.zip` into `Tools/tg5040/` on the SD card
   (MinUI uses `Tools/tg3040/` for the Brick).
2. In `HHHA.pak`, copy `config.example.json` to `config.json` and set:
   - `url` — your Home Assistant address. Use the IP address; `.local` names
     usually do not resolve on the device.
   - `token` — a long-lived access token (Home Assistant → your profile →
     Security → Long-lived access tokens).
   - `domains` — optional; which entity types to show, in display order.
   - `layout_url` — optional; where the tile layout is downloaded from. Either
     a full `http://` / `https://` URL, or a path starting with `/`, which is
     taken relative to `url` (recommended: `/api/hhha/layout`). Without it the
     flat entity list is shown.
3. Connect the Brick to Wi-Fi and start HHHA from the Tools menu. If HHHA is
   not listed, power the Brick off fully and boot it again; a newly added pak
   does not show up after only waking from sleep.

Updating by unzipping a new build over the old one keeps your `config.json`.

## Home Assistant integration

`custom_components/hhha` is a Home Assistant custom integration that stores
the tile layout (the 10 most recent revisions) and serves the current one at
`GET /api/hhha/layout` to callers with a valid access token. Install it by
adding this repository to HACS as a custom repository, or by copying
`custom_components/hhha` into the `custom_components` folder of your Home
Assistant configuration; restart Home Assistant and add "Handheld Home
Assistant" under Settings → Devices & services. Then set `layout_url` to
`/api/hhha/layout` in the handheld's `config.json`.

Its tests run in their own Docker image:

    ./build.sh ha-image   # once, and again when ha/Dockerfile changes
    ./build.sh ha-test

## Editing the layout with Claude

The integration has no editor and ships no MCP server of its own. It adds five
tools (`list_entities`, `get_layout`, `validate_layout`, `set_layout`,
`restore_layout`) to Home Assistant as the tool API "HHHA layout", and Home
Assistant's official
[Model Context Protocol Server](https://www.home-assistant.io/integrations/mcp_server)
integration hands them to Claude or any other MCP client. Nothing has to be
installed on the client: the tools describe the layout format themselves. The
same description is in
[`custom_components/hhha/format.md`](custom_components/hhha/format.md).

1. Install the integration and add "Handheld Home Assistant" as described
   above.
2. Add the "Model Context Protocol Server" integration (Settings → Devices &
   services), open its settings (Configure) and select "HHHA layout" in the
   list of LLM APIs. Leaving "All LLM APIs" switched on works too; the tools
   are then listed with a prefix, as `hhha-layout__set_layout` and so on.
3. Connect the client to Home Assistant's MCP endpoint,
   `http(s)://<home-assistant>/api/mcp`, signing in as an administrator or
   with a long-lived access token of one. `/api/mcp/hhha` is the same endpoint
   limited to these five tools, whatever is selected in step 2. For example,
   with Claude Code:

       claude mcp add --transport http hhha http://<home-assistant>:8123/api/mcp/hhha \
         --header "Authorization: Bearer <token>"

4. On the handheld, set `layout_url` to `/api/hhha/layout` in `config.json`.

Then ask for what you want, for example "put the kitchen lights and the CO2
sensor in a Kitchen folder on my handheld". Press X on the handheld to load the
saved layout. Home Assistant keeps the 10 most recent revisions, so "undo that"
works as well. The client can reach the tools only where it can reach Home
Assistant.

### Without the MCP Server (services)

The same five operations are Home Assistant services (actions):
`hhha.list_entities`, `hhha.get_layout`, `hhha.validate_layout`,
`hhha.set_layout` and `hhha.restore_layout`. They take the same arguments as
the tools and return the same objects as response data. Any client that can
call a service and read its response can use them, for example the community
ha-mcp server; no other setup is needed. They need integration version 0.3.0
or later.

The read services (`list_entities`, `get_layout`, `validate_layout`) run only
with a response requested. `set_layout` and `restore_layout` save either way;
without a response, a save that fails raises an error.

To try one by hand, open Developer tools → Actions, switch to YAML mode,
enter

    action: hhha.get_layout
    data: {}

and perform the action. The response, shown below it, has `revision`,
`layout` and `format`, the description of the layout format. For
`set_layout` and `restore_layout`, switch on "Return response" to see the
result.

Then ask the agent, for example, "put the kitchen lights in a Kitchen folder
on my handheld", and press X on the handheld to see it. "Undo that" restores
the previous revision.

## Controls

With a layout (tiles):

| Button       | Action                                             |
|--------------|----------------------------------------------------|
| D-pad        | Move selection; past the left or right edge: page  |
| L1/R1        | Previous / next page                               |
| A            | Open folder / toggle or run / open camera          |
| B            | Back to the parent folder; exit at the top         |
| X            | Reload the layout and refresh                      |
| MENU         | Exit                                               |

Unlocking a lock and opening a cover need a second A within 3 s (the footer
says `Press A again to unlock` / `open`); anything else cancels. Locking and
closing happen at once. Sensor tiles show the value and its unit.

A on a camera tile opens a full-screen live picture of that camera. It comes
from Home Assistant's camera stream as a series of pictures, or as one picture
per second for cameras without a stream; there is no sound. In the camera view
B goes back to the tiles, X connects again and MENU exits. If no picture can be
fetched the view says `Cannot show camera: <reason>`; if the picture stops
changing for 10 s the footer says `Picture is not updating` and the app
reconnects. Nothing is fetched from a camera while its view is closed.

Without `layout_url` (flat list):

| Button       | Action                  |
|--------------|-------------------------|
| D-pad ↑/↓    | Move selection          |
| D-pad ←/→, L1/R1 | Page up / down      |
| A            | Toggle / run            |
| X            | Refresh                 |
| B, MENU      | Exit                    |

If something does not work, the log is `hhha.txt` in the firmware's logs
folder (`.userdata/tg5040/logs/`).

## Licence

hhha is released under the MIT licence (see `LICENSE`). The bundled fonts keep
their own licences:

The bundled text font is DejaVu Sans (see `assets/DejaVuSans-LICENSE.txt`).
The tile icons come from the bundled Material Design Icons webfont by
Pictogrammers (`@mdi/font`, Apache 2.0; see
`assets/MaterialDesignIcons-LICENSE.txt`). JPEG pictures are decoded with
`zune-jpeg`. `tools/gen_mdi_codepoints.py`
rebuilds the name table `assets/mdi-codepoints.txt` when the font is upgraded.
