//! LightCraft, driven through its own command-line tool (`lightcraft-cli mcp`: one JSON message per line).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

/// A connection to a LightCraft session.
pub struct App {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    last_id: u64,
}

impl App {
    /// Starts `cli mcp` with `args` (which session to work on).
    pub fn start(cli: &Path, args: &[&str]) -> Result<App, String> {
        let mut child = Command::new(cli)
            .arg("mcp")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{} can't be started: {e}", cli.display()))?;
        let to = child.stdin.take();
        let from = BufReader::new(child.stdout.take().ok_or("LightCraft's tool has no output")?);
        let mut app = App { child, to, from, last_id: 0 };
        let me = json!({"name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION")});
        app.request("initialize", json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": me}))?;
        app.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(app)
    }

    /// Runs one LightCraft command and returns its result.
    pub fn command(&mut self, id: &str, params: Value) -> Result<Value, String> {
        let r = self.request("tools/call", json!({"name": "command_run", "arguments": {"id": id, "params": params}}))?;
        let text = r.pointer("/content/0/text").and_then(Value::as_str).unwrap_or_default();
        if r.get("isError").and_then(Value::as_bool).unwrap_or(false) {
            return Err(text.to_string());
        }
        // (a command without a result answers `ok`, which isn't JSON)
        Ok(serde_json::from_str(text).unwrap_or(Value::Null))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.last_id += 1;
        let id = self.last_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.from.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                return Err("LightCraft's tool stopped without an answer".into());
            }
            let Ok(mut reply) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if reply.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(e) = reply.get("error") {
                return Err(e.get("message").and_then(Value::as_str).unwrap_or("LightCraft refused the request").to_string());
            }
            return Ok(reply.get_mut("result").map(Value::take).unwrap_or_default());
        }
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let to = self.to.as_mut().ok_or("the connection is closed")?;
        writeln!(to, "{message}").and_then(|()| to.flush()).map_err(|e| format!("LightCraft's tool stopped: {e}"))
    }
}

impl Drop for App {
    /// The tool ends when its input closes.
    fn drop(&mut self) {
        self.to = None;
        let _ = self.child.wait();
    }
}

/// The installed `lightcraft-cli`: the one `LIGHTCRAFT_CLI` names, or the Mac app's.
pub fn find_cli() -> Result<PathBuf, String> {
    let inside = "Applications/LightCraft.app/Contents/MacOS/lightcraft-cli";
    let named = std::env::var_os("LIGHTCRAFT_CLI").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(|h| Path::new(&h).join(inside));
    let places = match named {
        Some(p) => vec![p],
        None => [Some(Path::new("/").join(inside)), home].into_iter().flatten().collect(),
    };
    places
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "LightCraft isn't in the Applications folder: set LIGHTCRAFT_CLI to its lightcraft-cli".into())
}
