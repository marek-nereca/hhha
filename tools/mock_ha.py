#!/usr/bin/env python3
"""Minimal fake Home Assistant for developing hhha without a real instance.

Serves GET /api/states and POST /api/services/<domain>/<service> on
127.0.0.1:8123 (or the port given as the first argument). Any token works.
Requests are served concurrently, one thread each.

Services: homeassistant.toggle (and <domain>.toggle), lock.lock, lock.unlock,
cover.open_cover, cover.close_cover, button.press, input_button.press; the
last six only act on entities of their own domain. Other services are
accepted and change nothing.

POST /mock/set_state with {"entity_id": ..., "state": ...} sets the state of
an existing entity, as if it had changed in Home Assistant.

GET /api/camera_proxy/<entity> answers with one JPEG and
GET /api/camera_proxy_stream/<entity> with an MJPEG stream framed like Home
Assistant's (chunked, "boundary=--frameboundary", a Content-Length per part),
a few frames per second until the client disconnects. Both need a `camera.*`
entity of STATES. The pictures are tools/fixtures/camera-<n>.jpg (1920 x 1080),
shown in turn.

    mock_ha.py [port] [--layout FILE] [--record-headers FILE] [--camera MODE]

--layout FILE          serve FILE as it is at GET /api/hhha/layout (read on
                       every request); without it that route answers 404.
--record-headers FILE  append one line per request to FILE:
                       "<method> <path> authorization=<yes|no>", and
                       "CLOSE <path>" when a camera stream's connection ends.
--camera MODE          stream (default): both camera routes work;
                       snapshot-only: the stream answers 404;
                       none: both answer 404;
                       corrupt: every second part of the stream is not a JPEG;
                       slow: the stream sends a part every 1.5 s only;
                       stall: the stream is opened but never sends a part.
"""
import argparse
import itertools
import json
import os
import select
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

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
    "lock.hallway_door": ("Front door", "locked"),
    "cover.hallway_blind": ("Hallway blind", "open"),
    "button.doorbell": ("Doorbell", "2026-11-27T08:15:00+00:00"),
    "sensor.hallway_temperature": ("Hallway temperature", "21.4"),
    "sensor.hallway_co2": ("Hallway CO2", "612"),
    "sensor.washing_machine": ("Washing machine", "idle"),
    "camera.front_door": ("Front door camera", "idle"),
}
# The `unit_of_measurement` attribute of the entities that have one.
UNITS = {
    "sensor.outdoor_temperature": "°C",
    "sensor.hallway_temperature": "°C",
    "sensor.hallway_co2": "ppm",
}
# The `icon` attribute of the entities that have one in Home Assistant.
ICONS = {
    "light.living_room": "mdi:ceiling-light",
    "switch.coffee_machine": "mdi:coffee-maker",
    "sensor.outdoor_temperature": "mdi:thermometer",
}
FLIP = {"on": "off", "off": "on", "open": "closed", "closed": "open"}
# (domain, service) -> the state it leaves an entity of that domain in.
SERVICES = {
    ("lock", "lock"): "locked",
    ("lock", "unlock"): "unlocked",
    ("cover", "open_cover"): "open",
    ("cover", "close_cover"): "closed",
    # A button's state is the time it was last pressed.
    ("button", "press"): "2026-11-28T12:00:00+00:00",
    ("input_button", "press"): "2026-11-28T12:00:00+00:00",
}


def attributes(eid, name):
    found = {"friendly_name": name}
    if eid in ICONS:
        found["icon"] = ICONS[eid]
    if eid in UNITS:
        found["unit_of_measurement"] = UNITS[eid]
    return found


LAYOUT_PATH = "/api/hhha/layout"
SNAPSHOT_PATH = "/api/camera_proxy/"
STREAM_PATH = "/api/camera_proxy_stream/"
CAMERA_MODES = ("stream", "snapshot-only", "none", "corrupt", "slow", "stall")
# Seconds between two parts of a camera stream, usually and in the mode `slow`.
FRAME_INTERVAL = 0.2
SLOW_FRAME_INTERVAL = 1.5
FIXTURES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures")
ARGS = argparse.Namespace(layout=None, record_headers=None, camera="stream")
RECORD_LOCK = threading.Lock()
# Counts the pictures served, so that each one differs from the one before.
PICTURES = itertools.count()


def picture():
    """The next camera picture (JPEG bytes)."""
    with open(os.path.join(FIXTURES, f"camera-{next(PICTURES) % 3 + 1}.jpg"), "rb") as jpeg:
        return jpeg.read()


def is_camera(eid):
    return eid in STATES and eid.startswith("camera.")


class Handler(BaseHTTPRequestHandler):
    def reply(self, code, body):
        self.reply_raw(code, json.dumps(body).encode())

    def reply_raw(self, code, data, content_type="application/json"):
        self.send_response(code)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def record(self, line):
        if ARGS.record_headers:
            with RECORD_LOCK, open(ARGS.record_headers, "a") as out:
                out.write(line + "\n")

    def authorized(self):
        present = "yes" if "Authorization" in self.headers else "no"
        self.record(f"{self.command} {self.path} authorization={present}")
        if self.headers.get("Authorization", "").startswith("Bearer "):
            return True
        self.reply(401, {"message": "Unauthorized"})
        return False

    def do_GET(self):
        if not self.authorized():
            return
        if self.path == LAYOUT_PATH:
            if ARGS.layout is None:
                return self.reply(404, {"message": "No layout saved"})
            with open(ARGS.layout, "rb") as layout:
                return self.reply_raw(200, layout.read())
        if self.path.startswith(STREAM_PATH):
            return self.camera_stream(self.path[len(STREAM_PATH):])
        if self.path.startswith(SNAPSHOT_PATH):
            if ARGS.camera == "none" or not is_camera(self.path[len(SNAPSHOT_PATH):]):
                return self.reply(404, {"message": "Not found"})
            return self.reply_raw(200, picture(), "image/jpeg")
        if self.path != "/api/states":
            return self.reply(404, {"message": "Not found"})
        self.reply(200, [
            {"entity_id": eid, "state": state, "attributes": attributes(eid, name)}
            for eid, (name, state) in STATES.items()
        ])

    def camera_stream(self, eid):
        """Parts until the client disconnects, written as Home Assistant does."""
        if ARGS.camera in ("snapshot-only", "none") or not is_camera(eid):
            return self.reply(404, {"message": "Not found"})
        self.protocol_version = "HTTP/1.1"
        self.send_response(200)
        self.send_header("Content-Type", "multipart/x-mixed-replace; boundary=--frameboundary")
        self.send_header("Transfer-Encoding", "chunked")
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True
        interval = SLOW_FRAME_INTERVAL if ARGS.camera == "slow" else FRAME_INTERVAL
        try:
            for number in itertools.count():
                if ARGS.camera != "stall":
                    corrupt = ARGS.camera == "corrupt" and number % 2 == 1
                    data = b"this is not a JPEG picture " * 40 if corrupt else picture()
                    part = (b"--frameboundary\r\nContent-Type: image/jpeg\r\n"
                            b"Content-Length: %d\r\n\r\n%b\r\n" % (len(data), data))
                    self.wfile.write(b"%x\r\n%b\r\n" % (len(part), part))
                # Until the next part is due, watch for the client going away:
                # its end of the connection becomes readable and reads empty.
                gone, _, _ = select.select([self.connection], [], [], interval)
                if gone and not self.connection.recv(1024):
                    break
        except OSError:
            pass
        self.record(f"CLOSE {self.path}")

    def do_POST(self):
        if not self.authorized():
            return
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        eid = body.get("entity_id")
        if eid not in STATES:
            return self.reply(400, {"message": "Bad request"})
        name, state = STATES[eid]
        if self.path == "/mock/set_state":
            if not isinstance(body.get("state"), str):
                return self.reply(400, {"message": "Bad request"})
            STATES[eid] = (name, body["state"])
            return self.reply(200, {})
        if not self.path.startswith("/api/services/"):
            return self.reply(400, {"message": "Bad request"})
        called = tuple(self.path[len("/api/services/"):].split("/"))
        if called in SERVICES:
            if eid.split(".")[0] != called[0]:
                return self.reply(400, {"message": "Entity is not of the service's domain"})
            STATES[eid] = (name, SERVICES[called])
        elif self.path.endswith("/toggle"):
            STATES[eid] = (name, FLIP.get(state, state))
        self.reply(200, [])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Minimal fake Home Assistant for hhha.")
    parser.add_argument("port", nargs="?", type=int, default=8123)
    parser.add_argument("--layout", metavar="FILE", help=f"file served at GET {LAYOUT_PATH}")
    parser.add_argument("--record-headers", metavar="FILE",
                        help="append each request's method, path and Authorization presence")
    parser.add_argument("--camera", metavar="MODE", choices=CAMERA_MODES, default="stream",
                        help="how the camera routes behave: " + ", ".join(CAMERA_MODES))
    ARGS = parser.parse_args()
    ThreadingHTTPServer(("127.0.0.1", ARGS.port), Handler).serve_forever()
