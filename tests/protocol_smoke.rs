//! Spawns the real binary and talks MCP to it over stdin/stdout.
//!
//! The key promise checked here: stdout carries *only* JSON-RPC messages.
//! A stray `println!` anywhere in the program would break this test.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

const TIMEOUT: Duration = Duration::from_secs(10);

#[test]
fn initialize_and_list_tools() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kovaaks-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("binary should start");

    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");

    // Read stdout on a helper thread so the test can enforce a timeout.
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let mut send = |message: Value| {
        writeln!(stdin, "{message}").expect("write to server");
        stdin.flush().expect("flush");
    };

    send(json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": { "name": "smoke-test", "version": "0.0.0" }
        }
    }));
    let init = next_response(&rx, 1);
    assert!(init["result"]["capabilities"]["tools"].is_object());

    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let list = next_response(&rx, 2);
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .expect("tools is an array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"ping"), "tools were: {names:?}");
    assert!(names.contains(&"suggest_training_playlist"), "{names:?}");

    assert!(init["result"]["capabilities"]["prompts"].is_object());
    send(json!({ "jsonrpc": "2.0", "id": 3, "method": "prompts/list" }));
    let prompts = next_response(&rx, 3);
    let prompt_names: Vec<&str> = prompts["result"]["prompts"]
        .as_array()
        .expect("prompts is an array")
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert!(prompt_names.contains(&"weekly_review"), "{prompt_names:?}");
    assert!(
        prompt_names.contains(&"make_easier_variant"),
        "{prompt_names:?}"
    );

    // Closing stdin is how a client says goodbye; the server must exit.
    drop(send);
    drop(stdin);
    let deadline = std::time::Instant::now() + TIMEOUT;
    loop {
        if child.try_wait().expect("wait").is_some() {
            break;
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            panic!("server did not exit after stdin closed");
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Reads stdout lines until the response with `id` arrives. Every line must
/// be valid JSON, or the test fails.
fn next_response(rx: &mpsc::Receiver<String>, id: u64) -> Value {
    loop {
        let line = rx
            .recv_timeout(TIMEOUT)
            .expect("server should answer within 10 s");
        let value: Value = serde_json::from_str(&line)
            .unwrap_or_else(|e| panic!("stdout line is not JSON ({e}): {line:?}"));
        if value["id"] == json!(id) {
            return value;
        }
    }
}
