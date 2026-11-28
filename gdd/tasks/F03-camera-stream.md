# F-03: Camera frame source (stream, snapshot fallback, decoding)

**Spec reference**: §2 / F-03 (behaviour 3, 4, 7; alternative flows 1–3), SC-04, SC-05, §9.3, ERR-06
**Gap type**: Full gap — nothing fetches or decodes pictures today
**Acceptance criteria** (from gdd/spec.md), proven here at the level of the frame source; the view-level proof is task F03-camera-view:
- [x] A on a camera tile shows a first frame within 3 s against a test server that streams MJPEG.
- [x] Against a server that offers only snapshots, the view shows a frame within 7 s and replaces it at least every 2 s.
- [x] After B, the test server sees the stream connection closed within 2 s and receives no further camera requests.
- [x] A corrupt frame between two good ones does not close the view; the next good frame is shown.
- [x] With the camera view implemented, the binary still depends only on libSDL2 and glibc.

---

## Implementation Steps

1. **Dependency** — `Cargo.toml`, `Cargo.lock`
   - This task may add exactly one JPEG decoder crate, pure Rust, no C code and no system library. Proposed: `zune-jpeg` (default features off where possible); `jpeg-decoder` is the fallback. Verify the choice builds in the bullseye image and that `ldd` / `readelf -d` of `target/release/hhha` lists only libSDL2, libc, libm, libdl, libpthread, libgcc as before. Report the binary size before and after.

2. **MJPEG parser (pure)** — new `src/mjpeg.rs`
   - Incremental parser of a `multipart/x-mixed-replace` body: feed bytes, get complete JPEG parts. Use `Content-Length` of a part when present, otherwise scan to the next boundary. Boundary taken from the response's `Content-Type`; tolerate a boundary given with or without the leading `--` and quoted.
   - Cap a single part (for example 8 MB); an oversized or malformed part is dropped and parsing resynchronises on the next boundary.

3. **Frame source** — new `src/camera.rs`
   - `pub fn open(cfg: &Config-like {base, auth}, entity: &str) -> Camera` starts a thread and returns a handle with a `Receiver<Event>` and a stop flag; dropping the handle (or `stop()`) ends the thread.
   - `Event::Frame { width, height, rgb: Vec<u8> }`, `Event::Failed(String)` (text for ERR-06, without the token).
   - Thread: `GET {base}/api/camera_proxy_stream/{entity}` with the Bearer token; parse with `mjpeg.rs`; decode each part to RGB24; send frames. If the stream cannot be opened or gives no frame within 5 s → poll `GET {base}/api/camera_proxy/{entity}` once per second. If the snapshot also fails → `Event::Failed`.
   - A part that does not decode is skipped and logged (`eprintln!`), never fatal.
   - Stopping: the read must not block longer than about 1 s (ureq `timeout_read`, checking the stop flag between reads) so that the connection is closed within 2 s of `stop()`. A stream that only times out on read with the flag clear is not an error by itself; "no frame within 5 s" is.
   - Only the newest frame matters: if the receiver is slow, drop frames instead of queueing them (bounded channel of 1 or an overwrite slot) so memory stays flat.
   - Use a separate `ureq` agent from the one in `src/ha.rs` (different timeouts); same TLS defaults, redirects as ureq's defaults (it strips `Authorization` on redirect).
   - No request is made unless `open` was called (SC-05).

4. **Mock server** — `tools/mock_ha.py`
   - `GET /api/camera_proxy/<entity>`: one JPEG; `GET /api/camera_proxy_stream/<entity>`: MJPEG, a few frames per second, until the client disconnects. Both need the Bearer header and a `camera.*` entity in `STATES`.
   - The host has no image library: embed two or three tiny valid JPEGs (different solid colours, and one 1920 x 1080 if it stays small) as base64 constants, or read them from `tools/fixtures/`; produce them once inside the build container.
   - Flags to shape tests: `--camera snapshot-only` (stream answers 404), `--camera none` (both 404), `--camera corrupt` (every second part is garbage). `--record-headers` already logs requests; also log when a stream connection ends (`CLOSE <path>`), so tests can assert the close.
   - The server is single-threaded (`HTTPServer`): a stream would block every other request. Switch to `ThreadingHTTPServer`.

## Tests

- `src/mjpeg.rs` unit tests: parts with and without `Content-Length`, a part split across feeds byte by byte, quoted boundary, garbage between parts, oversized part.
- `src/camera.rs` ignored tests (need the mock, like those in `src/ha.rs`, each starting its own mock on a free port): first frame within 3 s from the stream; snapshot-only gives a frame within 7 s and a new one at least every 2 s; after `stop()` the mock records `CLOSE` within 2 s and no later camera request; corrupt parts are skipped and good frames keep arriving; both 404 → `Event::Failed`; requests carry `Authorization`.
- Decoder test: a known JPEG decodes to the expected size and a pixel of the expected colour (± tolerance).
- Run: `./build.sh run cargo test --release`, the ignored ones with the mock per `CLAUDE.md`, `./build.sh check`.

## Dependencies

Independent of F03-camera-item in code; planned second so `camera.front_door` exists in the mock.

**Cross-component touchpoints**:
- `Cargo.toml` / `Cargo.lock` — owned by this task (the one allowed dependency).
- `tools/mock_ha.py` — also used by the ignored tests in `src/ha.rs` and `src/main.rs` and by the capture recipe in `CLAUDE.md`; the switch to a threading server must keep them passing. Owned by this task.
- `Dockerfile` — no change expected; if the crate needs a newer Rust than the image has, stop with `BLOCKED:` instead of changing the image.
- `README.md`, `CLAUDE.md` — orchestrator only.

## Notes

- How Home Assistant's `camera_proxy_stream` frames its parts (boundary name, whether `Content-Length` is sent) is not verified here; that is why the parser must handle both forms. Check Home Assistant's `camera` component source or docs if reachable, and say in the report what was verified.
- Decoding cost on the Brick is unknown; report the decode time for a 1920 x 1080 frame in the container as a first indication. No frame-rate target is in the spec.
