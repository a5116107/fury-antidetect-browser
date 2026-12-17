// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Connecting AI assistants to Fury: the Settings screen behind "AI assistants".
//!
//! The MCP server is `fury-agent mcp` (agent/src/mcp.rs), and every installed
//! copy already has the binary. What was missing was the step between: a person
//! had to find the paragraph in the README, find the binary inside the app, and
//! edit a JSON file by hand. A tester went looking for MCP "like AdsPower has",
//! did not find it, and said that is where people get lost and leave
//! (08.10.2026). So this writes the entry itself.
//!
//! What it touches: the `mcpServers.fury` entry of each client's config, and
//! nothing else in that file. A file that does not parse is left alone and the
//! person is told, rather than "repaired" into something they did not write.
//! The first time a file is changed, the original is kept beside it.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

use crate::commands::ApiErr;

/// The skill, the same text the MCP server sends in its handshake.
const SKILL: &str = include_str!("../../../shared/mcp/SKILL.md");
const ENTRY: &str = "fury";

/// Only the in-app model service methods, never arbitrary native IPC.
fn model_method(method: &str) -> Result<&'static str, ApiErr> {
    Ok(match method {
        "connections.list" => "ai.connections.list",
        "connections.save" => "ai.connections.save",
        "connections.remove" => "ai.connections.remove",
        "connections.test" => "ai.connections.test",
        "tools" => "ai.tools",
        "turn.start" => "ai.turn.start",
        "turn.status" => "ai.turn.status",
        "turn.stop" => "ai.turn.stop",
        "turn.confirm" => "ai.turn.confirm",
        _ => return Err(ApiErr::coded("ai.methodMissing", "ai.methodMissing")),
    })
}

#[tauri::command]
pub async fn assistants_model(method: String, request: Value) -> Result<Value, ApiErr> {
    let method = model_method(&method)?;
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call(method, request).await?)
}

#[derive(Serialize)]
pub struct Client {
    /// "claude_desktop" | "cursor"
    id: &'static str,
    /// The application looks installed: its configuration directory exists.
    installed: bool,
    /// Our entry is there and points at this copy's agent.
    connected: bool,
    /// Our entry is there but points somewhere else: a moved or older install.
    stale: bool,
    config: String,
}

#[derive(Serialize)]
pub struct State {
    agent: Option<String>,
    /// Why the agent path cannot be handed to anything that outlives this
    /// session, when it cannot: run from the disk image, or from a quarantine
    /// copy macOS made.
    agent_problem: Option<&'static str>,
    clients: Vec<Client>,
    snippet: Option<String>,
    skill_installed: bool,
    skill_path: String,
}

fn home() -> PathBuf {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    PathBuf::from(std::env::var(var).unwrap_or_else(|_| ".".into()))
}

/// Where each client keeps its MCP servers. Claude Desktop from the Microsoft
/// Store keeps its files in a package directory instead of %APPDATA%; both are
/// returned and every one that exists is written.
fn configs(id: &str) -> Vec<PathBuf> {
    match id {
        "claude_desktop" => {
            #[cfg(target_os = "macos")]
            {
                vec![home().join("Library/Application Support/Claude/claude_desktop_config.json")]
            }
            #[cfg(windows)]
            {
                let mut v = Vec::new();
                if let Ok(appdata) = std::env::var("APPDATA") {
                    v.push(PathBuf::from(appdata).join("Claude").join("claude_desktop_config.json"));
                }
                if let Ok(local) = std::env::var("LOCALAPPDATA") {
                    if let Ok(entries) = std::fs::read_dir(PathBuf::from(local).join("Packages")) {
                        for e in entries.flatten() {
                            if e.file_name().to_string_lossy().starts_with("Claude_") {
                                v.push(e.path().join("LocalCache/Roaming/Claude/claude_desktop_config.json"));
                            }
                        }
                    }
                }
                v
            }
            #[cfg(not(any(target_os = "macos", windows)))]
            {
                vec![home().join(".config/Claude/claude_desktop_config.json")]
            }
        }
        "cursor" => vec![home().join(".cursor").join("mcp.json")],
        "claude_code" => vec![claude_config_dir().join(".claude.json")],
        _ => Vec::new(),
    }
}

fn claude_config_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(||home().join(".claude"))
}

fn codex_config() -> PathBuf {
    let root=std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(||home().join(".codex"));
    root.join("config.toml")
}

fn has_program(name: &str) -> bool {
    let candidates=std::env::var_os("PATH").map(|path|std::env::split_paths(&path).collect::<Vec<_>>()).unwrap_or_default();
    for directory in candidates {
        for suffix in if cfg!(windows) { vec![".exe",".cmd",".bat",""] } else { vec![""] } {
            if directory.join(format!("{name}{suffix}")).is_file() { return true; }
        }
    }
    false
}

fn skill_path() -> PathBuf {
    claude_config_dir().join("skills").join("fury").join("SKILL.md")
}

fn agent() -> (Option<PathBuf>, Option<&'static str>) {
    let Some(path) = crate::agent::agent_binary() else {
        return (None, Some("missing"));
    };
    let s = path.to_string_lossy();
    // A path inside the disk image disappears when it is ejected, and a
    // translocated one when the app quits: an assistant pointed there would
    // stop working tomorrow with nothing to say why.
    if s.starts_with("/Volumes/") || s.contains("/AppTranslocation/") {
        return (Some(path), Some("not_installed"));
    }
    (Some(path), None)
}

fn entry(agent: &Path) -> Value {
    json!({ "command": agent.to_string_lossy(), "args": ["mcp"] })
}

fn read(path: &Path) -> Result<Value, ApiErr> {
    let config = match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(json!({})),
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            ApiErr::local(format!(
                "{} is not valid JSON ({e}). Fix it or remove it, then try again; it was left as it is.",
                path.display()
            ))
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(ApiErr::local(format!("could not read {}: {e}", path.display()))),
    }?;
    if !config.is_object() || config.get("mcpServers").is_some_and(|s| !s.is_object()) {
        return Err(ApiErr::local(format!("{} has an invalid MCP configuration structure; the file was left unchanged.", path.display())));
    }
    Ok(config)
}

fn write(path: &Path, value: &Value) -> Result<(), ApiErr> {
    let fail = |e: std::io::Error| ApiErr::local(format!("could not write {}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let backup = path.with_extension("json.before-fury");
    if path.exists() && !backup.exists() {
        std::fs::copy(path, &backup).map_err(fail)?;
    }
    let mut text = serde_json::to_string_pretty(value).unwrap_or_default();
    text.push('\n');
    // Beside it, then over it: a crash half way leaves the old file, not half
    // of a new one.
    let tmp = path.with_extension("json.fury-tmp");
    std::fs::write(&tmp, text).map_err(fail)?;
    std::fs::rename(&tmp, path).map_err(fail)
}

/// Add or replace our entry, keeping everything else in the file.
fn with_entry(mut config: Value, agent: &Path) -> Value {
    // read() has already validated the shape, without dropping user settings.
    let servers = config
        .as_object_mut()
        .unwrap()
        .entry("mcpServers")
        .or_insert_with(|| json!({}));
    servers.as_object_mut().unwrap().insert(ENTRY.into(), entry(agent));
    config
}

fn without_entry(mut config: Value) -> Value {
    if let Some(servers) = config.get_mut("mcpServers").and_then(Value::as_object_mut) {
        servers.remove(ENTRY);
    }
    config
}

fn ours(config: &Value) -> Option<&Value> {
    config.get("mcpServers")?.get(ENTRY)
}

fn client(id: &'static str, agent: Option<&Path>) -> Client {
    if id == "codex_cli" {
        let path=codex_config();
        let installed=has_program("codex");
        let found=read_codex(&path).ok().and_then(|doc|codex_entry(&doc));
        let want=agent.map(entry);
        let connected=found.as_ref().is_some_and(|value|Some(value)==want.as_ref());
        return Client { id, installed, connected, stale:found.is_some()&&!connected, config:path.display().to_string() };
    }
    let paths = configs(id);
    let installed = if id == "claude_code" { has_program("claude") }
        else { paths.iter().any(|p| p.parent().is_some_and(Path::exists)) };
    let found: Vec<Value> = paths
        .iter()
        .filter_map(|p| read(p).ok())
        .filter_map(|c| ours(&c).cloned())
        .collect();
    let want = agent.map(entry);
    let connected = !found.is_empty() && want.as_ref().is_some_and(|w| found.iter().all(|f| f == w));
    Client {
        id,
        installed,
        connected,
        stale: !found.is_empty() && !connected,
        config: paths
            .iter()
            .find(|p| p.parent().is_some_and(Path::exists))
            .or(paths.first())
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
    }
}

fn state() -> State {
    let (agent, agent_problem) = agent();
    let usable = agent.as_deref().filter(|_| agent_problem.is_none());
    State {
        agent: agent.as_ref().map(|p| p.display().to_string()),
        agent_problem,
        clients: vec![client("claude_desktop", usable), client("cursor", usable),
            client("codex_cli", usable), client("claude_code", usable)],
        snippet: usable.map(|a| {
            serde_json::to_string_pretty(&json!({ "mcpServers": { ENTRY: entry(a) } })).unwrap_or_default()
        }),
        skill_installed: std::fs::read_to_string(skill_path()).is_ok_and(|s| s == SKILL),
        skill_path: skill_path().display().to_string(),
    }
}

fn read_codex(path:&Path)->Result<toml_edit::DocumentMut,ApiErr>{
    match std::fs::read_to_string(path) {
        Ok(text)=>text.parse().map_err(|_|ApiErr::local(format!("{} is not valid TOML; the file was left unchanged.",path.display()))),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(toml_edit::DocumentMut::new()),
        Err(e)=>Err(ApiErr::local(format!("could not read {}: {e}",path.display()))),
    }
}

fn codex_entry(document:&toml_edit::DocumentMut)->Option<Value>{
    let server=document.get("mcp_servers")?.as_table_like()?.get(ENTRY)?;
    let command=server.get("command")?.as_str()?;
    let args=server.get("args")?.as_array()?.iter().map(|item|item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>()?;
    Some(json!({"command":command,"args":args}))
}

fn write_codex(path:&Path,agent:Option<&Path>)->Result<(),ApiErr>{
    let mut document=read_codex(path)?;
    if document.get("mcp_servers").is_some_and(|item|!item.is_table()) {
        return Err(ApiErr::local(format!("{} has an invalid mcp_servers table; the file was left unchanged.",path.display())));
    }
    if let Some(agent)=agent {
        if document.get("mcp_servers").is_none(){document["mcp_servers"]=toml_edit::table();}
        let mut server=toml_edit::Table::new();
        server["command"]=toml_edit::value(agent.to_string_lossy().to_string());
        let mut args=toml_edit::Array::new();args.push("mcp");
        server["args"]=toml_edit::value(args);
        document["mcp_servers"][ENTRY]=toml_edit::Item::Table(server);
    } else if let Some(servers)=document.get_mut("mcp_servers").and_then(toml_edit::Item::as_table_like_mut) {
        servers.remove(ENTRY);
    }
    let fail=|e:std::io::Error|ApiErr::local(format!("could not write {}: {e}",path.display()));
    if let Some(parent)=path.parent(){std::fs::create_dir_all(parent).map_err(fail)?;}
    let backup=path.with_extension("toml.before-fury");
    if path.exists()&&!backup.exists(){std::fs::copy(path,&backup).map_err(fail)?;}
    let tmp=path.with_extension("toml.fury-tmp");
    std::fs::write(&tmp,document.to_string()).map_err(fail)?;
    std::fs::rename(&tmp,path).map_err(fail)
}

#[tauri::command]
pub async fn assistants_state() -> Result<State, ApiErr> {
    Ok(state())
}

#[derive(Serialize)]
pub struct ConnectionTest {
    protocol_version: String,
    version: String,
    tools: usize,
}

async fn test_agent(path: &Path) -> Result<ConnectionTest, ApiErr> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let fail = || ApiErr::coded("err.aiConnection", "The local MCP check did not finish. Check the Fury installation and try again.");
    let mut command = tokio::process::Command::new(path);
    command.arg("mcp").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut child = command.spawn().map_err(|_| fail())?;
    let result = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        let mut input = child.stdin.take().ok_or_else(fail)?;
        for message in [
            json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fury-desktop-check","version":env!("CARGO_PKG_VERSION")}}}),
            json!({"method":"notifications/initialized"}),
            json!({"id":2,"method":"tools/list"}),
            json!({"id":3,"method":"ping"}),
            json!({"id":4,"method":"tools/call","params":{"name":"fury_status","arguments":{}}}),
        ] {
            let mut message = message;
            message["jsonrpc"] = json!("2.0");
            let mut bytes = serde_json::to_vec(&message).map_err(|_| fail())?;
            bytes.push(b'\n');
            input.write_all(&bytes).await.map_err(|_| fail())?;
        }
        drop(input);
        let mut output = BufReader::new(child.stdout.take().ok_or_else(fail)?);
        let mut replies = Vec::new();
        for id in 1..=4 {
            let mut bytes = Vec::new();
            (&mut output).take(1024 * 1024 + 1).read_until(b'\n', &mut bytes).await.map_err(|_| fail())?;
            if bytes.len() > 1024 * 1024 || !bytes.ends_with(b"\n") { return Err(fail()); }
            let reply: Value = serde_json::from_slice(&bytes).map_err(|_| fail())?;
            if reply["jsonrpc"] != "2.0" || reply["id"] != id || !reply["result"].is_object() || reply.get("error").is_some() { return Err(fail()); }
            replies.push(reply["result"].clone());
        }
        if replies[0]["protocolVersion"] != "2025-06-18" || replies[0]["serverInfo"]["name"] != "fury" { return Err(fail()); }
        let version = replies[0]["serverInfo"]["version"].as_str().filter(|s| !s.is_empty() && s.len() <= 64).ok_or_else(fail)?;
        let tools = replies[1]["tools"].as_array().filter(|v| !v.is_empty() && v.len() <= 200).ok_or_else(fail)?;
        let mut names = std::collections::HashSet::new();
        for tool in tools {
            let name = tool["name"].as_str().filter(|s| s.starts_with("fury_")).ok_or_else(fail)?;
            if !names.insert(name) || tool["inputSchema"]["type"] != "object" { return Err(fail()); }
        }
        if !names.contains("fury_status") || !names.contains("fury_read_page") || replies[2] != json!({}) || replies[3]["isError"] != false { return Err(fail()); }
        let status: Value = serde_json::from_str(replies[3]["content"][0]["text"].as_str().ok_or_else(fail)?).map_err(|_| fail())?;
        if status["version"] != version || !status["browser_installed"].is_boolean() { return Err(fail()); }
        let checked = ConnectionTest { protocol_version: "2025-06-18".into(), version: version.into(), tools: tools.len() };
        if !child.wait().await.map_err(|_| fail())?.success() { return Err(fail()); }
        Ok(checked)
    }).await.map_err(|_| fail()).and_then(|v| v);
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill().await;
    }
    result
}

#[tauri::command]
pub async fn assistants_test() -> Result<ConnectionTest, ApiErr> {
    let (agent, problem) = agent();
    let path = agent.filter(|_| problem.is_none()).ok_or_else(|| ApiErr::coded("err.aiConnection", "Install Fury before checking its local MCP connection."))?;
    test_agent(&path).await
}

/// Native-only file selection. The webview never supplies a filesystem path;
/// the MCP server has no route to this chooser or grant-creation action.
#[tauri::command]
pub async fn assistants_upload(app:tauri::AppHandle, mut request:Value)->Result<Value,ApiErr> {
    let fail=||ApiErr::coded("page.uploadArguments","page.uploadArguments");
    let action=request.get("action").and_then(Value::as_str).ok_or_else(fail)?.to_owned();
    let object=request.as_object_mut().ok_or_else(fail)?;
    if object.keys().any(|k|!matches!(k.as_str(),"action"|"id"|"tab_id"|"expected_run_id"|"snapshot_id"|"element"|"grant_id"|"confirmed")){return Err(fail());}
    if action=="profiles" {
        let profiles:Vec<Value>=crate::agent::call("profiles.list",json!({})).await?;
        return Ok(json!({"profiles":profiles.into_iter().filter(|p|p["running"]==true).map(|p|json!({"id":p["id"],"name":p["name"]})).collect::<Vec<_>>()}));
    }
    let method=match action.as_str() {
        "tabs" => {object.remove("action");object.insert("command".into(),json!({"action":"list"}));"page.tabs"},
        "fields" => {object.remove("action");"page.read"},
        "grant" => {
            if object.get("confirmed")!=Some(&json!(true)){return Err(ApiErr::coded("page.uploadConsent","page.uploadConsent"));}
            let Some(path)=crate::file_picker::choose(app,crate::file_picker::Kind::WebsiteUpload,None).await? else{return Ok(json!({"cancelled":true}));};
            object.insert("path".into(),json!(path));"page.upload"
        },
        "list"|"revoke"=>"page.upload",
        _=>return Err(fail()),
    };
    let mut value:Value=crate::agent::call(method,request).await?;
    if action=="fields" {
        let fields=value["elements"].as_array().ok_or_else(fail)?.iter().filter(|e|e["tag"]=="input" && e["type"]=="file" && e["disabled"]!=true).map(|e|json!({"element":e["n"],"label":e["label"]})).collect::<Vec<_>>();
        value=json!({"tab_id":value["tab_id"],"run_id":value["run_id"],"snapshot_id":value["snapshot_id"],"fields":fields});
    }
    Ok(value)
}

/// Console output is sensitive website data. Only this native desktop path
/// can create or revoke a grant; the MCP tool can only consume its UUID once.
#[tauri::command]
pub async fn assistants_console(mut request:Value)->Result<Value,ApiErr> {
    let fail=||ApiErr::coded("page.consoleArguments","page.consoleArguments");
    let action=request.get("action").and_then(Value::as_str).ok_or_else(fail)?.to_owned();
    let object=request.as_object_mut().ok_or_else(fail)?;
    if object.keys().any(|k|!matches!(k.as_str(),"action"|"id"|"tab_id"|"expected_run_id"|"grant_id"|"confirmed")){return Err(fail());}
    if action=="profiles" {
        let profiles:Vec<Value>=crate::agent::call("profiles.list",json!({})).await?;
        return Ok(json!({"profiles":profiles.into_iter().filter(|p|p["running"]==true).map(|p|json!({"id":p["id"],"name":p["name"]})).collect::<Vec<_>>() }));
    }
    let method=match action.as_str() {
        "tabs" => {object.remove("action");object.insert("command".into(),json!({"action":"list"}));"page.tabs"},
        "grant" => {if object.get("confirmed")!=Some(&json!(true)){return Err(ApiErr::coded("page.consoleConsent","page.consoleConsent"));}"page.console"},
        "list"|"revoke" => "page.console",
        _=>return Err(fail()),
    };
    Ok(crate::agent::call(method,request).await?)
}

/// HAR fields and scope are fixed by a native, per-capture confirmation.
#[tauri::command]
pub async fn assistants_har(mut request:Value)->Result<Value,ApiErr> {
    let fail=||ApiErr::coded("page.harArguments","page.harArguments");
    let action=request.get("action").and_then(Value::as_str).ok_or_else(fail)?.to_owned();
    let object=request.as_object_mut().ok_or_else(fail)?;
    if object.keys().any(|k|!matches!(k.as_str(),"action"|"id"|"tab_id"|"expected_run_id"|"grant_id"|"confirmed"|"fields"|"sample_ms")){return Err(fail());}
    if action=="profiles" {
        let profiles:Vec<Value>=crate::agent::call("profiles.list",json!({})).await?;
        return Ok(json!({"profiles":profiles.into_iter().filter(|p|p["running"]==true).map(|p|json!({"id":p["id"],"name":p["name"]})).collect::<Vec<_>>() }));
    }
    let method=match action.as_str() {
        "tabs"=>{object.remove("action");object.insert("command".into(),json!({"action":"list"}));"page.tabs"},
        "grant"=>{if object.get("confirmed")!=Some(&json!(true)){return Err(ApiErr::coded("page.harConsent","page.harConsent"));}"page.har"},
        "list"|"revoke"=>"page.har",
        _=>return Err(fail()),
    };
    Ok(crate::agent::call(method,request).await?)
}

#[tauri::command]
pub async fn assistants_connect(client: String) -> Result<State, ApiErr> {
    let (agent, problem) = agent();
    let agent = match (agent, problem) {
        (Some(a), None) => a,
        (_, Some("not_installed")) => {
            return Err(ApiErr::coded(
                "err.aiNotInstalled",
                "Fury is running from the disk image or Downloads. Move it to Applications, open it from there, and connect again.",
            ))
        }
        _ => return Err(ApiErr::local("the fury-agent binary was not found beside the application")),
    };
    if client == "codex_cli" && !has_program("codex") {
        return Err(ApiErr::local("Codex CLI was not found on PATH."));
    }
    if client == "claude_code" && !has_program("claude") {
        return Err(ApiErr::local("Claude Code was not found on PATH."));
    }
    if client == "codex_cli" {
        write_codex(&codex_config(),Some(&agent))?;
        return Ok(state());
    }
    let paths = configs(&client);
    if paths.is_empty() {
        return Err(ApiErr::local(format!("unknown assistant {client:?}")));
    }
    // Every location that exists, or the first if none does: Claude Desktop
    // creates its directory on first run, and writing ahead of it is harmless.
    let existing: Vec<&PathBuf> = paths.iter().filter(|p| p.parent().is_some_and(Path::exists)).collect();
    let targets: Vec<&PathBuf> = if existing.is_empty() { vec![&paths[0]] } else { existing };
    for path in targets {
        let config = read(path)?;
        write(path, &with_entry(config, &agent))?;
    }
    Ok(state())
}

#[tauri::command]
pub async fn assistants_disconnect(client: String) -> Result<State, ApiErr> {
    if client == "codex_cli" {
        write_codex(&codex_config(),None)?;
        return Ok(state());
    }
    let paths = configs(&client);
    if paths.is_empty(){return Err(ApiErr::local(format!("unknown assistant {client:?}")));}
    for path in paths {
        if !path.exists() {
            continue;
        }
        let config = read(&path)?;
        if ours(&config).is_some() {
            write(&path, &without_entry(config))?;
        }
    }
    Ok(state())
}

/// For Claude Code, which reads skills from ~/.claude/skills. Claude Desktop
/// and Cursor need no file: they get the same text from the server itself.
#[tauri::command]
pub async fn assistants_install_skill() -> Result<State, ApiErr> {
    let path = skill_path();
    let fail = |e: std::io::Error| ApiErr::local(format!("could not write {}: {e}", path.display()));
    std::fs::create_dir_all(path.parent().unwrap()).map_err(fail)?;
    std::fs::write(&path, SKILL).map_err(fail)?;
    Ok(state())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_entry_goes_in_and_everything_else_stays() {
        let before = json!({
            "preferences": { "x": 1 },
            "mcpServers": { "other": { "command": "node", "args": ["a.js"] } },
        });
        let after = with_entry(before.clone(), Path::new("/Applications/Fury.app/Contents/MacOS/fury-agent"));
        assert_eq!(after["preferences"], before["preferences"]);
        assert_eq!(after["mcpServers"]["other"], before["mcpServers"]["other"]);
        assert_eq!(after["mcpServers"]["fury"]["args"], json!(["mcp"]));
        let removed = without_entry(after);
        assert_eq!(removed, before);
    }

    #[test]
    fn a_config_with_no_servers_gets_the_section() {
        let after = with_entry(json!({ "preferences": {} }), Path::new("/x/fury-agent"));
        assert_eq!(after["mcpServers"]["fury"]["command"], "/x/fury-agent");
    }

    #[test]
    fn a_broken_file_is_refused_and_left_alone() {
        let dir = std::env::temp_dir().join(format!("fury-assist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("c.json");
        std::fs::write(&f, "{ not json").unwrap();
        assert!(read(&f).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{ not json");
        std::fs::write(&f, "{\"a\":1}").unwrap();
        write(&f, &with_entry(read(&f).unwrap(), Path::new("/x/fury-agent"))).unwrap();
        assert!(dir.join("c.json.before-fury").exists(), "the original is kept");
        assert_eq!(read(&f).unwrap()["a"], 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_valid_json_value_with_a_broken_config_shape_is_preserved() {
        let dir = std::env::temp_dir().join(format!("fury-assist-shape-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("client.json");
        for text in ["[]", "null", "{\"mcpServers\":\"CLIENT_SECRET_FIXTURE\"}"] {
            std::fs::write(&path, text).unwrap();
            assert!(read(&path).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            assert!(!path.with_extension("json.before-fury").exists());
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn codex_connection_changes_only_the_fury_table() {
        let dir=std::env::temp_dir().join(format!("fury-codex-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path=dir.join("config.toml");
        std::fs::write(&path,"# kept comment\nmodel = 'existing'\n\n[mcp_servers.other]\ncommand = 'node'\nargs = ['server.js']\n").unwrap();
        write_codex(&path,Some(Path::new("C:/Fury Copy/fury-agent.exe"))).unwrap();
        let mut document=read_codex(&path).unwrap();
        assert_eq!(codex_entry(&document).unwrap(),json!({"command":"C:/Fury Copy/fury-agent.exe","args":["mcp"]}));
        assert_eq!(document["model"].as_str(),Some("existing"));
        assert_eq!(document["mcp_servers"]["other"]["command"].as_str(),Some("node"));
        write_codex(&path,None).unwrap();
        document=read_codex(&path).unwrap();
        assert!(codex_entry(&document).is_none());
        assert_eq!(document["mcp_servers"]["other"]["args"][0].as_str(),Some("server.js"));
        assert!(dir.join("config.toml.before-fury").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_codex_toml_is_left_unchanged() {
        let dir=std::env::temp_dir().join(format!("fury-codex-invalid-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path=dir.join("config.toml");
        std::fs::write(&path,"[broken\nsecret = 'keep'").unwrap();
        assert!(write_codex(&path,Some(Path::new("/fury-agent"))).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(),"[broken\nsecret = 'keep'");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn connection_test_failure_has_no_backend_or_config_secrets() {
        let error = test_agent(Path::new("/MCP_PRIVATE_FIXTURE/missing-agent")).await.err().unwrap();
        let response = serde_json::to_string(&error).unwrap();
        assert!(response.contains("err.aiConnection"));
        assert!(!response.contains("MCP_PRIVATE_FIXTURE"));
    }

    #[tokio::test]
    async fn a_non_protocol_process_is_not_reported_as_connected() {
        // This test executable treats `mcp` as an unmatched test filter and
        // exits with ordinary text, not JSON-RPC. No agent or browser starts.
        let error = test_agent(&std::env::current_exe().unwrap()).await.err().unwrap();
        assert!(serde_json::to_string(&error).unwrap().contains("err.aiConnection"));
    }

    #[test]
    fn the_skill_is_the_one_the_server_sends() {
        // Git may check Markdown out as CRLF on Windows; YAML frontmatter
        // has the same first two lines on either platform.
        assert_eq!(SKILL.lines().take(2).collect::<Vec<_>>(), ["---", "name: fury"]);
        assert!(SKILL.contains("fury_read_page"));
    }

    #[test]
    fn model_bridge_is_exact_and_does_not_forward_native_methods() {
        for method in ["connections.list", "connections.save", "connections.remove", "connections.test", "tools", "turn.start", "turn.status", "turn.stop", "turn.confirm"] {
            assert_eq!(model_method(method).unwrap(), format!("ai.{method}"));
        }
        for method in ["profile.launch", "ai.turn.start", "turn.start.extra", "", "vault.retry", "shell"] {
            let error = model_method(method).unwrap_err();
            assert_eq!(error.code.as_deref(), Some("ai.methodMissing"));
        }
    }
}
