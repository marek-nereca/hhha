"""The `hhha.*` services (spec §4.3).

They take the arguments of the agent tools and return, as response data, the
same objects: both call `operations` (BR-08). Error results are returned, not
raised, so a caller sees `format` and every message, as with the tools; only
a save asked for without a response raises, so the caller does not take a
failed save for a successful one.
"""

from __future__ import annotations

from collections.abc import Awaitable, Callable
from typing import Any

import voluptuous as vol

from homeassistant.core import (
    HomeAssistant,
    ServiceCall,
    ServiceResponse,
    SupportsResponse,
    callback,
)
from homeassistant.exceptions import ServiceValidationError

from . import operations
from .const import DOMAIN, FORMAT_TEXT
from .store import LayoutStore

SERVICE_LIST_ENTITIES = "list_entities"
SERVICE_GET_LAYOUT = "get_layout"
SERVICE_VALIDATE_LAYOUT = "validate_layout"
SERVICE_SET_LAYOUT = "set_layout"
SERVICE_RESTORE_LAYOUT = "restore_layout"

ERROR_NOT_SET_UP = "Handheld Home Assistant is not set up"

_LAYOUT_SCHEMA = vol.Schema({vol.Required("layout"): vol.Any(dict, str)})

type _Operation = Callable[
    [HomeAssistant, LayoutStore, ServiceCall], Awaitable[operations.Result]
]


def _store(hass: HomeAssistant) -> LayoutStore:
    """The loaded entry's store; refuses the call when there is none."""
    entries = hass.config_entries.async_loaded_entries(DOMAIN)
    if not entries:
        raise ServiceValidationError(ERROR_NOT_SET_UP)
    store: LayoutStore = entries[0].runtime_data
    return store


def _first_message(data: dict[str, Any]) -> str:
    """The first problem of an error result, as one line."""
    if errors := data.get("errors"):
        return f"{errors[0]['path']}: {errors[0]['message']}"
    return str(data.get("error", "Failed"))


async def _list_entities(
    hass: HomeAssistant, store: LayoutStore, call: ServiceCall
) -> operations.Result:
    return await operations.list_entities(
        hass, domain=call.data.get("domain"), area=call.data.get("area")
    )


async def _get_layout(
    hass: HomeAssistant, store: LayoutStore, call: ServiceCall
) -> operations.Result:
    return await operations.get_layout(store, hass.data[FORMAT_TEXT])


async def _validate_layout(
    hass: HomeAssistant, store: LayoutStore, call: ServiceCall
) -> operations.Result:
    return await operations.validate_layout(hass, call.data["layout"])


async def _set_layout(
    hass: HomeAssistant, store: LayoutStore, call: ServiceCall
) -> operations.Result:
    return await operations.set_layout(hass, store, call.data["layout"])


async def _restore_layout(
    hass: HomeAssistant, store: LayoutStore, call: ServiceCall
) -> operations.Result:
    return await operations.restore_layout(store, call.data["revision"])


def _handler(
    operation: _Operation,
) -> Callable[[ServiceCall], Awaitable[ServiceResponse]]:
    """A service handler that runs the operation on the loaded entry's store."""

    async def handle(call: ServiceCall) -> ServiceResponse:
        hass = call.hass
        result = await operation(hass, _store(hass), call)
        if call.return_response:
            return result.data
        if result.error:
            raise ServiceValidationError(_first_message(result.data))
        return None

    return handle


@callback
def async_register_services(hass: HomeAssistant) -> None:
    """Register the five services; they need a loaded entry to run."""
    for name, operation, schema, supports_response in (
        (
            SERVICE_LIST_ENTITIES,
            _list_entities,
            vol.Schema({vol.Optional("domain"): str, vol.Optional("area"): str}),
            SupportsResponse.ONLY,
        ),
        (SERVICE_GET_LAYOUT, _get_layout, vol.Schema({}), SupportsResponse.ONLY),
        (
            SERVICE_VALIDATE_LAYOUT,
            _validate_layout,
            _LAYOUT_SCHEMA,
            SupportsResponse.ONLY,
        ),
        (SERVICE_SET_LAYOUT, _set_layout, _LAYOUT_SCHEMA, SupportsResponse.OPTIONAL),
        (
            SERVICE_RESTORE_LAYOUT,
            _restore_layout,
            vol.Schema({vol.Required("revision"): vol.All(int, vol.Range(min=1))}),
            SupportsResponse.OPTIONAL,
        ),
    ):
        hass.services.async_register(
            DOMAIN,
            name,
            _handler(operation),
            schema=schema,
            supports_response=supports_response,
        )
