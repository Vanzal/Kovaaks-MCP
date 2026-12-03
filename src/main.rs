//! Thin entry point: set up logging, build the server, serve it over stdio.
// stdout carries MCP messages; a stray print would break the protocol.
#![deny(clippy::print_stdout)]

use anyhow::Result;
use kovaaks_mcp::server::KovaaksServer;
use rmcp::{transport::stdio, ServiceExt};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    // Logs go to stderr only: stdout is the MCP channel.
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    tracing::info!("starting kovaaks-mcp {}", env!("CARGO_PKG_VERSION"));
    let service = KovaaksServer::new().serve(stdio()).await?;
    // Runs until the client closes stdin.
    service.waiting().await?;
    Ok(())
}
