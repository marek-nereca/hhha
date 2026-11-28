"""The tools as an MCP client sees them (spec §9.2, SC-01).

Home Assistant's own `mcp_server` integration is set up for real and a client
session of the MCP SDK talks to its Streamable HTTP endpoint on the test
server. `ha/Dockerfile` installs what `mcp_server` needs.
"""

from __future__ import annotations

from collections.abc import AsyncGenerator
from contextlib import asynccontextmanager
import json
from pathlib import Path
from typing import Any

import httpx
from mcp import types
from mcp.client.session import ClientSession
from mcp.client.streamable_http import streamable_http_client
from pytest_homeassistant_custom_component.common import MockConfigEntry
from pytest_homeassistant_custom_component.typing import ClientSessionGenerator

from homeassistant.components.mcp_server.const import (
    CONF_ALL_LLM_APIS,
    CONF_REQUIRE_ADMIN,
    DOMAIN as MCP_DOMAIN,
)
from homeassistant.const import CONF_LLM_HASS_API
from homeassistant.core import HomeAssistant
from homeassistant.setup import async_setup_component

from custom_components.hhha.const import LAYOUT_URL

EXAMPLE = Path(__file__).parents[2] / "layouts" / "valid" / "example.json"
TOOLS = {
    "list_entities",
    "get_layout",
    "validate_layout",
    "set_layout",
    "restore_layout",
}


async def setup_mcp_server(hass: HomeAssistant, **data: Any) -> None:
    """Add the MCP Server integration with the given settings."""
    assert await async_setup_component(hass, "homeassistant", {})
    mcp_entry = MockConfigEntry(
        domain=MCP_DOMAIN,
        version=1,
        minor_version=3,
        data={CONF_ALL_LLM_APIS: False, CONF_REQUIRE_ADMIN: True, **data},
    )
    mcp_entry.add_to_hass(hass)
    assert await hass.config_entries.async_setup(mcp_entry.entry_id)
    await hass.async_block_till_done()


@asynccontextmanager
async def mcp_session(
    hass_client: ClientSessionGenerator, token: str, path: str = "/api/mcp"
) -> AsyncGenerator[ClientSession]:
    """An initialized MCP client session on the test server."""
    client = await hass_client()
    url = f"http://{client.host}:{client.port}{path}"
    headers = {"Authorization": f"Bearer {token}"}
    async with (
        httpx.AsyncClient(headers=headers) as http_client,
        streamable_http_client(url, http_client=http_client) as (read, write, _),
        ClientSession(read, write) as session,
    ):
        await session.initialize()
        yield session


def data_of(result: types.CallToolResult) -> Any:
    """The JSON a tool returned; the integration sends it as one text block."""
    assert len(result.content) == 1
    assert isinstance(result.content[0], types.TextContent)
    return json.loads(result.content[0].text)


async def test_client_lists_the_five_tools(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client: ClientSessionGenerator,
    hass_access_token: str,
) -> None:
    await setup_mcp_server(hass, **{CONF_LLM_HASS_API: ["hhha"]})

    async with mcp_session(hass_client, hass_access_token) as session:
        listed = (await session.list_tools()).tools

    by_name = {tool.name: tool for tool in listed}
    assert set(by_name) == TOOLS
    assert len(listed) == 5
    for tool in listed:
        assert tool.description
        assert tool.inputSchema["type"] == "object"

    assert by_name["get_layout"].inputSchema == {"type": "object", "properties": {}}
    assert set(by_name["list_entities"].inputSchema["properties"]) == {
        "domain",
        "area",
    }
    assert "required" not in by_name["list_entities"].inputSchema
    for name in ("validate_layout", "set_layout"):
        schema = by_name[name].inputSchema
        assert schema["required"] == ["layout"]
        # An object, or the same as a JSON string for clients that send that.
        kinds = {option["type"] for option in schema["properties"]["layout"]["anyOf"]}
        assert kinds == {"object", "string"}
        assert schema["properties"]["layout"]["description"]
    revision = by_name["restore_layout"].inputSchema
    assert revision["required"] == ["revision"]
    assert revision["properties"]["revision"]["type"] == "integer"

    read_only = {tool.name for tool in listed if tool.annotations.readOnlyHint}
    assert read_only == {"list_entities", "get_layout", "validate_layout"}


async def test_client_edits_the_layout(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client: ClientSessionGenerator,
    hass_access_token: str,
) -> None:
    await setup_mcp_server(hass, **{CONF_LLM_HASS_API: ["hhha"]})
    hass.states.async_set("light.kitchen", "on", {"friendly_name": "Kitchen"})
    text = await hass.async_add_executor_job(EXAMPLE.read_text, "utf-8")
    layout = json.loads(text)

    async with mcp_session(hass_client, hass_access_token) as session:
        # ERR-04: an error result with a clear message, and the format.
        result = await session.call_tool("get_layout", {})
        assert result.isError is True
        assert data_of(result)["error"] == "No layout saved"
        assert "## Example" in data_of(result)["format"]

        result = await session.call_tool("list_entities", {"domain": "light"})
        assert result.isError is False
        assert data_of(result) == {
            "entities": [
                {
                    "entity_id": "light.kitchen",
                    "name": "Kitchen",
                    "domain": "light",
                    "area": None,
                    "floor": None,
                    "unit": None,
                }
            ]
        }

        result = await session.call_tool("validate_layout", {"layout": layout})
        assert result.isError is False
        assert data_of(result)["valid"] is True
        assert len(data_of(result)["warnings"]) == 3

        result = await session.call_tool("set_layout", {"layout": layout})
        assert result.isError is False
        assert data_of(result)["saved"] is True
        assert data_of(result)["revision"] == 1

        # The same layout as a JSON string.
        result = await session.call_tool("set_layout", {"layout": text})
        assert data_of(result)["revision"] == 2

        # Rejected: an error result that still carries every problem.
        result = await session.call_tool(
            "set_layout", {"layout": {"version": 2, "items": []}}
        )
        assert result.isError is True
        assert data_of(result) == {
            "saved": False,
            "errors": [{"path": "version", "message": "must be 1"}],
            "warnings": [],
        }

        result = await session.call_tool("get_layout", {})
        assert result.isError is False
        assert data_of(result)["revision"] == 2
        assert data_of(result)["layout"] == layout

        result = await session.call_tool("restore_layout", {"revision": 1})
        assert result.isError is False
        assert data_of(result) == {"saved": True, "revision": 3}

        # ERR-05.
        result = await session.call_tool("restore_layout", {"revision": 7})
        assert result.isError is True
        assert data_of(result) == {"error": "Revision 7 is not available"}

        # Arguments that do not fit the schema never reach the tool.
        result = await session.call_tool("restore_layout", {"revision": "one"})
        assert result.isError is True
        assert "Input validation error" in result.content[0].text

    client = await hass_client()
    response = await client.get(LAYOUT_URL)
    assert json.dumps(await response.json()) == json.dumps(layout)
    assert entry.runtime_data.current()["revision"] == 3


async def test_api_has_its_own_endpoint(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client: ClientSessionGenerator,
    hass_access_token: str,
) -> None:
    """`/api/mcp/hhha` serves only our tools, whatever is selected."""
    await setup_mcp_server(hass, **{CONF_LLM_HASS_API: ["assist"]})

    async with mcp_session(
        hass_client, hass_access_token, "/api/mcp/hhha"
    ) as session:
        listed = (await session.list_tools()).tools
    assert {tool.name for tool in listed} == TOOLS


async def test_with_all_apis_the_tools_are_listed_with_a_prefix(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client: ClientSessionGenerator,
    hass_access_token: str,
) -> None:
    """The MCP Server default: every LLM API, names prefixed per API."""
    await setup_mcp_server(
        hass, **{CONF_ALL_LLM_APIS: True, CONF_LLM_HASS_API: []}
    )

    async with mcp_session(hass_client, hass_access_token) as session:
        names = {tool.name for tool in (await session.list_tools()).tools}
        assert {f"hhha-layout__{name}" for name in TOOLS} <= names

        result = await session.call_tool("hhha-layout__get_layout", {})
        assert result.isError is True
        assert data_of(result)["error"] == "No layout saved"


async def test_tools_are_not_listed_when_the_api_is_not_selected(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client: ClientSessionGenerator,
    hass_access_token: str,
) -> None:
    await setup_mcp_server(hass, **{CONF_LLM_HASS_API: ["assist"]})

    async with mcp_session(hass_client, hass_access_token) as session:
        names = {tool.name for tool in (await session.list_tools()).tools}
    assert not any(name.endswith(tuple(TOOLS)) for name in names)
