"""Config flow of the hhha integration: one entry, nothing to configure."""

from __future__ import annotations

from typing import Any

from homeassistant.config_entries import ConfigFlow, ConfigFlowResult

from .const import DOMAIN, TITLE


class HhhaConfigFlow(ConfigFlow, domain=DOMAIN):
    """Adds the single hhha entry.

    A second entry is refused with `single_instance_allowed` (one layout per
    installation): by Home Assistant itself through `single_config_entry` in
    the manifest, and here for flows that get past that check.
    """

    VERSION = 1

    async def async_step_user(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Confirm and create the entry."""
        if self._async_current_entries():
            return self.async_abort(reason="single_instance_allowed")
        if user_input is None:
            return self.async_show_form(step_id="user")
        return self.async_create_entry(title=TITLE, data={})
