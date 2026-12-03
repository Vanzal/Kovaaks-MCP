# KovaaK's MCP

A small program that lets an AI assistant (Claude Desktop, OMP or any other
[MCP](https://modelcontextprotocol.io) client) look at your KovaaK's stats and,
later, help you build new scenarios and playlists. Everything runs on your own
computer: no accounts, no network access, no telemetry.

> **Status:** early development. Right now the server only has a `ping` tool
> that proves the connection works. The stats and scenario tools are coming.

## Build it

You need [Rust](https://rustup.rs/). Then:

```bash
git clone https://github.com/Vanzal/Kovaaks-MCP
cd Kovaaks-MCP
cargo build --release
```

The program is `target/release/kovaaks-mcp.exe` on Windows.

## Connect it to Claude Desktop

Add this to your Claude Desktop config (change the path to where your
`kovaaks-mcp.exe` is):

```json
{
  "mcpServers": {
    "kovaaks": {
      "command": "C:\\Tools\\kovaaks-mcp.exe",
      "args": [],
      "env": { "KOVAAKS_MCP_WRITE": "0" }
    }
  }
}
```

`KOVAAKS_MCP_WRITE=0` keeps the server read-only, which is the safe default.

## Contributing

See [AGENTS.md](AGENTS.md) for the project rules and
[docs/DECISIONS.md](docs/DECISIONS.md) for why things are the way they are.
