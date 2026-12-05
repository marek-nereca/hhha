# AGENTS.md

A guide for AI coding sessions working on this repository. It is not for agents
editing a handheld layout; those get the format from the integration itself
(`hhha.get_layout` or the `get_layout` tool).

**Commands, device constraints, testing and the GDD workflow are in
[`CLAUDE.md`](CLAUDE.md).** Read it first; its rules are binding.

## What hhha is

- A Home Assistant remote control for the TrimUI Brick, written in Rust + SDL2.
- A Home Assistant custom integration in Python that stores the tile layout,
  serves it to the handheld and lets AI agents edit it.

## Where things live

- `src/` — the handheld app (Rust).
- `custom_components/hhha/` — the integration (Python):
  - `operations.py` — the five layout operations (`list_entities`,
    `get_layout`, `validate_layout`, `set_layout`, `restore_layout`), shared by
    the tools and the services (BR-08).
  - `tools.py` + `llm_api.py` — the operations as tools of the "HHHA layout"
    API, for HA's MCP Server integration.
  - `services.py` + `services.yaml` — the operations as `hhha.*` services.
  - `sensor.py` — the status sensor `sensor.hhha_layout`.
  - `store.py` — layout revisions (10 kept); `http.py` — `GET /api/hhha/layout`.
  - `validation.py` — layout checks, the same rules as `src/layout.rs`.
  - `format.md` — the format text returned to agents.
- `layouts/` — valid and invalid example layouts: the shared contract between
  `src/layout.rs` and `validation.py`.
- `ha/tests/` — the integration's tests (pytest, `./build.sh ha-test`).
- `gdd/` — spec, state and tasks (gap-driven development).

## The two agent routes

An agent reaches the layout either through the MCP Server integration (tools)
or through the `hhha.*` services (any client, for example ha-mcp). Both are thin
wrappers around `operations.py` and must stay that way: same arguments, same
results, one revision history. A change in behaviour goes into `operations.py`,
never into only one route.

## Hard rules

- Never print or commit the Home Assistant token (`config.json`, `.device` are gitignored).
- The binary may only depend on libSDL2 and glibc from the device.
- `gdd/spec.md` is the source of truth.
