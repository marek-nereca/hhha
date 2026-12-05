"""The layout status sensor `sensor.hhha_layout` (spec §3.5, F-04)."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest
from pytest_homeassistant_custom_component.common import MockConfigEntry

from homeassistant.const import STATE_UNKNOWN
from homeassistant.core import Context, HomeAssistant
from homeassistant.helpers import device_registry as dr, entity_registry as er, llm

from custom_components.hhha.const import DOMAIN, STORAGE_KEY, STORAGE_VERSION

SENSOR = "sensor.hhha_layout"
EXAMPLE = Path(__file__).parents[2] / "layouts" / "valid" / "example.json"
EXAMPLE_ENTITIES = (
    "light.kitchen",
    "scene.cooking",
    "sensor.kitchen_co2",
    "lock.front_door",
)


def example() -> dict[str, Any]:
    return json.loads(EXAMPLE.read_text(encoding="utf-8"))


async def tool(hass: HomeAssistant, name: str, **args: Any) -> llm.ToolResult:
    context = llm.LLMContext(
        platform="test",
        context=Context(),
        language="*",
        assistant="conversation",
        device_id=None,
    )
    api = await llm.async_get_api(hass, DOMAIN, context)
    return await api.async_call_tool(llm.ToolInput(tool_name=name, tool_args=args))


@pytest.fixture
def example_entities(hass: HomeAssistant, entry: MockConfigEntry) -> None:
    for entity_id in EXAMPLE_ENTITIES:
        hass.states.async_set(entity_id, "on")


async def test_sensor_exists_on_the_device_after_setup(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    state = hass.states.get(SENSOR)
    assert state is not None
    assert state.state == STATE_UNKNOWN
    assert state.attributes["friendly_name"] == "Handheld Home Assistant layout"
    assert state.attributes["saved_at"] is None
    assert state.attributes["items"] is None
    assert state.attributes["folders"] is None

    registered = er.async_get(hass).async_get(SENSOR)
    assert registered is not None
    assert registered.unique_id == f"{entry.entry_id}_layout"
    assert registered.entity_category == er.EntityCategory.DIAGNOSTIC
    device = dr.async_get(hass).async_get(registered.device_id)
    assert device is not None
    assert device.name == "Handheld Home Assistant"
    assert device.identifiers == {(DOMAIN, entry.entry_id)}
    assert device.entry_type == dr.DeviceEntryType.SERVICE


async def test_sensor_follows_saves_through_both_routes(
    hass: HomeAssistant, example_entities: None, entry: MockConfigEntry
) -> None:
    store = entry.runtime_data

    result = await tool(hass, "set_layout", layout=example())
    assert result.data["saved"] is True
    state = hass.states.get(SENSOR)
    assert state.state == "1"
    assert state.attributes["saved_at"] == store.current()["saved_at"]
    # Ground floor, Kitchen, three Kitchen items, the lock.
    assert state.attributes["items"] == 6
    assert state.attributes["folders"] == 2

    lamp_only = {
        "version": 1,
        "items": [{"type": "control", "entity": "light.kitchen"}],
    }
    await hass.services.async_call(
        DOMAIN, "set_layout", {"layout": lamp_only}, blocking=True
    )
    state = hass.states.get(SENSOR)
    assert state.state == "2"
    assert state.attributes["saved_at"] == store.current()["saved_at"]
    assert state.attributes["items"] == 1
    assert state.attributes["folders"] == 0

    await hass.services.async_call(
        DOMAIN, "restore_layout", {"revision": 1}, blocking=True
    )
    assert hass.states.get(SENSOR).state == "3"
    await tool(hass, "restore_layout", revision=2)
    state = hass.states.get(SENSOR)
    assert state.state == "4"
    assert state.attributes["items"] == 1


async def test_how_to_edit_names_the_services_and_the_mcp_server(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    text = hass.states.get(SENSOR).attributes["how_to_edit"]
    for name in ("hhha.get_layout", "hhha.set_layout", "hhha.restore_layout"):
        assert name in text
    assert "hhha.validate_layout" in text
    assert "MCP Server" in text
    assert "format" in text


async def test_attributes_hold_no_layout_content(
    hass: HomeAssistant, example_entities: None, entry: MockConfigEntry
) -> None:
    await tool(hass, "set_layout", layout=example())
    attributes = hass.states.get(SENSOR).attributes
    assert "layout" not in attributes
    assert not isinstance(attributes["items"], list)
    assert "light.kitchen" not in json.dumps(dict(attributes))


async def test_sensor_shows_the_stored_revision_after_a_restart(
    hass: HomeAssistant, hass_storage: dict[str, Any]
) -> None:
    hass_storage[STORAGE_KEY] = {
        "version": STORAGE_VERSION,
        "minor_version": 1,
        "key": STORAGE_KEY,
        "data": {
            "revisions": [
                {
                    "revision": 6,
                    "saved_at": "2026-11-30T10:00:00+00:00",
                    "layout": {"version": 1, "items": []},
                },
                {
                    "revision": 7,
                    "saved_at": "2026-12-01T10:00:00+00:00",
                    "layout": example(),
                },
            ]
        },
    }
    entry = MockConfigEntry(domain=DOMAIN)
    entry.add_to_hass(hass)
    assert await hass.config_entries.async_setup(entry.entry_id)
    await hass.async_block_till_done()

    state = hass.states.get(SENSOR)
    assert state.state == "7"
    assert state.attributes["saved_at"] == "2026-12-01T10:00:00+00:00"
    assert state.attributes["items"] == 6


async def test_sensor_is_found_by_hhha_and_by_the_integration_name(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    def search(term: str) -> list[str]:
        term = term.casefold()
        return [
            state.entity_id
            for state in hass.states.async_all()
            if term in state.entity_id.casefold()
            or term in str(state.attributes.get("friendly_name", "")).casefold()
        ]

    assert SENSOR in search("hhha")
    assert SENSOR in search("Handheld Home Assistant")
    state = hass.states.get(SENSOR)
    assert "hhha" in state.entity_id
    assert "Handheld Home Assistant" in state.attributes["friendly_name"]


async def test_sensor_is_removed_with_the_entry(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    assert await hass.config_entries.async_unload(entry.entry_id)
    await hass.async_block_till_done()
    state = hass.states.get(SENSOR)
    assert state is None or state.state == "unavailable"
