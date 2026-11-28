"""The LLM API with the layout tools.

Home Assistant's MCP Server integration offers every registered LLM API in its
settings; selecting "HHHA layout" there exposes the tools to MCP clients
(SC-01: this integration ships no MCP server of its own).
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import override

from homeassistant.core import CALLBACK_TYPE, HomeAssistant
from homeassistant.helpers import llm

from .const import LLM_API_ID, LLM_API_NAME
from .store import LayoutStore
from .tools import build_tools, load_format

API_PROMPT = (
    "These tools edit the layout of the hhha handheld remote for Home"
    " Assistant: a tree of folders shown as grids of 4 x 3 tiles (12 per"
    " page) that display and control entities.\n"
    "1. Call get_layout to read the current layout and the description of"
    " the layout format.\n"
    "2. Call list_entities to find the entity ids, areas and floors.\n"
    "3. Call validate_layout to check a new layout; fix every error.\n"
    "4. Call set_layout with the whole layout to save it. Report warnings"
    " to the user.\n"
    "restore_layout brings back an earlier revision."
)


@dataclass(slots=True, kw_only=True)
class HhhaAPI(llm.API):
    """LLM API exposing the five layout tools."""

    store: LayoutStore
    format_text: str
    _tools: list[llm.Tool] = field(init=False)

    def __post_init__(self) -> None:
        """Build the tools once; nothing about them depends on the request."""
        self._tools = build_tools(self.store, self.format_text)

    @override
    async def async_get_api_instance(
        self, llm_context: llm.LLMContext
    ) -> llm.APIInstance:
        """Return the instance of the API."""
        return llm.APIInstance(
            api=self,
            api_prompt=API_PROMPT,
            llm_context=llm_context,
            tools=self._tools,
        )


async def async_register_llm_api(
    hass: HomeAssistant, store: LayoutStore
) -> CALLBACK_TYPE:
    """Register the API and return a callback that unregisters it."""
    format_text = await hass.async_add_executor_job(load_format)
    return llm.async_register_api(
        hass,
        HhhaAPI(
            hass=hass,
            id=LLM_API_ID,
            name=LLM_API_NAME,
            store=store,
            format_text=format_text,
        ),
    )
