"""Handheld Home Assistant (hhha): stores the handheld's tile layout."""

from __future__ import annotations

from homeassistant.config_entries import ConfigEntry
from homeassistant.const import Platform
from homeassistant.core import HomeAssistant
from homeassistant.helpers import config_validation as cv
from homeassistant.helpers.typing import ConfigType

from .const import DOMAIN, FORMAT_TEXT
from .http import async_register_view
from .llm_api import async_register_llm_api
from .services import async_register_services
from .store import LayoutStore
from .tools import load_format

type HhhaConfigEntry = ConfigEntry[LayoutStore]

PLATFORMS = [Platform.SENSOR]

CONFIG_SCHEMA = cv.config_entry_only_config_schema(DOMAIN)


async def async_setup(hass: HomeAssistant, config: ConfigType) -> bool:
    """Register the `hhha.*` services; they answer once an entry is loaded."""
    async_register_services(hass)
    return True


async def async_setup_entry(hass: HomeAssistant, entry: HhhaConfigEntry) -> bool:
    """Load the stored layout, serve it over HTTP and offer the agent tools."""
    store = LayoutStore(hass)
    await store.async_load()
    entry.runtime_data = store
    if FORMAT_TEXT not in hass.data:
        hass.data[FORMAT_TEXT] = await hass.async_add_executor_job(load_format)
    async_register_view(hass)
    entry.async_on_unload(
        async_register_llm_api(hass, store, hass.data[FORMAT_TEXT])
    )
    await hass.config_entries.async_forward_entry_setups(entry, PLATFORMS)
    return True


async def async_unload_entry(hass: HomeAssistant, entry: HhhaConfigEntry) -> bool:
    """Unload the entry and its status sensor.

    Home Assistant cannot remove an HTTP route, so the view stays registered;
    it finds the store through the loaded entry and answers 503 from now on.
    The services stay registered too and refuse to run without a loaded entry.
    The tool API is unregistered by the entry's unload callback.
    """
    return await hass.config_entries.async_unload_platforms(entry, PLATFORMS)
