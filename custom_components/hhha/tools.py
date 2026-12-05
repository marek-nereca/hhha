"""The agent tools (spec §4.2).

Their descriptions, the format text returned by `get_layout` (`format.md`) and
the validation messages are all a client model knows about the layout (SC-03).
"""

from __future__ import annotations

from pathlib import Path
from typing import override

import probatio

from homeassistant.core import HomeAssistant
from homeassistant.helpers import llm

from . import operations
from .const import DOMAIN, MAX_REVISIONS
from .operations import ERROR_NO_LAYOUT, ERROR_REVISION
from .store import LayoutStore
from .validation import CONTROL_DOMAINS

FORMAT_PATH = Path(__file__).with_name("format.md")

_READ_ONLY = llm.ToolAnnotations(
    read_only=True, destructive=False, idempotent=True, open_world=False
)
# Saving replaces the current layout; each call adds a revision.
_SAVE = llm.ToolAnnotations(
    read_only=False, destructive=True, idempotent=False, open_world=False
)

_LAYOUT_PARAMETER = (
    "The complete layout document as a JSON object: "
    '{"version": 1, "title"?: string, "items": [...]}.'
    " Always the whole layout, never a part of it or a patch."
)


def load_format() -> str:
    """Read the layout format description; blocking."""
    return FORMAT_PATH.read_text(encoding="utf-8")


def _result(result: operations.Result) -> llm.ToolResult:
    """The operation's result as a tool result; MCP clients see `error`."""
    return llm.ToolResult(data=result.data, error=result.error)


class _HhhaTool(llm.Tool):
    integration = DOMAIN

    def __init__(self, store: LayoutStore, format_text: str) -> None:
        self.store = store
        self.format_text = format_text


class ListEntitiesTool(_HhhaTool):
    """Every entity of Home Assistant, exposed to Assist or not."""

    name = "list_entities"
    title = "List Home Assistant entities"
    description = (
        "List the entities of this Home Assistant, to find the entity ids to"
        " put on the tiles of the hhha handheld remote's layout. Returns"
        ' {"entities": [{entity_id, name, domain, area, floor, unit}]} sorted'
        " by entity_id: name is the friendly name, area and floor are names"
        " (null when the entity has none), unit is the unit of measurement"
        " (null when it has none). All entities are listed, not only those"
        " exposed to voice assistants. The list can be long: pass `domain`"
        " and/or `area` to narrow it. Group tiles by the floors and areas"
        " reported here unless the user asks otherwise. Layout items of type"
        " `control` work with the domains "
        + ", ".join(sorted(CONTROL_DOMAINS))
        + "; any entity can be shown as a `sensor` item; a `camera` item"
        " (a live picture) needs an entity of the `camera` domain."
    )
    annotations = _READ_ONLY
    parameters = probatio.Schema(
        {
            probatio.Optional(
                "domain",
                description=(
                    "Only entities of this domain, for example `light` or"
                    " `sensor` (the part of the entity id before the dot)."
                ),
            ): str,
            probatio.Optional(
                "area",
                description=(
                    "Only entities in this area: the area's name as returned"
                    " in `area`, for example `Kitchen`. Case is ignored."
                ),
            ): str,
        }
    )

    @override
    async def async_call(
        self,
        hass: HomeAssistant,
        tool_input: llm.ToolInput,
        llm_context: llm.LLMContext,
    ) -> llm.ToolResult:
        args = self.parameters(tool_input.tool_args)
        return _result(
            await operations.list_entities(
                hass, domain=args.get("domain"), area=args.get("area")
            )
        )


class GetLayoutTool(_HhhaTool):
    """The current layout and the description of its format."""

    name = "get_layout"
    title = "Get the handheld's layout"
    description = (
        "Read the layout of the hhha handheld remote: the JSON document that"
        " defines its screens, a tree of folders shown as grids of 4 x 3"
        " tiles (12 per page) that display and control Home Assistant"
        " entities. Returns {revision, layout, format}: `layout` is the"
        " current document, `revision` its number, and `format` the complete"
        " description of the layout format with an example. Call this first"
        " and read `format` before writing or changing a layout. When no"
        f' layout was saved yet, the result is the error "{ERROR_NO_LAYOUT}"'
        " and still includes `format`; create a layout with `set_layout`."
    )
    annotations = _READ_ONLY

    @override
    async def async_call(
        self,
        hass: HomeAssistant,
        tool_input: llm.ToolInput,
        llm_context: llm.LLMContext,
    ) -> llm.ToolResult:
        return _result(await operations.get_layout(self.store, self.format_text))


class ValidateLayoutTool(_HhhaTool):
    """Check a layout without saving it."""

    name = "validate_layout"
    title = "Check a layout"
    description = (
        "Check a layout for the hhha handheld remote without saving it."
        " Returns {valid, errors, warnings}; each error and warning is"
        " {path, message}, where path points into the document (for example"
        " `items[0].items[2].entity`). `valid` is true when there are no"
        " errors, which means `set_layout` would save it. Errors are broken"
        " format rules. Warnings do not make a layout invalid: an"
        " `unknown entity` warning means Home Assistant has no entity with"
        " that id (usually a typo; check with `list_entities`), and items"
        " with an unsupported control domain or unknown type are left out by"
        " the handheld. The format is described by `get_layout`."
    )
    annotations = _READ_ONLY
    parameters = probatio.Schema(
        {
            probatio.Required(
                "layout", description=_LAYOUT_PARAMETER
            ): probatio.Any(dict, str)
        }
    )

    @override
    async def async_call(
        self,
        hass: HomeAssistant,
        tool_input: llm.ToolInput,
        llm_context: llm.LLMContext,
    ) -> llm.ToolResult:
        args = self.parameters(tool_input.tool_args)
        return _result(await operations.validate_layout(hass, args["layout"]))


class SetLayoutTool(_HhhaTool):
    """Validate a layout and save it as the next revision."""

    name = "set_layout"
    title = "Save the handheld's layout"
    description = (
        "Save a new layout for the hhha handheld remote, replacing the"
        " current one. The layout is checked like `validate_layout` does."
        " With no errors it is saved as a new revision and the result is"
        " {saved: true, revision, errors: [], warnings}; warnings (for example"
        " `unknown entity`) do not prevent saving, but tell the user about"
        " them. With any error nothing is saved and the result is"
        " {saved: false, errors, warnings}, one error per problem with its"
        " path: fix them all and send the whole layout again. Read the format"
        " and the current layout with `get_layout` first, and change only"
        " what the user asked for. The handheld shows the new layout after"
        " its next start or when X is pressed on it. The previous"
        f" {MAX_REVISIONS - 1} revisions stay available to `restore_layout`."
    )
    annotations = _SAVE
    parameters = ValidateLayoutTool.parameters

    @override
    async def async_call(
        self,
        hass: HomeAssistant,
        tool_input: llm.ToolInput,
        llm_context: llm.LLMContext,
    ) -> llm.ToolResult:
        args = self.parameters(tool_input.tool_args)
        return _result(await operations.set_layout(hass, self.store, args["layout"]))


class RestoreLayoutTool(_HhhaTool):
    """Make an earlier revision the current layout again."""

    name = "restore_layout"
    title = "Restore an earlier layout"
    description = (
        "Undo layout changes of the hhha handheld remote: make an earlier"
        " revision the current layout again. That revision's layout is saved"
        " as a new revision, so nothing is lost; the result is"
        " {saved: true, revision} with the new revision number. Only the"
        f" {MAX_REVISIONS} most recent revisions are kept; `get_layout` tells"
        " the current revision number, and each `set_layout` or"
        " `restore_layout` adds one. Asking for a revision that is not kept"
        f' is the error "{ERROR_REVISION.format("<n>")}" and changes nothing.'
    )
    annotations = _SAVE
    parameters = probatio.Schema(
        {
            probatio.Required(
                "revision",
                description="Number of the revision to restore, for example 3.",
            ): probatio.All(int, probatio.Range(min=1))
        }
    )

    @override
    async def async_call(
        self,
        hass: HomeAssistant,
        tool_input: llm.ToolInput,
        llm_context: llm.LLMContext,
    ) -> llm.ToolResult:
        args = self.parameters(tool_input.tool_args)
        return _result(await operations.restore_layout(self.store, args["revision"]))


def build_tools(store: LayoutStore, format_text: str) -> list[llm.Tool]:
    """The five tools of spec §4.2."""
    return [
        tool(store, format_text)
        for tool in (
            ListEntitiesTool,
            GetLayoutTool,
            ValidateLayoutTool,
            SetLayoutTool,
            RestoreLayoutTool,
        )
    ]
