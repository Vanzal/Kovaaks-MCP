//! The MCP server: tool definitions only. Real work lives in the other modules.

use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, PromptMessage, Role},
    prompt, prompt_handler, prompt_router, tool, tool_handler, tool_router, ServerHandler,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::analytics::{self, Run, SortBy, Window};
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

    /// Reads the play history. The library is only needed for tags and
    /// categories, so if the scenarios folder cannot be read it is treated
    /// as empty instead of failing the stats tool.
    fn load_stats(&self) -> LibResult<(Vec<Run>, Library)> {
        let cfg = self.config()?;
        let runs = analytics::load_runs(&cfg)?;
        let lib = Library::scan(&cfg).unwrap_or_else(|e| {
            tracing::warn!("scenario library unavailable for analytics: {e}");
            Library::empty()
        });
        Ok((runs, lib))
    }

    fn load_runs(&self) -> LibResult<Vec<Run>> {
        analytics::load_runs(&self.config()?)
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

/// Arguments for `list_played_scenarios`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListPlayedArgs {
    /// "last_played" (default), "plays" or "name".
    pub sort_by: Option<SortBy>,
    /// Maximum number of scenarios to return (default 50).
    pub limit: Option<usize>,
}

/// Arguments for `get_scenario_history`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScenarioHistoryArgs {
    /// Scenario name (exact, or a unique part of it).
    pub scenario: String,
    /// Newest runs to return (default 100).
    pub limit: Option<usize>,
}

/// Arguments for `get_personal_bests`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonalBestsArgs {
    /// One scenario; leave out for every played scenario.
    pub scenario: Option<String>,
}

/// Arguments for `get_progress`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProgressArgs {
    /// Scenario name (exact, or a unique part of it).
    pub scenario: String,
    /// "7d" (default), "30d" or "all", counted back from your newest run in any scenario.
    pub window: Option<Window>,
}

/// Arguments for `summarize_sessions`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SessionsArgs {
    /// First day to include, as YYYY-MM-DD.
    pub since: Option<String>,
    /// Last day to include, as YYYY-MM-DD.
    pub until: Option<String>,
}

/// Arguments for `find_weaknesses`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct WeaknessesArgs {
    /// Only scenarios with at least this many scored runs (default 5).
    pub min_runs: Option<usize>,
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

/// Arguments for `suggest_training_playlist`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SuggestArgs {
    /// Only this category: Clicking, Tracking, Switching or Other.
    pub focus: Option<String>,
    /// How many minutes the session should take (default 20).
    pub minutes: Option<u32>,
}

/// Arguments for the `make_easier_variant` prompt.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct MakeEasierArgs {
    /// Name of the scenario to make easier.
    pub scenario: String,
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
        description = "Lists scenarios you have played: name, play count, PB score, last played and GameTag (if the scenario file exists). sort_by: last_played (default), plays or name; limit default 50."
    )]
    pub fn list_played_scenarios(
        &self,
        Parameters(args): Parameters<ListPlayedArgs>,
    ) -> CallToolResult {
        to_tool_result(self.load_stats().map(|(runs, lib)| {
            analytics::played_scenarios(
                &runs,
                &lib,
                args.sort_by.unwrap_or(SortBy::LastPlayed),
                args.limit.unwrap_or(50),
            )
        }))
    }

    #[tool(
        description = "Chronological runs of one scenario: date, score, accuracy, kills, avg TTK, sens, FOV. The name may be a unique part of it; if several scenarios fit, returns {\"ambiguous\": true, \"candidates\": [...]}. limit default 100 (newest runs)."
    )]
    pub fn get_scenario_history(
        &self,
        Parameters(args): Parameters<ScenarioHistoryArgs>,
    ) -> CallToolResult {
        let result = self
            .load_runs()
            .and_then(|runs| analytics::history(&runs, &args.scenario, args.limit.unwrap_or(100)));
        match result {
            Err(Error::Ambiguous { candidates, .. }) => {
                json_result(&serde_json::json!({ "ambiguous": true, "candidates": candidates }))
            }
            other => to_tool_result(other),
        }
    }

    #[tool(
        description = "Personal best per played scenario (or just one scenario), with its date and the settings used."
    )]
    pub fn get_personal_bests(
        &self,
        Parameters(args): Parameters<PersonalBestsArgs>,
    ) -> CallToolResult {
        to_tool_result(
            self.load_runs()
                .and_then(|runs| analytics::personal_bests(&runs, args.scenario.as_deref())),
        )
    }

    #[tool(
        description = "How one scenario is going: first vs recent average, best, trend slope per run, consistency (standard deviation) and run count. window: 7d (default), 30d or all, counted back from your newest run in any scenario."
    )]
    pub fn get_progress(&self, Parameters(args): Parameters<ProgressArgs>) -> CallToolResult {
        to_tool_result(self.load_runs().and_then(|runs| {
            analytics::progress(&runs, &args.scenario, args.window.unwrap_or(Window::D7))
        }))
    }

    #[tool(
        description = "Groups runs into sessions (more than 30 minutes apart starts a new one): duration, scenarios played, runs and PBs hit. Optional since/until dates as YYYY-MM-DD."
    )]
    pub fn summarize_sessions(&self, Parameters(args): Parameters<SessionsArgs>) -> CallToolResult {
        let dates = || -> LibResult<_> {
            let since = args
                .since
                .as_deref()
                .map(analytics::parse_date)
                .transpose()?;
            let until = args
                .until
                .as_deref()
                .map(analytics::parse_date)
                .transpose()?;
            Ok((since, until))
        };
        to_tool_result(dates().and_then(|(since, until)| {
            self.load_runs()
                .map(|runs| analytics::sessions(&runs, since, until))
        }))
    }

    #[tool(
        description = "Finds scenarios that are declining or stagnating: compares recent average with the PB, grouped by category (clicking, tracking, switching, other) with the matched keyword. min_runs default 5."
    )]
    pub fn find_weaknesses(&self, Parameters(args): Parameters<WeaknessesArgs>) -> CallToolResult {
        to_tool_result(
            self.load_stats()
                .map(|(runs, lib)| analytics::weaknesses(&runs, &lib, args.min_runs.unwrap_or(5))),
        )
    }

    #[tool(
        description = "Lists every change of sens, sens scale, DPI, FOV or crosshair between runs, with dates."
    )]
    pub fn get_settings_history(&self) -> CallToolResult {
        to_tool_result(
            self.load_runs()
                .map(|runs| analytics::settings_history(&runs)),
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

    #[tool(
        description = "Suggests scenarios for a practice session: declining ones first, then stagnating ones, then those you have not played for longest, only ones that exist locally. focus: Clicking, Tracking, Switching or Other (optional); minutes default 20."
    )]
    pub fn suggest_training_playlist(
        &self,
        Parameters(args): Parameters<SuggestArgs>,
    ) -> CallToolResult {
        let minutes = args.minutes.unwrap_or(20);
        if minutes == 0 {
            return error_result(&Error::Validation("minutes must be at least 1".to_string()));
        }
        let focus = match args.focus.as_deref().map(analytics::Category::parse) {
            Some(Err(e)) => return error_result(&e),
            Some(Ok(category)) => Some(category),
            None => None,
        };
        to_tool_result(
            self.load_stats().map(|(runs, lib)| {
                analytics::suggest_training_playlist(&runs, &lib, focus, minutes)
            }),
        )
    }
}

#[prompt_router]
impl KovaaksServer {
    #[prompt(
        name = "weekly_review",
        description = "Review the last week of training and suggest what to practise next."
    )]
    fn weekly_review(&self) -> Vec<PromptMessage> {
        let text = "Please review my KovaaK's training from the last 7 days. \
            Call summarize_sessions with since set to the date 7 days ago, \
            then find_weaknesses, and get_progress for the scenarios I played most. \
            Tell me what improved, what declined or stalled, and any settings changes \
            (get_settings_history) that might explain it. \
            Finish with a short plan, using suggest_training_playlist for the next session.";
        vec![PromptMessage::new_text(Role::User, text)]
    }

    #[prompt(
        name = "make_easier_variant",
        description = "Create an easier copy of a scenario to practise on."
    )]
    fn make_easier_variant(
        &self,
        Parameters(args): Parameters<MakeEasierArgs>,
    ) -> Vec<PromptMessage> {
        let text = format!(
            "I want an easier version of the scenario \"{name}\". \
            Call get_scenario for it and get_scenario_history to see how I score. \
            Propose gentler settings (for example bigger or slower targets, or a longer time limit) \
            and explain them. After I agree, call create_scenario_variant with a new name \
            and those changes; do not overwrite the original.",
            name = args.scenario
        );
        vec![PromptMessage::new_text(Role::User, text)]
    }
}

// `tool_handler` and `prompt_handler` fill in the tool and prompt methods
// (and advertise both capabilities) from the routers above.
#[tool_handler]
#[prompt_handler]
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
