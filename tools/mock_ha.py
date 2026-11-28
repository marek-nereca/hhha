#!/usr/bin/env python3
"""Minimal fake Home Assistant for developing hhha without a real instance.

Serves GET /api/states and POST /api/services/<domain>/<service> on
127.0.0.1:8123 (or the port given as the first argument). Any token works.
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

STATES = {
    "light.living_room": ("Obývačka – hlavné svetlo", "on"),
    "light.kitchen": ("Kitchen", "off"),
    "light.bedroom": ("Bedroom lamp with a deliberately very long friendly name to test clipping", "off"),
    "switch.coffee_machine": ("Coffee machine", "on"),
    "switch.garden_pump": ("Garden pump", "unavailable"),
    "fan.office": ("Office fan", "off"),
    "cover.garage": ("Garage door", "closed"),
    "input_boolean.guest_mode": ("Guest mode", "off"),
    "scene.movie_night": ("Movie night", "2026-11-20T19:30:00+00:00"),
    "script.good_night": ("Good night", "off"),
    "sensor.outdoor_temperature": ("Outdoor temperature", "4.2"),
}
FLIP = {"on": "off", "off": "on", "open": "closed", "closed": "open"}


class Handler(BaseHTTPRequestHandler):
    def reply(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def authorized(self):
        if self.headers.get("Authorization", "").startswith("Bearer "):
            return True
        self.reply(401, {"message": "Unauthorized"})
        return False

    def do_GET(self):
        if not self.authorized():
            return
        if self.path != "/api/states":
            return self.reply(404, {"message": "Not found"})
        self.reply(200, [
            {"entity_id": eid, "state": state, "attributes": {"friendly_name": name}}
            for eid, (name, state) in STATES.items()
        ])

    def do_POST(self):
        if not self.authorized():
            return
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        eid = body.get("entity_id")
        if not self.path.startswith("/api/services/") or eid not in STATES:
            return self.reply(400, {"message": "Bad request"})
        name, state = STATES[eid]
        if self.path.endswith("/toggle"):
            STATES[eid] = (name, FLIP.get(state, state))
        self.reply(200, [])


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8123
    HTTPServer(("127.0.0.1", port), Handler).serve_forever()
