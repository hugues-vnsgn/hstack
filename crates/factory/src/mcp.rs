//! The board for a chat: an MCP server over stdin and stdout with three tools that only read.
//!
//! From `factory/mcp.py`. It answers the protocol of 2026-07-28 and the two versions before it.

use std::io::{self, BufRead, Write};

use crate::store::Ledger;

/// Answers one request per line until the input ends.
///
/// A line that is no request gets an error as its answer, and a notification gets none. If the
/// ledger refuses a call, for example for a run that does not exist, the answer is a tool result
/// with `isError`, so that the chat can read why. That includes a run id of the wrong form.
///
/// # Errors
///
/// If the input or the output is gone.
pub fn serve(
    ledger: &Ledger,
    version: &str,
    input: impl BufRead,
    output: impl Write,
) -> io::Result<()> {
    let _ = (ledger, version, input, output);
    todo!()
}
