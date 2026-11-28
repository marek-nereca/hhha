# Implementation Plan

Generated: 2026-11-28
Gap basis: diff gdd/spec.md gdd/state.md as of 2026-11-28 (F-03 only; F-01 and F-02 have no gap)

## Priority Order

Ordered by: dependencies first, then highest user-observable value.

1. [F-03: Camera item in the layout format](F03-camera-item.md) — both validators and the format text; lets layouts with cameras be saved and shown as tiles; no new dependency
2. [F-03: Camera frame source](F03-camera-stream.md) — stream, snapshot fallback, JPEG decoding, mock endpoints; the risky part (new dependency, unknown stream framing)
3. [F-03: Camera view on the handheld](F03-camera-view.md) — the full-screen view that uses 1 and 2

## Milestones

- **M1 — Cameras can be put in the layout**: task 1 — the integration (0.2.0) accepts and describes `camera` items; the handheld shows them as tiles that do nothing on A. Releasable on its own.
- **M2 — Live picture on the handheld**: tasks 2–3 — A on a camera tile opens the view.

## Dependency Map

- Tasks 1 and 3 both edit `src/main.rs`; task 3 runs after task 1.
- Tasks 1 and 2 both edit `tools/mock_ha.py` (`STATES` in 1, endpoints and threading in 2); run them one after the other, or give the file to task 2 and have the orchestrator add the `STATES` entry.
- `Cargo.toml` / `Cargo.lock`: task 2 only.
- `layouts/`: task 1 only.
- `README.md`, `CLAUDE.md`, `gdd/`: orchestrator only.

## Out of Scope

- Tile thumbnails, a frame-rate target, zoom and switching cameras with L1/R1 — decided against when F-03 was specified.
- HLS / WebRTC video and audio — excluded by SC-04.
