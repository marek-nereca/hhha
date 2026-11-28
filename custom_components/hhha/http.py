"""The layout download endpoint (spec §4.1)."""

from __future__ import annotations

from http import HTTPStatus

from aiohttp import web

from homeassistant.components.http import KEY_HASS, HomeAssistantView
from homeassistant.core import HomeAssistant, callback
from homeassistant.util.hass_dict import HassKey

from .const import DOMAIN, LAYOUT_URL

_VIEW_REGISTERED: HassKey[bool] = HassKey(f"{DOMAIN}_view_registered")


@callback
def async_register_view(hass: HomeAssistant) -> None:
    """Register the view; once per run, as routes cannot be removed."""
    if hass.data.get(_VIEW_REGISTERED):
        return
    hass.http.register_view(LayoutView())
    hass.data[_VIEW_REGISTERED] = True


class LayoutView(HomeAssistantView):
    """Serves the current layout to authenticated callers."""

    url = LAYOUT_URL
    name = "api:hhha:layout"
    requires_auth = True

    async def get(self, request: web.Request) -> web.Response:
        """Return the current layout, or 404 when none was saved (ERR-04)."""
        hass = request.app[KEY_HASS]
        entries = hass.config_entries.async_loaded_entries(DOMAIN)
        if not entries:
            return self.json_message(
                "hhha is not loaded", HTTPStatus.SERVICE_UNAVAILABLE
            )
        revision = entries[0].runtime_data.current()
        if revision is None:
            return self.json_message("No layout saved", HTTPStatus.NOT_FOUND)
        return self.json(revision["layout"])
