# Implementation Plan

Generated: 2026-12-05
Gap basis: diff gdd/spec.md gdd/state.md as of 2026-12-05 (scope: F-04)

## Priority Order

Ordered by: dependencies first, then highest user-observable value.

3. [F-04: Verify both routes on the real Home Assistant](F04-verify-real-ha.md) — manual end-to-end
   check by the user via ha-mcp and the official MCP Server after a HACS update.

## Milestones

- **M2 — Verified in real use**: task 3. Both access routes have been shown to work on the user's Home
  Assistant and the Brick, which closes F-04.

## Dependency Map

- Task 2 names files and services created in task 1.
- Task 3 needs tasks 1–2 committed and pushed (on the user's word) and installed via HACS.
- Shared files: `CLAUDE.md` is edited only by task 2 (the `## Layout` section). `strings.json`,
  `translations/en.json` and `__init__.py` belong to task 1.

## Out of Scope

- Admin-only restriction for the save services. The user chose "any HA user", the same as the tools.
- Changes to the handheld (`src/`) or to `GET /api/hhha/layout`. F-04 behaviour 6 forbids them.
