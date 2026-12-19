//! LSP base-protocol framing: a UTF-8 JSON body preceded by header lines
//! terminated by an empty line, with the body length given by
//! `Content-Length` (bytes). Ports the Kotlin `protocol/LspMessages.kt`.

use std::io::{self, Read, Write};

use crate::json::{self, Value};

/// Reads one framed message; `Ok(None)` on clean EOF (or a header block
/// without `Content-Length`), matching the Kotlin server's stream shutdown.
pub fn read_message<R: Read>(input: &mut R) -> io::Result<Option<Value>> {
    let Some(headers) = read_headers(input)? else {
        return Ok(None);
    };
    let content_length = headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("Content-Length") {
            value.trim().parse::<usize>().ok()
        } else {
            None
        }
    });
    let Some(content_length) = content_length else {
        return Ok(None);
    };

    let mut body = vec![0u8; content_length];
    input.read_exact(&mut body)?;
    match std::str::from_utf8(&body) {
        Ok(text) => json::parse(text)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) => Err(io::Error::new(io::ErrorKind::InvalidData, e)),
    }
}

/// Reads header bytes up to and including the `\r\n\r\n` terminator.
fn read_headers<R: Read>(input: &mut R) -> io::Result<Option<String>> {
    const TERMINATOR: &[u8] = b"\r\n\r\n";
    let mut header: Vec<u8> = Vec::with_capacity(128);
    loop {
        let mut byte = [0u8; 1];
        if input.read(&mut byte)? == 0 {
            return Ok(None);
        }
        header.push(byte[0]);
        if header.ends_with(TERMINATOR) {
            // Lossy: header lines are ASCII by contract; never corrupts the body.
            return Ok(Some(
                String::from_utf8_lossy(&header[..header.len() - 4]).into_owned(),
            ));
        }
    }
}

/// Writes one framed message: `Content-Length` header, UTF-8 body, flush.
/// stdout carries the protocol only, so every write is flushed per message.
pub fn write_message<W: Write>(output: &mut W, body: &str) -> io::Result<()> {
    output.write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())?;
    output.write_all(body.as_bytes())?;
    output.flush()
}

/// Writes one framed message from a JSON value (convenience for the server).
pub fn write_value<W: Write>(output: &mut W, value: &Value) -> io::Result<()> {
    write_message(output, &value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The LSP 3.16 spec example (semantic-token integer encoding) as a full
    /// JSON-RPC response, framed and round-tripped.
    const SPEC_EXAMPLE: &str = r#"{"jsonrpc":"2.0","id":2,"result":{"data":[0,0,5,0,0,0,10,3,2,0,1,8,1,2,0,1,0,5,0,0,1,4,9,1,0,1,0,17,1,0,3,0,16,1,0]}}"#;

    #[test]
    fn round_trips_a_framed_message() {
        let mut buffer = Vec::new();
        write_value(&mut buffer, &json::parse(SPEC_EXAMPLE).unwrap()).unwrap();
        assert!(buffer.starts_with(b"Content-Length: "));
        let mut cursor = buffer.as_slice();
        let parsed = read_message(&mut cursor).unwrap().unwrap();
        assert_eq!(parsed, json::parse(SPEC_EXAMPLE).unwrap());
        // The whole buffer was consumed exactly.
        assert!(cursor.is_empty());
    }

    #[test]
    fn clean_eof_ends_the_stream() {
        let empty: &[u8] = &[];
        let mut cursor = empty;
        assert!(read_message(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn headers_without_content_length_end_the_stream() {
        let mut cursor: &[u8] = b"X-Other: 1\r\n\r\n";
        assert!(read_message(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn content_length_is_case_insensitive_and_ignores_other_headers() {
        let message = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
        let framed = format!(
            "content-length: {}\r\nX-Trace: x\r\n\r\n{}",
            message.len(),
            message
        );
        let mut cursor = framed.as_bytes();
        let parsed = read_message(&mut cursor).unwrap().unwrap();
        assert_eq!(parsed.get("method").unwrap().as_str(), Some("initialized"));
    }

    #[test]
    fn writes_header_body_and_flushes() {
        let mut buffer = Vec::new();
        write_message(&mut buffer, "{\"a\":1}").unwrap();
        assert_eq!(buffer, b"Content-Length: 7\r\n\r\n{\"a\":1}".to_vec());
    }
}
