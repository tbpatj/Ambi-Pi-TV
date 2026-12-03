//! Wire protocol between the Pi and the desktop companion (`ambi-desk`).
//!
//! Runs over any byte stream; today that's a USB serial gadget (the Pi
//! appears to the computer as a serial port). The Pi owns the settings: it
//! sends a [`LinkConfig`] (resolution, fps, processor settings) and the
//! companion answers with raw edge [`Samples`], computed with the same
//! [`FrameProcessor`](crate::FrameProcessor) the Pi would use on a camera.
//! The Pi then runs no-signal detection, fingerprint learning and the
//! deadzone itself, exactly as for a camera.
//!
//! Frame layout (integers little-endian):
//!
//! ```text
//! "AP" | kind: u8 | len: u16 | check: u8 | payload: [u8; len] | crc32: u32
//! ```
//!
//! `check` is `!(kind ^ len_lo ^ len_hi)` and the CRC32 covers everything
//! after the magic up to the end of the payload. Control messages carry JSON;
//! samples are packed binary since they go out every frame. A reader that
//! loses its place (cable replugged, a corrupted byte) skips ahead to the
//! next "AP" whose checks hold. The header check lets it reject a false "AP"
//! inside other data after 6 bytes instead of waiting for a bogus length.

use crate::config::{CaptureResolution, ProcessorConfig};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Bumped when either side would misread the other's messages.
pub const PROTOCOL_VERSION: u16 = 1;

/// Product string the Pi's USB gadget advertises, so the companion can pick
/// its serial port out of the list.
pub const USB_PRODUCT: &str = "Ambi-Pi";

const MAGIC: [u8; 2] = *b"AP";
const HEADER_LEN: usize = 6; // magic + kind + len + check
const CRC_LEN: usize = 4;
/// Largest payload either side sends or accepts.
pub const MAX_PAYLOAD: usize = 32 * 1024;

const KIND_HELLO: u8 = 1;
const KIND_CONFIG: u8 = 2;
const KIND_SAMPLES: u8 = 3;
const KIND_STATUS: u8 = 4;

/// First message from each side after the port opens (and whenever the
/// other side's hello arrives, so a restarted peer learns who's there).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u16,
    /// "ambi-pi" or "ambi-desk".
    pub app: String,
    pub version: String,
}

impl Hello {
    pub fn new(app: &str, version: &str) -> Self {
        Self {
            protocol: PROTOCOL_VERSION,
            app: app.into(),
            version: version.into(),
        }
    }
}

/// Pi → companion: what to capture and how to sample it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkConfig {
    /// Changes with every new config; [`Samples::config_seq`] echoes it so
    /// the Pi can drop samples made with old settings.
    pub seq: u32,
    pub fps: u32,
    /// Size the GPU shrinks the screen to before sampling. `None` = the
    /// display's own size.
    pub resolution: Option<CaptureResolution>,
    pub processor: ProcessorConfig,
    /// Which display to capture: a [`LinkDisplay::id`] from the companion's
    /// status. `None`, or one that isn't connected, = the main display.
    #[serde(default)]
    pub display: Option<String>,
}

/// One display the companion can capture, as listed in [`DeskStatus`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkDisplay {
    /// Stable across restarts: the display ID on macOS, e.g. `DISPLAY2` on
    /// Windows.
    pub id: String,
    pub name: String,
    /// Native size in pixels.
    pub width: u32,
    pub height: u32,
    /// The main display (captured when none is chosen).
    pub primary: bool,
}

/// Companion → Pi: one frame's raw edge samples (Top, Bottom, Left, Right,
/// before the deadzone step).
#[derive(Debug, Clone, PartialEq)]
pub struct Samples {
    pub config_seq: u32,
    pub frame_seq: u32,
    pub samples: Vec<[u8; 3]>,
}

/// Companion → Pi: what it's capturing, shown like a camera's format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeskStatus {
    /// Name of the display being captured.
    pub display: String,
    /// [`LinkDisplay::id`] of the display being captured (empty if none).
    #[serde(default)]
    pub display_id: String,
    /// Every display the companion can see, for the Pi's display picker.
    #[serde(default)]
    pub displays: Vec<LinkDisplay>,
    /// Size of the frames being sampled (after GPU downscaling).
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Set while capture isn't working (e.g. screen recording not allowed).
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Hello(Hello),
    Config(LinkConfig),
    Samples(Samples),
    Status(DeskStatus),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkError {
    /// Payload over [`MAX_PAYLOAD`] (on encode), or a length field over it
    /// (on decode).
    TooLarge(usize),
    Checksum,
    UnknownKind(u8),
    /// The frame was intact but its payload didn't parse.
    Payload(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(n) => write!(f, "payload of {n} bytes is over {MAX_PAYLOAD}"),
            Self::Checksum => write!(f, "checksum mismatch"),
            Self::UnknownKind(k) => write!(f, "unknown message kind {k}"),
            Self::Payload(e) => write!(f, "bad payload: {e}"),
        }
    }
}

impl std::error::Error for LinkError {}

/// Encode one message as a complete frame.
pub fn encode(message: &Message) -> Result<Vec<u8>, LinkError> {
    let (kind, payload) = match message {
        Message::Hello(m) => (KIND_HELLO, json(m)),
        Message::Config(m) => (KIND_CONFIG, json(m)),
        Message::Status(m) => (KIND_STATUS, json(m)),
        Message::Samples(m) => (KIND_SAMPLES, encode_samples(m)?),
    };
    if payload.len() > MAX_PAYLOAD {
        return Err(LinkError::TooLarge(payload.len()));
    }
    let mut frame = Vec::with_capacity(HEADER_LEN + payload.len() + CRC_LEN);
    frame.extend_from_slice(&MAGIC);
    frame.push(kind);
    let len = (payload.len() as u16).to_le_bytes();
    frame.extend_from_slice(&len);
    frame.push(header_check(kind, len));
    frame.extend_from_slice(&payload);
    let crc = crc32fast::hash(&frame[MAGIC.len()..]);
    frame.extend_from_slice(&crc.to_le_bytes());
    Ok(frame)
}

fn header_check(kind: u8, len: [u8; 2]) -> u8 {
    !(kind ^ len[0] ^ len[1])
}

fn known_kind(kind: u8) -> bool {
    matches!(kind, KIND_HELLO | KIND_CONFIG | KIND_SAMPLES | KIND_STATUS)
}

fn json<T: Serialize>(message: &T) -> Vec<u8> {
    // Plain structs of numbers and strings: can't fail.
    serde_json::to_vec(message).expect("link message serializes")
}

fn encode_samples(m: &Samples) -> Result<Vec<u8>, LinkError> {
    let count = m.samples.len();
    let len = 10 + count * 3;
    if count > u16::MAX as usize || len > MAX_PAYLOAD {
        return Err(LinkError::TooLarge(len));
    }
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&m.config_seq.to_le_bytes());
    out.extend_from_slice(&m.frame_seq.to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    for rgb in &m.samples {
        out.extend_from_slice(rgb);
    }
    Ok(out)
}

fn decode_samples(p: &[u8]) -> Result<Samples, LinkError> {
    let bad = || LinkError::Payload("samples payload too short".into());
    let u32_at = |i: usize| -> Result<u32, LinkError> {
        Ok(u32::from_le_bytes(p.get(i..i + 4).ok_or_else(bad)?.try_into().unwrap()))
    };
    let config_seq = u32_at(0)?;
    let frame_seq = u32_at(4)?;
    let count = u16::from_le_bytes(p.get(8..10).ok_or_else(bad)?.try_into().unwrap()) as usize;
    let rgb = p.get(10..).ok_or_else(bad)?;
    if rgb.len() != count * 3 {
        return Err(LinkError::Payload(format!(
            "{count} samples need {} bytes, got {}",
            count * 3,
            rgb.len()
        )));
    }
    Ok(Samples {
        config_seq,
        frame_seq,
        samples: rgb.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
    })
}

fn decode_payload(kind: u8, payload: &[u8]) -> Result<Message, LinkError> {
    fn json<T: serde::de::DeserializeOwned>(p: &[u8]) -> Result<T, LinkError> {
        serde_json::from_slice(p).map_err(|e| LinkError::Payload(e.to_string()))
    }
    match kind {
        KIND_HELLO => json(payload).map(Message::Hello),
        KIND_CONFIG => json(payload).map(Message::Config),
        KIND_STATUS => json(payload).map(Message::Status),
        KIND_SAMPLES => decode_samples(payload).map(Message::Samples),
        other => Err(LinkError::UnknownKind(other)),
    }
}

/// Reassembles frames from a byte stream that arrives in arbitrary pieces.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add bytes as they arrive; then call [`next_message`](Self::next_message)
    /// until it returns `None`.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Forget any partial frame (e.g. after the port was reopened).
    pub fn clear(&mut self) {
        self.buf.clear();
    }

    /// The next complete message, an error for a frame that was skipped, or
    /// `None` when more bytes are needed. Errors are informational: decoding
    /// carries on from the next frame.
    pub fn next_message(&mut self) -> Option<Result<Message, LinkError>> {
        // Skip to the next magic. Keep a trailing 'A': it may be half of one.
        match self.buf.windows(2).position(|w| w == MAGIC) {
            Some(0) => {}
            Some(at) => {
                self.buf.drain(..at);
            }
            None => {
                let keep = usize::from(self.buf.last() == Some(&MAGIC[0]));
                self.buf.drain(..self.buf.len() - keep);
                return None;
            }
        }
        if self.buf.len() < HEADER_LEN {
            return None;
        }
        let kind = self.buf[2];
        let len_bytes = [self.buf[3], self.buf[4]];
        let len = u16::from_le_bytes(len_bytes) as usize;
        // Not a real frame start: drop the "A" and look for the next one.
        if self.buf[5] != header_check(kind, len_bytes) {
            self.buf.drain(..1);
            return Some(Err(LinkError::Checksum));
        }
        if !known_kind(kind) {
            self.buf.drain(..1);
            return Some(Err(LinkError::UnknownKind(kind)));
        }
        if len > MAX_PAYLOAD {
            self.buf.drain(..1);
            return Some(Err(LinkError::TooLarge(len)));
        }
        let total = HEADER_LEN + len + CRC_LEN;
        if self.buf.len() < total {
            return None;
        }
        let body_end = HEADER_LEN + len;
        let expected = u32::from_le_bytes(self.buf[body_end..total].try_into().unwrap());
        if crc32fast::hash(&self.buf[MAGIC.len()..body_end]) != expected {
            self.buf.drain(..1);
            return Some(Err(LinkError::Checksum));
        }
        let result = decode_payload(kind, &self.buf[HEADER_LEN..body_end]);
        self.buf.drain(..total);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> LinkConfig {
        LinkConfig {
            seq: 7,
            fps: 60,
            resolution: Some(CaptureResolution {
                width: 320,
                height: 180,
            }),
            processor: ProcessorConfig::default_tv(),
            display: Some("2".into()),
        }
    }

    fn samples(n: usize) -> Samples {
        Samples {
            config_seq: 7,
            frame_seq: 42,
            samples: (0..n).map(|i| [i as u8, (i * 2) as u8, 255]).collect(),
        }
    }

    fn all_messages() -> Vec<Message> {
        vec![
            Message::Hello(Hello::new("ambi-desk", "0.1.0")),
            Message::Config(config()),
            Message::Samples(samples(200)),
            Message::Status(DeskStatus {
                display: "Built-in Retina Display".into(),
                display_id: "1".into(),
                displays: vec![LinkDisplay {
                    id: "1".into(),
                    name: "Built-in Retina Display".into(),
                    width: 3024,
                    height: 1964,
                    primary: true,
                }],
                width: 320,
                height: 180,
                fps: 60,
                error: None,
            }),
        ]
    }

    fn decode_all(d: &mut Decoder) -> Vec<Result<Message, LinkError>> {
        std::iter::from_fn(|| d.next_message()).collect()
    }

    #[test]
    fn every_message_round_trips() {
        for message in all_messages() {
            let mut d = Decoder::new();
            d.push(&encode(&message).unwrap());
            assert_eq!(decode_all(&mut d), vec![Ok(message)]);
        }
    }

    #[test]
    fn frames_split_into_single_bytes_still_decode() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        for message in all_messages() {
            for byte in encode(&message).unwrap() {
                d.push(&[byte]);
                out.extend(decode_all(&mut d));
            }
        }
        assert_eq!(out, all_messages().into_iter().map(Ok).collect::<Vec<_>>());
    }

    #[test]
    fn skips_garbage_and_resyncs() {
        let good = Message::Samples(samples(4));
        let mut stream = b"noise A AP\x03".to_vec();
        stream.extend(encode(&good).unwrap());
        let mut d = Decoder::new();
        d.push(&stream);
        // The fake "AP" header fails its check byte at once, so the real
        // frame right behind it isn't swallowed as its payload.
        let out = decode_all(&mut d);
        assert_eq!(out, vec![Err(LinkError::Checksum), Ok(good)]);
    }

    #[test]
    fn corrupted_frame_is_dropped_and_the_next_one_decodes() {
        let mut first = encode(&Message::Samples(samples(4))).unwrap();
        first[HEADER_LEN + 2] ^= 0xFF; // inside the payload
        let second = Message::Hello(Hello::new("ambi-pi", "0.2.0"));
        let mut d = Decoder::new();
        d.push(&first);
        d.push(&encode(&second).unwrap());
        let out = decode_all(&mut d);
        assert!(out.contains(&Err(LinkError::Checksum)));
        assert_eq!(out.last(), Some(&Ok(second)));
    }

    #[test]
    fn oversized_samples_are_refused() {
        assert!(matches!(
            encode(&Message::Samples(samples(MAX_PAYLOAD / 3))),
            Err(LinkError::TooLarge(_))
        ));
    }

    #[test]
    fn sample_count_must_match_payload() {
        let mut payload = encode_samples(&samples(3)).unwrap();
        payload.pop();
        assert!(matches!(
            decode_samples(&payload),
            Err(LinkError::Payload(_))
        ));
    }

    #[test]
    fn trailing_half_magic_is_kept() {
        let frame = encode(&Message::Hello(Hello::new("ambi-pi", "1"))).unwrap();
        let mut d = Decoder::new();
        d.push(b"xyzA");
        assert_eq!(d.next_message(), None);
        d.push(&frame[1..]);
        assert!(matches!(d.next_message(), Some(Ok(Message::Hello(_)))));
    }
}
