"""The layout store: revisions, retention and reloading (spec §3.4)."""

from __future__ import annotations

from datetime import UTC, datetime
from typing import Any

from homeassistant.core import HomeAssistant
from homeassistant.util import dt as dt_util

from custom_components.hhha.const import STORAGE_KEY
from custom_components.hhha.store import LayoutStore


def layout(number: int) -> dict[str, Any]:
    return {"version": 1, "title": f"Layout {number}", "items": []}


async def loaded(hass: HomeAssistant) -> LayoutStore:
    store = LayoutStore(hass)
    await store.async_load()
    return store


async def test_empty_store_has_no_layout(hass: HomeAssistant) -> None:
    store = await loaded(hass)
    assert store.current() is None
    assert store.get(1) is None


async def test_save_numbers_revisions_from_one(hass: HomeAssistant) -> None:
    store = await loaded(hass)
    before = dt_util.utcnow()
    assert await store.save(layout(1)) == 1
    assert await store.save(layout(2)) == 2

    current = store.current()
    assert current is not None
    assert current["revision"] == 2
    assert current["layout"] == layout(2)
    assert store.get(1)["layout"] == layout(1)

    saved_at = datetime.fromisoformat(current["saved_at"])
    assert saved_at.utcoffset() == UTC.utcoffset(None)
    assert before <= saved_at <= dt_util.utcnow()


async def test_saved_layout_is_a_copy(hass: HomeAssistant) -> None:
    store = await loaded(hass)
    mine = layout(1)
    await store.save(mine)
    mine["items"].append({"type": "sensor", "entity": "sensor.x"})
    assert store.current()["layout"] == layout(1)


async def test_eleven_saves_keep_revisions_2_to_11(hass: HomeAssistant) -> None:
    store = await loaded(hass)
    for number in range(1, 12):
        assert await store.save(layout(number)) == number

    assert store.get(1) is None
    for number in range(2, 12):
        assert store.get(number)["layout"] == layout(number)
    assert store.current()["revision"] == 11
    assert store.get(12) is None

    # Numbering goes on after the oldest revisions are dropped.
    assert await store.save(layout(12)) == 12
    assert store.get(2) is None


async def test_data_survives_a_restart(
    hass: HomeAssistant, storage: dict[str, Any]
) -> None:
    store = await loaded(hass)
    for number in range(1, 12):
        await store.save(layout(number))

    stored = storage[STORAGE_KEY]["data"]
    assert [entry["revision"] for entry in stored["revisions"]] == list(range(2, 12))
    assert set(stored["revisions"][0]) == {"revision", "saved_at", "layout"}

    # A fresh instance reads what the first one wrote, as after a restart.
    fresh = await loaded(hass)
    assert fresh.current() == store.current()
    assert fresh.current()["layout"] == layout(11)
    assert fresh.get(1) is None
    assert fresh.get(2)["layout"] == layout(2)
    assert await fresh.save(layout(12)) == 12
