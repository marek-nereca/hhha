"""The validator against the shared example layouts (BR-07) and its details."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest

from custom_components.hhha.validation import CONTROL_DOMAINS, validate

LAYOUTS = Path(__file__).parents[2] / "layouts"
VALID = sorted((LAYOUTS / "valid").glob("*.json"))
# Not JSON at all, so it never reaches the validator.
INVALID = sorted(
    path for path in (LAYOUTS / "invalid").glob("*.json") if path.name != "not-json.json"
)
NINTH_FOLDER = ".".join(["items[0]"] * 9)


def load(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def fixture(name: str) -> Any:
    return load(LAYOUTS / name)


def flat(count: int) -> dict[str, Any]:
    """A layout with `count` controls in the root."""
    return {
        "version": 1,
        "items": [
            {"type": "control", "entity": f"light.lamp_{i}"} for i in range(count)
        ],
    }


def entities(layout: Any) -> set[str]:
    """Every string `entity` in the layout."""
    if isinstance(layout, dict):
        own = {layout["entity"]} if isinstance(layout.get("entity"), str) else set()
        return own.union(*(entities(value) for value in layout.values()))
    if isinstance(layout, list):
        return set().union(*(entities(value) for value in layout))
    return set()


def test_fixture_directories_are_found() -> None:
    assert len(VALID) >= 8
    assert len(INVALID) >= 12


@pytest.mark.parametrize("path", VALID, ids=lambda path: path.name)
def test_every_valid_fixture_has_no_errors(path: Path) -> None:
    errors, _ = validate(load(path), set())
    assert errors == []


@pytest.mark.parametrize("path", INVALID, ids=lambda path: path.name)
def test_every_invalid_fixture_has_an_error(path: Path) -> None:
    layout = load(path)
    errors, _ = validate(layout, entities(layout))
    assert errors
    for error in errors:
        assert set(error) == {"path", "message"}
        assert error["path"] and error["message"]


@pytest.mark.parametrize(
    ("name", "path"),
    [
        ("version-2.json", "version"),
        ("missing-version.json", "version"),
        ("missing-items.json", "items"),
        ("folder-without-name.json", "items[0].items[1].name"),
        ("folder-without-items.json", "items[0].items"),
        ("control-without-entity.json", "items[0].entity"),
        ("bad-entity-id.json", "items[0].entity"),
        ("name-too-long.json", "items[0].name"),
        ("title-empty.json", "title"),
        ("icon-without-mdi-prefix.json", "items[0].icon"),
        ("nested-9-deep.json", NINTH_FOLDER),
        ("too-many-items.json", "items"),
        ("camera-wrong-domain.json", "items[0].entity"),
        ("camera-without-entity.json", "items[0].entity"),
    ],
)
def test_invalid_fixture_has_exactly_the_documented_error(name: str, path: str) -> None:
    errors, _ = validate(fixture(f"invalid/{name}"), set())
    assert [error["path"] for error in errors] == [path]


def test_messages_name_the_broken_rule() -> None:
    def only(name: str) -> dict[str, str]:
        (error,) = validate(fixture(f"invalid/{name}"), set())[0]
        return error

    assert only("version-2.json") == {"path": "version", "message": "must be 1"}
    assert only("folder-without-name.json") == {
        "path": "items[0].items[1].name",
        "message": "is required",
    }
    assert only("nested-9-deep.json") == {
        "path": NINTH_FOLDER,
        "message": "folders nest more than 8 levels deep",
    }


def test_every_error_is_reported() -> None:
    layout = {
        "version": 2,
        "title": "",
        "items": [
            {"type": "folder", "items": [{"type": "sensor", "entity": "Sensor.x"}]},
            {"type": "control", "entity": "light.x", "name": "n" * 41, "icon": "x"},
            {"type": "folder", "name": "No items"},
            "x",
        ],
    }
    errors, _ = validate(layout, {"light.x"})
    assert [error["path"] for error in errors] == [
        "version",
        "title",
        "items[0].name",
        "items[0].items[0].entity",
        "items[1].name",
        "items[1].icon",
        "items[2].items",
        "items[3]",
    ]


def test_unknown_entity_is_exactly_one_warning() -> None:
    layout = fixture("valid/example.json")
    known = entities(layout)
    assert validate(layout, known) == ([], [])

    errors, warnings = validate(layout, known - {"sensor.kitchen_co2"})
    assert errors == []
    assert warnings == [
        {
            "path": "items[0].items[0].items[2].entity",
            "message": "unknown entity `sensor.kitchen_co2`",
        }
    ]


def test_unknown_type_is_a_warning_and_its_fields_are_not_checked() -> None:
    errors, warnings = validate(fixture("valid/unknown-type.json"), {"light.kitchen"})
    assert errors == []
    assert [warning["path"] for warning in warnings] == ["items[0].type"]
    assert "gauge" in warnings[0]["message"]

    layout = {"version": 1, "items": [{"type": "gauge", "entity": 5, "name": ""}]}
    assert validate(layout, set())[0] == []


def test_camera_fixture_is_accepted_without_warnings() -> None:
    layout = fixture("valid/camera.json")
    known = entities(layout)
    assert known == {"camera.front_door", "camera.garden"}
    assert validate(layout, known) == ([], [])


def test_camera_on_another_domain_is_an_error_at_its_entity() -> None:
    # Known to Home Assistant or not: the domain alone makes it an error.
    for known in (set(), {"light.kitchen"}):
        errors, warnings = validate(fixture("invalid/camera-wrong-domain.json"), known)
        assert errors == [
            {
                "path": "items[0].entity",
                "message": "must be a `camera` entity, not `light`",
            }
        ]
        assert warnings == []


def test_camera_without_entity_is_an_error() -> None:
    errors, _ = validate(fixture("invalid/camera-without-entity.json"), set())
    assert errors == [{"path": "items[0].entity", "message": "is required"}]


def test_unknown_camera_entity_is_a_warning() -> None:
    layout = fixture("valid/camera.json")
    errors, warnings = validate(layout, {"camera.front_door"})
    assert errors == []
    assert warnings == [
        {
            "path": "items[1].items[0].entity",
            "message": "unknown entity `camera.garden`",
        }
    ]


def test_camera_has_its_other_fields_checked() -> None:
    layout = {
        "version": 1,
        "items": [
            {"type": "camera", "entity": "light.x", "name": "", "icon": "x"},
            {"type": "camera", "entity": "Camera.x"},
            {"type": "camera", "entity": "camera.x", "name": "n" * 41},
        ],
    }
    errors, warnings = validate(layout, {"light.x", "camera.x"})
    assert [error["path"] for error in errors] == [
        "items[0].entity",
        "items[0].name",
        "items[0].icon",
        "items[1].entity",
        "items[2].name",
    ]
    assert warnings == []


def test_unsupported_control_domain_is_a_warning() -> None:
    errors, warnings = validate(
        fixture("valid/unsupported-control-domain.json"), {"sensor.x"}
    )
    assert errors == []
    assert [warning["path"] for warning in warnings] == ["items[0]"]
    assert "sensor" in warnings[0]["message"]


def test_unsupported_control_still_has_its_fields_checked() -> None:
    layout = {
        "version": 1,
        "items": [{"type": "control", "entity": "sensor.x", "name": ""}],
    }
    errors, _ = validate(layout, {"sensor.x"})
    assert [error["path"] for error in errors] == ["items[0].name"]


@pytest.mark.parametrize("domain", sorted(CONTROL_DOMAINS))
def test_every_control_domain_is_accepted(domain: str) -> None:
    entity = f"{domain}.x"
    layout = {"version": 1, "items": [{"type": "control", "entity": entity}]}
    assert validate(layout, {entity}) == ([], [])


def test_control_domains_are_those_of_the_handheld() -> None:
    assert CONTROL_DOMAINS == {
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


def test_limits_are_inclusive() -> None:
    assert validate(flat(200), set())[0] == []
    assert validate(flat(201), set())[0]

    # Counted in characters, not bytes.
    assert validate({"version": 1, "title": "ř" * 40, "items": []}, set())[0] == []
    assert validate({"version": 1, "title": "ř" * 41, "items": []}, set())[0]

    assert validate(fixture("valid/nested-8-deep.json"), set())[0] == []


def test_null_optional_fields_count_as_absent() -> None:
    layout = fixture("valid/null-optional-fields.json")
    assert validate(layout, {"light.kitchen"}) == ([], [])


# The malformed documents `src/layout.rs` is tested with, and a few more.
@pytest.mark.parametrize(
    ("text", "path"),
    [
        ('[]', "layout"),
        ('"x"', "layout"),
        ('null', "layout"),
        ('{"version": 1.0, "items": []}', "version"),
        ('{"version": "1", "items": []}', "version"),
        ('{"version": true, "items": []}', "version"),
        ('{"version": null, "items": []}', "version"),
        ('{"version": 1, "title": 5, "items": []}', "title"),
        ('{"version": 1, "items": {}}', "items"),
        ('{"version": 1, "items": null}', "items"),
        ('{"version": 1, "items": ["x"]}', "items[0]"),
        ('{"version": 1, "items": [{"entity": "light.x"}]}', "items[0].type"),
        ('{"version": 1, "items": [{"type": 1}]}', "items[0].type"),
        ('{"version": 1, "items": [{"type": null}]}', "items[0].type"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": "Sensor.x"}]}', "items[0].entity"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": "sensor.a.b"}]}', "items[0].entity"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": "sensor."}]}', "items[0].entity"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": ".x"}]}', "items[0].entity"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": "sensor"}]}', "items[0].entity"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": "sensor.x\\n"}]}', "items[0].entity"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": "sensor.ř"}]}', "items[0].entity"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": null}]}', "items[0].entity"),
        ('{"version": 1, "items": [{"type": "control", "entity": "sensor.x", "name": ""}]}', "items[0].name"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": "sensor.x", "icon": "mdi:"}]}', "items[0].icon"),
        ('{"version": 1, "items": [{"type": "sensor", "entity": "sensor.x", "icon": 1}]}', "items[0].icon"),
        ('{"version": 1, "items": [{"type": "folder", "name": null, "items": []}]}', "items[0].name"),
        ('{"version": 1, "items": [{"type": "folder", "name": 5, "items": []}]}', "items[0].name"),
        ('{"version": 1, "items": [{"type": "folder", "name": "A", "items": {}}]}', "items[0].items"),
    ],
)
def test_malformed_values_are_rejected(text: str, path: str) -> None:
    errors, _ = validate(json.loads(text), {"sensor.x", "light.x"})
    assert [error["path"] for error in errors] == [path]


def test_unknown_keys_are_ignored() -> None:
    layout = {
        "version": 1,
        "comment": "x",
        "items": [{"type": "sensor", "entity": "sensor.x", "extra": [1]}],
    }
    assert validate(layout, {"sensor.x"}) == ([], [])
