//! LISMA language server entry point.
//!
//! Speaks the Language Server Protocol (JSON-RPC 2.0, Content-Length framing)
//! over stdio. stdout is reserved for the protocol; all diagnostics go to
//! stderr. Ports the Kotlin `Main.kt`.

mod framing;
mod json;
mod server;
mod service;
mod tokens;

use std::io;

use server::LspServer;

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    LspServer::new(stdin.lock(), stdout.lock()).run();
}
