//! The live stream's wire format, apart from the connection that carries it
//! (live.rs): SSE blocks split out of a byte stream, each data field's
//! base64(gzip(…)) undone, and the block read as what its `event:` name says.
//!
//! One connection (`/api/v1/sse`) carries every topic; the event name is the
//! topic:
//!
//!   trem.rts.v1        JSON, the station frame (rts_frame.rs)
//!   trem.intensity.v1  TREM XML (intensity.rs)
//!   eq.eew.v1          JSON array, every EEW in force — a full snapshot that
//!                      replaces the last one
//!   eq.report.v1       JSON `{ reason, data }`, one earthquake report
//!
//! and the server's own: `info` (the greeting, plain JSON), `unsubscribed`
//! (one topic stopped, plain JSON), `close` (it is closing, plain text), and
//! `: ping <unix s>` comment lines.

use std::borrow::Cow;
use std::io::Read;

use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine as _;
use serde_json::{Map, Value};

pub const RTS: &str = "trem.rts.v1";
pub const INTENSITY: &str = "trem.intensity.v1";
pub const EEW: &str = "eq.eew.v1";
pub const REPORT: &str = "eq.report.v1";

/// What the app subscribes to, in one connection.
pub const TOPICS: [&str; 4] = [INTENSITY, EEW, REPORT, RTS];

/// One SSE block.
#[derive(Debug, Default, PartialEq)]
pub struct Frame {
    pub event: Option<String>,
    pub data: String,
    /// A `:` comment line — the server's `: ping <unix s>` heartbeat.
    pub comment: Option<String>,
}

impl Frame {
    pub fn parse(block: &str) -> Self {
        let mut frame = Frame::default();
        let mut data: Vec<&str> = Vec::new();
        for line in block.split('\n').filter(|line| !line.is_empty()) {
            if let Some(comment) = line.strip_prefix(':') {
                frame.comment = Some(comment.trim().to_string());
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => frame.event = Some(value.to_string()),
                "data" => data.push(value),
                _ => {}
            }
        }
        frame.data = data.join("\n");
        frame
    }

    /// Its event name; an unnamed one with data is a `message`.
    pub fn kind(&self) -> &str {
        self.event.as_deref().unwrap_or("message")
    }

    /// Whether it carries more than a comment.
    pub fn speaks(&self) -> bool {
        self.event.is_some() || !self.data.is_empty()
    }
}

/// Splits a byte stream into SSE frames, holding a partial one for the next chunk.
#[derive(Default)]
pub struct FrameReader {
    buffer: Vec<u8>,
}

impl FrameReader {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Frame> {
        // The blank line may straddle two chunks.
        let mut from = self.buffer.len().saturating_sub(1);
        self.buffer
            .extend(chunk.iter().copied().filter(|&b| b != b'\r'));
        let mut frames = Vec::new();
        let mut start = 0;
        while let Some(at) = self.buffer[from..].windows(2).position(|w| w == b"\n\n") {
            let end = from + at;
            frames.push(Frame::parse(&String::from_utf8_lossy(
                &self.buffer[start..end],
            )));
            start = end + 2;
            from = start;
        }
        self.buffer.drain(..start);
        frames
    }
}

/// A data field of the stream: base64 of gzip of the payload. A field that is
/// not — plain JSON, as the server's own events are — comes back as is.
pub fn decode_payload(data: &str) -> Result<Cow<'_, str>, String> {
    // Unpadded base64 is taken as well.
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let compact: Cow<str> = if data.contains(char::is_whitespace) {
        data.split_whitespace().collect::<String>().into()
    } else {
        data.into()
    };
    match LENIENT.decode(compact.as_bytes()) {
        Ok(bytes) if bytes.starts_with(&[0x1f, 0x8b]) => {
            let mut text = String::new();
            flate2::read::GzDecoder::new(&bytes[..])
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            Ok(text.into())
        }
        _ => Ok(data.into()),
    }
}

/// The `info` greeting: the node, the topics granted, and why any were not.
#[derive(Debug, Default, PartialEq)]
pub struct Greeting {
    pub location: Option<String>,
    pub topics: Option<Vec<String>>,
    pub denied: Vec<(String, String)>,
}

impl Greeting {
    fn read(raw: &str) -> Option<Self> {
        let value: Map<String, Value> = serde_json::from_str(raw).ok()?;
        let string = |v: &Value| v.as_str().map(str::to_string);
        let denied = value.get("denied").and_then(Value::as_object);
        Some(Self {
            location: value.get("location").and_then(string),
            topics: value
                .get("topics")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(string).collect()),
            denied: denied
                .into_iter()
                .flatten()
                .map(|(topic, why)| (topic.clone(), string(why).unwrap_or_default()))
                .collect(),
        })
    }
}

/// What a frame says.
#[derive(Debug, PartialEq)]
pub enum Message {
    /// The greeting, read (`None` when it is not JSON), and verbatim.
    Info(Option<Greeting>, String),
    Rts(Map<String, Value>),
    /// TREM XML.
    Intensity(String),
    /// The EEWs in force: replaces the previous list.
    Eew(Value),
    /// One earthquake report, unchecked.
    Report {
        reason: i64,
        data: Value,
    },
    /// One topic stopped; the others carry on.
    Unsubscribed(Option<String>, String),
    /// The server is closing the connection.
    Close(String),
    /// An event this app does not know.
    Unknown(String),
    /// A known topic whose payload could not be read.
    Bad(String, String),
}

impl Message {
    /// Reads a frame that [`Frame::speaks`].
    pub fn read(frame: Frame) -> Self {
        let event = frame.event.unwrap_or_else(|| "message".into());
        match event.as_str() {
            "info" => return Self::Info(Greeting::read(&frame.data), frame.data),
            "unsubscribed" => {
                let value: Value = serde_json::from_str(&frame.data).unwrap_or(Value::Null);
                let field = |name: &str| value[name].as_str().map(str::to_string);
                let reason = field("reason").unwrap_or(frame.data);
                return Self::Unsubscribed(field("topic"), reason);
            }
            "close" => return Self::Close(frame.data),
            RTS | INTENSITY | EEW | REPORT => {}
            _ => return Self::Unknown(event),
        }
        let text = match decode_payload(&frame.data) {
            Ok(text) => text,
            Err(e) => return Self::Bad(event, e),
        };
        if event == INTENSITY {
            return Self::Intensity(text.into_owned());
        }
        let value: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(e) => return Self::Bad(event, e.to_string()),
        };
        match (event.as_str(), value) {
            (RTS, Value::Object(payload)) => Self::Rts(payload),
            (RTS, _) => Self::Bad(event, "not a station frame".into()),
            (EEW, list @ Value::Array(_)) => Self::Eew(list),
            (EEW, _) => Self::Bad(event, "not a list of EEWs".into()),
            (_, Value::Object(mut message)) => {
                let reason = message.get("reason").and_then(Value::as_f64);
                match (reason, message.remove("data")) {
                    (Some(reason), Some(data)) if data.is_object() => Self::Report {
                        reason: reason as i64,
                        data,
                    },
                    _ => Self::Bad(event, "not a report message".into()),
                }
            }
            _ => Self::Bad(event, "not a report message".into()),
        }
    }
}

/// Frames as the SSE server writes them, for the tests. Every value here is
/// made up; nothing is fetched.
#[cfg(test)]
pub mod fixtures {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    pub const XML: &str = concat!(
        "<Report><Head><EventID>20260917120000</EventID><InfoType>發表</InfoType><Serial>1</Serial></Head>",
        r#"<Body><Area level="2"><Town code="970"/></Area><Area level="1"><Town code="972"/><Town code="973"/></Area></Body></Report>"#
    );

    pub fn gzip(text: &str) -> Vec<u8> {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(text.as_bytes()).unwrap();
        gz.finish().unwrap()
    }

    /// base64(gzip(text)), as the server writes every topic's data field.
    pub fn packed(text: impl ToString) -> String {
        base64::engine::general_purpose::STANDARD.encode(gzip(&text.to_string()))
    }

    pub fn block(event: &str, data: &str) -> String {
        format!("event: {event}\ndata: {data}\n\n")
    }

    pub fn greeting() -> Value {
        json!({"location": "lb-test", "topics": [EEW, INTENSITY, REPORT, RTS], "anonymous": true})
    }

    /// A station frame: one alerting station, one quiet.
    pub fn rts() -> Value {
        json!({"source": "core-test", "ts": 1_790_000_000_000i64, "eq": [],
               "stations": {"117825C": {"i": 2.1, "pga": 3.5, "alert": 1}, "11336952": {"i": -0.3, "pga": 0.4}}})
    }

    /// An EEW snapshot: the whole list in force.
    pub fn eews() -> Value {
        json!([{"author": "cwa", "id": "1150001", "serial": 2, "status": 0, "final": 0,
                "eq": {"time": 1_790_000_000_000i64, "lon": 121.5, "lat": 23.9, "depth": 10, "mag": 5.1,
                       "loc": "花蓮縣近海", "max": 4},
                "time": 1_790_000_012_000i64}])
    }

    /// One report's `data`, as eq.report.v1 carries it.
    pub fn report() -> Value {
        json!({
            "id": "115079-2026-1109-122157", "lat": 23.62, "lon": 120.66, "depth": 10.5,
            "loc": "雲林縣政府東南東方  23.2  公里 (位於雲林縣古坑鄉)", "mag": 4.2, "time": 1_794_198_117_000i64,
            "list": {
                "雲林縣": {"int": 3, "town": {"草嶺": {"lat": 23.6, "lon": 120.68, "int": 3}}},
                "嘉義縣": {"int": 2, "town": {"阿里山": {"lat": 23.5, "lon": 120.8, "int": 2}}},
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use serde_json::json;

    fn read(event: &str, data: &str) -> Message {
        Message::read(Frame {
            event: Some(event.into()),
            data: data.into(),
            comment: None,
        })
    }

    #[test]
    fn a_block_has_an_event_data_and_a_comment() {
        let f = Frame::parse("event: eq.eew.v1\ndata: abc");
        assert_eq!((f.kind(), f.data.as_str()), ("eq.eew.v1", "abc"));
        let ping = Frame::parse(": ping 1790000000");
        assert_eq!(ping.comment.as_deref(), Some("ping 1790000000"));
        assert!(!ping.speaks());
        assert_eq!(Frame::parse("data: a\ndata: b").data, "a\nb");
        // `retry:` and `id:` carry nothing the app reads.
        assert_eq!(Frame::parse("retry: 3000"), Frame::default());
    }

    #[test]
    fn blocks_split_anywhere_with_crlf_line_ends() {
        let wire = "retry: 3000\r\n\r\nevent: info\r\ndata: 臺灣\r\n\r\n: ping 1\r\n\r\nevent: trem.rts.v1\r\ndata: QUJD\r\n\r\n";
        for size in [1, 2, 7, wire.len()] {
            let mut reader = FrameReader::default();
            let out: Vec<Frame> = wire
                .as_bytes()
                .chunks(size)
                .flat_map(|chunk| reader.push(chunk))
                .collect();
            let kinds: Vec<&str> = out
                .iter()
                .map(|f| f.event.as_deref().or(f.comment.as_deref()).unwrap_or(""))
                .collect();
            assert_eq!(kinds, ["", "info", "ping 1", "trem.rts.v1"]);
            assert_eq!(
                (out[1].data.as_str(), out[3].data.as_str()),
                ("臺灣", "QUJD")
            );
        }
    }

    #[test]
    fn a_payload_is_unpacked_or_taken_as_it_is() {
        assert_eq!(
            decode_payload(&packed("臺灣 <XML/>")).unwrap(),
            "臺灣 <XML/>"
        );
        let long = "x".repeat(200);
        let b64 = packed(&long);
        assert_eq!(
            decode_payload(&format!("{}\n{}", &b64[..10], &b64[10..])).unwrap(),
            long
        );
        assert_eq!(
            decode_payload(r#"[{"id":"1"}]"#).unwrap(),
            r#"[{"id":"1"}]"#
        );
        assert_eq!(decode_payload("QUJD").unwrap(), "QUJD"); // "ABC"
        let bytes = gzip(&rts().to_string());
        let cut = base64::engine::general_purpose::STANDARD.encode(&bytes[..bytes.len() - 12]);
        assert!(decode_payload(&cut).is_err());
    }

    #[test]
    fn every_topic_reads_as_its_own_message() {
        let Message::Rts(payload) = read(RTS, &packed(rts())) else {
            panic!("not a station frame");
        };
        assert_eq!(Value::Object(payload), rts());
        assert_eq!(
            read(INTENSITY, &packed(XML)),
            Message::Intensity(XML.into())
        );
        assert_eq!(read(EEW, &packed(eews())), Message::Eew(eews()));
        assert_eq!(read(EEW, &packed("[]")), Message::Eew(json!([])));
        let message = json!({"reason": 0, "data": report()});
        assert_eq!(
            read(REPORT, &packed(message)),
            Message::Report {
                reason: 0,
                data: report()
            }
        );
        assert_eq!(read("new.v9", "x"), Message::Unknown("new.v9".into()));
        assert_eq!(read("close", "bye"), Message::Close("bye".into()));
    }

    #[test]
    fn an_unreadable_payload_is_bad() {
        let cut = base64::engine::general_purpose::STANDARD.encode(&gzip("[]")[..8]);
        for (topic, data) in [
            (EEW, packed(json!({"id": "x"}))),
            (REPORT, packed(json!({"data": report()}))),
            (REPORT, packed(json!({"reason": 1, "data": null}))),
            (RTS, packed("not json")),
            (RTS, packed("[]")),
            (EEW, cut),
        ] {
            assert!(matches!(read(topic, &data), Message::Bad(t, _) if t == topic));
        }
    }

    #[test]
    fn the_servers_own_words() {
        let raw = json!({"location": "lb", "topics": [RTS], "denied": {REPORT: "quota exceeded"}});
        let Message::Info(Some(g), text) = read("info", &raw.to_string()) else {
            panic!("no greeting");
        };
        assert_eq!(text, raw.to_string());
        assert_eq!(g.topics, Some(vec![RTS.to_string()]));
        assert_eq!(
            g.denied,
            [(REPORT.to_string(), "quota exceeded".to_string())]
        );
        assert_eq!(read("info", "hello"), Message::Info(None, "hello".into()));
        assert_eq!(
            read(
                "unsubscribed",
                r#"{"topic":"trem.rts.v1","reason":"quota"}"#
            ),
            Message::Unsubscribed(Some(RTS.into()), "quota".into())
        );
        assert_eq!(
            read("unsubscribed", "gone"),
            Message::Unsubscribed(None, "gone".into())
        );
    }
}
