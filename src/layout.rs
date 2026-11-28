//! The layout document (the folder tree shown as tiles): model and validation.
//! The rules are listed in `layouts/README.md`; the files next to it are the
//! examples this validation and the Home Assistant integration must agree on.

use serde_json::{Map, Value};
use std::collections::HashSet;

const DEFAULT_TITLE: &str = "Home";
const MAX_LABEL_CHARS: usize = 40;
const MAX_ITEMS: usize = 200;
const MAX_FOLDER_DEPTH: usize = 8;
const ICON_PREFIX: &str = "mdi:";
/// Domains a control item can act on.
const CONTROL_DOMAINS: [&str; 10] = [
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
];
/// The only domain a camera item can show.
const CAMERA_DOMAIN: &str = "camera";

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub title: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Folder { name: String, icon: Option<String>, items: Vec<Item> },
    Control { entity: String, name: Option<String>, icon: Option<String> },
    Sensor { entity: String, name: Option<String>, icon: Option<String> },
    Camera { entity: String, name: Option<String>, icon: Option<String> },
}

impl Layout {
    /// The ids of every entity a control, sensor or camera in any folder
    /// refers to.
    pub fn entity_ids(&self) -> HashSet<String> {
        fn collect(items: &[Item], out: &mut HashSet<String>) {
            for item in items {
                match item {
                    Item::Folder { items, .. } => collect(items, out),
                    Item::Control { entity, .. }
                    | Item::Sensor { entity, .. }
                    | Item::Camera { entity, .. } => {
                        out.insert(entity.clone());
                    }
                }
            }
        }
        let mut out = HashSet::new();
        collect(&self.items, &mut out);
        out
    }
}

/// Parses and validates a layout document. The error is the first problem in
/// document order, as `<path>: <message>` (e.g. `items[0].items[2].entity: ...`).
///
/// Items with an unknown `type` and controls on an unsupported domain are not
/// errors: they are logged and left out of the result. A camera on an entity
/// of another domain is an error.
pub fn parse(json: &str) -> Result<Layout, String> {
    let root: Value =
        serde_json::from_str(json).map_err(|e| format!("layout: is not valid JSON ({e})"))?;
    let root = root.as_object().ok_or("layout: must be a JSON object")?;

    match root.get("version") {
        None => return Err("version: is required".into()),
        // `as_u64` is `None` for floats, so `1.0` is rejected too.
        Some(v) if v.as_u64() == Some(1) => {}
        Some(_) => return Err("version: must be 1".into()),
    }
    let title = label(root, "", "title")?.unwrap_or_else(|| DEFAULT_TITLE.into());
    let items = items(root, "", 1)?;
    Ok(Layout { title, items })
}

fn join(path: &str, field: &str) -> String {
    if path.is_empty() {
        field.to_string()
    } else {
        format!("{path}.{field}")
    }
}

/// Optional string field; absent and `null` are both `None`.
fn string(obj: &Map<String, Value>, path: &str, field: &str) -> Result<Option<String>, String> {
    match obj.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{}: must be a string", join(path, field))),
    }
}

/// Optional `title` / `name`.
fn label(obj: &Map<String, Value>, path: &str, field: &str) -> Result<Option<String>, String> {
    let value = string(obj, path, field)?;
    if let Some(s) = &value {
        let chars = s.chars().count();
        if chars == 0 || chars > MAX_LABEL_CHARS {
            return Err(format!(
                "{}: must be 1–{MAX_LABEL_CHARS} characters, has {chars}",
                join(path, field)
            ));
        }
    }
    Ok(value)
}

fn icon(obj: &Map<String, Value>, path: &str) -> Result<Option<String>, String> {
    let value = string(obj, path, "icon")?;
    if let Some(s) = &value {
        if s.strip_prefix(ICON_PREFIX).is_none_or(str::is_empty) {
            return Err(format!("{}: must be `{ICON_PREFIX}<name>`", join(path, "icon")));
        }
    }
    Ok(value)
}

/// Required `entity`; returns the id and its domain.
fn entity(obj: &Map<String, Value>, path: &str) -> Result<(String, String), String> {
    let path = join(path, "entity");
    let id = match obj.get("entity") {
        None => return Err(format!("{path}: is required")),
        Some(Value::String(s)) => s,
        Some(_) => return Err(format!("{path}: must be a string")),
    };
    let part_ok = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    match id.split_once('.') {
        Some((domain, object_id)) if part_ok(domain) && part_ok(object_id) => {
            Ok((id.clone(), domain.to_string()))
        }
        _ => Err(format!("{path}: must be `<domain>.<object_id>`")),
    }
}

/// Required `items` of the root (`path` empty) or of a folder. `depth` is the
/// folder level a folder directly in this array would have.
fn items(obj: &Map<String, Value>, path: &str, depth: usize) -> Result<Vec<Item>, String> {
    let path = join(path, "items");
    let list = match obj.get("items") {
        None => return Err(format!("{path}: is required")),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(format!("{path}: must be an array")),
    };
    if list.len() > MAX_ITEMS {
        return Err(format!("{path}: has {} entries, at most {MAX_ITEMS} allowed", list.len()));
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, value) in list.iter().enumerate() {
        if let Some(item) = item(value, &format!("{path}[{i}]"), depth)? {
            out.push(item);
        }
    }
    Ok(out)
}

/// `Ok(None)` is an item that is skipped (and logged) without making the
/// layout invalid.
fn item(value: &Value, path: &str, depth: usize) -> Result<Option<Item>, String> {
    let obj = value.as_object().ok_or_else(|| format!("{path}: must be a JSON object"))?;
    let kind = match obj.get("type") {
        None => return Err(format!("{path}.type: is required")),
        Some(Value::String(s)) => s.as_str(),
        Some(_) => return Err(format!("{path}.type: must be a string")),
    };
    match kind {
        "folder" => {
            if depth > MAX_FOLDER_DEPTH {
                return Err(format!(
                    "{path}: folders nest more than {MAX_FOLDER_DEPTH} levels deep"
                ));
            }
            let name = label(obj, path, "name")?
                .ok_or_else(|| format!("{path}.name: is required"))?;
            let icon = icon(obj, path)?;
            let items = items(obj, path, depth + 1)?;
            Ok(Some(Item::Folder { name, icon, items }))
        }
        "control" | "sensor" => {
            let (entity, domain) = entity(obj, path)?;
            let name = label(obj, path, "name")?;
            let icon = icon(obj, path)?;
            if kind == "sensor" {
                Ok(Some(Item::Sensor { entity, name, icon }))
            } else if CONTROL_DOMAINS.contains(&domain.as_str()) {
                Ok(Some(Item::Control { entity, name, icon }))
            } else {
                eprintln!("layout: skipping {path}: control domain `{domain}` is not supported");
                Ok(None)
            }
        }
        "camera" => {
            let (entity, domain) = entity(obj, path)?;
            if domain != CAMERA_DOMAIN {
                return Err(format!(
                    "{path}.entity: must be a `{CAMERA_DOMAIN}` entity, not `{domain}`"
                ));
            }
            let name = label(obj, path, "name")?;
            let icon = icon(obj, path)?;
            Ok(Some(Item::Camera { entity, name, icon }))
        }
        other => {
            eprintln!("layout: skipping {path}: unknown type `{other}`");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const VALID_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/layouts/valid");
    const INVALID_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/layouts/invalid");

    /// `(file name, content)` of every `.json` file in `dir`.
    fn fixtures(dir: &str) -> Vec<(String, String)> {
        let mut out: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .map(|path| {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                (name, fs::read_to_string(&path).unwrap())
            })
            .collect();
        out.sort();
        out
    }

    fn fixture(dir: &str, name: &str) -> String {
        fs::read_to_string(format!("{dir}/{name}")).unwrap()
    }

    fn control(entity: &str) -> Item {
        Item::Control { entity: entity.into(), name: None, icon: None }
    }

    /// A layout with `count` controls in the root.
    fn flat(count: usize) -> String {
        let items: Vec<_> = (0..count)
            .map(|i| format!(r#"{{"type": "control", "entity": "light.lamp_{i}"}}"#))
            .collect();
        format!(r#"{{"version": 1, "items": [{}]}}"#, items.join(","))
    }

    #[test]
    fn every_valid_fixture_parses() {
        let files = fixtures(VALID_DIR);
        assert!(files.len() >= 8, "only {} files in {VALID_DIR}", files.len());
        for (name, json) in files {
            if let Err(e) = parse(&json) {
                panic!("valid/{name} was rejected: {e}");
            }
        }
    }

    #[test]
    fn every_invalid_fixture_fails() {
        let files = fixtures(INVALID_DIR);
        assert!(files.len() >= 13, "only {} files in {INVALID_DIR}", files.len());
        for (name, json) in files {
            assert!(parse(&json).is_err(), "invalid/{name} was accepted");
        }
    }

    #[test]
    fn errors_carry_the_path_of_the_problem() {
        let cases = [
            ("not-json.json", "layout: "),
            ("version-2.json", "version: "),
            ("missing-version.json", "version: "),
            ("missing-items.json", "items: "),
            ("folder-without-name.json", "items[0].items[1].name: "),
            ("folder-without-items.json", "items[0].items: "),
            ("control-without-entity.json", "items[0].entity: "),
            ("bad-entity-id.json", "items[0].entity: "),
            ("name-too-long.json", "items[0].name: "),
            ("title-empty.json", "title: "),
            ("icon-without-mdi-prefix.json", "items[0].icon: "),
            ("too-many-items.json", "items: "),
            ("camera-wrong-domain.json", "items[0].entity: "),
            ("camera-without-entity.json", "items[0].entity: "),
        ];
        for (name, prefix) in cases {
            let err = parse(&fixture(INVALID_DIR, name)).unwrap_err();
            assert!(err.starts_with(prefix), "invalid/{name}: {err}");
        }
    }

    #[test]
    fn ninth_folder_level_is_the_reported_problem() {
        let err = parse(&fixture(INVALID_DIR, "nested-9-deep.json")).unwrap_err();
        let path = ["items[0]"; 9].join(".");
        assert_eq!(err, format!("{path}: folders nest more than 8 levels deep"));
    }

    #[test]
    fn example_layout_becomes_the_expected_tree() {
        let layout = parse(&fixture(VALID_DIR, "example.json")).unwrap();
        let expected = Layout {
            title: "Home".into(),
            items: vec![Item::Folder {
                name: "Ground floor".into(),
                icon: Some("mdi:home-floor-0".into()),
                items: vec![
                    Item::Folder {
                        name: "Kitchen".into(),
                        icon: None,
                        items: vec![
                            control("light.kitchen"),
                            Item::Control {
                                entity: "scene.cooking".into(),
                                name: Some("Cooking".into()),
                                icon: None,
                            },
                            Item::Sensor {
                                entity: "sensor.kitchen_co2".into(),
                                name: Some("CO2".into()),
                                icon: None,
                            },
                        ],
                    },
                    control("lock.front_door"),
                ],
            }],
        };
        assert_eq!(layout, expected);
    }

    #[test]
    fn entity_ids_cover_every_folder_once() {
        let layout = parse(&fixture(VALID_DIR, "example.json")).unwrap();
        let expected = ["light.kitchen", "scene.cooking", "sensor.kitchen_co2", "lock.front_door"];
        assert_eq!(layout.entity_ids(), expected.map(String::from).into());
        assert!(parse(&fixture(VALID_DIR, "empty-root.json")).unwrap().entity_ids().is_empty());
    }

    #[test]
    fn camera_items_are_kept_with_their_optional_fields() {
        let layout = parse(&fixture(VALID_DIR, "camera.json")).unwrap();
        let expected = vec![
            Item::Camera { entity: "camera.front_door".into(), name: None, icon: None },
            Item::Folder {
                name: "Garden".into(),
                icon: None,
                items: vec![Item::Camera {
                    entity: "camera.garden".into(),
                    name: Some("Garden gate".into()),
                    icon: Some("mdi:webcam".into()),
                }],
            },
        ];
        assert_eq!(layout.items, expected);
        // Their states are fetched like those of the other entity items.
        let ids = ["camera.front_door", "camera.garden"];
        assert_eq!(layout.entity_ids(), ids.map(String::from).into());
    }

    #[test]
    fn camera_on_another_domain_is_an_error_not_a_skip() {
        let err = parse(&fixture(INVALID_DIR, "camera-wrong-domain.json")).unwrap_err();
        assert_eq!(err, "items[0].entity: must be a `camera` entity, not `light`");

        // Inside a folder, and with the other fields checked as usual.
        let nested = |camera: &str| {
            format!(
                r#"{{"version": 1, "items": [
                    {{"type": "control", "entity": "light.x"}},
                    {{"type": "folder", "name": "Room", "items": [{camera}]}}
                ]}}"#
            )
        };
        let cases = [
            (r#"{"type": "camera", "entity": "sensor.front_door"}"#, "items[1].items[0].entity: "),
            (r#"{"type": "camera", "entity": "Camera.x"}"#, "items[1].items[0].entity: "),
            (r#"{"type": "camera", "entity": 5}"#, "items[1].items[0].entity: "),
            (r#"{"type": "camera", "entity": "camera.x", "name": ""}"#, "items[1].items[0].name: "),
            (r#"{"type": "camera", "entity": "camera.x", "icon": "cctv"}"#, "items[1].items[0].icon: "),
        ];
        for (camera, prefix) in cases {
            let err = parse(&nested(camera)).unwrap_err();
            assert!(err.starts_with(prefix), "{camera}: {err}");
        }
    }

    #[test]
    fn optional_fields_are_kept() {
        let layout = parse(&fixture(VALID_DIR, "optional-fields.json")).unwrap();
        assert_eq!(layout.title, "My house");
        let Item::Folder { icon, items, .. } = &layout.items[0] else {
            panic!("not a folder: {:?}", layout.items[0]);
        };
        assert_eq!(icon.as_deref(), Some("mdi:silverware-fork-knife"));
        assert_eq!(
            items[0],
            Item::Control {
                entity: "light.kitchen".into(),
                name: Some("Ceiling".into()),
                icon: Some("mdi:ceiling-light".into()),
            }
        );
    }

    #[test]
    fn null_optional_fields_count_as_absent() {
        let layout = parse(&fixture(VALID_DIR, "null-optional-fields.json")).unwrap();
        assert_eq!(layout.title, "Home");
        assert_eq!(layout.items, [control("light.kitchen")]);
    }

    #[test]
    fn unknown_type_is_dropped_and_sibling_survives() {
        let layout = parse(&fixture(VALID_DIR, "unknown-type.json")).unwrap();
        assert_eq!(layout.items, [control("light.kitchen")]);
    }

    #[test]
    fn unsupported_control_domain_is_dropped_and_sibling_survives() {
        let layout = parse(&fixture(VALID_DIR, "unsupported-control-domain.json")).unwrap();
        assert_eq!(
            layout.items,
            [Item::Sensor { entity: "sensor.x".into(), name: None, icon: None }]
        );
    }

    #[test]
    fn every_control_domain_is_accepted() {
        for domain in CONTROL_DOMAINS {
            let json = format!(
                r#"{{"version": 1, "items": [{{"type": "control", "entity": "{domain}.x"}}]}}"#
            );
            assert_eq!(parse(&json).unwrap().items.len(), 1, "{domain}");
        }
    }

    #[test]
    fn limits_are_inclusive() {
        assert_eq!(parse(&flat(200)).unwrap().items.len(), 200);
        assert!(parse(&flat(201)).is_err());

        let titled = |title: &str| format!(r#"{{"version": 1, "title": "{title}", "items": []}}"#);
        // Counted in characters, not bytes.
        assert!(parse(&titled(&"ř".repeat(40))).is_ok());
        assert!(parse(&titled(&"ř".repeat(41))).is_err());

        let levels = fixtures(VALID_DIR)
            .into_iter()
            .find(|(name, _)| name == "nested-8-deep.json")
            .unwrap()
            .1
            .matches(r#""folder""#)
            .count();
        assert_eq!(levels, 8);
    }

    #[test]
    fn malformed_values_are_rejected() {
        let cases = [
            (r#"[]"#, "layout: "),
            (r#"{"version": 1.0, "items": []}"#, "version: "),
            (r#"{"version": "1", "items": []}"#, "version: "),
            (r#"{"version": 1, "title": 5, "items": []}"#, "title: "),
            (r#"{"version": 1, "items": {}}"#, "items: "),
            (r#"{"version": 1, "items": ["x"]}"#, "items[0]: "),
            (r#"{"version": 1, "items": [{"entity": "light.x"}]}"#, "items[0].type: "),
            (r#"{"version": 1, "items": [{"type": 1}]}"#, "items[0].type: "),
            (r#"{"version": 1, "items": [{"type": "sensor", "entity": "Sensor.x"}]}"#, "items[0].entity: "),
            (r#"{"version": 1, "items": [{"type": "sensor", "entity": "sensor.a.b"}]}"#, "items[0].entity: "),
            (r#"{"version": 1, "items": [{"type": "sensor", "entity": "sensor."}]}"#, "items[0].entity: "),
            (r#"{"version": 1, "items": [{"type": "control", "entity": "sensor.x", "name": ""}]}"#, "items[0].name: "),
            (r#"{"version": 1, "items": [{"type": "sensor", "entity": "sensor.x", "icon": "mdi:"}]}"#, "items[0].icon: "),
        ];
        for (json, prefix) in cases {
            let err = parse(json).unwrap_err();
            assert!(err.starts_with(prefix), "{json}: {err}");
        }
    }
}
