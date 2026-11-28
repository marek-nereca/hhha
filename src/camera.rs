//! Camera frame source (F-03): fetches the pictures of one camera entity on
//! its own thread and decodes them, so the UI never blocks.
//!
//! How the camera view uses it:
//!
//! - [`open`]`(url, token, entity)` starts the source and returns a
//!   [`Camera`]. Nothing is requested from Home Assistant before that (SC-05).
//! - [`Camera::poll`] is called on every pass of the event loop. It returns
//!   what is new since the last call, without waiting: `Event::Frame` with the
//!   newest picture as RGB24 (`rgb.len() == width * height * 3`, rows top
//!   down, no padding), or `Event::Failed(reason)` — the text after
//!   `Cannot show camera: ` of ERR-06. Pictures the UI did not take in time
//!   are replaced, not queued. After `Failed` the source has ended and
//!   nothing more comes; open a new one to retry.
//! - Dropping the `Camera` (or [`Camera::stop`]) ends the source: no picture
//!   is delivered any more and no new request is started. An open stream is
//!   closed within `READ_TIMEOUT` plus the decoding of one picture; a
//!   snapshot request under way is not cut short and ends within
//!   `SNAPSHOT_TIMEOUT`. Neither call waits for that.
//!
//! What the thread does: it reads the MJPEG stream
//! `GET /api/camera_proxy_stream/<entity>`. When the stream cannot be opened
//! or brings no picture for `NO_FRAME_LIMIT`, it asks for
//! `GET /api/camera_proxy/<entity>` every `SNAPSHOT_INTERVAL` instead; a
//! stream that had been delivering is opened once more before that. `Failed`
//! is sent when a snapshot fails before any picture was delivered. A picture
//! that cannot be decoded is logged and skipped. The token is sent as a
//! Bearer header and appears in no log line and no reason.

use crate::mjpeg;
use std::{
    io::{ErrorKind, Read},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, PoisonError,
    },
    thread::{self, Thread},
    time::{Duration, Instant},
};
use zune_jpeg::{
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
    JpegDecoder,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest wait for bytes of the stream (and for its response headers). It
/// bounds how long a stopped source keeps its connection, so a read that
/// times out is not an error: the stream is just quiet.
const READ_TIMEOUT: Duration = Duration::from_secs(1);
/// A stream that brings no picture for this long is given up.
const NO_FRAME_LIMIT: Duration = Duration::from_secs(5);
/// Pause before a stream that ended is opened again.
const REOPEN_PAUSE: Duration = Duration::from_secs(1);
const SNAPSHOT_INTERVAL: Duration = Duration::from_secs(1);
/// Overall limit for one snapshot request. Cameras behind Home Assistant
/// often need a few seconds for a still picture.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(5);
/// Pictures wider or higher than this are not decoded (48 MB as RGB24).
const MAX_SIDE: usize = 4096;

#[derive(Debug, PartialEq)]
pub enum Event {
    /// A decoded picture: `width * height` pixels of 3 bytes (R, G, B).
    Frame { width: u32, height: u32, rgb: Vec<u8> },
    /// No picture can be fetched; the reason, for ERR-06.
    Failed(String),
}

struct Shared {
    stop: AtomicBool,
    /// The newest event the UI has not taken yet.
    newest: Mutex<Option<Event>>,
}

/// A running frame source; see the module text.
pub struct Camera {
    shared: Arc<Shared>,
    thread: Thread,
}

impl Camera {
    /// The newest event since the last call, if any. Never blocks.
    pub fn poll(&self) -> Option<Event> {
        self.shared.newest.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Ends the source, as dropping it does.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // It may be waiting for the next snapshot's time.
        self.thread.unpark();
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts fetching the pictures of the camera `entity` from the Home
/// Assistant at `url`, authorised by `token`.
pub fn open(url: &str, token: &str, entity: &str) -> Camera {
    let shared = Arc::new(Shared { stop: AtomicBool::new(false), newest: Mutex::new(None) });
    let source = Source {
        shared: Arc::clone(&shared),
        base: url.trim_end_matches('/').to_owned(),
        auth: format!("Bearer {token}"),
        entity: entity.to_owned(),
    };
    let thread = thread::spawn(move || source.run()).thread().clone();
    Camera { shared, thread }
}

/// Decodes a JPEG picture to an `Event::Frame`.
pub fn decode(jpeg: &[u8]) -> Result<Event, String> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(MAX_SIDE)
        .set_max_height(MAX_SIDE);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let rgb = decoder.decode().map_err(|e| e.to_string())?;
    match decoder.dimensions() {
        Some((width, height)) if width > 0 && rgb.len() == width * height * 3 => {
            Ok(Event::Frame { width: width as u32, height: height as u32, rgb })
        }
        size => Err(format!("unexpected output: {} bytes for {size:?}", rgb.len())),
    }
}

/// The reason a request failed, as shown after `Cannot show camera: `.
fn describe(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(401, _) => "Home Assistant refused the token (HTTP 401)".into(),
        ureq::Error::Status(code, _) => format!("Home Assistant returned HTTP {code}"),
        ureq::Error::Transport(t) => {
            eprintln!("camera: {t}");
            format!("cannot reach Home Assistant ({})", t.kind())
        }
    }
}

/// How reading a stream ended.
enum Stream {
    /// The source was stopped.
    Stopped,
    /// It ended or went quiet after delivering pictures.
    Delivered,
    /// It could not be opened or brought no picture.
    NoFrame,
}

/// The thread's side of a [`Camera`].
struct Source {
    shared: Arc<Shared>,
    base: String,
    auth: String,
    entity: String,
}

impl Source {
    fn stopped(&self) -> bool {
        self.shared.stop.load(Ordering::Relaxed)
    }

    fn publish(&self, event: Event) {
        if !self.stopped() {
            *self.shared.newest.lock().unwrap_or_else(PoisonError::into_inner) = Some(event);
        }
    }

    /// Waits until `until`; false when the source was stopped meanwhile.
    fn wait_until(&self, until: Instant) -> bool {
        loop {
            if self.stopped() {
                return false;
            }
            match until.checked_duration_since(Instant::now()) {
                Some(left) if !left.is_zero() => thread::park_timeout(left),
                _ => return true,
            }
        }
    }

    fn run(&self) {
        // An agent of its own: the timeouts differ from those of `ha.rs`, and
        // its connections are closed when this thread ends.
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(CONNECT_TIMEOUT)
            .timeout_read(READ_TIMEOUT)
            .build();

        let mut delivered = false;
        loop {
            match self.stream(&agent) {
                Stream::Stopped => return,
                Stream::NoFrame => break,
                Stream::Delivered => {
                    delivered = true;
                    if !self.wait_until(Instant::now() + REOPEN_PAUSE) {
                        return;
                    }
                }
            }
        }

        eprintln!("camera: {}: no stream, using snapshots", self.entity);
        loop {
            let started = Instant::now();
            match self.snapshot(&agent) {
                Ok(frame) => {
                    delivered = true;
                    self.publish(frame);
                }
                // Later failures are for whoever watches the picture's age.
                Err(reason) if delivered => eprintln!("camera: snapshot: {reason}"),
                Err(reason) => {
                    eprintln!("camera: {}: no snapshot either: {reason}", self.entity);
                    return self.publish(Event::Failed(reason));
                }
            }
            if !self.wait_until(started + SNAPSHOT_INTERVAL) {
                return;
            }
        }
    }

    /// Reads the MJPEG stream and publishes its pictures until it ends, goes
    /// quiet or the source is stopped.
    fn stream(&self, agent: &ureq::Agent) -> Stream {
        if self.stopped() {
            return Stream::Stopped;
        }
        let url = format!("{}/api/camera_proxy_stream/{}", self.base, self.entity);
        let response = match agent.get(&url).set("Authorization", &self.auth).call() {
            Ok(response) => response,
            Err(err) => {
                eprintln!("camera: stream: {}", describe(err));
                return Stream::NoFrame;
            }
        };
        let content_type = response.header("Content-Type").unwrap_or_default();
        let Some(boundary) = mjpeg::boundary(content_type) else {
            eprintln!("camera: stream: not a multipart stream ({content_type})");
            return Stream::NoFrame;
        };

        let mut parser = mjpeg::Parser::new(&boundary);
        let mut body = response.into_reader();
        let mut chunk = vec![0; 32 * 1024];
        let mut delivered = false;
        let mut last_frame = Instant::now();
        let end = |delivered| if delivered { Stream::Delivered } else { Stream::NoFrame };
        loop {
            if self.stopped() {
                return Stream::Stopped;
            }
            if last_frame.elapsed() >= NO_FRAME_LIMIT {
                eprintln!("camera: stream: no picture for {} s", NO_FRAME_LIMIT.as_secs());
                return end(delivered);
            }
            let read = match body.read(&mut chunk) {
                Ok(0) => {
                    eprintln!("camera: stream: ended");
                    return end(delivered);
                }
                Ok(read) => read,
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => continue,
                Err(e) => {
                    eprintln!("camera: stream: {e}");
                    return end(delivered);
                }
            };
            // Only the newest picture is of interest.
            let Some(jpeg) = parser.feed(&chunk[..read]).pop() else { continue };
            match decode(&jpeg) {
                Ok(frame) => {
                    self.publish(frame);
                    delivered = true;
                    last_frame = Instant::now();
                }
                Err(problem) => eprintln!("camera: picture skipped: {problem}"),
            }
        }
    }

    /// Fetches and decodes one snapshot.
    fn snapshot(&self, agent: &ureq::Agent) -> Result<Event, String> {
        let url = format!("{}/api/camera_proxy/{}", self.base, self.entity);
        let response = agent
            .get(&url)
            .set("Authorization", &self.auth)
            .timeout(SNAPSHOT_TIMEOUT)
            .call()
            .map_err(describe)?;
        let mut jpeg = Vec::new();
        response
            .into_reader()
            .take(mjpeg::MAX_PART as u64 + 1)
            .read_to_end(&mut jpeg)
            .map_err(|e| format!("cannot read the picture ({})", e.kind()))?;
        if jpeg.len() > mjpeg::MAX_PART {
            return Err("the picture is too large".into());
        }
        decode(&jpeg).map_err(|problem| {
            eprintln!("camera: snapshot: {problem}");
            "the picture cannot be decoded".to_string()
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::cache::tests::TempDir;
    use std::{
        fs,
        net::{TcpListener, TcpStream},
        path::PathBuf,
        process::{Child, Command},
    };

    const REPO: &str = env!("CARGO_MANIFEST_DIR");
    const ENTITY: &str = "camera.front_door";
    pub const STREAM: &str = "/api/camera_proxy_stream/camera.front_door";
    pub const SNAPSHOT: &str = "/api/camera_proxy/camera.front_door";
    /// The backgrounds of `tools/fixtures/camera-<n>.jpg`.
    const BACKGROUNDS: [[u8; 3]; 3] = [[20, 60, 120], [120, 60, 20], [20, 110, 60]];

    fn fixture(number: usize) -> Vec<u8> {
        fs::read(format!("{REPO}/tools/fixtures/camera-{number}.jpg")).unwrap()
    }

    fn pixel(event: &Event, x: usize, y: usize) -> [u8; 3] {
        let Event::Frame { width, rgb, .. } = event else { panic!("not a frame: {event:?}") };
        let at = (y * *width as usize + x) * 3;
        [rgb[at], rgb[at + 1], rgb[at + 2]]
    }

    fn close(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 12)
    }

    /// Which fixture the frame shows (1 to 3), by its background.
    fn shown(event: &Event) -> usize {
        let found = pixel(event, 960, 300);
        1 + BACKGROUNDS.iter().position(|b| close(found, *b)).unwrap_or_else(|| panic!("background {found:?}"))
    }

    /// The next event of `camera`, waiting up to `limit` for it.
    fn next(camera: &Camera, limit: Duration) -> Option<Event> {
        let deadline = Instant::now() + limit;
        loop {
            match camera.poll() {
                Some(event) => return Some(event),
                None if Instant::now() >= deadline => return None,
                None => thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    #[test]
    fn fixture_decodes_to_its_size_and_colours() {
        for number in 1..=3 {
            let frame = decode(&fixture(number)).unwrap();
            let Event::Frame { width, height, rgb } = &frame else { panic!("not a frame") };
            assert_eq!((*width, *height), (1920, 1080));
            assert_eq!(rgb.len(), 1920 * 1080 * 3);
            assert_eq!(shown(&frame), number);
            // The corner blocks and the white line on the outermost pixels.
            assert!(close(pixel(&frame, 100, 100), [220, 30, 30]), "{:?}", pixel(&frame, 100, 100));
            assert!(close(pixel(&frame, 1820, 100), [30, 200, 30]));
            assert!(close(pixel(&frame, 100, 980), [30, 30, 220]));
            assert!(close(pixel(&frame, 1820, 980), [230, 220, 30]));
            for (x, y) in [(960, 1), (960, 1078), (1, 300), (1918, 300)] {
                assert!(close(pixel(&frame, x, y), [255, 255, 255]), "{:?}", pixel(&frame, x, y));
            }
        }
    }

    #[test]
    fn what_is_not_a_jpeg_does_not_decode() {
        assert!(decode(b"").is_err());
        assert!(decode(b"this is not a JPEG picture").is_err());
        // The headers alone, without the picture's data.
        assert!(decode(&fixture(1)[..300]).is_err());
    }

    /// Nothing listens on the port, so this needs no server.
    #[test]
    fn unreachable_host_fails_with_a_reason_that_has_no_token() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let started = Instant::now();
        let camera = open(&format!("http://127.0.0.1:{port}/"), "secret-token", ENTITY);
        let event = next(&camera, Duration::from_secs(5));
        assert_eq!(event, Some(Event::Failed("cannot reach Home Assistant (Connection Failed)".into())));
        assert!(started.elapsed() < Duration::from_secs(5));
        // The source has ended: nothing follows.
        assert_eq!(next(&camera, Duration::from_millis(1500)), None);
    }

    // The tests below start their own `tools/mock_ha.py` on a free port, so
    // they need python3.

    /// An own instance of `tools/mock_ha.py` that records its requests,
    /// stopped on drop.
    pub struct Mock {
        child: Child,
        pub url: String,
        port: u16,
        camera: String,
        record: PathBuf,
        _dir: TempDir,
    }

    /// Starts `tools/mock_ha.py` on `port` and waits until it listens.
    fn spawn(port: u16, camera: &str, record: &PathBuf) -> Child {
        let child = Command::new("python3")
            .arg(format!("{REPO}/tools/mock_ha.py"))
            .arg(port.to_string())
            .args(["--camera", camera, "--record-headers", record.to_str().unwrap()])
            .spawn()
            .expect("cannot start python3");
        let deadline = Instant::now() + Duration::from_secs(10);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < deadline, "mock_ha.py did not start");
            thread::sleep(Duration::from_millis(50));
        }
        child
    }

    impl Mock {
        /// `name` must differ between tests; `camera` is the `--camera` mode.
        pub fn start(name: &str, camera: &str) -> Mock {
            let dir = TempDir::new(name);
            let record = dir.0.join("requests.txt");
            let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            let child = spawn(port, camera, &record);
            Mock { child, url: format!("http://127.0.0.1:{port}"), port, camera: camera.to_owned(), record, _dir: dir }
        }

        /// Ends the server, as if Home Assistant went away.
        pub fn stop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }

        /// Starts the server again after `stop`, on the same port.
        pub fn restart(&mut self) {
            self.child = spawn(self.port, &self.camera, &self.record);
        }

        /// The lines recorded so far.
        pub fn recorded(&self) -> Vec<String> {
            fs::read_to_string(&self.record).unwrap_or_default().lines().map(String::from).collect()
        }

        /// Waits up to `limit` for a recorded line equal to `line`.
        pub fn wait_for(&self, line: &str, limit: Duration) -> bool {
            let deadline = Instant::now() + limit;
            loop {
                if self.recorded().iter().any(|l| l == line) {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for Mock {
        fn drop(&mut self) {
            self.stop();
        }
    }

    pub fn get(path: &str) -> String {
        format!("GET {path} authorization=yes")
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn stream_gives_a_first_frame_within_3_s_and_goes_on() {
        let mock = Mock::start("camera-stream", "stream");
        // Nothing is requested before a source is opened (SC-05).
        thread::sleep(Duration::from_millis(300));
        assert_eq!(mock.recorded(), [] as [&str; 0]);

        let started = Instant::now();
        // A base URL with a trailing slash, as it may be in config.json.
        let camera = open(&format!("{}/", mock.url), "x", ENTITY);
        let first = next(&camera, Duration::from_secs(3)).expect("no frame within 3 s");
        assert!(started.elapsed() < Duration::from_secs(3));
        let Event::Frame { width, height, rgb } = &first else { panic!("{first:?}") };
        assert_eq!((*width, *height, rgb.len()), (1920, 1080, 1920 * 1080 * 3));

        // The pictures keep coming, each a different one.
        let mut before = shown(&first);
        for _ in 0..5 {
            let frame = next(&camera, Duration::from_secs(1)).expect("the stream stopped");
            assert_ne!(shown(&frame), before);
            before = shown(&frame);
        }
        // One request, with the token; no snapshot was needed.
        assert_eq!(mock.recorded(), [get(STREAM)]);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn a_stream_quiet_for_longer_than_one_read_waits_is_kept() {
        let mock = Mock::start("camera-slow", "slow");
        let camera = open(&mock.url, "x", ENTITY);
        let mut before = 0;
        for _ in 0..4 {
            let frame = next(&camera, Duration::from_secs(3)).expect("no frame within 3 s");
            assert_ne!(shown(&frame), before);
            before = shown(&frame);
        }
        // Still the one stream: the pauses did not end it.
        assert_eq!(mock.recorded(), [get(STREAM)]);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn snapshot_only_gives_a_frame_within_7_s_and_a_new_one_every_2_s() {
        let mock = Mock::start("camera-snapshot-only", "snapshot-only");
        let started = Instant::now();
        let camera = open(&mock.url, "x", ENTITY);
        let first = next(&camera, Duration::from_secs(7)).expect("no frame within 7 s");
        assert!(started.elapsed() < Duration::from_secs(7));

        let mut before = shown(&first);
        let mut last = Instant::now();
        for _ in 0..4 {
            let frame = next(&camera, Duration::from_secs(2)).expect("no new frame within 2 s");
            assert!(last.elapsed() < Duration::from_secs(2));
            assert_ne!(shown(&frame), before);
            before = shown(&frame);
            last = Instant::now();
        }
        // The stream was tried once; then about one snapshot per second.
        let recorded = mock.recorded();
        assert_eq!(recorded[0], get(STREAM));
        assert!(recorded[1..].iter().all(|line| *line == get(SNAPSHOT)), "{recorded:?}");
        let snapshots = recorded.len() - 1;
        let seconds = started.elapsed().as_secs_f32();
        assert!(snapshots >= 5 && (snapshots as f32) < seconds + 2.0, "{snapshots} in {seconds} s");
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn a_stream_without_pictures_is_replaced_by_snapshots_after_5_s() {
        let mock = Mock::start("camera-stall", "stall");
        let started = Instant::now();
        let camera = open(&mock.url, "x", ENTITY);
        let first = next(&camera, Duration::from_secs(7)).expect("no frame within 7 s");
        let waited = started.elapsed();
        assert!(matches!(first, Event::Frame { .. }));
        assert!(waited >= NO_FRAME_LIMIT && waited < Duration::from_secs(7), "{waited:?}");
        // The quiet stream was closed for it.
        assert!(mock.wait_for(&format!("CLOSE {STREAM}"), Duration::from_secs(1)));
        assert_eq!(mock.recorded()[..3], [get(STREAM), format!("CLOSE {STREAM}"), get(SNAPSHOT)]);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn stopping_closes_the_stream_within_2_s_and_nothing_is_requested_after() {
        // Stopped by dropping the handle, and by `stop()`.
        for by_drop in [true, false] {
            let mock = Mock::start(&format!("camera-stop-{by_drop}"), "stream");
            let camera = open(&mock.url, "x", ENTITY);
            next(&camera, Duration::from_secs(3)).expect("no frame within 3 s");

            let stopped = Instant::now();
            let kept = if by_drop {
                drop(camera);
                None
            } else {
                camera.stop();
                Some(camera)
            };
            assert!(mock.wait_for(&format!("CLOSE {STREAM}"), Duration::from_secs(2)), "not closed within 2 s");
            assert!(stopped.elapsed() < Duration::from_secs(2));

            thread::sleep(Duration::from_secs(3));
            assert_eq!(mock.recorded(), [get(STREAM), format!("CLOSE {STREAM}")]);
            // And no picture is delivered after the stop.
            if let Some(camera) = kept {
                camera.poll();
                thread::sleep(Duration::from_millis(500));
                assert_eq!(camera.poll(), None);
            }
        }
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn stopping_ends_the_snapshot_requests() {
        let mock = Mock::start("camera-stop-snapshots", "snapshot-only");
        let camera = open(&mock.url, "x", ENTITY);
        next(&camera, Duration::from_secs(7)).expect("no frame within 7 s");
        drop(camera);
        // A request under way may still be recorded.
        thread::sleep(Duration::from_millis(200));
        let requests = mock.recorded().len();
        thread::sleep(Duration::from_secs(3));
        assert_eq!(mock.recorded().len(), requests);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn corrupt_parts_are_skipped_and_good_frames_keep_arriving() {
        let mock = Mock::start("camera-corrupt", "corrupt");
        let camera = open(&mock.url, "x", ENTITY);
        let started = Instant::now();
        let mut before = 0;
        // Every second part of this stream is not a picture.
        for _ in 0..6 {
            let frame = next(&camera, Duration::from_secs(3)).expect("no frame within 3 s");
            assert_ne!(shown(&frame), before);
            before = shown(&frame);
        }
        // Six good pictures took eleven parts, all from the one stream.
        assert!(started.elapsed() > Duration::from_secs(1));
        assert_eq!(mock.recorded(), [get(STREAM)]);
    }

    #[test]
    #[ignore = "starts tools/mock_ha.py (needs python3)"]
    fn neither_stream_nor_snapshot_is_a_failure() {
        let mock = Mock::start("camera-none", "none");
        let started = Instant::now();
        let camera = open(&mock.url, "x", ENTITY);
        let event = next(&camera, Duration::from_secs(3));
        assert_eq!(event, Some(Event::Failed("Home Assistant returned HTTP 404".into())));
        assert!(started.elapsed() < Duration::from_secs(3));

        // The source has ended: one request each, and nothing after.
        thread::sleep(Duration::from_secs(2));
        assert_eq!(camera.poll(), None);
        assert_eq!(mock.recorded(), [get(STREAM), get(SNAPSHOT)]);

        // An entity the server does not have fails the same way.
        let camera = open(&mock.url, "x", "camera.not_there");
        let event = next(&camera, Duration::from_secs(3));
        assert_eq!(event, Some(Event::Failed("Home Assistant returned HTTP 404".into())));
    }
}
