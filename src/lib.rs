//! KovaaK's MCP: a local MCP server for reading KovaaK's stats and
//! generating scenarios and playlists.
//!
//! All logic lives in this library so it can be tested without MCP;
//! `server.rs` is only a thin layer of tool definitions on top.

// stdout is the MCP channel: a single stray print would corrupt the protocol.
#![deny(clippy::print_stdout)]

pub mod analytics;
pub mod config;
pub mod error;
pub mod formats;
pub mod generate;
pub mod library;
pub mod safety;
pub mod server;
