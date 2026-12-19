//! Minimal LSP server: lifecycle, full document sync, pull-model semantic
//! tokens. Ports the Kotlin `protocol/LspServer.kt`.
//!
//! Extension model: new request features are added as [`LspServer::handle`]
//! branches backed by [`crate::service`]; server-to-client push features
//! (e.g. publishDiagnostics) go through [`LspServer::send_notification`].

use std::collections::HashMap;
use std::io::{Read, Write};

use crate::framing::{read_message, write_value};
use crate::json::Value;
use crate::service;
use crate::tokens::{LSP_TOKEN_LEGEND, encode};

const EXIT_NORMAL: i32 = 0;
const EXIT_AFTER_FAILURE: i32 = 1;
const METHOD_NOT_FOUND: i64 = -32601;
const TEXT_DOCUMENT_SYNC_FULL: i64 = 1;
const SERVER_NAME: &str = "lisma-lsp";
const SERVER_VERSION: &str = "1.0.0";

pub struct LspServer<R, W> {
    input: R,
    output: W,
    documents: HashMap<String, String>,
    shutdown_requested: bool,
}

impl<R: Read, W: Write> LspServer<R, W> {
    pub fn new(input: R, output: W) -> Self {
        Self {
            input,
            output,
            documents: HashMap::new(),
            shutdown_requested: false,
        }
    }

    /// Blocking dispatch loop; returns when the input stream closes.
    ///
    /// A malformed message (invalid JSON body) is logged to stderr and
    /// skipped rather than killing the server: the UI client is latency-
    /// sensitive and resident, and one corrupt frame should not take the
    /// session down (the Kotlin server would propagate the parse exception;
    /// the UI never sends malformed frames, so this only affects robustness).
    pub fn run(&mut self) {
        loop {
            match read_message(&mut self.input) {
                Ok(Some(message)) => self.handle(&message),
                Ok(None) => break,
                Err(error) => {
                    eprintln!("isma-lsp: malformed message: {error}");
                    // Keep the loop only if the stream is still usable; an IO
                    // error means the peer is gone.
                    if error.kind() == std::io::ErrorKind::InvalidData {
                        continue;
                    }
                    break;
                }
            }
        }
    }

    fn handle(&mut self, message: &Value) {
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return;
        };
        let id = message.get("id");
        let params = message.get("params").unwrap_or(&Value::Null);

        match method {
            "initialize" => self.respond(id, &initialize_result()),
            "initialized" => {}
            "shutdown" => {
                self.shutdown_requested = true;
                self.respond(id, &Value::Null);
            }
            "exit" => std::process::exit(if self.shutdown_requested {
                EXIT_NORMAL
            } else {
                EXIT_AFTER_FAILURE
            }),

            "textDocument/didOpen" => {
                let Some(document) = params.get("textDocument") else {
                    return;
                };
                let Some(uri) = document.get("uri").and_then(Value::as_str) else {
                    return;
                };
                let text = document
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                self.documents.insert(uri.to_string(), text.to_string());
            }
            "textDocument/didChange" => {
                let Some(document) = params.get("textDocument") else {
                    return;
                };
                let Some(uri) = document.get("uri").and_then(Value::as_str) else {
                    return;
                };
                // Full-document sync: the last change wins (Kotlin parity).
                let Some(change) = params
                    .get("contentChanges")
                    .and_then(Value::as_array)
                    .and_then(|changes| changes.last())
                else {
                    return;
                };
                let text = change
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                self.documents.insert(uri.to_string(), text.to_string());
            }
            "textDocument/didClose" => {
                let Some(uri) = params
                    .get("textDocument")
                    .and_then(|document| document.get("uri"))
                    .and_then(Value::as_str)
                else {
                    return;
                };
                self.documents.remove(uri);
            }

            "textDocument/semanticTokens/full" => {
                let Some(uri) = params
                    .get("textDocument")
                    .and_then(|document| document.get("uri"))
                    .and_then(Value::as_str)
                else {
                    return;
                };
                let text = self
                    .documents
                    .get(uri)
                    .map(String::as_str)
                    .unwrap_or_default();
                let data = encode(&service::semantic_tokens(text));
                self.respond(
                    id,
                    &Value::Object(vec![(
                        "data".to_string(),
                        Value::Array(data.into_iter().map(Value::Int).collect()),
                    )]),
                );
            }

            _ => {
                if id.is_some() {
                    self.respond_error(
                        id,
                        METHOD_NOT_FOUND,
                        &format!("Method not found: {method}"),
                    );
                }
            }
        }
    }

    fn respond(&mut self, id: Option<&Value>, result: &Value) {
        let Some(id) = id else { return };
        let _ = write_value(
            &mut self.output,
            &Value::Object(vec![
                ("jsonrpc".to_string(), Value::Str("2.0".to_string())),
                ("id".to_string(), id.clone()),
                ("result".to_string(), result.clone()),
            ]),
        );
    }

    fn respond_error(&mut self, id: Option<&Value>, code: i64, message: &str) {
        let Some(id) = id else { return };
        let _ = write_value(
            &mut self.output,
            &Value::Object(vec![
                ("jsonrpc".to_string(), Value::Str("2.0".to_string())),
                ("id".to_string(), id.clone()),
                (
                    "error".to_string(),
                    Value::Object(vec![
                        ("code".to_string(), Value::Int(code)),
                        ("message".to_string(), Value::Str(message.to_string())),
                    ]),
                ),
            ]),
        );
    }

    /// Server-to-client notification hook (future push features).
    #[allow(dead_code)]
    pub fn send_notification(&mut self, method: &str, params: &Value) {
        let _ = write_value(
            &mut self.output,
            &Value::Object(vec![
                ("jsonrpc".to_string(), Value::Str("2.0".to_string())),
                ("method".to_string(), Value::Str(method.to_string())),
                ("params".to_string(), params.clone()),
            ]),
        );
    }
}

fn initialize_result() -> Value {
    Value::Object(vec![
        (
            "capabilities".to_string(),
            Value::Object(vec![
                (
                    "textDocumentSync".to_string(),
                    Value::Int(TEXT_DOCUMENT_SYNC_FULL),
                ),
                (
                    "semanticTokensProvider".to_string(),
                    Value::Object(vec![
                        (
                            "legend".to_string(),
                            Value::Object(vec![
                                (
                                    "tokenTypes".to_string(),
                                    Value::Array(
                                        LSP_TOKEN_LEGEND
                                            .iter()
                                            .map(|name| Value::Str((*name).to_string()))
                                            .collect(),
                                    ),
                                ),
                                ("tokenModifiers".to_string(), Value::Array(vec![])),
                            ]),
                        ),
                        ("full".to_string(), Value::Object(vec![])),
                    ]),
                ),
            ]),
        ),
        (
            "serverInfo".to_string(),
            Value::Object(vec![
                ("name".to_string(), Value::Str(SERVER_NAME.to_string())),
                (
                    "version".to_string(),
                    Value::Str(SERVER_VERSION.to_string()),
                ),
            ]),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::DecodedSemanticToken;

    /// Drives the server synchronously: every message is pre-framed into the
    /// input, `run()` processes all of them until EOF, and the responses are
    /// decoded from the output buffer. The server is single-threaded and
    /// synchronous, so batching cannot reorder anything.
    fn drive(messages: &[String]) -> Vec<Value> {
        let mut input = String::new();
        for message in messages {
            input.push_str(&format!(
                "Content-Length: {}\r\n\r\n{}",
                message.len(),
                message
            ));
        }
        let mut output = Vec::new();
        LspServer::new(input.as_bytes(), &mut output).run();
        decode_frames(&output)
    }

    fn decode_frames(buffer: &[u8]) -> Vec<Value> {
        let mut cursor = buffer;
        let mut frames = Vec::new();
        while let Ok(Some(frame)) = read_message(&mut cursor) {
            frames.push(frame);
        }
        frames
    }

    fn send(method: &str, id: Option<i64>, params: Value) -> String {
        let mut message = vec![
            ("jsonrpc".to_string(), Value::Str("2.0".to_string())),
            ("method".to_string(), Value::Str(method.to_string())),
        ];
        if let Some(id) = id {
            message.insert(1, ("id".to_string(), Value::Int(id)));
        }
        message.push(("params".to_string(), params));
        Value::Object(message).to_string()
    }

    fn request(method: &str, id: i64) -> String {
        send(method, Some(id), Value::Object(vec![]))
    }

    fn open_document(uri: &str, text: &str, version: i64) -> String {
        send(
            "textDocument/didOpen",
            None,
            Value::Object(vec![(
                "textDocument".to_string(),
                Value::Object(vec![
                    ("uri".to_string(), Value::Str(uri.to_string())),
                    ("languageId".to_string(), Value::Str("lisma".to_string())),
                    ("version".to_string(), Value::Int(version)),
                    ("text".to_string(), Value::Str(text.to_string())),
                ]),
            )]),
        )
    }

    fn change_document(uri: &str, text: &str, version: i64) -> String {
        send(
            "textDocument/didChange",
            None,
            Value::Object(vec![
                (
                    "textDocument".to_string(),
                    Value::Object(vec![
                        ("uri".to_string(), Value::Str(uri.to_string())),
                        ("version".to_string(), Value::Int(version)),
                    ]),
                ),
                (
                    "contentChanges".to_string(),
                    Value::Array(vec![Value::Object(vec![(
                        "text".to_string(),
                        Value::Str(text.to_string()),
                    )])]),
                ),
            ]),
        )
    }

    fn semantic_tokens_request(uri: &str, id: i64) -> String {
        send(
            "textDocument/semanticTokens/full",
            Some(id),
            Value::Object(vec![(
                "textDocument".to_string(),
                Value::Object(vec![("uri".to_string(), Value::Str(uri.to_string()))]),
            )]),
        )
    }

    fn data_of(response: &Value) -> Vec<i64> {
        response
            .get("result")
            .unwrap()
            .get("data")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect()
    }

    fn decode_result(response: &Value) -> Vec<DecodedSemanticToken> {
        crate::tokens::decode(&data_of(response))
    }

    // -- Ported: LspServerTest (6 tests) ------------------------------------

    #[test]
    fn initialize_advertises_sync_and_semantic_token_capabilities() {
        let responses = drive(&[request("initialize", 1)]);
        let response = &responses[0];
        let capabilities = response.get("result").unwrap().get("capabilities").unwrap();

        assert_eq!(capabilities.get("textDocumentSync"), Some(&Value::Int(1)));
        let provider = capabilities.get("semanticTokensProvider").unwrap();
        let legend = provider.get("legend").unwrap();
        let token_types: Vec<&str> = legend
            .get("tokenTypes")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(token_types, vec!["keyword", "comment", "number"]);
        assert_eq!(
            provider.get("full"),
            Some(&Value::Object(vec![])),
            "semanticTokensProvider.full must be an empty object"
        );
        assert_eq!(
            response
                .get("result")
                .unwrap()
                .get("serverInfo")
                .unwrap()
                .get("name")
                .unwrap()
                .as_str(),
            Some("lisma-lsp")
        );
    }

    #[test]
    fn semantic_tokens_full_round_trip_over_the_wire() {
        let responses = drive(&[
            request("initialize", 1),
            send("initialized", None, Value::Object(vec![])),
            open_document("file:///test.lisma", "const a = 1.5;\n// note", 1),
            semantic_tokens_request("file:///test.lisma", 2),
        ]);
        // initialize response + semantic tokens response (initialized is a
        // notification and gets no reply).
        assert_eq!(responses.len(), 2);
        let response = &responses[1];

        assert_eq!(
            decode_result(response),
            vec![
                DecodedSemanticToken {
                    line: 0,
                    start_char: 0,
                    length: 5,
                    type_index: 0,
                }, // const -> keyword
                DecodedSemanticToken {
                    line: 0,
                    start_char: 10,
                    length: 3,
                    type_index: 2,
                }, // 1.5 -> number
                DecodedSemanticToken {
                    line: 1,
                    start_char: 0,
                    length: 7,
                    type_index: 1,
                }, // // note -> comment
            ]
        );
    }

    #[test]
    fn did_change_replaces_document_content() {
        let responses = drive(&[
            request("initialize", 1),
            open_document("file:///test.lisma", "const a = 1;", 1),
            change_document("file:///test.lisma", "state Main (x) { x' = -x; }", 2),
            semantic_tokens_request("file:///test.lisma", 2),
        ]);
        let decoded = decode_result(&responses[1]);
        assert_eq!(decoded.len(), 1);
        assert_eq!(
            decoded[0],
            DecodedSemanticToken {
                line: 0,
                start_char: 0,
                length: 5,
                type_index: 0,
            }
        ); // state -> keyword
    }

    #[test]
    fn did_close_removes_document() {
        let responses = drive(&[
            request("initialize", 1),
            open_document("file:///gone.lisma", "const a = 1;", 1),
            send(
                "textDocument/didClose",
                None,
                Value::Object(vec![(
                    "textDocument".to_string(),
                    Value::Object(vec![(
                        "uri".to_string(),
                        Value::Str("file:///gone.lisma".to_string()),
                    )]),
                )]),
            ),
            semantic_tokens_request("file:///gone.lisma", 2),
        ]);
        assert!(decode_result(&responses[1]).is_empty());
    }

    #[test]
    fn unknown_request_gets_method_not_found_error() {
        let responses = drive(&[
            request("initialize", 1),
            request("workspace/unknownThing", 7),
        ]);
        let error = responses[1].get("error").unwrap();
        assert_eq!(error.get("code"), Some(&Value::Int(-32601)));
    }

    #[test]
    fn shutdown_responds_with_null() {
        let responses = drive(&[request("initialize", 1), request("shutdown", 2)]);
        assert_eq!(responses[1].get("result"), Some(&Value::Null));
    }
}
