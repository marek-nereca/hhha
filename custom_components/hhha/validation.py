"""Validation of a layout document (spec §3.2–3.3).

The rules are those of the handheld's parser, `src/layout.rs`, and are listed
in `layouts/README.md`; the files next to it are the examples both must agree
on (BR-07). Unlike the handheld, which stops at the first problem, this
reports all of them.
"""

from __future__ import annotations

from collections.abc import Set as AbstractSet
import re
from typing import Any, TypedDict

MAX_LABEL_CHARS = 40
MAX_ITEMS = 200
MAX_FOLDER_DEPTH = 8
ICON_PREFIX = "mdi:"
# Domains a control item can act on (BR-01).
CONTROL_DOMAINS = frozenset(
    {
        "light",
        "switch",
        "fan",
        "input_boolean",
        "scene",
        "script",
        "button",
        "input_button",
        "lock",
        "cover",
    }
)
# The only domain a camera item can show.
CAMERA_DOMAIN = "camera"

_ENTITY_ID = re.compile(r"([a-z0-9_]+)\.[a-z0-9_]+")


class Issue(TypedDict):
    """One problem: where it is (e.g. `items[0].items[2].entity`) and what."""

    path: str
    message: str


def validate(
    layout: Any, known_entities: AbstractSet[str]
) -> tuple[list[Issue], list[Issue]]:
    """Check a layout (decoded JSON) and return (errors, warnings).

    A layout with errors is one the handheld rejects (a `camera` item on an
    entity of another domain is one of them). Warnings are items the
    handheld skips (unknown `type`, unsupported control domain) and entities
    that are not in `known_entities`.
    """
    checker = _Checker(known_entities)
    checker.layout(layout)
    return checker.errors, checker.warnings


def _join(path: str, field: str) -> str:
    return f"{path}.{field}" if path else field


class _Checker:
    def __init__(self, known_entities: AbstractSet[str]) -> None:
        self.known_entities = known_entities
        self.errors: list[Issue] = []
        self.warnings: list[Issue] = []

    def error(self, path: str, message: str) -> None:
        self.errors.append(Issue(path=path, message=message))

    def warning(self, path: str, message: str) -> None:
        self.warnings.append(Issue(path=path, message=message))

    def layout(self, root: Any) -> None:
        if not isinstance(root, dict):
            self.error("layout", "must be a JSON object")
            return
        if "version" not in root:
            self.error("version", "is required")
        # `type(...) is int` keeps out 1.0 and True, which both equal 1.
        elif type(root["version"]) is not int or root["version"] != 1:
            self.error("version", "must be 1")
        self.label(root, "", "title")
        self.items(root, "", 1)

    def string(self, obj: dict[str, Any], path: str, field: str) -> str | None:
        """Optional string field; absent and null are both None."""
        value = obj.get(field)
        if value is None or isinstance(value, str):
            return value
        self.error(_join(path, field), "must be a string")
        return None

    def label(self, obj: dict[str, Any], path: str, field: str) -> str | None:
        """Optional `title` / `name`; lengths are in code points."""
        value = self.string(obj, path, field)
        if value is not None and not 1 <= len(value) <= MAX_LABEL_CHARS:
            self.error(
                _join(path, field),
                f"must be 1–{MAX_LABEL_CHARS} characters, has {len(value)}",
            )
        return value

    def icon(self, obj: dict[str, Any], path: str) -> None:
        value = self.string(obj, path, "icon")
        if value is not None and not (
            value.startswith(ICON_PREFIX) and len(value) > len(ICON_PREFIX)
        ):
            self.error(_join(path, "icon"), f"must be `{ICON_PREFIX}<name>`")

    def entity(self, obj: dict[str, Any], path: str) -> tuple[str, str] | None:
        """Required `entity`; returns the id and its domain when well-formed."""
        path = _join(path, "entity")
        if "entity" not in obj:
            self.error(path, "is required")
            return None
        value = obj["entity"]
        if not isinstance(value, str):
            self.error(path, "must be a string")
            return None
        match = _ENTITY_ID.fullmatch(value)
        if match is None:
            self.error(path, "must be `<domain>.<object_id>`")
            return None
        return value, match[1]

    def items(self, obj: dict[str, Any], path: str, depth: int) -> None:
        """Required `items` of the root (`path` empty) or of a folder.

        `depth` is the folder level a folder directly in this array would have.
        """
        path = _join(path, "items")
        if "items" not in obj:
            self.error(path, "is required")
            return
        entries = obj["items"]
        if not isinstance(entries, list):
            self.error(path, "must be an array")
            return
        if len(entries) > MAX_ITEMS:
            self.error(
                path, f"has {len(entries)} entries, at most {MAX_ITEMS} allowed"
            )
        for index, entry in enumerate(entries):
            self.item(entry, f"{path}[{index}]", depth)

    def item(self, obj: Any, path: str, depth: int) -> None:
        if not isinstance(obj, dict):
            self.error(path, "must be a JSON object")
            return
        if "type" not in obj:
            self.error(f"{path}.type", "is required")
            return
        kind = obj["type"]
        if not isinstance(kind, str):
            self.error(f"{path}.type", "must be a string")
            return
        if kind == "folder":
            if depth > MAX_FOLDER_DEPTH:
                # Reported once, at the folder that is too deep; what is
                # inside it is not looked at.
                self.error(
                    path, f"folders nest more than {MAX_FOLDER_DEPTH} levels deep"
                )
                return
            if obj.get("name") is None:
                self.error(f"{path}.name", "is required")
            else:
                self.label(obj, path, "name")
            self.icon(obj, path)
            self.items(obj, path, depth + 1)
        elif kind in ("control", "sensor", "camera"):
            entity = self.entity(obj, path)
            wrong_domain = (
                kind == "camera"
                and entity is not None
                and entity[1] != CAMERA_DOMAIN
            )
            if wrong_domain:
                self.error(
                    f"{path}.entity",
                    f"must be a `{CAMERA_DOMAIN}` entity, not `{entity[1]}`",
                )
            self.label(obj, path, "name")
            self.icon(obj, path)
            if entity is None or wrong_domain:
                return
            entity_id, domain = entity
            if kind == "control" and domain not in CONTROL_DOMAINS:
                self.warning(
                    path,
                    f"control domain `{domain}` is not supported;"
                    " the handheld skips this item",
                )
            elif entity_id not in self.known_entities:
                self.warning(f"{path}.entity", f"unknown entity `{entity_id}`")
        else:
            # The fields of an item of an unknown type are not checked.
            self.warning(
                f"{path}.type",
                f"unknown type `{kind}`; the handheld skips this item",
            )
