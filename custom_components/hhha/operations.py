"""The five layout operations (spec §4.2, §4.3).

The agent tools (`tools.py`) and the `hhha.*` services (`services.py`) both
call these functions, so they validate, save and answer alike (BR-08).
"""

from __future__ import annotations

from dataclasses import dataclass, field
import json
from typing import Any

from homeassistant.core import HomeAssistant
from homeassistant.helpers import (
    area_registry as ar,
    device_registry as dr,
    entity_registry as er,
    floor_registry as fr,
)
from homeassistant.util.json import JsonObjectType

from .store import LayoutStore
from .validation import Issue, validate

ERROR_NO_LAYOUT = "No layout saved"
ERROR_REVISION = "Revision {} is not available"


@dataclass(frozen=True, slots=True)
class Result:
    """What an operation returns: the JSON object and whether it failed."""

    data: dict[str, Any] = field(default_factory=dict)
    error: bool = False


def _error(message: str, **extra: Any) -> Result:
    """A failed call: the error message and anything that helps the caller."""
    return Result(data={"error": message, **extra}, error=True)


def _decode_layout(value: Any) -> tuple[Any, list[Issue]]:
    """Return the layout and, when it is a string that is not JSON, the error.

    Some clients send the object as a JSON string; it is parsed.
    """
    if not isinstance(value, str):
        return value, []
    try:
        return json.loads(value), []
    except ValueError as err:
        return None, [Issue(path="layout", message=f"is not valid JSON: {err}")]


def _known_entities(hass: HomeAssistant) -> set[str]:
    """Every entity id Home Assistant knows: with a state or registered."""
    return set(hass.states.async_entity_ids()) | set(er.async_get(hass).entities)


def _check(hass: HomeAssistant, value: Any) -> tuple[Any, list[Issue], list[Issue]]:
    """Decode and validate a `layout` argument: (layout, errors, warnings)."""
    layout, errors = _decode_layout(value)
    if errors:
        return None, errors, []
    errors, warnings = validate(layout, _known_entities(hass))
    return layout, errors, warnings


async def list_entities(
    hass: HomeAssistant, *, domain: str | None = None, area: str | None = None
) -> Result:
    """Every entity with a state, optionally only of a domain or in an area."""
    wanted_area = area.strip().casefold() if area else None

    entities = er.async_get(hass)
    devices = dr.async_get(hass)
    areas = ar.async_get(hass)
    floors = fr.async_get(hass)

    result: list[JsonObjectType] = []
    for state in sorted(hass.states.async_all(), key=lambda s: s.entity_id):
        if domain and state.domain != domain.strip().lower():
            continue
        # An entity without an area of its own is in its device's area.
        area_id = None
        if entry := entities.async_get(state.entity_id):
            area_id = entry.area_id
            if area_id is None and entry.device_id:
                device = devices.async_get(entry.device_id)
                area_id = device.area_id if device else None
        found = areas.async_get_area(area_id) if area_id else None
        floor = (
            floors.async_get_floor(found.floor_id)
            if found and found.floor_id
            else None
        )
        if wanted_area and (
            found is None
            or wanted_area not in (found.name.casefold(), found.id.casefold())
        ):
            continue
        result.append(
            {
                "entity_id": state.entity_id,
                "name": state.name,
                "domain": state.domain,
                "area": found.name if found else None,
                "floor": floor.name if floor else None,
                "unit": state.attributes.get("unit_of_measurement"),
            }
        )
    return Result(data={"entities": result})


async def get_layout(store: LayoutStore, format_text: str) -> Result:
    """The current layout, its revision and the format description."""
    current = store.current()
    if current is None:
        return _error(ERROR_NO_LAYOUT, format=format_text)
    return Result(
        data={
            "revision": current["revision"],
            "layout": current["layout"],
            "format": format_text,
        }
    )


async def validate_layout(hass: HomeAssistant, layout: Any) -> Result:
    """Check a layout (object or JSON string) without saving it."""
    _, errors, warnings = _check(hass, layout)
    return Result(data={"valid": not errors, "errors": errors, "warnings": warnings})


async def set_layout(hass: HomeAssistant, store: LayoutStore, layout: Any) -> Result:
    """Validate a layout and, without errors, save it as the next revision."""
    checked, errors, warnings = _check(hass, layout)
    if errors:
        return Result(
            data={"saved": False, "errors": errors, "warnings": warnings},
            error=True,
        )
    revision = await store.save(checked)
    return Result(
        data={"saved": True, "revision": revision, "errors": [], "warnings": warnings}
    )


async def restore_layout(store: LayoutStore, revision: int) -> Result:
    """Save a kept revision's layout again as the next revision."""
    wanted = store.get(revision)
    if wanted is None:
        return _error(ERROR_REVISION.format(revision))
    number = await store.save(wanted["layout"])
    return Result(data={"saved": True, "revision": number})
