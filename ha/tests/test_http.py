"""GET /api/hhha/layout (spec §4.1)."""

from __future__ import annotations

from http import HTTPStatus
import json
from pathlib import Path

from pytest_homeassistant_custom_component.common import MockConfigEntry
from pytest_homeassistant_custom_component.typing import ClientSessionGenerator

from homeassistant.core import HomeAssistant

from custom_components.hhha.const import LAYOUT_URL

EXAMPLE = Path(__file__).parents[2] / "layouts" / "valid" / "example.json"


async def test_url_is_the_one_in_the_spec() -> None:
    assert LAYOUT_URL == "/api/hhha/layout"


async def test_without_token_is_401(
    hass: HomeAssistant,
    entry: MockConfigEntry,
    hass_client_no_auth: ClientSessionGenerator,
) -> None:
    await entry.runtime_data.save({"version": 1, "items": []})
    client = await hass_client_no_auth()
    response = await client.get(LAYOUT_URL)
    assert response.status == HTTPStatus.UNAUTHORIZED

    response = await client.get(LAYOUT_URL, headers={"Authorization": "Bearer nope"})
    assert response.status == HTTPStatus.UNAUTHORIZED


async def test_before_any_save_is_404(
    hass: HomeAssistant, entry: MockConfigEntry, hass_client: ClientSessionGenerator
) -> None:
    client = await hass_client()
    response = await client.get(LAYOUT_URL)
    assert response.status == HTTPStatus.NOT_FOUND
    assert await response.json() == {"message": "No layout saved"}


async def test_saved_layout_is_returned(
    hass: HomeAssistant, entry: MockConfigEntry, hass_client: ClientSessionGenerator
) -> None:
    text = await hass.async_add_executor_job(EXAMPLE.read_text, "utf-8")
    layout = json.loads(text)
    await entry.runtime_data.save(layout)

    client = await hass_client()
    response = await client.get(LAYOUT_URL)
    assert response.status == HTTPStatus.OK
    assert response.content_type == "application/json"
    body = await response.text()
    assert json.loads(body) == layout
    # Same key order too, not only the same values.
    assert json.dumps(json.loads(body)) == json.dumps(layout)

    await entry.runtime_data.save({"version": 1, "items": []})
    response = await client.get(LAYOUT_URL)
    assert await response.json() == {"version": 1, "items": []}


async def test_layout_survives_reloading_the_entry(
    hass: HomeAssistant, entry: MockConfigEntry, hass_client: ClientSessionGenerator
) -> None:
    await entry.runtime_data.save({"version": 1, "title": "Kept", "items": []})
    assert await hass.config_entries.async_reload(entry.entry_id)
    await hass.async_block_till_done()

    client = await hass_client()
    response = await client.get(LAYOUT_URL)
    assert response.status == HTTPStatus.OK
    assert await response.json() == {"version": 1, "title": "Kept", "items": []}


async def test_unloaded_entry_is_503(
    hass: HomeAssistant, entry: MockConfigEntry, hass_client: ClientSessionGenerator
) -> None:
    await entry.runtime_data.save({"version": 1, "items": []})
    assert await hass.config_entries.async_unload(entry.entry_id)
    await hass.async_block_till_done()

    client = await hass_client()
    response = await client.get(LAYOUT_URL)
    assert response.status == HTTPStatus.SERVICE_UNAVAILABLE
