"""Constants of the Handheld Home Assistant (hhha) integration."""

from homeassistant.util.hass_dict import HassKey

DOMAIN = "hhha"
TITLE = "Handheld Home Assistant"

STORAGE_KEY = "hhha.layout"
STORAGE_VERSION = 1
MAX_REVISIONS = 10

LAYOUT_URL = "/api/hhha/layout"

# The tool API, as listed in the MCP Server integration's settings.
LLM_API_ID = "hhha"
LLM_API_NAME = "HHHA layout"

# The status sensor (spec §3.5).
SENSOR_ENTITY_ID = "sensor.hhha_layout"

# The layout format description (`format.md`), read once at setup.
FORMAT_TEXT: HassKey[str] = HassKey(f"{DOMAIN}_format")
