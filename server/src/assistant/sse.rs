//! Server-sent events, read as they arrive (milestone M6-A; decisions in `docs/milestones/M6-assistant.md`). The parser takes the
//! bytes in whatever pieces the connection delivers them and returns an event when its blank line has come, so an event may be
//! split anywhere, even inside a multi-byte character. It follows the event-stream rules: a line ends with CRLF, LF or CR; a line
//! that starts with a colon is a comment; `event` and `data` are read, and `id`, `retry` and any other field are ignored; an
//! event with no data is not dispatched.

use std::str;

/// The longest line, and the longest data of one event, in bytes. A longer one is refused, so a stream cannot make the server
/// keep unbounded text in memory.
pub const MAX_EVENT_BYTES: usize = 1024 * 1024;

/// One event of the stream: its name (when the stream gave one) and its data, the data lines joined with line feeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// The stream is not event-stream text this parser accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SseError {
    /// A line, or the data of one event, is longer than [`MAX_EVENT_BYTES`].
    TooLong,
    /// A line is not UTF-8.
    NotUtf8,
}

/// Reads event-stream bytes. Feed it every piece of the stream, in order, to [`SseParser::push`].
#[derive(Debug, Default)]
pub struct SseParser {
    /// The bytes of the line being read, without its line end.
    line: Vec<u8>,
    /// The last byte was a CR, so a LF that follows it ends no line of its own.
    after_cr: bool,
    /// The `event` field of the event being read.
    event: Option<String>,
    /// The `data` fields of the event being read, each followed by a line feed.
    data: String,
    /// At least one `data` field came, so the event is dispatched at its blank line.
    has_data: bool,
}

impl SseParser {
    /// Reads the next piece of the stream and answers the events it completes, in order.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<SseEvent>, SseError> {
        let mut events = Vec::new();
        for &byte in bytes {
            match byte {
                b'\n' if self.after_cr => self.after_cr = false,
                b'\r' => {
                    self.after_cr = true;
                    self.end_line(&mut events)?;
                }
                b'\n' => {
                    self.after_cr = false;
                    self.end_line(&mut events)?;
                }
                _ => {
                    self.after_cr = false;
                    if self.line.len() >= MAX_EVENT_BYTES {
                        return Err(SseError::TooLong);
                    }
                    self.line.push(byte);
                }
            }
        }
        Ok(events)
    }

    /// Handles one complete line.
    fn end_line(&mut self, events: &mut Vec<SseEvent>) -> Result<(), SseError> {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            self.dispatch(events);
            return Ok(());
        }
        if line.first() == Some(&b':') {
            return Ok(());
        }
        let text = str::from_utf8(&line).map_err(|_| SseError::NotUtf8)?;
        let (field, value) = match text.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (text, ""),
        };
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => {
                if self.data.len() + value.len() + 1 > MAX_EVENT_BYTES {
                    return Err(SseError::TooLong);
                }
                self.data.push_str(value);
                self.data.push('\n');
                self.has_data = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// Ends the event being read. An event with data is dispatched; every field is reset either way.
    fn dispatch(&mut self, events: &mut Vec<SseEvent>) {
        let event = self.event.take();
        let mut data = std::mem::take(&mut self.data);
        if self.has_data {
            data.pop();
            events.push(SseEvent { event, data });
        }
        self.has_data = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events_of(pieces: &[&[u8]]) -> Result<Vec<SseEvent>, SseError> {
        let mut parser = SseParser::default();
        let mut events = Vec::new();
        for piece in pieces {
            events.extend(parser.push(piece)?);
        }
        Ok(events)
    }

    fn event(name: Option<&str>, data: &str) -> SseEvent {
        SseEvent {
            event: name.map(str::to_owned),
            data: data.to_owned(),
        }
    }

    #[test]
    fn an_event_is_dispatched_at_its_blank_line() {
        let before = events_of(&[b"event: ping\ndata: {\"type\":\"ping\"}\n"]).expect("no error");
        assert!(before.is_empty(), "the blank line has not come yet");

        let after = events_of(&[b"event: ping\ndata: {\"type\":\"ping\"}\n\n"]).expect("no error");
        assert_eq!(after, vec![event(Some("ping"), "{\"type\":\"ping\"}")]);
    }

    #[test]
    fn the_events_do_not_depend_on_where_the_pieces_are_cut() {
        let text = "event: a\ndata: {\"text\":\"ö€\"}\n\n: comment\n\r\nevent: b\r\ndata: x\r\ndata: y\r\n\r\n\rdata: z\r\r";
        let bytes = text.as_bytes();
        let whole = events_of(&[bytes]).expect("no error");
        assert_eq!(
            whole,
            vec![
                event(Some("a"), "{\"text\":\"ö€\"}"),
                event(Some("b"), "x\ny"),
                event(None, "z"),
            ]
        );
        for cut in 0..=bytes.len() {
            let (head, tail) = bytes.split_at(cut);
            assert_eq!(
                events_of(&[head, tail]).expect("no error"),
                whole,
                "the stream cut at byte {cut}"
            );
        }
    }

    #[test]
    fn comments_unknown_fields_and_events_without_data_are_skipped() {
        let events = events_of(&[
            b": keep-alive\n\nid: 7\nretry: 100\nevent: lonely\n\nunknown: x\ndata: kept\n\n",
        ])
        .expect("no error");
        assert_eq!(events, vec![event(None, "kept")]);
    }

    #[test]
    fn data_lines_are_joined_and_one_leading_space_is_dropped() {
        let events = events_of(&[b"data:first\ndata:  second\n\n"]).expect("no error");
        assert_eq!(events, vec![event(None, "first\n second")]);
    }

    #[test]
    fn an_unfinished_event_is_not_dispatched() {
        assert!(events_of(&[b"data: half\n"]).expect("no error").is_empty());
    }

    #[test]
    fn a_line_longer_than_the_limit_is_refused() {
        let long = vec![b'a'; MAX_EVENT_BYTES + 1];
        assert_eq!(events_of(&[&long]), Err(SseError::TooLong));
    }

    #[test]
    fn data_longer_than_the_limit_is_refused_across_lines() {
        let line = format!("data: {}\n", "x".repeat(600 * 1024));
        assert_eq!(
            events_of(&[line.as_bytes(), line.as_bytes()]),
            Err(SseError::TooLong)
        );
    }

    #[test]
    fn a_line_that_is_not_utf8_is_refused() {
        assert_eq!(events_of(&[b"data: \xff\n\n"]), Err(SseError::NotUtf8));
    }
}
