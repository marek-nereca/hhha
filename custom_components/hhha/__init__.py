"""Handheld Home Assistant (hhha): stores the handheld's tile layout."""

from __future__ import annotations

from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant

from .http import async_register_view
from .llm_api import async_register_llm_api
from .store import LayoutStore

type HhhaConfigEntry = ConfigEntry[LayoutStore]


async def async_setup_entry(hass: HomeAssistant, entry: HhhaConfigEntry) -> bool:
    """Load the stored layout, serve it over HTTP and offer the agent tools."""
    store = LayoutStore(hass)
    await store.async_load()
    entry.runtime_data = store
    async_register_view(hass)
    entry.async_on_unload(await async_register_llm_api(hass, store))
    return True


async def async_unload_entry(hass: HomeAssistant, entry: HhhaConfigEntry) -> bool:
    """Unload the entry.

    Home Assistant cannot remove an HTTP route, so the view stays registered;
    it finds the store through the loaded entry and answers 503 from now on.
    The tool API is unregistered by the entry's unload callback.
    """
    return True
