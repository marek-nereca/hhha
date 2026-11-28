# Test environment for the Home Assistant integration (custom_components/hhha).
# Separate from the Rust build image (../Dockerfile); used by
# `./build.sh ha-image` and `./build.sh ha-test`.
#
# pytest-homeassistant-custom-component pins the Home Assistant version it is
# extracted from: 0.13.375 brings homeassistant==2026.10.4 and needs
# Python >= 3.14. Upgrade both by changing the version below.
FROM python:3.14-slim

RUN pip install --no-cache-dir --root-user-action=ignore \
        pytest-homeassistant-custom-component==0.13.375

# Home Assistant's own MCP Server integration, set up by ha/tests/test_mcp.py
# to list the hhha tools the way a client sees them. The test package does not
# install integration requirements, so they are listed here: those of
# `mcp_server` and of `conversation`, which it depends on. Versions are the
# ones in the manifests of the Home Assistant version above.
RUN pip install --no-cache-dir --root-user-action=ignore \
        mcp==1.28.1 aiohttp_sse==2.2.0 \
        hassil==3.12.1 home-assistant-intents==2026.10.6 gazetteer-matcher==1.1.0
