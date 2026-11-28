//! Home Assistant REST client, run on a worker thread so the UI never blocks.

use crate::{
    cache,
    config::Config,
    layout::{self, Layout},
};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// Give Home Assistant a moment to apply a service call before re-reading states.
const SETTLE_DELAY: Duration = Duration::from_millis(300);
/// After a service call the states are fetched this often, for this long: some
/// entities (a Hue room group, a cover) report their new state a few seconds late.
const FAST_POLL_INTERVAL: Duration = Duration::from_secs(1);
const FAST_POLL_WINDOW: Duration = Duration::from_secs(5);
/// Overall limit for one layout download; it is not retried automatically.
const LAYOUT_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Entity {
    pub id: String,
    pub name: String,
    pub state: String,
    /// The `icon` attribute, e.g. `mdi:sofa`, when the entity has one.
    pub icon: Option<String>,
    /// The `unit_of_measurement` attribute, e.g. `°C`, when the entity has one.
    pub unit: Option<String>,
}

/// The entities by id, for views that look states up instead of listing them.
pub fn by_id(entities: &[Entity]) -> HashMap<&str, &Entity> {
    entities.iter().map(|e| (e.id.as_str(), e)).collect()
}

pub enum Cmd {
    /// Re-read the states.
    Refresh,
    /// Download the layout again, then re-read the states.
    Reload,
    /// Call the service `domain`.`service` on the entity with this id (see
    /// `action::for_entity`), then re-read the states.
    Activate { entity: String, domain: &'static str, service: &'static str },
}

pub enum Update {
    /// With a layout in use: the entities it refers to, whatever their
    /// domain. Otherwise: the entities of the configured domains, in display
    /// order.
    States(Vec<Entity>),
    Error(String),
    /// Result of a layout download; only sent when `layout_url` is set.
    /// `layout` is the downloaded layout, or the cached one (if any) with a
    /// `notice` saying why the download was not used.
    Layout { layout: Option<Layout>, notice: Option<String> },
}

#[derive(Deserialize)]
struct RawState {
    entity_id: String,
    state: String,
    #[serde(default)]
    attributes: RawAttributes,
}

#[derive(Deserialize, Default)]
struct RawAttributes {
    friendly_name: Option<String>,
    icon: Option<String>,
    unit_of_measurement: Option<String>,
}

struct Client {
    agent: ureq::Agent,
    base: String,
    auth: String,
    domains: Vec<String>,
    /// `None` when `layout_url` is not set; `Err` is why it cannot be used.
    layout_url: Option<Result<String, String>>,
    /// Where the layout cache is kept.
    cache_dir: PathBuf,
}

fn domain_of(entity_id: &str) -> &str {
    entity_id.split('.').next().unwrap_or("")
}

fn describe(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(401, _) => "Unauthorized - check the token in config.json".into(),
        ureq::Error::Status(code, _) => format!("Home Assistant returned HTTP {code}"),
        ureq::Error::Transport(t) => format!("Cannot reach Home Assistant: {t}"),
    }
}

/// Picks the entities to report from everything Home Assistant returned:
/// those in `wanted` (the ones a layout refers to) when given, otherwise those
/// of `domains`, ordered by domain as listed and then by name.
fn select(raw: Vec<RawState>, domains: &[String], wanted: Option<&HashSet<String>>) -> Vec<Entity> {
    let entity = |s: RawState| {
        let name = s.attributes.friendly_name.unwrap_or_else(|| s.entity_id.clone());
        Entity {
            id: s.entity_id,
            name,
            state: s.state,
            icon: s.attributes.icon,
            unit: s.attributes.unit_of_measurement,
        }
    };
    if let Some(wanted) = wanted {
        return raw.into_iter().filter(|s| wanted.contains(&s.entity_id)).map(entity).collect();
    }
    let rank = |id: &str| domains.iter().position(|d| d == domain_of(id));
    let mut entities: Vec<(usize, Entity)> =
        raw.into_iter().filter_map(|s| Some((rank(&s.entity_id)?, entity(s)))).collect();
    entities.sort_by(|(ra, a), (rb, b)| {
        ra.cmp(rb).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entities.into_iter().map(|(_, e)| e).collect()
}

/// Scheme, host and port of an `http(s)://` URL, with the scheme's default
/// port filled in. `None` for anything else.
fn origin(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    // A backslash ends the authority too, as HTTP clients treat it like `/`.
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = if host_port.starts_with('[') {
        // IPv6 literal: the colons inside the brackets are not the port.
        let (host, after) = host_port.split_at(host_port.find(']')? + 1);
        match after {
            "" => (host, None),
            _ => (host, Some(after.strip_prefix(':')?)),
        }
    } else {
        match host_port.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        }
    };
    let port = match port {
        None | Some("") => default_port,
        Some(p) => p.parse().ok()?,
    };
    (!host.is_empty()).then(|| (scheme, host.to_ascii_lowercase(), port))
}

/// True when both URLs have the same scheme, host and port. URLs that cannot
/// be read are never the same origin as anything.
fn same_origin(a: &str, b: &str) -> bool {
    matches!((origin(a), origin(b)), (Some(a), Some(b)) if a == b)
}

/// `None` when `layout_url` is not set; `Err` when it is set to something
/// that is neither an `http(s)://` URL nor a path starting with `/`.
fn layout_source(cfg: &Config) -> Option<Result<String, String>> {
    cfg.layout_url.as_ref()?;
    Some(
        cfg.resolve_layout_url()
            .ok_or_else(|| "layout_url must be an http(s) URL or start with /".to_string()),
    )
}

/// Decides what one layout download leads to: the layout to show and the
/// footer notice (ERR-01 / ERR-02). `fetched` is the downloaded text or the
/// reason the download failed. The cache is written here and nowhere else,
/// only with text that `layout::parse` accepted (BR-04).
fn load_layout(fetched: Result<String, String>, cache_dir: &Path) -> (Option<Layout>, Option<String>) {
    let cached = || cache::read(cache_dir).and_then(|text| layout::parse(&text).ok());
    let text = match fetched {
        Ok(text) => text,
        Err(reason) => {
            eprintln!("layout: download failed: {reason}");
            return match cached() {
                Some(layout) => {
                    (Some(layout), Some("Layout not updated — using saved copy".into()))
                }
                None => (None, Some(format!("Cannot load layout: {reason}"))),
            };
        }
    };
    match layout::parse(&text) {
        Ok(layout) => {
            // A cache that cannot be written only matters on a later start.
            if let Err(e) = cache::write(cache_dir, &text) {
                eprintln!("layout: cannot save the cache in {}: {e}", cache_dir.display());
            }
            (Some(layout), None)
        }
        Err(problem) => {
            eprintln!("layout: downloaded layout is invalid: {problem}");
            (cached(), Some(format!("Layout is invalid: {problem}")))
        }
    }
}

impl Client {
    /// Downloads the layout text from `url`. The token is only sent to the
    /// origin of Home Assistant itself.
    fn fetch_layout(&self, url: &str) -> Result<String, String> {
        let mut request = self.agent.get(url).timeout(LAYOUT_TIMEOUT);
        if same_origin(url, &self.base) {
            request = request.set("Authorization", &self.auth);
        }
        request
            .call()
            .map_err(|err| match err {
                ureq::Error::Status(code, _) => format!("layout host returned HTTP {code}"),
                ureq::Error::Transport(t) => {
                    eprintln!("layout: {t}");
                    format!("cannot reach the layout host ({})", t.kind())
                }
            })?
            .into_string()
            .map_err(|e| format!("cannot read the layout ({e})"))
    }

    /// One layout download and what follows from it (layout and notice, see
    /// `load_layout`); `None` when `layout_url` is not set.
    fn layout_update(&self) -> Option<(Option<Layout>, Option<String>)> {
        let fetched = match self.layout_url.as_ref()? {
            Ok(url) => self.fetch_layout(url),
            Err(reason) => Err(reason.clone()),
        };
        Some(load_layout(fetched, &self.cache_dir))
    }

    /// The current states; see `select` for which ones.
    fn states(&self, wanted: Option<&HashSet<String>>) -> Result<Vec<Entity>, String> {
        let raw: Vec<RawState> = self
            .agent
            .get(&format!("{}/api/states", self.base))
            .set("Authorization", &self.auth)
            .call()
            .map_err(describe)?
            .into_json()
            .map_err(|e| format!("Bad response from Home Assistant: {e}"))?;
        Ok(select(raw, &self.domains, wanted))
    }

    fn activate(&self, entity_id: &str, domain: &str, service: &str) -> Result<(), String> {
        self.agent
            .post(&format!("{}/api/services/{domain}/{service}", self.base))
            .set("Authorization", &self.auth)
            .send_json(ureq::json!({ "entity_id": entity_id }))
            .map_err(describe)?;
        Ok(())
    }
}

/// Starts the worker. It loads the layout (when `layout_url` is set) and
/// fetches states immediately, then fetches states on every command and every
/// `POLL_INTERVAL`, and exits when either channel end is dropped. The layout
/// cache is kept in `cache_dir`.
pub fn spawn(cfg: Config, cache_dir: PathBuf) -> (Sender<Cmd>, Receiver<Update>) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (update_tx, update_rx) = mpsc::channel();

    thread::spawn(move || {
        let client = Client {
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(5))
                .timeout(Duration::from_secs(10))
                .build(),
            base: cfg.url.trim_end_matches('/').to_owned(),
            auth: format!("Bearer {}", cfg.token),
            layout_url: layout_source(&cfg),
            domains: cfg.domains,
            cache_dir,
        };

        // The entities of the layout in use; `None` while there is no layout.
        let mut wanted: Option<HashSet<String>> = None;
        let mut cmd = Cmd::Reload;
        // Until then states are fetched every `FAST_POLL_INTERVAL`.
        let mut fast_until = Instant::now();
        loop {
            // The layout goes first, so tiles can be shown before the states arrive.
            if let Cmd::Reload = cmd {
                if let Some((layout, notice)) = client.layout_update() {
                    wanted = layout.as_ref().map(Layout::entity_ids);
                    if update_tx.send(Update::Layout { layout, notice }).is_err() {
                        break;
                    }
                }
            }
            let result = match &cmd {
                Cmd::Refresh | Cmd::Reload => client.states(wanted.as_ref()),
                Cmd::Activate { entity, domain, service } => client.activate(entity, domain, service).and_then(|()| {
                    thread::sleep(SETTLE_DELAY);
                    client.states(wanted.as_ref())
                }),
            };
            let update = result.map_or_else(Update::Error, Update::States);
            if update_tx.send(update).is_err() {
                break;
            }
            if let Cmd::Activate { .. } = cmd {
                fast_until = Instant::now() + FAST_POLL_WINDOW;
            }
            let interval = if Instant::now() < fast_until { FAST_POLL_INTERVAL } else { POLL_INTERVAL };
            cmd = match cmd_rx.recv_timeout(interval) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => Cmd::Refresh,
                Err(RecvTimeoutError::Disconnected) => break,
            };
        }
    });

    (cmd_tx, update_rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::tests::TempDir;
    use std::{
        fs,
        net::{TcpListener, TcpStream},
        process::{Child, Command},
        time::Instant,
    };

    const REPO: &str = env!("CARGO_MANIFEST_DIR");
    const EXAMPLE: &str = "layouts/valid/example.json";
    const VERSION_2: &str = "layouts/invalid/version-2.json";

    fn repo_file(path: &str) -> String {
        fs::read_to_string(format!("{REPO}/{path}")).unwrap()
    }

    fn config(url: &str, layout_url: Option<&str>) -> Config {
        let mut json = serde_json::json!({"url": url, "token": "x"});
        if let Some(value) = layout_url {
            json["layout_url"] = value.into();
        }
        serde_json::from_value(json).unwrap()
    }

    /// A port on 127.0.0.1 that nothing listens on.
    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    fn expect_layout(update: Update) -> (Option<Layout>, Option<String>) {
        match update {
            Update::Layout { layout, notice } => (layout, notice),
            Update::States(_) => panic!("states instead of a layout"),
            Update::Error(e) => panic!("{e}"),
        }
    }

    /// An own instance of `tools/mock_ha.py`, stopped on drop.
    struct Mock {
        child: Child,
        url: String,
    }

    impl Mock {
        fn start(args: &[&str]) -> Mock {
            let port = free_port();
            let child = Command::new("python3")
                .arg(format!("{REPO}/tools/mock_ha.py"))
                .arg(port.to_string())
                .args(args)
                .spawn()
                .expect("cannot start python3");
            let mock = Mock { child, url: format!("http://127.0.0.1:{port}") };
            let deadline = Instant::now() + Duration::from_secs(10);
            while TcpStream::connect(("127.0.0.1", port)).is_err() {
                assert!(Instant::now() < deadline, "mock_ha.py did not start");
                thread::sleep(Duration::from_millis(50));
            }
            mock
        }

        /// Serving the repo file `layout` at `/api/hhha/layout`.
        fn with_layout(layout: &str) -> Mock {
            Mock::start(&["--layout", &format!("{REPO}/{layout}")])
        }
    }

    impl Drop for Mock {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn raw(states: &[(&str, &str, Option<&str>)]) -> Vec<RawState> {
        let json: Vec<_> = states
            .iter()
            .map(|(id, state, name)| {
                serde_json::json!({
                    "entity_id": id,
                    "state": state,
                    "attributes": {"friendly_name": name},
                })
            })
            .collect();
        serde_json::from_value(json.into()).unwrap()
    }

    fn ids(entities: &[Entity]) -> Vec<&str> {
        entities.iter().map(|e| e.id.as_str()).collect()
    }

    const REPORTED: [(&str, &str, Option<&str>); 4] = [
        ("sensor.kitchen_co2", "612", Some("CO2")),
        ("switch.pump", "on", Some("Pump")),
        ("light.kitchen", "off", Some("kitchen")),
        ("light.attic", "on", None),
    ];

    #[test]
    fn without_a_layout_states_follow_the_configured_domains() {
        let domains = ["switch", "light"].map(String::from);
        let entities = select(raw(&REPORTED), &domains, None);
        // Domain order as configured, then by name; the sensor is not listed.
        assert_eq!(ids(&entities), ["switch.pump", "light.kitchen", "light.attic"]);
        assert_eq!(entities[2].name, "light.attic");
        assert_eq!(entities[0].state, "on");
    }

    #[test]
    fn with_a_layout_states_are_those_it_refers_to_in_any_domain() {
        let domains = ["switch".to_string()];
        let wanted = ["sensor.kitchen_co2", "light.attic", "lock.not_reported"].map(String::from).into();
        let entities = select(raw(&REPORTED), &domains, Some(&wanted));
        assert_eq!(ids(&entities), ["sensor.kitchen_co2", "light.attic"]);

        let states = by_id(&entities);
        assert_eq!(states["sensor.kitchen_co2"].state, "612");
        assert_eq!(states["sensor.kitchen_co2"].name, "CO2");
        assert!(!states.contains_key("switch.pump"));
        assert!(!states.contains_key("lock.not_reported"));
    }

    #[test]
    fn icon_attribute_is_reported_when_present() {
        let raw: Vec<RawState> = serde_json::from_str(
            r#"[{"entity_id": "light.sofa", "state": "on", "attributes": {"icon": "mdi:sofa"}},
                {"entity_id": "light.attic", "state": "off", "attributes": {"friendly_name": "Attic"}},
                {"entity_id": "light.bare", "state": "off"}]"#,
        )
        .unwrap();
        let entities = select(raw, &["light".to_string()], None);
        let icons: Vec<_> = entities.iter().map(|e| (e.id.as_str(), e.icon.as_deref())).collect();
        assert_eq!(icons, [("light.attic", None), ("light.bare", None), ("light.sofa", Some("mdi:sofa"))]);
    }

    #[test]
    fn same_origin_compares_scheme_host_and_port() {
        let same = [
            ("http://ha.local:8123", "http://ha.local:8123/api/hhha/layout"),
            ("http://ha.local:8123/", "http://HA.local:8123/x?y=1#z"),
            ("http://ha.local", "http://ha.local:80/layout.json"),
            ("https://ha.local", "https://ha.local:443/layout.json"),
            ("HTTPS://ha.local:8443", "https://user:pw@ha.local:8443/"),
            ("http://[::1]:8123", "http://[::1]:8123/layout"),
            ("http://[::1]", "http://[::1]:80/layout"),
        ];
        for (a, b) in same {
            assert!(same_origin(a, b), "{a} vs {b}");
            assert!(same_origin(b, a), "{b} vs {a}");
        }
    }

    #[test]
    fn same_origin_rejects_other_origins() {
        let different = [
            // host
            ("http://ha.local:8123", "http://files.example:8123/layout.json"),
            ("http://ha.local:8123", "http://ha.local.evil.example:8123/"),
            ("http://ha.local:8123", "http://ha.local:8123@evil.example/"),
            ("http://ha.local:8123", "http://evil.example\\@ha.local:8123/"),
            ("http://[::1]:8123", "http://[::2]:8123/"),
            // port
            ("http://ha.local:8123", "http://ha.local:8124/layout.json"),
            ("http://ha.local:8123", "http://ha.local/layout.json"),
            ("https://ha.local", "https://ha.local:80/"),
            // scheme
            ("http://ha.local", "https://ha.local/layout.json"),
            ("http://ha.local:8123", "https://ha.local:8123/layout.json"),
            ("http://ha.local:443", "https://ha.local/"),
            // not readable
            ("http://ha.local:8123", "ftp://ha.local:8123/"),
            ("http://ha.local:8123", "/api/hhha/layout"),
            ("http://ha.local:x", "http://ha.local:x"),
            ("http://", "http://"),
        ];
        for (a, b) in different {
            assert!(!same_origin(a, b), "{a} vs {b}");
            assert!(!same_origin(b, a), "{b} vs {a}");
        }
    }

    #[test]
    fn layout_source_tells_unset_from_unusable() {
        let url = "http://ha.local:8123/";
        assert_eq!(layout_source(&config(url, None)), None);
        assert_eq!(
            layout_source(&config(url, Some("/api/hhha/layout"))),
            Some(Ok("http://ha.local:8123/api/hhha/layout".into()))
        );
        assert_eq!(
            layout_source(&config(url, Some("api/hhha/layout"))),
            Some(Err("layout_url must be an http(s) URL or start with /".into()))
        );
    }

    #[test]
    fn valid_download_is_cached_exactly_and_has_no_notice() {
        let dir = TempDir::new("load-valid");
        let text = repo_file(EXAMPLE);
        let (layout, notice) = load_layout(Ok(text.clone()), &dir.0);
        assert_eq!(layout, Some(layout::parse(&text).unwrap()));
        assert_eq!(notice, None);
        assert_eq!(cache::read(&dir.0), Some(text));
    }

    #[test]
    fn valid_download_replaces_the_cache() {
        let dir = TempDir::new("load-replace");
        cache::write(&dir.0, &repo_file("layouts/valid/empty-root.json")).unwrap();
        let text = repo_file(EXAMPLE);
        load_layout(Ok(text.clone()), &dir.0);
        assert_eq!(cache::read(&dir.0), Some(text));
    }

    #[test]
    fn invalid_download_never_writes_the_cache() {
        let dir = TempDir::new("load-invalid-no-cache");
        for name in ["version-2.json", "not-json.json", "folder-without-name.json"] {
            let text = repo_file(&format!("layouts/invalid/{name}"));
            let problem = layout::parse(&text).unwrap_err();
            let (layout, notice) = load_layout(Ok(text), &dir.0);
            assert_eq!(layout, None, "{name}");
            assert_eq!(notice, Some(format!("Layout is invalid: {problem}")), "{name}");
            assert_eq!(cache::read(&dir.0), None, "{name}");
        }
    }

    #[test]
    fn invalid_download_keeps_and_uses_the_cache() {
        let dir = TempDir::new("load-invalid-cache");
        let cached = repo_file(EXAMPLE);
        cache::write(&dir.0, &cached).unwrap();
        let (layout, notice) = load_layout(Ok(repo_file(VERSION_2)), &dir.0);
        assert_eq!(layout, Some(layout::parse(&cached).unwrap()));
        assert_eq!(notice.as_deref(), Some("Layout is invalid: version: must be 1"));
        assert_eq!(cache::read(&dir.0), Some(cached));
    }

    #[test]
    fn failed_download_uses_the_cache() {
        let dir = TempDir::new("load-failed-cache");
        let cached = repo_file(EXAMPLE);
        cache::write(&dir.0, &cached).unwrap();
        let (layout, notice) = load_layout(Err("layout host returned HTTP 404".into()), &dir.0);
        assert_eq!(layout, Some(layout::parse(&cached).unwrap()));
        assert_eq!(notice.as_deref(), Some("Layout not updated — using saved copy"));
        assert_eq!(cache::read(&dir.0), Some(cached));
    }

    #[test]
    fn failed_download_without_cache_gives_the_reason() {
        let dir = TempDir::new("load-failed-no-cache");
        let (layout, notice) = load_layout(Err("layout host returned HTTP 404".into()), &dir.0);
        assert_eq!(layout, None);
        assert_eq!(notice.as_deref(), Some("Cannot load layout: layout host returned HTTP 404"));
        assert_eq!(cache::read(&dir.0), None);
    }

    #[test]
    fn failed_download_does_not_use_a_broken_cache() {
        let dir = TempDir::new("load-failed-broken-cache");
        let broken = repo_file(VERSION_2);
        cache::write(&dir.0, &broken).unwrap();
        let (layout, notice) = load_layout(Err("timeout".into()), &dir.0);
        assert_eq!(layout, None);
        assert_eq!(notice.as_deref(), Some("Cannot load layout: timeout"));
        assert_eq!(cache::read(&dir.0), Some(broken));
    }

    /// Nothing listens on the port, so this needs no server.
    #[test]
    fn unreachable_host_with_cache_yields_cached_layout_within_6_s() {
        let dir = TempDir::new("worker-host-down");
        let cached = repo_file(EXAMPLE);
        cache::write(&dir.0, &cached).unwrap();
        let url = format!("http://127.0.0.1:{}", free_port());

        let started = Instant::now();
        let (_tx, rx) = spawn(config(&url, Some("/api/hhha/layout")), dir.0.clone());
        let (layout, notice) = expect_layout(rx.recv().unwrap());
        assert!(started.elapsed() < Duration::from_secs(6));
        assert_eq!(layout, Some(layout::parse(&cached).unwrap()));
        assert_eq!(notice.as_deref(), Some("Layout not updated — using saved copy"));
        assert_eq!(cache::read(&dir.0), Some(cached));
        // The states are still fetched after the layout.
        assert!(matches!(rx.recv().unwrap(), Update::Error(_)));
    }

    #[test]
    fn unreachable_host_without_cache_yields_the_reason() {
        let dir = TempDir::new("worker-host-down-no-cache");
        let url = format!("http://127.0.0.1:{}", free_port());
        let (_tx, rx) = spawn(config(&url, Some("/api/hhha/layout")), dir.0.clone());
        let (layout, notice) = expect_layout(rx.recv().unwrap());
        assert_eq!(layout, None);
        assert_eq!(
            notice.as_deref(),
            Some("Cannot load layout: cannot reach the layout host (Connection Failed)")
        );
        assert_eq!(cache::read(&dir.0), None);
    }

    #[test]
    fn unusable_layout_url_is_a_notice_not_the_flat_list() {
        let dir = TempDir::new("worker-bad-layout-url");
        let url = format!("http://127.0.0.1:{}", free_port());
        let (_tx, rx) = spawn(config(&url, Some("api/hhha/layout")), dir.0.clone());
        let (layout, notice) = expect_layout(rx.recv().unwrap());
        assert_eq!(layout, None);
        assert_eq!(
            notice.as_deref(),
            Some("Cannot load layout: layout_url must be an http(s) URL or start with /")
        );
    }

    #[test]
    fn without_layout_url_no_layout_update_is_sent() {
        let dir = TempDir::new("worker-no-layout-url");
        let url = format!("http://127.0.0.1:{}", free_port());
        let (tx, rx) = spawn(config(&url, None), dir.0.clone());
        assert!(matches!(rx.recv().unwrap(), Update::Error(_)));
        tx.send(Cmd::Reload).unwrap();
        assert!(matches!(rx.recv().unwrap(), Update::Error(_)));
        assert_eq!(cache::read(&dir.0), None);
    }

    /// Needs `tools/mock_ha.py` running on 127.0.0.1:8123:
    /// `cargo test -- --ignored`
    #[test]
    #[ignore = "needs tools/mock_ha.py"]
    fn activate_toggles_entity() {
        let cfg: Config =
            serde_json::from_str(r#"{"url": "http://127.0.0.1:8123/", "token": "x"}"#).unwrap();
        let dir = TempDir::new("activate");
        let (tx, rx) = spawn(cfg, dir.0.clone());
        let state_of = |update: Update| match update {
            Update::States(list) => {
                list.into_iter().find(|e| e.id == "light.kitchen").unwrap().state
            }
            Update::Error(e) => panic!("{e}"),
            Update::Layout { .. } => panic!("layout without layout_url"),
        };

        let before = state_of(rx.recv().unwrap());
        tx.send(Cmd::Activate { entity: "light.kitchen".into(), domain: "homeassistant", service: "toggle" })
            .unwrap();
        let after = state_of(rx.recv().unwrap());
        assert_ne!(before, after);
    }

    // The tests below start their own `tools/mock_ha.py` on a free port, so
    // they need python3 but not the instance on 8123.

    const HOUSE: &str = "layouts/valid/house.json";

    fn expect_states(update: Update) -> Vec<Entity> {
        match update {
            Update::States(entities) => entities,
            Update::Error(e) => panic!("{e}"),
            Update::Layout { .. } => panic!("a layout instead of states"),
        }
    }

    /// Sends what A does to `id` in `state` and returns its state afterwards.
    fn act(tx: &Sender<Cmd>, rx: &Receiver<Update>, id: &str, state: &str) -> String {
        let action = crate::action::for_entity(id, state).unwrap();
        tx.send(Cmd::Activate { entity: id.into(), domain: action.domain, service: action.service }).unwrap();
        by_id(&expect_states(rx.recv().unwrap()))[id].state.clone()
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn lock_is_unlocked_by_lock_unlock_only_and_locked_again() {
        let mock = Mock::with_layout(HOUSE);
        let dir = TempDir::new("mock-lock");
        let (tx, rx) = spawn(config(&mock.url, Some("/api/hhha/layout")), dir.0.clone());
        expect_layout(rx.recv().unwrap());
        let lock = "lock.hallway_door";
        assert_eq!(by_id(&expect_states(rx.recv().unwrap()))[lock].state, "locked");

        // The generic toggle, as sent for lights, does not unlock.
        tx.send(Cmd::Activate { entity: lock.into(), domain: "homeassistant", service: "toggle" }).unwrap();
        assert_eq!(by_id(&expect_states(rx.recv().unwrap()))[lock].state, "locked");

        let started = Instant::now();
        assert_eq!(act(&tx, &rx, lock, "locked"), "unlocked");
        // The new state is there well within 2 s of the action.
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(act(&tx, &rx, lock, "unlocked"), "locked");
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn cover_closes_and_opens_and_button_is_pressed() {
        let mock = Mock::with_layout(HOUSE);
        let dir = TempDir::new("mock-cover");
        let (tx, rx) = spawn(config(&mock.url, Some("/api/hhha/layout")), dir.0.clone());
        expect_layout(rx.recv().unwrap());
        let states = expect_states(rx.recv().unwrap());
        let cover = "cover.hallway_blind";
        assert_eq!(by_id(&states)[cover].state, "open");
        let pressed_before = by_id(&states)["button.doorbell"].state.clone();

        assert_eq!(act(&tx, &rx, cover, "open"), "closed");
        assert_eq!(act(&tx, &rx, cover, "closed"), "open");
        assert_ne!(act(&tx, &rx, "button.doorbell", &pressed_before), pressed_before);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn sensor_has_its_unit_and_a_changed_value_shows_in_the_next_poll() {
        let mock = Mock::with_layout(HOUSE);
        let dir = TempDir::new("mock-sensor");
        let (_tx, rx) = spawn(config(&mock.url, Some("/api/hhha/layout")), dir.0.clone());
        expect_layout(rx.recv().unwrap());
        let entities = expect_states(rx.recv().unwrap());
        let states = by_id(&entities);
        let sensor = "sensor.hallway_temperature";
        assert_eq!((states[sensor].state.as_str(), states[sensor].unit.as_deref()), ("21.4", Some("°C")));
        assert_eq!(states["sensor.hallway_co2"].unit.as_deref(), Some("ppm"));
        assert_eq!(states["sensor.washing_machine"].unit, None);
        assert_eq!(states["light.kitchen"].unit, None);

        let changed = Instant::now();
        ureq::post(&format!("{}/mock/set_state", mock.url))
            .set("Authorization", "Bearer x")
            .send_json(ureq::json!({"entity_id": sensor, "state": "22.9"}))
            .unwrap();
        // Nothing is asked for: the periodic poll brings it.
        let entities = expect_states(rx.recv().unwrap());
        assert!(changed.elapsed() < Duration::from_secs(6));
        let states = by_id(&entities);
        assert_eq!((states[sensor].state.as_str(), states[sensor].unit.as_deref()), ("22.9", Some("°C")));
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn fresh_download_writes_the_cache() {
        let mock = Mock::with_layout(EXAMPLE);
        let dir = TempDir::new("mock-fresh");
        let (tx, rx) = spawn(config(&mock.url, Some("/api/hhha/layout")), dir.0.clone());

        let (layout, notice) = expect_layout(rx.recv().unwrap());
        let served = repo_file(EXAMPLE);
        assert_eq!(layout, Some(layout::parse(&served).unwrap()));
        assert_eq!(notice, None);
        assert_eq!(cache::read(&dir.0), Some(served.clone()));
        assert!(matches!(rx.recv().unwrap(), Update::States(_)));

        // Reload downloads again; the periodic refresh does not.
        fs::remove_file(dir.0.join("layout.cache.json")).unwrap();
        tx.send(Cmd::Refresh).unwrap();
        assert!(matches!(rx.recv().unwrap(), Update::States(_)));
        assert_eq!(cache::read(&dir.0), None);
        tx.send(Cmd::Reload).unwrap();
        assert_eq!(expect_layout(rx.recv().unwrap()).1, None);
        assert_eq!(cache::read(&dir.0), Some(served));
        assert!(matches!(rx.recv().unwrap(), Update::States(_)));
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn with_a_layout_the_worker_reports_its_entities_whatever_the_domain() {
        // `sensor` is not among the default domains of the flat list.
        let mock = Mock::with_layout("layouts/valid/house.json");
        let dir = TempDir::new("mock-layout-states");
        let (tx, rx) = spawn(config(&mock.url, Some("/api/hhha/layout")), dir.0.clone());
        let wanted = expect_layout(rx.recv().unwrap()).0.unwrap().entity_ids();
        assert!(wanted.contains("light.pantry"));
        // The same after the first download and after a periodic refresh.
        for _ in 0..2 {
            let Update::States(entities) = rx.recv().unwrap() else { panic!("no states") };
            let states = by_id(&entities);
            assert_eq!(states["sensor.outdoor_temperature"].state, "4.2");
            assert_eq!(states["light.living_room"].state, "on");
            // The mock does not report this one.
            assert!(!states.contains_key("light.pantry"));
            tx.send(Cmd::Refresh).unwrap();
        }

        // Entities the layout does not name are left out, default domain or not.
        let mock = Mock::with_layout(EXAMPLE);
        let dir = TempDir::new("mock-layout-states-example");
        let (_tx, rx) = spawn(config(&mock.url, Some("/api/hhha/layout")), dir.0.clone());
        expect_layout(rx.recv().unwrap());
        let Update::States(entities) = rx.recv().unwrap() else { panic!("no states") };
        assert_eq!(ids(&entities), ["light.kitchen"]);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn invalid_layout_leaves_the_cache_byte_identical() {
        let mock = Mock::with_layout(VERSION_2);
        let dir = TempDir::new("mock-invalid");
        let cached = fs::read(format!("{REPO}/{EXAMPLE}")).unwrap();
        fs::write(dir.0.join("layout.cache.json"), &cached).unwrap();
        let (_tx, rx) = spawn(config(&mock.url, Some("/api/hhha/layout")), dir.0.clone());

        let (layout, notice) = expect_layout(rx.recv().unwrap());
        assert_eq!(layout, Some(layout::parse(&repo_file(EXAMPLE)).unwrap()));
        assert_eq!(notice.as_deref(), Some("Layout is invalid: version: must be 1"));
        assert_eq!(fs::read(dir.0.join("layout.cache.json")).unwrap(), cached);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn missing_layout_on_the_host_is_a_download_failure() {
        let mock = Mock::start(&[]);
        let dir = TempDir::new("mock-404");
        let (_tx, rx) = spawn(config(&mock.url, Some("/api/hhha/layout")), dir.0.clone());
        let (layout, notice) = expect_layout(rx.recv().unwrap());
        assert_eq!(layout, None);
        assert_eq!(notice.as_deref(), Some("Cannot load layout: layout host returned HTTP 404"));
        assert_eq!(cache::read(&dir.0), None);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn authorization_is_sent_to_the_same_origin_only() {
        let dir = TempDir::new("mock-auth");
        let record = dir.0.join("requests.txt");
        let mock = Mock::start(&[
            "--layout",
            &format!("{REPO}/{EXAMPLE}"),
            "--record-headers",
            record.to_str().unwrap(),
        ]);
        let layout_url = format!("{}/api/hhha/layout", mock.url);
        let layout_requests = || -> Vec<String> {
            fs::read_to_string(&record)
                .unwrap_or_default()
                .lines()
                .filter(|line| line.starts_with("GET /api/hhha/layout "))
                .map(String::from)
                .collect()
        };

        // Same origin, as a path and as a full URL: the token is sent.
        for value in ["/api/hhha/layout", layout_url.as_str()] {
            let (_tx, rx) = spawn(config(&mock.url, Some(value)), dir.0.clone());
            assert_eq!(expect_layout(rx.recv().unwrap()).1, None);
        }
        assert_eq!(layout_requests(), ["GET /api/hhha/layout authorization=yes"; 2]);

        // Home Assistant on another port is another origin: no token, which
        // the mock answers with 401.
        fs::remove_file(dir.0.join("layout.cache.json")).unwrap();
        let other = format!("http://127.0.0.1:{}", free_port());
        let (_tx, rx) = spawn(config(&other, Some(&layout_url)), dir.0.clone());
        let (layout, notice) = expect_layout(rx.recv().unwrap());
        assert_eq!(layout, None);
        assert_eq!(notice.as_deref(), Some("Cannot load layout: layout host returned HTTP 401"));
        assert_eq!(layout_requests().last().unwrap(), "GET /api/hhha/layout authorization=no");
        assert_eq!(layout_requests().len(), 3);
    }
}
