//! Lifecycle tests driving the real `isma-lsp` binary over stdio: the exact
//! exchange the UI client (`lsp.rs`) performs, plus exit-code behaviour.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

fn frame(message: &str) -> String {
    format!("Content-Length: {}\r\n\r\n{}", message.len(), message)
}

/// Runs the binary with `input` on stdin (then EOF), returning (exit code,
/// stdout bytes).
fn run_server(input: &str) -> (i32, Vec<u8>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_isma-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn isma-lsp");
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    (output.status.code().unwrap(), output.stdout)
}

/// Reads one framed message from the server's stdout.
fn read_frame(stream: &mut impl Read) -> Option<String> {
    let mut headers = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if stream.read(&mut byte).unwrap() == 0 {
            return None;
        }
        headers.push(byte[0]);
        if headers.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let header = String::from_utf8_lossy(&headers[..headers.len() - 4]).into_owned();
    let content_length: usize = header.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("Content-Length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })?;
    let mut body = vec![0u8; content_length];
    stream.read_exact(&mut body).unwrap();
    Some(String::from_utf8(body).unwrap())
}

#[test]
fn ui_contract_exchange_initialize_didopen_semantictokens_shutdown_exit() {
    // The exact message shapes the UI client sends (see isma-ui lsp.rs):
    // initialize with clientInfo, initialized with `{}` params, didOpen at
    // version 1, semanticTokens/full, didClose, shutdown with `{}`, exit.
    let input = format!(
        "{}{}{}{}{}{}{}",
        frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{},"clientInfo":{"name":"isma-ui","version":"1.0"}}}"#
        ),
        frame(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#),
        frame(
            r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///isma/doc1.lisma","languageId":"lisma","version":1,"text":"const a = 1.5;\n// note"}}}"#
        ),
        frame(
            r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":"file:///isma/doc1.lisma"}}}"#
        ),
        frame(
            r#"{"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":"file:///isma/doc1.lisma"}}}"#
        ),
        frame(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"exit","params":{}}"#),
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_isma-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn isma-lsp");
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
        stdin.flush().unwrap();
    }
    let mut stdout = child.stdout.take().unwrap();

    // Response 1: initialize capabilities.
    let initialize = read_frame(&mut stdout).expect("initialize response");
    assert!(initialize.contains(r#""textDocumentSync":1"#));
    assert!(initialize.contains(r#""tokenTypes":["keyword","comment","number"]"#));
    assert!(initialize.contains(r#""name":"lisma-lsp""#));

    // Response 2: semantic tokens (initialized/didOpen/didClose get none).
    let tokens = read_frame(&mut stdout).expect("semantic tokens response");
    assert_eq!(
        tokens,
        r#"{"jsonrpc":"2.0","id":2,"result":{"data":[0,0,5,0,0,0,10,3,2,0,1,0,7,1,0]}}"#
    );

    // Response 3: shutdown → null.
    let shutdown = read_frame(&mut stdout).expect("shutdown response");
    assert!(shutdown.contains(r#""result":null"#));

    // No further frames; `exit` terminates the process.
    assert!(read_frame(&mut stdout).is_none());
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0), "shutdown then exit must exit 0");
}

#[test]
fn exit_without_shutdown_exits_nonzero() {
    let (code, _) = run_server(&frame(r#"{"jsonrpc":"2.0","method":"exit","params":{}}"#));
    assert_eq!(code, 1);
}

#[test]
fn shutdown_then_exit_exits_zero_via_batch() {
    let input = format!(
        "{}{}",
        frame(r#"{"jsonrpc":"2.0","id":1,"method":"shutdown","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"exit","params":{}}"#),
    );
    let (code, stdout) = run_server(&input);
    assert_eq!(code, 0);
    assert!(stdout.starts_with(b"Content-Length: "));
    assert!(String::from_utf8_lossy(&stdout).contains(r#""result":null"#));
}

#[test]
fn clean_eof_terminates_the_server() {
    // No `exit` at all: the server must stop when stdin closes.
    let (code, _) = run_server(&frame(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    ));
    assert_eq!(code, 0);
}
