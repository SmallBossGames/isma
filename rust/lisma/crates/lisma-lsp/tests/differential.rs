//! Differential test: the Rust server's semantic tokens must equal the Kotlin
//! `isma-lsp` server's over the whole `e2e-tests/models/*.lisma` corpus.
//!
//! The golden `tests/golden/corpus.semtokens.json` is frozen output of the
//! Kotlin server (built with `./gradlew :lisma-compiler:lisma-lsp:installDist`,
//! driven over stdio the same way `lsp_diff.py` does: initialize → per model
//! didOpen + semanticTokens/full). Verified identical between the Kotlin and
//! Rust servers over all 36 models on 2026-12-19. Regenerate it from the
//! Kotlin server if the grammar or the corpus changes; until then it is the
//! parity reference.

use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[test]
fn semantic_tokens_match_kotlin_server_over_corpus() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let golden_path = manifest.join("tests/golden/corpus.semtokens.json");
    let corpus_dir = manifest.join("../../../../e2e-tests/models");

    assert!(
        corpus_dir.is_dir(),
        "corpus dir not found: {}",
        corpus_dir.display()
    );

    let golden_text = fs::read_to_string(&golden_path).expect("golden readable");
    let golden: Golden = serde_lite::parse(&golden_text);

    let mut models: Vec<PathBuf> = fs::read_dir(&corpus_dir)
        .expect("corpus dir readable")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "lisma"))
        .collect();
    models.sort();
    assert!(!models.is_empty(), "no models found in corpus");

    let mut child = Command::new(env!("CARGO_BIN_EXE_isma-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn isma-lsp");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    );
    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#,
    );
    read_frame(&mut stdout); // initialize response

    for model in &models {
        let name = model.file_name().unwrap().to_string_lossy().into_owned();
        let text =
            fs::read_to_string(model).unwrap_or_else(|e| panic!("read {}: {e}", model.display()));
        let uri = format!("file:///diff/{name}");
        let did_open = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"__URI__","languageId":"lisma","version":1,"text":__TEXT__}}}"#
            .replace("__URI__", &uri)
            .replace("__TEXT__", &json_string(&text));
        send(&mut stdin, &did_open);
        send(
            &mut stdin,
            &format!(
                r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/semanticTokens/full","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
            ),
        );
        let response = read_frame(&mut stdout);
        let actual = extract_data(&response);
        let expected = golden
            .get(&name)
            .unwrap_or_else(|| panic!("no golden entry for {name}"));
        assert_eq!(
            expected, &actual,
            "semantic tokens differ from the Kotlin server for {name}"
        );
    }

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":3,"method":"shutdown","params":{}}"#,
    );
    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","method":"exit","params":{}}"#,
    );
    drop(stdin);
    let status = child.wait().expect("wait for server");
    assert_eq!(status.code(), Some(0));
}

// -- Minimal helpers: no JSON crate, just enough for this test -------------

/// The golden shape: `{"<model>.lisma": [ints]}`.
struct Golden(Vec<(String, Vec<i64>)>);

impl Golden {
    fn get(&self, key: &str) -> Option<&Vec<i64>> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

mod serde_lite {
    use super::Golden;

    /// Parses the golden's flat two-level shape: objects of name → int array.
    pub fn parse(text: &str) -> Golden {
        let text = text.trim();
        assert!(
            text.starts_with('{') && text.ends_with('}'),
            "golden must be an object"
        );
        let inner = &text[1..text.len() - 1];
        let mut entries = Vec::new();
        let mut rest = inner.trim();
        while !rest.is_empty() {
            assert!(
                rest.starts_with('"'),
                "golden entry must start with a quoted key"
            );
            let key_end = find_closing_quote(rest, 1).expect("key quoted");
            let key = rest[1..key_end].to_string();
            rest = rest[key_end + 1..].trim_start();
            assert!(rest.starts_with(':'), "expected ':' after golden key");
            rest = rest[1..].trim_start();
            assert!(rest.starts_with('['), "golden value must be an array");
            let array_end = rest.find(']').expect("array closed");
            let ints: Vec<i64> = rest[1..array_end]
                .split(',')
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().parse().expect("golden int"))
                .collect();
            entries.push((key, ints));
            rest = rest[array_end + 1..].trim_start();
            if let Some(stripped) = rest.strip_prefix(',') {
                rest = stripped.trim_start();
            }
        }
        Golden(entries)
    }

    fn find_closing_quote(s: &str, from: usize) -> Option<usize> {
        s[from..].find('"').map(|i| i + from)
    }
}

/// Escapes `s` as a JSON string (the corpus is UTF-8 text; escapes beyond the
/// common ones are emitted as \uXXXX).
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn send(stdin: &mut impl Write, message: &str) {
    let body = message.as_bytes();
    write!(stdin, "Content-Length: {}\r\n\r\n", body.len())
        .and_then(|_| stdin.write_all(body))
        .and_then(|_| stdin.flush())
        .expect("write to server stdin");
}

fn read_frame(stream: &mut impl Read) -> String {
    let mut headers = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if stream.read(&mut byte).expect("read header") == 0 {
            panic!("server closed stdout before sending a response");
        }
        headers.push(byte[0]);
        if headers.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let header = String::from_utf8_lossy(&headers[..headers.len() - 4]).into_owned();
    let content_length: usize = header
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("Content-Length") {
                value.trim().parse().ok()
            } else {
                None
            }
        })
        .expect("Content-Length header");
    let mut body = vec![0u8; content_length];
    stream.read_exact(&mut body).expect("read body");
    String::from_utf8(body).expect("UTF-8 body")
}

/// Extracts the flat integer array after `"data":[` in the server's response.
/// The response shape is the server's own (`{"jsonrpc":...,"result":{"data":[…]}}`),
/// so a literal scan is exact.
fn extract_data(response: &str) -> Vec<i64> {
    let start = response
        .find("\"data\":[")
        .map(|i| i + "\"data\":[".len())
        .expect("data array in response");
    let end = response[start..].find(']').expect("data array closed") + start;
    response[start..end]
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().parse().expect("data int"))
        .collect()
}
