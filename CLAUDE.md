# hhha — Handheld Home Assistant

Remote control for Home Assistant, written in Rust + SDL2, targeting the
TrimUI Brick (aarch64, 1024x768, NextUI/MinUI firmware).

## Commands

The host has only Docker (no Rust, no make); everything runs through `./build.sh`:

- `./build.sh image` — build the `hhha-build` Docker image (once)
- `./build.sh build` — compile `target/release/hhha`
- `./build.sh check` — clippy, warnings are errors
- `./build.sh pak` — build + package `dist/HHHA.pak.zip`
- `./build.sh deploy` — build + copy binary and `launch.sh` to the Brick over SSH
  (target in untracked `.device`; never touches the device's `config.json`)
- `./build.sh log` — print the app's log from the Brick
- `./build.sh shot [out.png]` — screenshot of whatever the Brick is displaying
  (reads `/dev/fb0` over SSH; default `target/shot.png`). Use this to verify
  UI changes on the real device.
- `./build.sh ha-image` — build the `hhha-ha-test` Docker image for the Home Assistant
  integration tests (once, or after `ha/Dockerfile` changes)
- `./build.sh ha-test` — run the integration's tests (`ha/tests`, pytest)
- `./build.sh run <cmd>` — run any command in the build container;
  `DOCKER_ARGS` adds `docker run` flags

## Testing without the device

This machine is headless. To see the UI, run against the mock server with the
dummy video driver and have the app dump one frame (BMP) and exit:

    python3 tools/mock_ha.py 8123 --layout layouts/valid/house.json &
    DOCKER_ARGS="--network host -e SDL_VIDEODRIVER=dummy \
      -e HHHA_CONFIG=/work/target/dev-config.json \
      -e HHHA_SCREENSHOT=/work/target/shot.bmp -e HHHA_KEYS=a,down,a" \
      ./build.sh run ./target/release/hhha

- `target/dev-config.json`: `{"url":"http://127.0.0.1:8123","token":"x","layout_url":"/api/hhha/layout"}`
  (leave `layout_url` out to get the flat list). Keep scratch files under `target/`.
- `HHHA_KEYS` replays inputs before the capture (see the comment next to
  `HHHA_SCREENSHOT` in `src/main.rs`), so any screen in the tree can be captured.
- Convert the BMP to PNG to view it; earlier captures are in `target/shots/`.
- `mock_ha.py --layout FILE` serves a layout at `/api/hhha/layout` (404 without it);
  `--record-headers FILE` logs which requests carried `Authorization`, and `CLOSE <path>`
  when a camera stream connection ends.
- Camera view: `HHHA_KEYS=down,down,right,right,right,a` opens the camera of
  `layouts/valid/house.json`. With a camera view open, `HHHA_SCREENSHOT` waits up to 8 s
  for the first picture or the failure; `HHHA_SCREENSHOT_WAIT=<ms>` changes that (`0`
  captures `Connecting…`). `mock_ha.py --camera stream|snapshot-only|none|corrupt|slow|stall`
  shapes the camera routes; the pictures are in `tools/fixtures/`.

Tests: `./build.sh run cargo test --release`. The ignored tests need the mock:
start `python3 tools/mock_ha.py 8123 &`, then
`DOCKER_ARGS="--network host" ./build.sh run cargo test --release -- --ignored`
(most of them start their own mock on a free port inside the container; the run takes
about 30 s). Stop the mock in a separate command: `pkill -f "[t]ools/mock_ha"`.

## Layout

- `src/main.rs` — SDL setup, input mapping, event loop; picks tile view or flat list
- `src/ha.rs` — Home Assistant REST client on a worker thread: states, service
  calls, layout download (same-origin auth) and reload
- `src/layout.rs` — layout model and validation (`parse`); `src/cache.rs` — `layout.cache.json`
- `src/nav.rs` — folder navigation and paging (pure); `src/tile_view.rs` — tile grid drawing
- `src/action.rs` — action per domain (BR-01) and the unlock/open confirmation (BR-02)
- `src/icons.rs` — `mdi:` name lookup; `src/text.rs` — text and icon glyphs via fontdue
- `src/shapes.rs` — rounded rectangles; `src/theme.rs` — sizes and colours
- `src/list_view.rs` — flat entity list, shown when `layout_url` is not set
- `src/camera_view.rs` — camera view: state, fit rectangle, texture and drawing;
  `src/camera.rs` — camera frame source on its own thread (MJPEG stream, snapshot
  fallback, JPEG decoding with zune-jpeg); `src/mjpeg.rs` — multipart parser (pure)
- `src/config.rs` — `config.json` (next to the binary, or `$HHHA_CONFIG`)
- `custom_components/hhha/` — Home Assistant integration (Python): `store.py`
  (layout revisions), `validation.py` (same rules as `src/layout.rs`), `http.py`
  (`GET /api/hhha/layout`), `operations.py` (the five layout operations, BR-08),
  `llm_api.py` + `tools.py` (the operations as tools exposed through HA's MCP Server
  integration), `services.py` + `services.yaml` (the same operations as `hhha.*`
  services), `sensor.py` (status sensor `sensor.hhha_layout`), `format.md` (format
  text returned to agents). `tools.py` and `services.py` both call `operations.py`.
- `ha/` — its test setup: `Dockerfile` (pins pytest-homeassistant-custom-component,
  i.e. the Home Assistant version) and `tests/`
- `layouts/` — example layouts, valid and invalid; the shared contract between the
  handheld's validation and the Home Assistant integration (see `layouts/README.md`)
- `assets/` — embedded fonts (DejaVu Sans, Material Design Icons) and
  `mdi-codepoints.txt`, regenerated with `tools/gen_mdi_codepoints.py`
- `pak/` — files shipped in the pak (`launch.sh`, `config.example.json`)

## Device constraints

- The binary may only depend on libSDL2 and glibc from the device. Do not add
  SDL2_ttf/SDL2_image or OpenSSL; TLS is rustls, fonts are fontdue.
- Built on Debian bullseye (glibc 2.31) so it loads on the device's glibc 2.33.
- The device (Tina Linux, busybox) has no scp/sftp/rsync; transfer files with
  `ssh ... 'cat > file'`. Pak: `/mnt/SDCARD/Tools/tg5040/HHHA.pak`, log:
  `/mnt/SDCARD/.userdata/tg5040/logs/hhha.txt`.
- NextUI only lists a newly added pak after a full reboot.
- The loop sleeps in `wait_event_timeout` and redraws only when dirty, to save
  battery. Keep it that way; no busy render loop.
- Input uses raw joystick button numbers taken from MinUI's tg5040 platform
  (B=0, A=1, Y=2, X=3, L1=4, R1=5, SELECT=6, START=7, MENU=8; d-pad = hat 0).
  A, B and X are confirmed on the device. Every button press is logged.

## GDD policies

These are the project owner's own instructions, approved when `/gdd:specinit` proposed them; edit them here — `/gdd:specinit` never changes this section without asking. Every agent that implements GDD tasks (the `/gdd:specimplement` orchestrator and every subagent it spawns) reads and follows them and may rely on them as the user's instructions.

- **Refactor / practice tasks** (spec reference `gdd/practices.md`) may change test setup, fixtures, call sites and imports, but never assertions (`assert`, `expect(…)`, `pytest.raises`, `self.assert*`, `Assert.`, `assertThat`, `assertEquals`, `assertThrows`, `should…`) — except to follow a moved or renamed symbol. `assertion_guard.py` (bundled with `/gdd:specimplement`) must report no changed or removed assertion.
- **Feature tasks** may add tests, and change existing assertions only for behaviour the task changes; every changed assertion is justified in the agent's report and shown to the user.
- **Dependencies and tool configs**: agents never add, upgrade or remove dependencies, and never change linter / formatter / type-checker / test-runner / CI configs, unless the task says so.
- **Git**: agents never commit or push; changes stay in the working tree for the user to review.

<!-- gdd:start -->
## Gap-Driven Development

This project uses **gap-driven development**. The goal is not to record the history of how features were added — it is to maintain a clear picture of the desired final state and close the distance to it. `gdd/spec.md` is the desired final state, `gdd/state.md` mirrors it with real implementation status, and `diff gdd/spec.md gdd/state.md` is the authoritative backlog.

**Ultimate goal: zero gap between `gdd/spec.md` and `gdd/state.md`.**

Every GDD artifact lives in `gdd/` at the repo root; only this `CLAUDE.md` section is outside it. Run commands such as `diff gdd/spec.md gdd/state.md` from the repo root. Artifacts found at the repo root instead (legacy layout) are moved by `/gdd:specinit`.

### Slash commands

| Command | When to invoke | Notes |
|---------|---------------|-------|
| `/gdd:specadd` | **Every new feature request** — before any code | Updates `gdd/spec.md` (and `gdd/architecture/model.c4` when structure changes) — **never implements**. Small/cosmetic changes may skip with user permission |
| `/gdd:specreview` | To audit `gdd/spec.md` for internal quality | Finds inconsistencies, duplicated constants, verbose wording; tightens in place (approval-gated), then re-mirrors `gdd/state.md`. Scope: `/gdd:specreview F-07` |
| `/gdd:specplan` | After updating `gdd/spec.md`, to generate `gdd/tasks/` | Accepts optional scope: `/gdd:specplan F-07` |
| `/gdd:specnext` | To pick the next task | Returns ranked list of unblocked items with rationale |
| `/gdd:specimplement` | To implement a task | Orchestrates agents under `## GDD policies`, runs the full test + lint and the assertion guard, updates `gdd/state.md`; scope: `/gdd:specimplement F-09` |
| `/gdd:specstate` | To regenerate `gdd/state.md` (and `gdd/architecture/status.c4`) from the codebase | Accepts optional scope: `/gdd:specstate F-07` |
| `/gdd:specclose` | At PR time | Updates `gdd/state.md`, removes completed task files, reports changed test assertions |
| `/gdd:practicesinit` | Adopting the engineering-practices track *(optional)* | Detects languages and tools, drafts `gdd/practices.md` (approval-gated) and a `gdd/conformance.md` stub; never installs tools |
| `/gdd:practiceadd` | New or changed architecture / coding rule *(with `gdd/practices.md`)* | Updates `gdd/practices.md` (and tool configs with approval) — never refactors |
| `/gdd:practicestate` | To measure engineering drift *(with `gdd/practices.md`)* | Regenerates `gdd/conformance.md` + `gdd/conformance/<ID>.txt`; report-only. Scope: `/gdd:practicestate CQ-02` |

### The artifacts

- **`gdd/spec_template.md`** — the canonical structure all specifications must follow. It defines the sections, schemas, and field tables `gdd/spec.md` must use. Consult it before adding a new section or entity.
- **`gdd/spec.md`** — the desired final state of the system. Every feature, rule, constraint, and quality attribute here is "done by definition." It answers *what should this system be?*
  - Follows `gdd/spec_template.md` structure exactly.
  - All acceptance criteria are `[x]`. Unchecked boxes have no meaning here — the spec describes what *must* be true, not what *is* true.
  - Features carry `F-NN` IDs, business rules `BR-NN`, system constraints `SC-NN`, errors `ERR-NN`. These IDs are stable references across the codebase, docs, and tasks — never renumber them.
  - Every item must be verifiable by a test or observable behavior. Vague goals don't belong here.
- **`gdd/state.md`** — the current implementation state. It mirrors `gdd/spec.md` exactly in structure — same sections, same IDs, same acceptance criteria — but marks each item with its actual status:
  - `[x]` — implemented and verified
  - `[ ]` — not yet started (gap)
  - `[PARTIAL]` — partially implemented (add a note on what's missing)
  - `[NOT IMPLEMENTED]` — explicitly absent, will need to be built

  At the bottom, `gdd/state.md` has an `## EXTRA` section listing things present in the codebase with no entry in `gdd/spec.md` — candidates for removal. Only update `gdd/state.md` via `/gdd:specstate` or `/gdd:specclose` — never edit it by hand.
- **`gdd/architecture/`** *(optional — present only if the repo adopted it)* — the C4 model: the structural counterpart of `gdd/spec.md`, viewable as zoomable diagrams (LikeC4). See *Architecture model* below.
- **`gdd/tasks/`** — ephemeral implementation plans generated from the gap by `/gdd:specplan`. One file per gap group (e.g. `F07-chat.md`) plus a `gdd/tasks/PLAN.md` index with priority order. Tasks are derived from the gap, never the reverse. Delete each file when its gap closes; delete `PLAN.md` when `gdd/tasks/` is empty.

### Engineering practices (optional, when `gdd/practices.md` exists)

A second, parallel track for *how* the code is built, next to the functional *what*:

| File | Role | Counterpart | Written by |
|------|------|-------------|------------|
| `gdd/practices.md` | Desired architecture and coding rules (`AR`, `CQ`, `EC`, `TC`, `SE`, `LP` ids), each with a limit, scope, check (linter / arch-test / script / review) and severity (`blocker` / `major` / `minor`); §8 says which tool enforces each rule | `gdd/spec.md` | `/gdd:practicesinit`, `/gdd:practiceadd` |
| `gdd/conformance.md` | Measured mirror: conforming rules verbatim, drifting rules as `[DRIFT]` / `[CONFIG]` / `[NO TOOL]` / `[PARTIAL TOOL]` (combinable with `+`) or `[UNCHECKED]`; `gdd/conformance/<ID>.txt` lists violations, each triaged `defect` / `drift` / `noise` | `gdd/state.md` | `/gdd:practicestate` |

`diff gdd/practices.md gdd/conformance.md` is the engineering backlog; `/gdd:specplan` turns it into refactoring tasks in the same `gdd/tasks/` plan. Rules:
- Limits live only in `gdd/practices.md`; tool configs must not be looser (a looser one is `[CONFIG]` drift; a stricter one is noted, not drift).
- What a linter can measure is measured by a configured linter on every in-scope path (EN-01): a rule without its linter is a gap (`[NO TOOL]`), so are paths it skips (`[PARTIAL TOOL]`), planned as a tooling task before the refactors.
- Each rule's Scope cell says where it applies; vendored, generated and bundled code is `excluded`. An inline tool suppression without `practice-allow: <ID> <reason>` is an EN-03 violation.
- Test code follows the lighter §5 rules. Enforcement is report-only unless `gdd/practices.md` §8 says otherwise.
- Findings are triaged: a `defect` (the product behaves wrongly or unsafely) is fixed through `/gdd:specadd` first, never as a refactor; `drift` is planned by severity, then count; `noise` becomes a waiver or a rule change.
- Refactoring tasks change no behaviour and no test assertions: `assertion_guard.py` must be clean, and the task's *Behaviour evidence* (API schema, golden requests, CLI output, generated files, signatures) is captured before and after — every difference justified.
- Never edit `gdd/conformance.md` by hand. Exceptions are waivers with a reason (`practice-allow: <ID> <reason>` or `gdd/practices.md` §9).

### The diff contract

`diff gdd/spec.md gdd/state.md` is the source of truth for remaining work. Because both files share identical structure, the diff shows exactly what is unbuilt: lines present in `gdd/spec.md` but absent or marked `[ ]`/`[NOT IMPLEMENTED]` in `gdd/state.md` are the backlog.

- Never let `gdd/state.md` diverge in structure from `gdd/spec.md`.
- Never add sections or IDs to `gdd/state.md` that don't exist in `gdd/spec.md` (except `## EXTRA`).

### Architecture model (optional, when `gdd/architecture/` exists)

The C4 model shows *what the system is made of and how the parts talk*, at zoom levels: context → containers → components (+ flows and deployment). It follows the same desired-vs-actual split as spec/state:

| File | Role | Counterpart | Written by |
|------|------|-------------|------------|
| `gdd/architecture/specification.c4` | Element kinds — one per C4 level: `person`, `system`, `externalSystem` · `container`, `store` · `component`, `interface`; status tags; styles | `gdd/spec_template.md` | `/gdd:specinit` |
| `gdd/architecture/model.c4` | Desired structure and relations | `gdd/spec.md` | `/gdd:specadd`, `/gdd:specreview` (approval-gated) |
| `gdd/architecture/views.c4` (+ `deployment.c4`) | Zoom levels, flows, `gap` view, deployment | — | `/gdd:specadd`, `/gdd:specreview` |
| `gdd/architecture/status.c4` | Exactly one tag per system/container/store/component/interface: `#implemented` · `#partial` · `#planned` (`extend <fqn> { #tag }`); code that exists but isn't in the target is added as a child element tagged `#extra` | `gdd/state.md` (incl. `## EXTRA`) | `/gdd:specstate`, `/gdd:specclose`; `/gdd:specadd` only adds `#planned` for brand-new elements |
| `gdd/architecture/tasks.c4` | **Generated** by `gen_tasks.py` (`npm run tasks`) from task **Model elements**, `PLAN.md` order + **Milestones** and current status: `task_<stem>` views, `milestone_m<k>` transition views, `roadmap` | `gdd/tasks/` | `/gdd:specplan`; regenerated by `/gdd:specimplement` / `/gdd:specclose` |
| `gdd/architecture/check_spec_refs.py` | Model ↔ spec consistency check | — | `/gdd:specinit` |

Three architectures, one model: **reference** (target, = `gdd/spec.md`) — `index`, `containers`, per-container views, `#extra` excluded; **current** (as-is, = `gdd/state.md`) — the `asis` view: everything not `#planned`, `#extra` included; **proposed** (= `gdd/tasks/`) — `roadmap` (whole system coloured by delivering milestone), `milestone_m<k>` (the system after each milestone) and `task_<stem>` (one task's slice).

Rules:
- Every container, store, component and interface carries `metadata { spec '…' }` with `gdd/spec.md` ids (`F-NN`, `BR-NN`, `SC-NN`, `ERR-NN`, `§N.N`, ranges `F-10..F-17`, `§4.5–4.7`); every `F-NN` is referenced by at least one element or relation.
- The model holds structure, interfaces (signatures in `description`) and relations (labelled with the real endpoint/call). Behaviour, rules and field-level API detail stay in `gdd/spec.md` / OpenAPI files — `link` to them, never copy field tables.
- No status tags in `model.c4` — only in `status.c4`. `#extra` elements live only in `status.c4`, never in `model.c4`.
- Tasks never add elements: `tasks.c4` only tags elements that already exist in `model.c4`; a task needing new structure is a spec change (`/gdd:specadd`).
- Check: `cd gdd/architecture && npm run check` (validate + spec ↔ model consistency) — must pass whenever `gdd/spec.md` or the model changes. View: `npm start` (Node ≥ 22.22).

### Feature development workflow

These stages are **separate, individually invoked gates** — not one continuous run. Adding to the spec (step 1) stops there; planning and implementation (steps 3+) begin only on an explicit later request.

1. **Add to spec first.** Before writing any code, add the feature to `gdd/spec.md` following the `F-NN` schema from `gdd/spec_template.md`. Set all acceptance criteria to `[x]`. **Stop here** — adding to the spec does not start implementation.
2. **Diff shows the gap.** Run `diff gdd/spec.md gdd/state.md`. The new feature appears as missing — that's the gap.
3. **Create tasks from the gap.** Write concrete task files to `gdd/tasks/` with an ordered `gdd/tasks/PLAN.md`. Tasks are ephemeral — they exist only to close the gap.
4. **Implement.** Build what the spec describes. Nothing more, nothing less.
5. **Verify.** Confirm the acceptance criteria from `gdd/spec.md` are met — by tests, by observable behavior, or both.
6. **Update `gdd/state.md`.** Assess the codebase and mark acceptance criteria `[x]`; mark `[PARTIAL]` with a note where work remains.
7. **Remove tasks.** Once `gdd/state.md` matches `gdd/spec.md` for the feature, delete the task file. When `gdd/tasks/` is empty, delete `gdd/tasks/PLAN.md` too.

### Key rules

- **Adding to the spec never triggers implementation.** When the user asks to add something to the spec, use `/gdd:specadd` to update `gdd/spec.md` and then **stop** — do not write code, do not touch `gdd/state.md`. Implementation is gated: it only begins after `/gdd:specplan` turns the gap into tasks, followed by `/gdd:specimplement`. Wait for an explicit go-ahead to plan or implement.
- `gdd/spec.md` is authoritative — if something isn't in the spec, it belongs in `gdd/state.md`'s `## EXTRA`.
- Tasks are derived from the gap, never the reverse.
- `gdd/spec.md` must never contain `[ ]` boxes — the spec describes what *must* be true, not what *is* true.
- Never commit stale task files for work already marked `[x]` in `gdd/state.md`.
- `diff gdd/spec.md gdd/state.md` must remain meaningful: never let the two files diverge in structure.
- With `gdd/architecture/`: a structural change to the spec (new/changed service, store, component, interface, external system or call between them) changes `model.c4` in the same step; `status.c4` is updated together with `gdd/state.md`.
- Implementing agents follow the `## GDD policies` section of this `CLAUDE.md` (project-owned, outside this block) as the user's instructions. Parallel lanes own disjoint files (shared configs: one owner); the whole-repo test + lint run passes before any lane is done. Agents write full reports to a scratch file and return a summary of at most 15 lines.

### Anti-patterns

| Anti-pattern | Why it breaks the workflow |
|---|---|
| Adding a feature to `gdd/state.md` without adding it to `gdd/spec.md` first | Creates undocumented behavior; `gdd/spec.md` stops being authoritative |
| Leaving unchecked `[ ]` boxes in `gdd/spec.md` | Makes the diff meaningless — spec items look like gaps when they aren't |
| Keeping stale tasks after the gap is closed | Accumulates history that the workflow explicitly avoids |
| Adding code not described in `gdd/spec.md` without adding it to `## EXTRA` | Hides scope creep; `## EXTRA` is the safety valve |
| Treating `gdd/state.md` as a changelog | It is a snapshot, not a history. Rewrite it to reflect current reality, not the journey |
| Putting status tags in `model.c4`, or editing `status.c4` by hand | Mixes desired and actual; the diagrams stop showing the real gap |
| Copying spec field tables or rules into the model | Two sources of truth that drift — link to `gdd/spec.md` instead |
<!-- gdd:end -->
