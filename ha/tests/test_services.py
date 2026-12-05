"""The `hhha.*` services (spec §4.3, F-04): same results as the tools (BR-08)."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest
import voluptuous as vol
from pytest_homeassistant_custom_component.common import MockConfigEntry

from homeassistant.core import Context, HomeAssistant, SupportsResponse
from homeassistant.exceptions import ServiceValidationError
from homeassistant.helpers import area_registry as ar, entity_registry as er, llm
from homeassistant.helpers.service import async_get_all_descriptions
from homeassistant.setup import async_setup_component

from custom_components.hhha.const import DOMAIN

LAYOUTS = Path(__file__).parents[2] / "layouts"
SERVICES = {
    "list_entities": SupportsResponse.ONLY,
    "get_layout": SupportsResponse.ONLY,
    "validate_layout": SupportsResponse.ONLY,
    "set_layout": SupportsResponse.OPTIONAL,
    "restore_layout": SupportsResponse.OPTIONAL,
}
EXAMPLE_ENTITIES = (
    "light.kitchen",
    "scene.cooking",
    "sensor.kitchen_co2",
    "lock.front_door",
)
INVALID = sorted((LAYOUTS / "invalid").glob("*.json"))


def fixture(name: str) -> Any:
    return json.loads((LAYOUTS / name).read_text(encoding="utf-8"))


def invalid_layout(path: Path) -> Any:
    """The file's layout; a file that is not JSON is sent as its text."""
    text = path.read_text(encoding="utf-8")
    try:
        return json.loads(text)
    except ValueError:
        return text


def numbered(number: int) -> dict[str, Any]:
    return {"version": 1, "title": f"Layout {number}", "items": []}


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


async def service(hass: HomeAssistant, name: str, **data: Any) -> Any:
    return await hass.services.async_call(
        DOMAIN, name, data, blocking=True, return_response=True
    )


async def assert_same(hass: HomeAssistant, name: str, **args: Any) -> Any:
    """Call the tool and the service with the same input; return the data."""
    from_tool = await tool(hass, name, **args)
    from_service = await service(hass, name, **args)
    # What the MCP Server integration and the websocket API do with them.
    assert json.loads(json.dumps(from_service)) == json.loads(
        json.dumps(from_tool.data)
    )
    return from_service


@pytest.fixture
def example_entities(hass: HomeAssistant, entry: MockConfigEntry) -> None:
    for entity_id in EXAMPLE_ENTITIES:
        hass.states.async_set(entity_id, "on")


async def test_services_are_registered_with_their_response_support(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    assert set(hass.services.async_services_for_domain(DOMAIN)) == set(SERVICES)
    for name, support in SERVICES.items():
        assert hass.services.supports_response(DOMAIN, name) == support


async def test_services_have_descriptions_for_every_field(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    descriptions = (await async_get_all_descriptions(hass))[DOMAIN]
    assert set(descriptions) == set(SERVICES)
    for name, description in descriptions.items():
        text = description["description"]
        assert text.startswith(
            "Layout of the hhha handheld remote (Handheld Home Assistant): a"
            " tree of folders shown as tiles on a TrimUI Brick."
        ), name
        assert "hhha" in text and "handheld" in text, name
        assert "hhha.get_layout" in text, name
        assert description["name"], name
        for field, spec in description.get("fields", {}).items():
            assert spec.get("description"), f"{name}.{field}"
            assert spec.get("name"), f"{name}.{field}"
    assert set(descriptions["list_entities"]["fields"]) == {"domain", "area"}
    assert descriptions["get_layout"].get("fields", {}) == {}
    assert set(descriptions["validate_layout"]["fields"]) == {"layout"}
    assert set(descriptions["set_layout"]["fields"]) == {"layout"}
    assert set(descriptions["restore_layout"]["fields"]) == {"revision"}
    assert "minus one" in descriptions["restore_layout"]["description"]


async def test_example_layout_gives_the_same_results(
    hass: HomeAssistant, example_entities: None
) -> None:
    layout = fixture("valid/example.json")
    data = await assert_same(hass, "validate_layout", layout=layout)
    assert data == {"valid": True, "errors": [], "warnings": []}

    from_tool = await tool(hass, "set_layout", layout=layout)
    from_service = await service(hass, "set_layout", layout=layout)
    assert from_tool.data == {
        "saved": True,
        "revision": 1,
        "errors": [],
        "warnings": [],
    }
    # The same answer, one revision further in the same history.
    assert from_service == {**from_tool.data, "revision": 2}


@pytest.mark.parametrize("path", INVALID, ids=[path.name for path in INVALID])
async def test_invalid_layouts_give_the_same_results(
    hass: HomeAssistant, entry: MockConfigEntry, path: Path
) -> None:
    layout = invalid_layout(path)
    data = await assert_same(hass, "validate_layout", layout=layout)
    assert data["valid"] is False
    data = await assert_same(hass, "set_layout", layout=layout)
    assert data["saved"] is False
    assert data["errors"]
    assert entry.runtime_data.current() is None


async def test_unknown_entity_gives_the_same_results(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    layout = {"version": 1, "items": [{"type": "control", "entity": "light.nope"}]}
    data = await assert_same(hass, "validate_layout", layout=layout)
    assert data["valid"] is True
    assert data["warnings"]
    from_tool = await tool(hass, "set_layout", layout=layout)
    from_service = await service(hass, "set_layout", layout=layout)
    assert from_service == {**from_tool.data, "revision": 2}
    assert from_service["warnings"] == from_tool.data["warnings"]


async def test_no_layout_gives_the_same_result(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    data = await assert_same(hass, "get_layout")
    assert data["error"] == "No layout saved"
    assert "format" in data


async def test_unknown_revision_gives_the_same_result(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    await entry.runtime_data.save(numbered(1))
    data = await assert_same(hass, "restore_layout", revision=7)
    assert data == {"error": "Revision 7 is not available"}
    assert entry.runtime_data.current()["revision"] == 1


async def test_list_entities_gives_the_same_results(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    assert await async_setup_component(hass, "homeassistant", {})
    kitchen = ar.async_get(hass).async_create("Kitchen")
    lamp = er.async_get(hass).async_get_or_create(
        "light", "test", "lamp", suggested_object_id="kitchen"
    )
    er.async_get(hass).async_update_entity(lamp.entity_id, area_id=kitchen.id)
    hass.states.async_set(lamp.entity_id, "on", {"friendly_name": "Kitchen light"})
    hass.states.async_set("sensor.outside", "3", {"unit_of_measurement": "°C"})

    everything = await assert_same(hass, "list_entities")
    ids = [entity["entity_id"] for entity in everything["entities"]]
    assert {"light.kitchen", "sensor.outside", "sensor.hhha_layout"} <= set(ids)
    data = await assert_same(hass, "list_entities", domain="light")
    assert [entity["entity_id"] for entity in data["entities"]] == ["light.kitchen"]
    data = await assert_same(hass, "list_entities", area="kitchen")
    assert [entity["entity_id"] for entity in data["entities"]] == ["light.kitchen"]
    data = await assert_same(hass, "list_entities", domain="sensor", area="Kitchen")
    assert data == {"entities": []}


async def test_tool_save_is_read_and_restored_by_the_services(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    await tool(hass, "set_layout", layout=numbered(1))
    await tool(hass, "set_layout", layout=numbered(2))
    data = await service(hass, "get_layout")
    assert data["revision"] == 2
    assert data["layout"] == numbered(2)

    assert await service(hass, "restore_layout", revision=1) == {
        "saved": True,
        "revision": 3,
    }
    data = (await tool(hass, "get_layout")).data
    assert data["revision"] == 3
    assert data["layout"] == numbered(1)


async def test_service_save_is_read_and_restored_by_the_tools(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    await service(hass, "set_layout", layout=numbered(1))
    await service(hass, "set_layout", layout=numbered(2))
    data = (await tool(hass, "get_layout")).data
    assert data["revision"] == 2
    assert data["layout"] == numbered(2)

    result = await tool(hass, "restore_layout", revision=1)
    assert result.data == {"saved": True, "revision": 3}
    data = await service(hass, "get_layout")
    assert data["revision"] == 3
    assert data["layout"] == numbered(1)


async def test_saves_without_a_response(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    store = entry.runtime_data
    assert (
        await hass.services.async_call(
            DOMAIN, "set_layout", {"layout": numbered(1)}, blocking=True
        )
        is None
    )
    assert store.current()["revision"] == 1
    await hass.services.async_call(
        DOMAIN, "set_layout", {"layout": numbered(2)}, blocking=True
    )
    await hass.services.async_call(
        DOMAIN, "restore_layout", {"revision": 1}, blocking=True
    )
    assert store.current()["revision"] == 3
    assert store.current()["layout"] == numbered(1)


async def test_failed_saves_without_a_response_raise(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    store = entry.runtime_data
    with pytest.raises(ServiceValidationError, match="version"):
        await hass.services.async_call(
            DOMAIN,
            "set_layout",
            {"layout": fixture("invalid/version-2.json")},
            blocking=True,
        )
    assert store.current() is None
    await store.save(numbered(1))
    with pytest.raises(ServiceValidationError, match="Revision 5 is not available"):
        await hass.services.async_call(
            DOMAIN, "restore_layout", {"revision": 5}, blocking=True
        )
    assert store.current()["revision"] == 1


@pytest.mark.parametrize(
    ("name", "data"),
    [
        ("list_entities", {}),
        ("get_layout", {}),
        ("validate_layout", {"layout": {"version": 1, "items": []}}),
    ],
)
async def test_read_services_need_a_response(
    hass: HomeAssistant, entry: MockConfigEntry, name: str, data: dict[str, Any]
) -> None:
    with pytest.raises(ServiceValidationError):
        await hass.services.async_call(DOMAIN, name, data, blocking=True)


async def test_services_refuse_without_a_loaded_entry(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    assert await hass.config_entries.async_unload(entry.entry_id)
    await hass.async_block_till_done()
    assert hass.services.has_service(DOMAIN, "get_layout")
    with pytest.raises(ServiceValidationError, match="not set up"):
        await service(hass, "get_layout")
    with pytest.raises(ServiceValidationError, match="not set up"):
        await service(hass, "set_layout", layout=numbered(1))


async def test_layout_as_a_json_string_is_accepted(
    hass: HomeAssistant, example_entities: None
) -> None:
    text = (LAYOUTS / "valid" / "example.json").read_text(encoding="utf-8")
    data = await assert_same(hass, "validate_layout", layout=text)
    assert data["valid"] is True
    data = await service(hass, "set_layout", layout=text)
    assert data["saved"] is True
    assert entry_layout(hass) == fixture("valid/example.json")


def entry_layout(hass: HomeAssistant) -> Any:
    (entry,) = hass.config_entries.async_loaded_entries(DOMAIN)
    return entry.runtime_data.current()["layout"]


async def test_revision_must_be_positive(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    with pytest.raises(vol.Invalid):
        await service(hass, "restore_layout", revision=0)


def test_service_texts_agree_in_every_file() -> None:
    """strings.json, translations/en.json and services.yaml say the same."""
    import yaml  # noqa: PLC0415 - Home Assistant's own dependency

    integration = Path(__file__).parents[2] / "custom_components" / "hhha"
    strings = json.loads((integration / "strings.json").read_text(encoding="utf-8"))
    english = json.loads(
        (integration / "translations" / "en.json").read_text(encoding="utf-8")
    )
    assert strings == english
    services = yaml.safe_load((integration / "services.yaml").read_text("utf-8"))
    assert set(services) == set(strings["services"]) == set(SERVICES)
    for name, texts in strings["services"].items():
        assert services[name]["name"] == texts["name"]
        assert services[name]["description"] == texts["description"]
        fields = (services[name] or {}).get("fields", {})
        assert set(fields) == set(texts.get("fields", {}))
        for field, field_texts in texts.get("fields", {}).items():
            assert fields[field]["name"] == field_texts["name"]
            assert fields[field]["description"] == field_texts["description"]
