//! The MCP server: tool definitions only. Real work lives in the other modules.

use rmcp::{
    model::{CallToolResult, ContentBlock},
    tool, tool_handler, tool_router, ServerHandler,
};
use serde::Serialize;

use crate::error::Error;

/// The server object handed to rmcp. It holds no state yet; later tasks add
/// the resolved install config here.
#[derive(Clone, Debug, Default)]
pub struct KovaaksServer;

impl KovaaksServer {
    pub fn new() -> Self {
        Self
    }
}

/// Turns any serializable value into a successful tool result containing
/// pretty-printed JSON text.
pub fn json_result<T: Serialize>(value: &T) -> CallToolResult {
    match serde_json::to_string_pretty(value) {
        Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
        // Serializing our own plain data structs should never fail; if it does,
        // tell the client in words rather than crashing the server.
        Err(e) => CallToolResult::error(vec![ContentBlock::text(format!(
            "Could not format the result as JSON: {e}."
        ))]),
    }
}

/// Turns a library error into a tool-level error result (`is_error: true`)
/// whose text is the error's readable sentence. The assistant sees this and
/// can explain or retry, instead of the whole request failing.
pub fn error_result(err: &Error) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(err.to_string())])
}

#[tool_router]
impl KovaaksServer {
    /// Health check: replies "pong". Proves the server is connected.
    #[tool(description = "Health check. Replies with \"pong\".")]
    fn ping(&self) -> CallToolResult {
        CallToolResult::success(vec![ContentBlock::text("pong")])
    }
}

// `tool_handler` fills in `call_tool`/`list_tools` from the router above.
#[tool_handler]
impl ServerHandler for KovaaksServer {}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(result: &CallToolResult) -> String {
        serde_json::to_value(&result.content[0]).unwrap()["text"]
            .as_str()
            .unwrap()
            .to_string()
    }

    #[test]
    fn json_result_is_pretty_text_and_not_an_error() {
        let result = json_result(&serde_json::json!({"a": 1}));
        assert_eq!(result.is_error, Some(false));
        assert_eq!(text_of(&result), "{\n  \"a\": 1\n}");
    }

    #[test]
    fn error_result_flags_error_with_display_text() {
        let err = Error::WritesDisabled;
        let result = error_result(&err);
        assert_eq!(result.is_error, Some(true));
        assert_eq!(text_of(&result), err.to_string());
    }
}
