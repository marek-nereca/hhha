# F-04: Verify both routes on the real Home Assistant

**Spec reference**: §2 / F-04 acceptance criteria 7 and 8; §9.4
**Gap type**: Full gap. This can only be checked by the user, with their own Home Assistant, two
Claude sessions and the Brick. It is not an implementing-agent task.
**Acceptance criteria** (from gdd/spec.md):
- [x] In a Claude session connected only through ha-mcp, "put the kitchen lights in a Kitchen folder on my handheld" saves a new revision and pressing X on the handheld shows the folder; "undo that" restores the previous revision.
- [x] The same two requests succeed in a session connected only through the official MCP Server.

---

## Implementation Steps

1. **Ship the integration**. The orchestrator does this, but only after the user asks for a commit
   and push: merge to `main` and push. The user then updates `hhha` in HACS ("Update information",
   then "Redownload" to 0.3.0) and restarts Home Assistant fully.
2. **Check visibility** (user, in Home Assistant):
   - Settings → Devices & services → Handheld Home Assistant shows 1 device and 1 entity.
   - Searching entities for `hhha` finds `sensor.hhha_layout`, whose state is the current revision.
   - Developer tools → Actions lists the five `hhha.*` actions with descriptions.
     `hhha.get_layout` with "return response" returns the layout.
3. **ha-mcp route** (user): in a new Claude session that has only ha-mcp (not the `hhha` MCP
   server), ask "put the kitchen lights in a Kitchen folder on my handheld". Then check that
   `sensor.hhha_layout` went up by one, and press X on the Brick (`./build.sh shot` captures it).
   Then ask "undo that", and check that the revision went up again with the previous content.
4. **Official MCP Server route** (user or this session, which has the `hhha` tools): the same two
   requests, with the same checks.
5. **Report**: if ha-mcp cannot read the service response (spec §9.4, failure behaviour), record
   what it did and stop. That is a spec question, not a code fix.

## Tests

Manual only; the steps above are the test.

## Dependencies

Requires `F04-services-and-sensor.md` and `F04-docs.md` to be done, committed and installed via HACS.

**Cross-component touchpoints**: the user's real Home Assistant and the Brick. No repo files.

## Notes

- Do not contact the real Home Assistant from the build VM except through the user's MCP sessions.
- The Kitchen folder already exists in revision 5, so the request may produce a reordering or no
  change. Use another room if that makes the test unclear, for example "put the Workroom lights in
  a Workroom Lights folder".
