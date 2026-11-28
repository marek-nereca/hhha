# hhha — Handheld Home Assistant

A Home Assistant remote control for the TrimUI Brick (NextUI / MinUI).
It lists your lights, switches, fans, covers, helpers, scenes and scripts and
lets you toggle them with the A button.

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
3. Connect the Brick to Wi-Fi and start HHHA from the Tools menu. If HHHA is
   not listed, power the Brick off fully and boot it again; a newly added pak
   does not show up after only waking from sleep.

Updating by unzipping a new build over the old one keeps your `config.json`.

## Controls

| Button       | Action                  |
|--------------|-------------------------|
| D-pad ↑/↓    | Move selection          |
| D-pad ←/→, L1/R1 | Page up / down      |
| A            | Toggle / run            |
| X            | Refresh                 |
| B, MENU      | Exit                    |

If something does not work, the log is `hhha.txt` in the firmware's logs
folder (`.userdata/tg5040/logs/`).

The bundled font is DejaVu Sans (see `assets/DejaVuSans-LICENSE.txt`).
