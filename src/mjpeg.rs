//! Incremental parser of an MJPEG stream: the body of a
//! `multipart/x-mixed-replace` response, cut into its parts (one JPEG each).
//! Pure: bytes in, complete parts out; nothing is decoded here.
//!
//! Home Assistant's own stream (`camera_proxy_stream`) announces
//! `boundary=--frameboundary`, separates the parts with the line
//! `--frameboundary` and sends a `Content-Length` with each part. Cameras
//! whose stream Home Assistant passes through frame theirs as they like, so
//! the boundary is accepted with or without the leading dashes and quoted,
//! and a part without `Content-Length` ends at the next boundary.

/// A part larger than this is dropped.
pub const MAX_PART: usize = 8 * 1024 * 1024;
/// The header lines of one part may not be longer than this.
const MAX_HEADERS: usize = 4096;

/// The `boundary` parameter of a `multipart/...` content type, without
/// quotes. `None` for any other content type or when there is no boundary.
pub fn boundary(content_type: &str) -> Option<String> {
    let (kind, params) = content_type.split_once(';')?;
    if !kind.trim().to_ascii_lowercase().starts_with("multipart/") {
        return None;
    }
    params.split(';').find_map(|param| {
        let (name, value) = param.split_once('=')?;
        let value = value.trim().trim_matches('"');
        (name.trim().eq_ignore_ascii_case("boundary") && !value.trim_matches('-').is_empty())
            .then(|| value.to_string())
    })
}

enum State {
    /// Skipping everything up to the next boundary.
    Seek,
    /// Just after a boundary, collecting the part's header lines.
    Headers,
    /// In a part's data; with its length when the headers gave one.
    Body(Option<usize>),
}

pub struct Parser {
    /// `--` and the boundary without its own leading dashes; this finds the
    /// separator line whether or not the announced boundary included them.
    delimiter: Vec<u8>,
    /// Received bytes not yet used.
    buf: Vec<u8>,
    /// `buf` holds no delimiter starting before this offset.
    scanned: usize,
    state: State,
}

/// Offset of the first `needle` in `hay` that starts at `from` or later.
fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while at + needle.len() <= hay.len() {
        at += hay[at..].iter().position(|&b| b == needle[0])?;
        if hay[at..].starts_with(needle) {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// Where the header lines at the start of `buf` end: their length and the
/// offset of the data after the empty line. `None` while the empty line has
/// not arrived.
fn header_end(buf: &[u8]) -> Option<(usize, usize)> {
    let crlf = find(buf, b"\r\n\r\n", 0).map(|at| (at, at + 4));
    let lf = find(buf, b"\n\n", 0).map(|at| (at, at + 2));
    match (crlf, lf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    }
}

/// The value of the `Content-Length` header line, if there is a usable one.
fn content_length(headers: &[u8]) -> Option<usize> {
    headers.split(|&b| b == b'\n').find_map(|line| {
        let (name, value) = std::str::from_utf8(line).ok()?.split_once(':')?;
        name.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse().ok())?
    })
}

impl Parser {
    /// A parser for a body whose content type announced `boundary` (see
    /// [`boundary`]).
    pub fn new(boundary: &str) -> Parser {
        let mut delimiter = b"--".to_vec();
        delimiter.extend_from_slice(boundary.trim_start_matches('-').as_bytes());
        Parser { delimiter, buf: Vec::new(), scanned: 0, state: State::Seek }
    }

    fn consume(&mut self, len: usize) {
        self.buf.drain(..len);
        self.scanned = 0;
    }

    /// Drops what cannot contain the start of a delimiter any more.
    fn keep_tail(&mut self) {
        let cut = self.buf.len().saturating_sub(self.delimiter.len() - 1);
        self.consume(cut);
    }

    /// Takes the next bytes of the body and returns the parts they complete,
    /// oldest first. A part that is too large or malformed is left out and
    /// parsing goes on at the next boundary.
    pub fn feed(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(data);
        let mut parts = Vec::new();
        loop {
            match self.state {
                State::Seek => match find(&self.buf, &self.delimiter, self.scanned) {
                    Some(at) => {
                        self.consume(at + self.delimiter.len());
                        self.state = State::Headers;
                    }
                    None => {
                        self.keep_tail();
                        break;
                    }
                },
                State::Headers => match header_end(&self.buf) {
                    Some((len, _)) if len > MAX_HEADERS => self.state = State::Seek,
                    Some((len, body)) => {
                        let length = content_length(&self.buf[..len]);
                        self.consume(body);
                        self.state = match length {
                            Some(length) if length > MAX_PART => State::Seek,
                            length => State::Body(length),
                        };
                    }
                    None if self.buf.len() > MAX_HEADERS => self.state = State::Seek,
                    None => break,
                },
                State::Body(Some(length)) => {
                    if self.buf.len() < length {
                        break;
                    }
                    if length > 0 {
                        parts.push(self.buf[..length].to_vec());
                    }
                    self.consume(length);
                    self.state = State::Seek;
                }
                State::Body(None) => match find(&self.buf, &self.delimiter, self.scanned) {
                    Some(at) => {
                        // The line break before the boundary is not data, nor
                        // are further dashes that start the boundary's line.
                        let data = &self.buf[..at];
                        let dashes = data.iter().rev().take_while(|&&b| b == b'-').count();
                        let line = &data[..data.len() - dashes];
                        let data = if line.ends_with(b"\n") { line } else { data };
                        let data = data.strip_suffix(b"\n").unwrap_or(data);
                        let data = data.strip_suffix(b"\r").unwrap_or(data);
                        if !data.is_empty() && data.len() <= MAX_PART {
                            parts.push(data.to_vec());
                        }
                        self.consume(at + self.delimiter.len());
                        self.state = State::Headers;
                    }
                    None if self.buf.len() > MAX_PART + self.delimiter.len() => {
                        self.state = State::Seek;
                    }
                    None => {
                        self.scanned = self.buf.len().saturating_sub(self.delimiter.len() - 1);
                        break;
                    }
                },
            }
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HA_TYPE: &str = "multipart/x-mixed-replace; boundary=--frameboundary";

    /// A part as Home Assistant writes it.
    fn ha_part(data: &[u8]) -> Vec<u8> {
        let mut part =
            format!("--frameboundary\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n", data.len())
                .into_bytes();
        part.extend_from_slice(data);
        part.extend_from_slice(b"\r\n");
        part
    }

    /// A part without `Content-Length`, as some cameras write it.
    fn bare_part(boundary: &str, data: &[u8]) -> Vec<u8> {
        let mut part = format!("--{boundary}\r\nContent-Type: image/jpeg\r\n\r\n").into_bytes();
        part.extend_from_slice(data);
        part.extend_from_slice(b"\r\n");
        part
    }

    fn parser(content_type: &str) -> Parser {
        Parser::new(&boundary(content_type).unwrap())
    }

    #[test]
    fn boundary_is_read_from_the_content_type() {
        assert_eq!(boundary(HA_TYPE).as_deref(), Some("--frameboundary"));
        assert_eq!(boundary("multipart/x-mixed-replace;boundary=frame").as_deref(), Some("frame"));
        assert_eq!(
            boundary("Multipart/X-Mixed-Replace; charset=x; Boundary=\"my frame\"").as_deref(),
            Some("my frame")
        );
        assert_eq!(boundary("multipart/x-mixed-replace"), None);
        assert_eq!(boundary("multipart/x-mixed-replace; boundary="), None);
        assert_eq!(boundary("multipart/x-mixed-replace; boundary=--"), None);
        assert_eq!(boundary("image/jpeg; boundary=frame"), None);
        assert_eq!(boundary("application/json"), None);
    }

    #[test]
    fn parts_with_content_length_are_cut_by_their_length() {
        let mut parser = parser(HA_TYPE);
        // The data contains the boundary and line breaks: the length decides.
        let first = b"\xff\xd8 one \r\n--frameboundary\r\n\r\n \xff\xd9".to_vec();
        let second = b"\xff\xd8 two \xff\xd9".to_vec();
        let mut body = ha_part(&first);
        body.extend(ha_part(&second));
        assert_eq!(parser.feed(&body), [first, second]);
        assert!(parser.feed(b"").is_empty());
    }

    #[test]
    fn parts_without_content_length_end_at_the_next_boundary() {
        let mut parser = parser("multipart/x-mixed-replace; boundary=frame");
        let mut body = bare_part("frame", b"\xff\xd8 one \xff\xd9");
        body.extend(bare_part("frame", b"\xff\xd8 two\r\n\r\n \xff\xd9"));
        // The second part is complete only when the next boundary arrives.
        assert_eq!(parser.feed(&body), [b"\xff\xd8 one \xff\xd9".to_vec()]);
        assert_eq!(parser.feed(b"--frame\r\n"), [b"\xff\xd8 two\r\n\r\n \xff\xd9".to_vec()]);
    }

    #[test]
    fn a_stream_fed_byte_by_byte_gives_the_same_parts() {
        let frames: Vec<Vec<u8>> =
            (0u8..5).map(|n| (0..200).map(|i| (i as u8).wrapping_mul(n + 3)).collect()).collect();
        let with_length: Vec<u8> = frames.iter().flat_map(|f| ha_part(f)).collect();
        let mut without_length: Vec<u8> = frames.iter().flat_map(|f| bare_part("frameboundary", f)).collect();
        without_length.extend_from_slice(b"--frameboundary--\r\n");

        for body in [with_length, without_length] {
            let mut parser = parser(HA_TYPE);
            let parts: Vec<Vec<u8>> = body.iter().flat_map(|byte| parser.feed(&[*byte])).collect();
            assert_eq!(parts, frames);
        }
    }

    #[test]
    fn boundary_may_be_quoted_and_announced_with_or_without_dashes() {
        let frame = b"\xff\xd8 picture \xff\xd9".to_vec();
        for content_type in [
            "multipart/x-mixed-replace; boundary=frame",
            "multipart/x-mixed-replace; boundary=--frame",
            "multipart/x-mixed-replace; boundary=\"frame\"",
            "multipart/x-mixed-replace; boundary=\"--frame\"",
        ] {
            // Written as `--frame`, and as `----frame` by a server that adds
            // the dashes to a boundary that already has them.
            for written in ["frame", "--frame"] {
                let mut parser = parser(content_type);
                let mut body = bare_part(written, &frame);
                body.extend(bare_part(written, &frame));
                assert_eq!(parser.feed(&body), [frame.clone()], "{content_type} / {written}");
            }
        }
    }

    #[test]
    fn garbage_between_parts_is_skipped() {
        let mut parser = parser(HA_TYPE);
        let mut body = b"preamble \r\n-- not a boundary --frame\r\n".to_vec();
        body.extend(ha_part(b"one"));
        body.extend_from_slice(b"\x00\x01 garbage \r\n\r\n more garbage");
        body.extend(ha_part(b"two"));
        // A part whose header lines never end is given up, not collected.
        body.extend_from_slice(b"--frameboundary\r\n");
        body.extend(vec![b'x'; MAX_HEADERS + 100]);
        body.extend_from_slice(b"\r\n");
        body.extend(ha_part(b"three"));
        assert_eq!(parser.feed(&body), [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]);
    }

    #[test]
    fn a_wrong_content_length_loses_that_part_only() {
        let mut parser = parser(HA_TYPE);
        // Shorter than the data: the rest is garbage before the next boundary.
        let mut body =
            b"--frameboundary\r\nContent-Length: 4\r\n\r\nlonger than four\r\n".to_vec();
        body.extend(ha_part(b"good"));
        // Not a number: the part ends at the next boundary instead.
        body.extend_from_slice(b"--frameboundary\r\ncontent-length: many\r\n\r\nscanned\r\n");
        body.extend(ha_part(b"last"));
        assert_eq!(
            parser.feed(&body),
            [b"long".to_vec(), b"good".to_vec(), b"scanned".to_vec(), b"last".to_vec()]
        );
    }

    #[test]
    fn an_oversized_part_is_dropped_and_the_next_one_arrives() {
        let chunk = vec![0xabu8; 64 * 1024];
        let feed_oversized = |parser: &mut Parser| {
            let mut sent = 0;
            while sent <= MAX_PART + chunk.len() {
                assert!(parser.feed(&chunk).is_empty());
                // Nothing of the dropped part piles up.
                assert!(parser.buf.len() <= MAX_PART + 2 * chunk.len());
                sent += chunk.len();
            }
        };

        // Announced as too large: skipped without being collected at all.
        let mut announced = parser(HA_TYPE);
        let header = format!("--frameboundary\r\nContent-Length: {}\r\n\r\n", MAX_PART + 1);
        assert!(announced.feed(header.as_bytes()).is_empty());
        feed_oversized(&mut announced);
        assert!(announced.buf.len() < 64);
        assert_eq!(announced.feed(&ha_part(b"after")), [b"after".to_vec()]);

        // Without a length: given up once it has grown past the limit.
        let mut scanned = parser(HA_TYPE);
        assert!(scanned.feed(b"--frameboundary\r\nContent-Type: image/jpeg\r\n\r\n").is_empty());
        feed_oversized(&mut scanned);
        assert!(scanned.buf.len() < 64);
        assert_eq!(scanned.feed(&ha_part(b"after")), [b"after".to_vec()]);
    }
}
