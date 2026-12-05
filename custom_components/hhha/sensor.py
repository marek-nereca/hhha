"""The layout status sensor `sensor.hhha_layout` (spec §3.5).

It makes the integration visible and searchable in Home Assistant: its state
is the current revision. It holds no layout content, keeping large
attributes out of the recorder.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

from homeassistant.components.sensor import SensorEntity
from homeassistant.const import EntityCategory
from homeassistant.core import HomeAssistant
from homeassistant.helpers.device_registry import DeviceEntryType, DeviceInfo
from homeassistant.helpers.entity_platform import AddConfigEntryEntitiesCallback

from .const import DOMAIN, LLM_API_NAME, SENSOR_ENTITY_ID, TITLE
from .store import LayoutStore

if TYPE_CHECKING:
    from . import HhhaConfigEntry

HOW_TO_EDIT = (
    "This is the layout of the hhha handheld remote. Read the layout and its"
    " format with the service hhha.get_layout (with a response). Change it"
    " with hhha.validate_layout, then hhha.set_layout, always sending the"
    " whole layout. Undo a change with hhha.restore_layout. Or use the"
    f' "{LLM_API_NAME}" API of the MCP Server integration, which has the same'
    " tools. The handheld loads the new layout when X is pressed on it."
)


async def async_setup_entry(
    hass: HomeAssistant,
    entry: HhhaConfigEntry,
    async_add_entities: AddConfigEntryEntitiesCallback,
) -> None:
    """Add the status sensor."""
    async_add_entities([LayoutSensor(entry.entry_id, entry.runtime_data)])


def _count(items: Any) -> tuple[int, int]:
    """Count the items at every level and the folders among them."""
    if not isinstance(items, list):
        return 0, 0
    total = folders = 0
    for item in items:
        if not isinstance(item, dict):
            continue
        total += 1
        if item.get("type") == "folder":
            folders += 1
        inner_total, inner_folders = _count(item.get("items"))
        total += inner_total
        folders += inner_folders
    return total, folders


class LayoutSensor(SensorEntity):
    """The current layout revision; `unknown` before the first save."""

    _attr_has_entity_name = True
    _attr_translation_key = "layout"
    _attr_icon = "mdi:gamepad-variant"
    _attr_entity_category = EntityCategory.DIAGNOSTIC
    _attr_should_poll = False

    def __init__(self, entry_id: str, store: LayoutStore) -> None:
        """Create the sensor of the given entry."""
        self._store = store
        self._attr_unique_id = f"{entry_id}_layout"
        self.entity_id = SENSOR_ENTITY_ID
        self._attr_device_info = DeviceInfo(
            identifiers={(DOMAIN, entry_id)},
            name=TITLE,
            entry_type=DeviceEntryType.SERVICE,
            manufacturer="hhha",
            model="Layout",
        )

    async def async_added_to_hass(self) -> None:
        """Write the state again after every save or restore."""
        self.async_on_remove(self._store.add_listener(self.async_write_ha_state))

    @property
    def native_value(self) -> int | None:
        """The current revision, or None (`unknown`) when nothing is saved."""
        current = self._store.current()
        return current["revision"] if current else None

    @property
    def extra_state_attributes(self) -> dict[str, Any]:
        """When the layout was saved and its size; never the layout itself."""
        current = self._store.current()
        if current is None:
            saved_at = items = folders = None
        else:
            saved_at = current["saved_at"]
            items, folders = _count(current["layout"].get("items"))
        return {
            "saved_at": saved_at,
            "items": items,
            "folders": folders,
            "how_to_edit": HOW_TO_EDIT,
        }
