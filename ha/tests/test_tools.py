"""The agent tools, called through Home Assistant's LLM API (spec §4.2)."""

from __future__ import annotations

from http import HTTPStatus
import json
from pathlib import Path
import re
from typing import Any

import probatio
import pytest
from pytest_homeassistant_custom_component.common import MockConfigEntry
from pytest_homeassistant_custom_component.typing import ClientSessionGenerator

from homeassistant.components.homeassistant.exposed_entities import (
    async_expose_entity,
    async_should_expose,
)
from homeassistant.core import Context, HomeAssistant
from homeassistant.exceptions import HomeAssistantError
from homeassistant.helpers import (
    area_registry as ar,
    device_registry as dr,
    entity_registry as er,
    floor_registry as fr,
    llm,
)
from homeassistant.setup import async_setup_component

from custom_components.hhha.const import DOMAIN, LAYOUT_URL
from custom_components.hhha.tools import FORMAT_PATH
from custom_components.hhha.validation import (
    CONTROL_DOMAINS,
    ICON_PREFIX,
    MAX_FOLDER_DEPTH,
    MAX_ITEMS,
    MAX_LABEL_CHARS,
    validate,
)

LAYOUTS = Path(__file__).parents[2] / "layouts"
TOOLS = {
    "list_entities",
    "get_layout",
    "validate_layout",
    "set_layout",
    "restore_layout",
}
EXAMPLE_ENTITIES = (
    "light.kitchen",
    "scene.cooking",
    "sensor.kitchen_co2",
    "lock.front_door",
)
NINTH_FOLDER = ".".join(["items[0]"] * 9)
FORMAT = FORMAT_PATH.read_text(encoding="utf-8")


def fixture(name: str) -> Any:
    return json.loads((LAYOUTS / name).read_text(encoding="utf-8"))


def numbered(number: int) -> dict[str, Any]:
    return {"version": 1, "title": f"Layout {number}", "items": []}


def llm_context() -> llm.LLMContext:
    return llm.LLMContext(
        platform="test",
        context=Context(),
        language="*",
        assistant="conversation",
        device_id=None,
    )


async def call(hass: HomeAssistant, tool: str, **args: Any) -> llm.ToolResult:
    api = await llm.async_get_api(hass, DOMAIN, llm_context())
    result = await api.async_call_tool(llm.ToolInput(tool_name=tool, tool_args=args))
    # What the MCP Server integration does with every result.
    json.dumps(result.data)
    return result


async def http_layout(
    hass_client: ClientSessionGenerator,
) -> tuple[int, Any]:
    client = await hass_client()
    response = await client.get(LAYOUT_URL)
    return response.status, json.loads(await response.text())


async def test_api_exposes_exactly_the_five_tools(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    api = await llm.async_get_api(hass, "hhha", llm_context())
    assert api.api.name == "HHHA layout"
    assert {tool.name for tool in api.tools} == TOOLS
    assert len(api.tools) == 5
    for name in ("get_layout", "list_entities", "validate_layout", "set_layout"):
        assert name in api.api_prompt
    for tool in api.tools:
        assert tool.integration == DOMAIN
        # SC-03: the description is all a client knows about the tool.
        assert len(tool.description) > 200
        assert "handheld" in tool.description
    read_only = {tool.name for tool in api.tools if tool.annotations.read_only}
    assert read_only == {"list_entities", "get_layout", "validate_layout"}


async def test_api_is_registered_only_while_the_entry_is_loaded(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    assert await hass.config_entries.async_unload(entry.entry_id)
    await hass.async_block_till_done()
    assert DOMAIN not in {api.id for api in llm.async_get_apis(hass)}
    with pytest.raises(HomeAssistantError):
        await llm.async_get_api(hass, DOMAIN, llm_context())

    assert await hass.config_entries.async_setup(entry.entry_id)
    await hass.async_block_till_done()
    assert DOMAIN in {api.id for api in llm.async_get_apis(hass)}


async def test_set_layout_example_is_served_unchanged(
    hass: HomeAssistant, entry: MockConfigEntry, hass_client: ClientSessionGenerator
) -> None:
    for entity_id in EXAMPLE_ENTITIES:
        hass.states.async_set(entity_id, "on")
    layout = fixture("valid/example.json")

    result = await call(hass, "set_layout", layout=layout)
    assert result.error is False
    assert result.data == {"saved": True, "revision": 1, "errors": [], "warnings": []}

    status, served = await http_layout(hass_client)
    assert status == HTTPStatus.OK
    assert served == layout
    # Same key order too, not only the same values.
    assert json.dumps(served) == json.dumps(layout)


@pytest.mark.parametrize(
    ("name", "paths"),
    [
        ("invalid/version-2.json", ["version"]),
        ("invalid/folder-without-name.json", ["items[0].items[1].name"]),
        ("invalid/nested-9-deep.json", [NINTH_FOLDER]),
        ("invalid/camera-wrong-domain.json", ["items[0].entity"]),
    ],
)
async def test_set_layout_with_errors_saves_nothing(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client: ClientSessionGenerator,
    name: str,
    paths: list[str],
) -> None:
    store = entry.runtime_data

    # Nothing saved before: still nothing afterwards.
    result = await call(hass, "set_layout", layout=fixture(name))
    assert result.error is True
    assert result.data["saved"] is False
    assert "revision" not in result.data
    assert [error["path"] for error in result.data["errors"]] == paths
    assert all(error["message"] for error in result.data["errors"])
    assert store.current() is None

    # With a saved layout: it stays the current one.
    assert (await call(hass, "set_layout", layout=numbered(1))).data["saved"] is True
    result = await call(hass, "set_layout", layout=fixture(name))
    assert result.data["saved"] is False
    assert [error["path"] for error in result.data["errors"]] == paths
    assert store.current()["revision"] == 1
    assert await http_layout(hass_client) == (HTTPStatus.OK, numbered(1))


async def test_set_layout_saves_a_layout_with_cameras(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client: ClientSessionGenerator,
) -> None:
    hass.states.async_set("camera.front_door", "idle")
    layout = fixture("valid/camera.json")

    result = await call(hass, "set_layout", layout=layout)
    assert result.data["saved"] is True
    assert result.data["revision"] == 1
    # Only the camera Home Assistant does not have is warned about.
    assert result.data["warnings"] == [
        {
            "path": "items[1].items[0].entity",
            "message": "unknown entity `camera.garden`",
        }
    ]
    assert await http_layout(hass_client) == (HTTPStatus.OK, layout)

    single = {"version": 1, "items": [{"type": "camera", "entity": "camera.front_door"}]}
    result = await call(hass, "set_layout", layout=single)
    assert result.data["saved"] is True
    assert result.data["warnings"] == []


async def test_camera_on_a_light_is_rejected_with_the_handhelds_wording(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    hass.states.async_set("light.kitchen", "off")
    layout = fixture("invalid/camera-wrong-domain.json")
    for tool in ("validate_layout", "set_layout"):
        result = await call(hass, tool, layout=layout)
        assert result.data["errors"] == [
            {
                "path": "items[0].entity",
                "message": "must be a `camera` entity, not `light`",
            }
        ]
    assert entry.runtime_data.current() is None


async def test_set_layout_reports_every_error(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    layout = {
        "version": 2,
        "items": [{"type": "folder", "items": [{"type": "control"}]}],
    }
    result = await call(hass, "set_layout", layout=layout)
    assert result.data["saved"] is False
    assert [error["path"] for error in result.data["errors"]] == [
        "version",
        "items[0].name",
        "items[0].items[0].entity",
    ]
    assert entry.runtime_data.current() is None


async def test_set_layout_with_unknown_entity_saves_with_one_warning(
    hass: HomeAssistant, entry: MockConfigEntry, hass_client: ClientSessionGenerator
) -> None:
    for entity_id in EXAMPLE_ENTITIES:
        if entity_id != "scene.cooking":
            hass.states.async_set(entity_id, "on")
    layout = fixture("valid/example.json")

    result = await call(hass, "set_layout", layout=layout)
    assert result.error is False
    assert result.data == {
        "saved": True,
        "revision": 1,
        "errors": [],
        "warnings": [
            {
                "path": "items[0].items[0].items[1].entity",
                "message": "unknown entity `scene.cooking`",
            }
        ],
    }
    assert await http_layout(hass_client) == (HTTPStatus.OK, layout)


async def test_registered_entity_without_state_is_known(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    registered = er.async_get(hass).async_get_or_create("light", "test", "unique-1")
    assert hass.states.get(registered.entity_id) is None
    layout = {
        "version": 1,
        "items": [{"type": "control", "entity": registered.entity_id}],
    }
    result = await call(hass, "validate_layout", layout=layout)
    assert result.data == {"valid": True, "errors": [], "warnings": []}


async def test_validate_layout_saves_nothing(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    hass.states.async_set("light.kitchen", "on")
    result = await call(hass, "validate_layout", layout=fixture("valid/example.json"))
    assert result.error is False
    assert result.data["valid"] is True
    assert result.data["errors"] == []
    assert len(result.data["warnings"]) == 3

    result = await call(
        hass, "validate_layout", layout=fixture("invalid/version-2.json")
    )
    assert result.error is False
    assert result.data["valid"] is False
    assert result.data["errors"] == [{"path": "version", "message": "must be 1"}]

    assert entry.runtime_data.current() is None


async def test_layout_sent_as_a_json_string_is_parsed(
    hass: HomeAssistant, entry: MockConfigEntry, hass_client: ClientSessionGenerator
) -> None:
    text = (LAYOUTS / "valid" / "example.json").read_text(encoding="utf-8")
    result = await call(hass, "validate_layout", layout=text)
    assert result.data["valid"] is True

    result = await call(hass, "set_layout", layout=text)
    assert result.data["saved"] is True
    status, served = await http_layout(hass_client)
    assert json.dumps(served) == json.dumps(json.loads(text))

    not_json = (LAYOUTS / "invalid" / "not-json.json").read_text(encoding="utf-8")
    result = await call(hass, "set_layout", layout=not_json)
    assert result.data["saved"] is False
    assert [error["path"] for error in result.data["errors"]] == ["layout"]
    assert result.data["errors"][0]["message"].startswith("is not valid JSON")
    assert entry.runtime_data.current()["revision"] == 1

    # A string holding JSON that is not an object fails like any non-object.
    result = await call(hass, "validate_layout", layout="[]")
    assert result.data["errors"] == [
        {"path": "layout", "message": "must be a JSON object"}
    ]


async def test_wrong_arguments_are_refused(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    with pytest.raises(probatio.Invalid):
        await call(hass, "set_layout")
    with pytest.raises(probatio.Invalid):
        await call(hass, "set_layout", layout=5)
    with pytest.raises(probatio.Invalid):
        await call(hass, "restore_layout", revision="two")
    assert entry.runtime_data.current() is None


async def test_get_layout_before_any_save_is_err_04(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    result = await call(hass, "get_layout")
    assert result.error is True
    assert result.data["error"] == "No layout saved"
    # A client starting from nothing still needs the format (SC-03).
    assert result.data["format"] == FORMAT
    assert set(result.data) == {"error", "format"}


async def test_get_layout_returns_revision_layout_and_format(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    await call(hass, "set_layout", layout=numbered(1))
    await call(hass, "set_layout", layout=numbered(2))

    result = await call(hass, "get_layout")
    assert result.error is False
    assert result.data == {"revision": 2, "layout": numbered(2), "format": FORMAT}


async def saved_eleven(hass: HomeAssistant) -> None:
    for number in range(1, 12):
        result = await call(hass, "set_layout", layout=numbered(number))
        assert result.data["revision"] == number


@pytest.mark.parametrize("revision", range(2, 12))
async def test_after_eleven_saves_revisions_2_to_11_can_be_restored(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client: ClientSessionGenerator,
    revision: int,
) -> None:
    await saved_eleven(hass)

    result = await call(hass, "restore_layout", revision=revision)
    assert result.error is False
    assert result.data == {"saved": True, "revision": 12}
    assert await http_layout(hass_client) == (HTTPStatus.OK, numbered(revision))
    current = (await call(hass, "get_layout")).data
    assert (current["revision"], current["layout"]) == (12, numbered(revision))


async def test_restoring_a_revision_not_kept_is_err_05(
    hass: HomeAssistant, entry: MockConfigEntry, hass_client: ClientSessionGenerator
) -> None:
    await saved_eleven(hass)

    for revision in (1, 12, 99):
        result = await call(hass, "restore_layout", revision=revision)
        assert result.error is True
        assert result.data == {"error": f"Revision {revision} is not available"}

    assert entry.runtime_data.current()["revision"] == 11
    assert await http_layout(hass_client) == (HTTPStatus.OK, numbered(11))


async def test_restore_before_any_save_is_err_05(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    result = await call(hass, "restore_layout", revision=1)
    assert result.error is True
    assert result.data == {"error": "Revision 1 is not available"}
    assert entry.runtime_data.current() is None


@pytest.fixture
async def house(hass: HomeAssistant, entry: MockConfigEntry) -> None:
    """A few entities joined to areas and floors in different ways."""
    assert await async_setup_component(hass, "homeassistant", {})
    # Only the entities below: leave out hhha's own status sensor.
    hass.states.async_remove("sensor.hhha_layout")
    floor = fr.async_get(hass).async_create("Ground floor")
    areas = ar.async_get(hass)
    kitchen = areas.async_create("Kitchen", floor_id=floor.floor_id)
    garage = areas.async_create("Garage")
    device = dr.async_get(hass).async_get_or_create(
        config_entry_id=entry.entry_id, identifiers={("test", "meter")}
    )
    dr.async_get(hass).async_update_device(device.id, area_id=kitchen.id)
    entities = er.async_get(hass)

    # Area through the device.
    co2 = entities.async_get_or_create(
        "sensor", "test", "co2", device_id=device.id, suggested_object_id="kitchen_co2"
    )
    assert co2.entity_id == "sensor.kitchen_co2"
    hass.states.async_set(
        co2.entity_id,
        "612",
        {"friendly_name": "Kitchen CO2", "unit_of_measurement": "ppm"},
    )
    # Area of its own, no device.
    door = entities.async_get_or_create(
        "lock", "test", "door", suggested_object_id="garage_door"
    )
    entities.async_update_entity(door.entity_id, area_id=garage.id)
    hass.states.async_set(door.entity_id, "locked", {"friendly_name": "Garage door"})
    # Not in any registry.
    hass.states.async_set("light.loose", "off")

    for entity_id in (co2.entity_id, door.entity_id, "light.loose"):
        async_expose_entity(hass, "conversation", entity_id, False)


async def test_list_entities_includes_entities_not_exposed_to_assist(
    hass: HomeAssistant, house: None
) -> None:
    for entity_id in ("sensor.kitchen_co2", "lock.garage_door", "light.loose"):
        assert not async_should_expose(hass, "conversation", entity_id)

    result = await call(hass, "list_entities")
    assert result.error is False
    assert result.data == {
        "entities": [
            {
                "entity_id": "light.loose",
                "name": "loose",
                "domain": "light",
                "area": None,
                "floor": None,
                "unit": None,
            },
            {
                "entity_id": "lock.garage_door",
                "name": "Garage door",
                "domain": "lock",
                "area": "Garage",
                "floor": None,
                "unit": None,
            },
            {
                "entity_id": "sensor.kitchen_co2",
                "name": "Kitchen CO2",
                "domain": "sensor",
                "area": "Kitchen",
                "floor": "Ground floor",
                "unit": "ppm",
            },
        ]
    }


async def test_list_entities_filters(hass: HomeAssistant, house: None) -> None:
    async def ids(**args: str) -> list[str]:
        result = await call(hass, "list_entities", **args)
        return [entity["entity_id"] for entity in result.data["entities"]]

    assert await ids(domain="lock") == ["lock.garage_door"]
    assert await ids(area="Kitchen") == ["sensor.kitchen_co2"]
    assert await ids(area="kitchen") == ["sensor.kitchen_co2"]
    assert await ids(domain="sensor", area="Garage") == []
    assert await ids(domain="climate") == []
    assert await ids(area="Attic") == []


# format.md is the documentation a client gets; it must agree with the validator.


def test_format_example_is_the_spec_example_and_valid() -> None:
    blocks = re.findall(r"```json\n(.*?)```", FORMAT, flags=re.DOTALL)
    assert len(blocks) == 1
    example = json.loads(blocks[0])
    assert example == fixture("valid/example.json")
    assert validate(example, set(EXAMPLE_ENTITIES)) == ([], [])


def test_format_describes_the_camera_type() -> None:
    items = FORMAT.split("## Items")[1].split("### What a control does")[0]
    assert "`folder`, `control`, `sensor` or `camera`" in items
    assert "| `entity` | string | control, sensor, camera |" in items
    bullet = items.split("- `camera` — ")[1]
    assert "live picture" in bullet
    assert "Only `camera.*` entities are allowed" in bullet
    # The item it shows as an example is one the validator accepts.
    (example,) = re.findall(r"`(\{ \"type\": \"camera\".*?\})`", bullet)
    layout = {"version": 1, "items": [json.loads(example)]}
    assert validate(layout, {"camera.front_door"}) == ([], [])


async def test_get_layout_format_mentions_camera(
    hass: HomeAssistant, entry: MockConfigEntry
) -> None:
    # Before any save (ERR-04) and after one.
    assert "- `camera` — " in (await call(hass, "get_layout")).data["format"]
    await call(hass, "set_layout", layout=fixture("valid/camera.json"))
    assert "- `camera` — " in (await call(hass, "get_layout")).data["format"]

    api = await llm.async_get_api(hass, DOMAIN, llm_context())
    (list_entities,) = [tool for tool in api.tools if tool.name == "list_entities"]
    assert "`camera` item" in list_entities.description


def test_format_states_the_limits_of_the_validator() -> None:
    assert FORMAT.count(f"1–{MAX_LABEL_CHARS} characters") == 2  # title, name
    assert FORMAT.count(f"at most {MAX_ITEMS} entries") == 2  # root, folder
    assert f"at most {MAX_FOLDER_DEPTH} levels deep" in FORMAT
    assert f"`{ICON_PREFIX}<name>`" in FORMAT
    assert "must be `1`" in FORMAT
    assert "4 columns x 3 rows" in FORMAT
    assert "12 tiles per page" in FORMAT


def test_format_lists_exactly_the_control_domains() -> None:
    table = FORMAT.split("### What a control does, by domain")[1].split("\n\n")[1]
    rows = [line.split("|")[1] for line in table.splitlines()[2:]]
    assert len(rows) == 5
    assert set(re.findall(r"`([a-z_]+)`", "".join(rows))) == CONTROL_DOMAINS


def test_format_names_the_warnings_as_the_validator_words_them() -> None:
    layout = {
        "version": 1,
        "items": [
            {"type": "sensor", "entity": "sensor.gone"},
            {"type": "control", "entity": "climate.living_room"},
            {"type": "gauge"},
        ],
    }
    errors, warnings = validate(layout, set())
    assert errors == []
    section = FORMAT.split("## Errors and warnings")[1].split("## Example")[0]
    phrases = re.findall(r"^- `([^`]+)`", section, flags=re.MULTILINE)
    assert len(phrases) == len(warnings) == 3
    for phrase, warning in zip(phrases, warnings, strict=True):
        pattern = re.escape(phrase).replace(r"\.\.\.", ".*")
        assert re.search(pattern, warning["message"]), (phrase, warning)
