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
use crate::generate::{self, VariantRequest};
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

/// Arguments for `create_scenario_variant`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateVariantArgs {
    /// Scenario to copy (exact, or a unique part of its name).
    pub template: String,
    /// Name of the new scenario; also its file name.
    pub new_name: String,
    /// Top-level changes, e.g. {"Timelimit": "30.0"}.
    #[serde(default)]
    pub overrides: std::collections::BTreeMap<String, String>,
    /// Changes inside sections, e.g. {"Character Profile:target": {"MainBBRadius": "20"}}.
    pub profile_overrides:
        Option<std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>>,
    /// Allow keys the template does not have (default false).
    pub allow_new_keys: Option<bool>,
    /// Only show the diff and target path, write nothing (default true).
    pub dry_run: Option<bool>,
}

/// Omitted options fall back to the safe choices: preview only, no new keys.
impl From<CreateVariantArgs> for VariantRequest {
    fn from(args: CreateVariantArgs) -> Self {
        VariantRequest {
            template: args.template,
            new_name: args.new_name,
            overrides: args.overrides,
            profile_overrides: args.profile_overrides,
            allow_new_keys: args.allow_new_keys.unwrap_or(false),
            dry_run: args.dry_run.unwrap_or(true),
        }
    }
}

/// Arguments for `create_playlist`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreatePlaylistArgs {
    /// Name of the new playlist; also its file name.
    pub name: String,
    /// Scenario names, in play order.
    pub scenarios: Vec<String>,
    /// Optional description (default empty).
    pub description: Option<String>,
    /// Only preview, write nothing (default true).
    pub dry_run: Option<bool>,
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
            let limit = args.limit.unwrap_or(50);
            let (total, shown) =
                lib.filter_scenarios(args.query.as_deref(), args.tag.as_deref(), limit);
            serde_json::json!({
                "total_matching": total,
                "scenarios": shown,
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
                .map(|p| p.summary())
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

    #[tool(
        description = "Copies a scenario under a new name with changed settings (writes a new .sce file; never changes existing files). dry_run defaults to true and only shows a diff and the target path. Real writes need KOVAAKS_MCP_WRITE=1."
    )]
    pub fn create_scenario_variant(
        &self,
        Parameters(args): Parameters<CreateVariantArgs>,
    ) -> CallToolResult {
        let request = VariantRequest::from(args);
        to_tool_result(
            self.load()
                .and_then(|(cfg, lib)| generate::create_scenario_variant(&cfg, &lib, &request)),
        )
    }

    #[tool(
        description = "Creates a playlist from scenario names (writes a new playlist .json file; never changes existing files). dry_run defaults to true and only previews. Real writes need KOVAAKS_MCP_WRITE=1."
    )]
    pub fn create_playlist(
        &self,
        Parameters(args): Parameters<CreatePlaylistArgs>,
    ) -> CallToolResult {
        to_tool_result(self.load().and_then(|(cfg, lib)| {
            generate::create_playlist(
                &cfg,
                &lib,
                &args.name,
                &args.scenarios,
                args.description.as_deref().unwrap_or(""),
                args.dry_run.unwrap_or(true),
            )
        }))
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
