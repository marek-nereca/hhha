# F-03: Camera view on the handheld

**Spec reference**: §2 / F-03 (behaviour 2, 5, 6, 7; alternative flows 1, 3), ERR-06
**Gap type**: Full gap
**Acceptance criteria** (from gdd/spec.md):
- [x] A on a camera tile shows a first frame within 3 s against a test server that streams MJPEG.
- [x] Against a server that offers only snapshots, the view shows a frame within 7 s and replaces it at least every 2 s.
- [x] A 1920 x 1080 frame is drawn 1024 px wide and 576 px high, centred, with nothing outside the screen.
- [x] After B, the test server sees the stream connection closed within 2 s and receives no further camera requests.
- [x] With both endpoints returning 404, the view shows ERR-06 and X retries.
- [x] A corrupt frame between two good ones does not close the view; the next good frame is shown.
- [x] On the Brick, a camera view of a real camera is legible in a `./build.sh shot` capture.

---

## Implementation Steps

1. **Fit rectangle (pure)** — new `src/camera_view.rs`
   - `fit(frame_w, frame_h, area_w, area_h) -> Rect`: largest rectangle of the frame's aspect ratio inside the area, centred. Decide and document the area: the spec's criterion (1920 x 1080 → 1024 x 576, centred) is met with the full 1024 x 768 screen as the area; the header path and the footer are drawn over or outside the picture — choose so that nothing of the picture is hidden for a 16:9 frame (bars are 96 px, the header is 84 px, the footer 60 px).

2. **View state** — `src/main.rs`
   - `App` gains the open camera view: entity, name, the `camera::Camera` handle, the last frame, the time of the last frame, an error text.
   - `Action::Activate` on `Item::Camera` whose entity Home Assistant reports and is not `unavailable` / `unknown` → open the view (`camera::open`). Needs the base URL and token: keep what `camera::open` needs from the `Config` loaded in `run()`.
   - While the view is open: B closes it (drop the handle; selection stays on the camera tile), X drops the handle and opens again (retry), MENU exits, every other input is ignored. `nav` is not changed by the view.
   - Event loop: drain the camera receiver each iteration and mark dirty on a frame. The loop sleeps in `wait_event_timeout`; while a view is open use a short timeout (about 30 ms) so frames show promptly, and the normal timeout otherwise. No busy loop (see `CLAUDE.md`, Device constraints).
   - No frame for 10 s after one was shown → footer `Picture is not updating`, reopen the source; cleared by the next frame.
   - `Event::Failed(reason)` → ERR-06 text `Cannot show camera: <reason>`, footer `X  retry    B  back`.
   - States polling in `src/ha.rs` continues unchanged.

3. **Drawing** — `src/camera_view.rs`, `src/main.rs` (`draw`)
   - Upload the RGB frame to a streaming texture (recreate when the size changes; `unsafe_textures` is on, destroy the old one) and copy it to `fit(...)`; black elsewhere.
   - Header: the path ending in the camera's name (`nav.breadcrumb` + name, via `nav::join_path`). Before the first frame: `Connecting…` centred (reuse `tile_view::draw_message` or its style). Error: the ERR-06 text in `theme::ERROR`.
   - Footer hints for the view (`B  back`, and `X  retry` on error).

4. **Headless captures** — `src/main.rs`
   - `HHHA_KEYS` + `HHHA_SCREENSHOT` capture the frame "after the first reply from Home Assistant"; with a camera view open the capture must wait for the first camera frame or the failure (bounded, for example 8 s), so `HHHA_KEYS=…,a` on a camera tile yields a picture of the view.

## Tests

- `src/camera_view.rs` unit tests: `fit` for 1920 x 1080 → 1024 x 576 at y = 96; 4:3 fills the screen; a portrait frame gets side bars; zero sizes do not panic.
- `src/main.rs` tests (`Bench`): A on a camera tile opens the view; B closes it and the selection is unchanged; A on an unavailable camera does nothing; other inputs are ignored while open; X reopens.
- Ignored tests with the mock (stream, `--camera snapshot-only`, `--camera none`, `--camera corrupt`): the view-level versions of the criteria above, driven through `App` without SDL where possible.
- Headless captures into `target/shots/`: the view with a frame, `Connecting…`, and ERR-06; check by eye that text is legible and the picture is not covered.
- Device (orchestrator, not the agent): deploy, open a real camera, `./build.sh shot`.

## Dependencies

Requires F03-camera-item (`Item::Camera`, the tile) and F03-camera-stream (`camera::open`, events, mock endpoints).

**Cross-component touchpoints**:
- `src/main.rs` — also changed by F03-camera-item (the `Activate` match); run after it, not in parallel.
- `tools/mock_ha.py` — owned by F03-camera-stream; report needed changes instead of editing, unless that task is done.
- `README.md` (controls table, camera section), `CLAUDE.md` (layout of `src/`, capture recipe) — orchestrator only.

## Notes

- Do not launch the app on the Brick by stopping `nextui.elf`: that powered the device off on 2026-11-28. The device capture is taken after the user opens HHHA themself.
- The last acceptance criterion needs a real camera in the user's Home Assistant and the user at the device; if that is not possible during the run it stays `[PARTIAL]` in `gdd/state.md`.
