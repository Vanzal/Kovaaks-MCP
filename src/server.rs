//! The MCP server: tool definitions only. Real work lives in the other modules.

use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    tool, tool_handler, tool_router, ServerHandler,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{Config, ProfileKind};
use crate::error::{Error, Result as LibResult};
use crate::library::{self, Library};

/// The server object handed to rmcp. With no config the install is looked up
/// on every call (so a fixed install path is picked up without a restart and
/// a missing install becomes a readable tool error, not a crash).
#[derive(Clone, Debug, Default)]
pub struct KovaaksServer {
    config: Option<Config>,
}

impl KovaaksServer {
    pub fn new() -> Self {
        Self::default()
    }

    /// A server that always uses this install (used by tests).
    pub fn with_config(config: Config) -> Self {
        Self {
            config: Some(config),
        }
    }

    fn config(&self) -> LibResult<Config> {
        match &self.config {
            Some(c) => Ok(c.clone()),
            None => Config::resolve(),
        }
    }

    /// Resolves the install and scans the library, or hands back the error.
    fn load(&self) -> LibResult<(Config, Library)> {
        let cfg = self.config()?;
        let lib = Library::scan(&cfg)?;
        Ok((cfg, lib))
    }
}

/// Arguments for `list_local_scenarios`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListScenariosArgs {
    /// Only scenarios whose name contains this text (case-insensitive).
    pub query: Option<String>,
    /// Only scenarios whose GameTag, DifficultyTag or AuthorsTag contains this text.
    pub tag: Option<String>,
    /// Maximum number of scenarios to return (default 50).
    pub limit: Option<usize>,
}

/// Arguments for `get_scenario`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetScenarioArgs {
    /// Scenario name (exact, or a unique part of it).
    pub name: String,
    /// "top" (default), "all", or section headers such as "Bot Profile".
    pub include_sections: Option<Vec<String>>,
}

/// Arguments for `get_playlist`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetPlaylistArgs {
    /// Playlist name (exact, or a unique part of it).
    pub name: String,
}

/// Arguments for `list_profiles`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListProfilesArgs {
    /// bot, character, weapon, dodge, aim or ability.
    pub kind: ProfileKind,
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

/// Success becomes JSON text; an error becomes a readable tool error.
fn to_tool_result<T: Serialize>(result: LibResult<T>) -> CallToolResult {
    match result {
        Ok(value) => json_result(&value),
        Err(err) => error_result(&err),
    }
}

#[tool_router]
impl KovaaksServer {
    /// Health check: replies "pong". Proves the server is connected.
    #[tool(description = "Health check. Replies with \"pong\".")]
    fn ping(&self) -> CallToolResult {
        CallToolResult::success(vec![ContentBlock::text("pong")])
    }

    #[tool(
        description = "Shows the KovaaK's install found, whether writing is enabled, and counts of scenarios, playlists and stats files."
    )]
    pub fn get_status(&self) -> CallToolResult {
        to_tool_result(self.load().map(|(cfg, lib)| library::status(&cfg, &lib)))
    }

    #[tool(
        description = "Lists scenarios from the local and workshop folders (name, file, tags, time limit, bot count, description). Optional name filter, tag filter and limit (default 50)."
    )]
    pub fn list_local_scenarios(
        &self,
        Parameters(args): Parameters<ListScenariosArgs>,
    ) -> CallToolResult {
        to_tool_result(self.load().map(|(_, lib)| {
            let query = args.query.as_deref().map(str::to_lowercase);
            let tag = args.tag.as_deref().map(str::to_lowercase);
            let limit = args.limit.unwrap_or(50);
            let matching: Vec<_> = lib
                .scenarios
                .iter()
                .filter(|s| {
                    query
                        .as_ref()
                        .is_none_or(|q| s.name.to_lowercase().contains(q))
                })
                .filter(|s| {
                    tag.as_ref().is_none_or(|t| {
                        [&s.game_tag, &s.difficulty_tag, &s.authors_tag]
                            .iter()
                            .any(|v| v.to_lowercase().contains(t))
                    })
                })
                .collect();
            serde_json::json!({
                "total_matching": matching.len(),
                "scenarios": matching.into_iter().take(limit).collect::<Vec<_>>(),
            })
        }))
    }

    #[tool(
        description = "Shows one scenario's settings. include_sections: \"top\" (default), \"all\", or section headers like \"Bot Profile\". Never returns map data, only its size."
    )]
    pub fn get_scenario(&self, Parameters(args): Parameters<GetScenarioArgs>) -> CallToolResult {
        let sections = args
            .include_sections
            .unwrap_or_else(|| vec!["top".to_string()]);
        to_tool_result(
            self.load()
                .and_then(|(_, lib)| library::scenario_detail(&lib, &args.name, &sections)),
        )
    }

    #[tool(
        description = "Lists playlists with how many of their scenarios exist locally and which are missing."
    )]
    pub fn list_playlists(&self) -> CallToolResult {
        to_tool_result(self.load().map(|(_, lib)| {
            lib.playlists
                .iter()
                .map(|p| {
                    serde_json::json!({
                        "name": p.name,
                        "file_name": p.file_name,
                        "scenario_count": p.scenarios.len(),
                        "present_count": p.present.len(),
                        "missing_count": p.missing.len(),
                        "description": p.description,
                    })
                })
                .collect::<Vec<_>>()
        }))
    }

    #[tool(
        description = "Shows one playlist: its scenarios, which exist locally and which are missing."
    )]
    pub fn get_playlist(&self, Parameters(args): Parameters<GetPlaylistArgs>) -> CallToolResult {
        to_tool_result(
            self.load()
                .and_then(|(_, lib)| lib.resolve_playlist(&args.name).cloned()),
        )
    }

    #[tool(
        description = "Lists profiles of one kind (bot, character, weapon, dodge, aim, ability) with their key settings."
    )]
    pub fn list_profiles(&self, Parameters(args): Parameters<ListProfilesArgs>) -> CallToolResult {
        to_tool_result(
            self.config()
                .and_then(|cfg| library::list_profiles(&cfg, args.kind)),
        )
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
