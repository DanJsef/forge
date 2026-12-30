//! Large agent_end transcripts repeat messages already delivered by individual events.
use serde::{
    Deserialize,
    de::{IgnoredAny, MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::io::{self, BufRead, BufReader, Read};

const MAX_TRANSCRIPT: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentEnd {
    #[serde(rename = "type")]
    kind: String,
    // Zero-sized markers require an array without retaining the message contents.
    #[serde(rename = "messages")]
    _messages: Vec<IgnoredAny>,
    #[serde(rename = "willRetry")]
    will_retry: bool,
}

struct AgentEndObject;

impl<'de> Visitor<'de> for AgentEndObject {
    type Value = AgentEnd;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a native agent_end object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<AgentEnd, A::Error> {
        AgentEnd::deserialize(MapAccessDeserializer::new(map))
    }
}

pub(super) fn compact_agent_end(prefix: Vec<u8>, reader: &mut impl BufRead) -> Option<String> {
    // Bound total input as well as memory; no arbitrary-size native record is admitted.
    let remainder = RecordRemainder {
        reader,
        finished: prefix.last() == Some(&b'\n'),
    };
    let input = io::Cursor::new(prefix).chain(remainder).take(MAX_TRANSCRIPT + 1);
    let mut input = BufReader::new(Utf8Reader {
        reader: input,
        pending: Vec::new(),
    });
    let mut decoder = serde_json::Deserializer::from_reader(&mut input);
    let event = serde::Deserializer::deserialize_map(&mut decoder, AgentEndObject).ok()?;
    decoder.end().ok()?;
    if event.kind != "agent_end" || input.get_ref().reader.limit() == 0 {
        return None;
    }
    Some(serde_json::json!({"type":"agent_end", "willRetry":event.will_retry}).to_string())
}

// serde's IgnoredAny validates JSON syntax but does not validate UTF-8 inside skipped strings.
struct Utf8Reader<R> {
    reader: R,
    pending: Vec<u8>,
}

impl<R: Read> Read for Utf8Reader<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(output)?;
        self.pending.extend_from_slice(&output[..count]);
        match std::str::from_utf8(&self.pending) {
            Ok(_) => self.pending.clear(),
            Err(error) if error.error_len().is_none() && count > 0 => {
                self.pending.drain(..error.valid_up_to());
            }
            Err(_) => {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid UTF-8 in Pi record"));
            }
        }
        Ok(count)
    }
}

// Keep JSON decoding within this LF-delimited record, including malformed/trailing data.
struct RecordRemainder<'a, R> {
    reader: &'a mut R,
    finished: bool,
}

impl<R: BufRead> Read for RecordRemainder<'_, R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.finished || output.is_empty() {
            return Ok(0);
        }
        let buffered = self.reader.fill_buf()?;
        let count = buffered.len().min(output.len());
        let count = match buffered[..count].iter().position(|byte| *byte == b'\n') {
            Some(index) => {
                self.finished = true;
                index + 1
            }
            None => count,
        };
        output[..count].copy_from_slice(&buffered[..count]);
        self.reader.consume(count);
        Ok(count)
    }
}
