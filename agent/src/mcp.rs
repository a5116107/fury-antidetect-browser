// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! `fury-agent mcp`: Fury as an MCP server, for Claude Desktop, Cursor, Claude
//! Code and any other client that speaks the Model Context Protocol.
//!
//! It is this binary rather than a script because a script needs an
//! interpreter, and the Python one that came before it (tools/mcp/fury-mcp.py,
//! removed in 0.2.18) also needed the local HTTP API switched on with an
//! environment variable no ordinary install sets. So it worked for whoever
//! wrote it. A tester looking for MCP "like AdsPower has" found the paragraph
//! in the README and nothing in the application (08.10.2026).
//!
//! Every installed copy has this binary, so the desktop can point a client at
//! it with one button. It talks to the agent over the same socket the desktop
//! uses -- no port, no token -- and starts the agent if nothing answers.
//!
//! What it may do is a fixed list (TOOLS), and that list is the whole surface:
//! there is no "call any method" tool. It can read the profile list, create
//! profiles and save proxies, rename, tag and re-proxy a profile, move one to
//! the Trash, open and close profiles, warm them, and drive the page of one it
//! opened. Creating was added on a tester's request (08.10.2026): "AdsPower's
//! AI does everything". It cannot erase a profile, change a fingerprint,
//! export cookies or read passwords; proxy passwords and notes are cut out of
//! everything it returns, because what it returns goes to a model provider.
//!
//! Protocol: newline-delimited JSON-RPC 2.0 on stdin/stdout. Nothing else may
//! ever be written to stdout -- logging goes to stderr and the log file.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
mod tasks;

const PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// The skill, delivered by the server itself: clients put `instructions` from
/// the handshake in front of the model, so it knows how Fury works without the
/// person installing anything else. The same text ships as SKILL.md from the
/// desktop for clients that read skills from disk.
pub const SKILL: &str = include_str!("../../shared/mcp/SKILL.md");

/// The skill without its front matter, which is for skill loaders, not for
/// the model.
pub fn instructions() -> &'static str {
    SKILL
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map(|(_, body)| body.trim_start())
        .unwrap_or(SKILL)
}

type Reply = Pin<Box<dyn Future<Output = anyhow::Result<Value>> + Send>>;
/// One request to the agent. A function rather than the socket itself, so the
/// tests can answer for the agent.
pub type Backend = dyn Fn(&'static str, Value) -> Reply + Send + Sync;

/// One catalog/schema for external MCP and the in-app model service.
pub(crate) fn tool_catalog() -> Vec<Value> {
    TOOLS.iter().map(|tool| json!({"name":tool.name,"description":tool.description,
        "inputSchema":tool.input_schema()})).collect()
}

pub(crate) fn validate_tool_arguments(name: &str, args: &Value) -> anyhow::Result<()> {
    let tool = TOOLS.iter().find(|tool| tool.name == name).ok_or_else(|| anyhow::anyhow!("Unknown tool"))?;
    validate_arguments(args, &tool.input_schema(), "arguments")
}

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: fn() -> Value,
}

impl Tool {
    fn input_schema(&self) -> Value {
        let mut schema = (self.schema)();
        if page_method(self.name).is_some() {
            schema["properties"]["tab_id"] = json!({"type":"string","description":"An exact top-level id from fury_list_tabs; pair with expected_run_id"});
            schema["properties"]["expected_run_id"] = json!({"type":"string","description":"The run_id from fury_list_tabs; old runs are rejected"});
            schema["dependentRequired"] = json!({"tab_id":["expected_run_id"]});
        }
        schema["additionalProperties"] = json!(false);
        for (name, field) in schema["properties"].as_object_mut().unwrap() {
            match field["type"].as_str() {
                Some("string") => {
                    if matches!(name.as_str(), "profile" | "workflow" | "task_id" | "request_id" | "name" | "tab_id" | "expected_run_id") {
                        field["minLength"] = json!(1);
                    }
                    field["maxLength"] = json!(match name.as_str() {
                        "lines" => 2 * 1024 * 1024,
                        "text" => 100_000,
                        "inputs_json" => 16_384,
                        "url" | "proxy_line" => 8192,
                        _ => 256,
                    });
                    if matches!(name.as_str(), "request_id" | "expected_run_id" | "snapshot_id") { field["format"] = json!("uuid"); }
                }
                Some("array") => {
                    field["maxItems"] = json!(100);
                    field["items"]["maxLength"] = json!(8192);
                    if name == "profiles" {
                        field["minItems"] = json!(1);
                    }
                }
                Some("integer") => {
                    let (min, max) = match name.as_str() {
                        "count" => (1u64, 50u64),
                        "version" => (1, u32::MAX as u64),
                        "revision" => (0, u64::MAX),
                        "start_at_ms" => (1, 32_503_680_000_000),
                        "every_minutes" => (1, 1440),
                        "runs" => (1, 100),
                        "days" => (1, 90),
                        "sites_min" | "sites_max" => (1, 100),
                        "hour_from" => (0, 23),
                        "hour_to" => (1, 24),
                        "max_chars" => (0, 100_000),
                        "element" => (0, 199),
                        "sample_ms" => (500, 5000),
                        _ => unreachable!("integer bound missing for MCP field {name}"),
                    };
                    field["minimum"] = json!(min);
                    field["maximum"] = json!(max);
                }
                _ => {}
            }
        }
        schema
    }
}

/// Validate the subset used by this fixed tool catalog. Do not coerce a wrong
/// type into a default: that could turn a malformed request into a real write.
fn validate_arguments(value: &Value, schema: &Value, field: &str) -> anyhow::Result<()> {
    use anyhow::ensure;
    if let Some(allowed) = schema["enum"].as_array() {
        ensure!(allowed.contains(value), "{field} must be one of its listed choices");
    }
    match schema["type"].as_str() {
        Some("object") => {
            let object = value.as_object().ok_or_else(|| anyhow::anyhow!("{field} must be an object"))?;
            if let Some(required) = schema["required"].as_array() {
                for key in required.iter().filter_map(Value::as_str) {
                    ensure!(object.contains_key(key), "{key} is required");
                }
            }
            if let Some(dependencies) = schema["dependentRequired"].as_object() {
                for (key, required) in dependencies {
                    if object.contains_key(key) {
                        for field in required.as_array().into_iter().flatten().filter_map(Value::as_str) {
                            ensure!(object.contains_key(field), "{field} is required with {key}");
                        }
                    }
                }
            }
            for (key, value) in object {
                let property = schema["properties"].get(key).ok_or_else(|| anyhow::anyhow!("unsupported tool argument"))?;
                validate_arguments(value, property, key)?;
            }
        }
        Some("string") => {
            let text = value.as_str().ok_or_else(|| anyhow::anyhow!("{field} must be a string"))?;
            ensure!(schema["minLength"].as_u64().unwrap_or(0) == 0 || !text.trim().is_empty(), "{field} must not be blank");
            ensure!(text.chars().count() <= schema["maxLength"].as_u64().unwrap_or(u64::MAX) as usize, "{field} exceeds its length limit");
            if schema["format"] == "uuid" { ensure!(uuid::Uuid::parse_str(text).is_ok(), "{field} must be a UUID"); }
        }
        Some("integer") => {
            let number = value.as_u64().ok_or_else(|| anyhow::anyhow!("{field} must be a non-negative integer"))?;
            ensure!(number >= schema["minimum"].as_u64().unwrap_or(0) && number <= schema["maximum"].as_u64().unwrap_or(u64::MAX), "{field} is outside its supported range");
        }
        Some("boolean") => ensure!(value.is_boolean(), "{field} must be a boolean"),
        Some("array") => {
            let items = value.as_array().ok_or_else(|| anyhow::anyhow!("{field} must be an array"))?;
            ensure!(items.len() as u64 >= schema["minItems"].as_u64().unwrap_or(0) && items.len() as u64 <= schema["maxItems"].as_u64().unwrap_or(u64::MAX), "{field} has an unsupported item count");
            for item in items {
                validate_arguments(item, &schema["items"], field)?;
            }
        }
        _ => anyhow::bail!("unsupported MCP argument schema"),
    }
    Ok(())
}

fn profile_arg() -> Value {
    json!({ "type": "string", "description": "Profile id, or its exact name as shown in Fury" })
}

fn page_method(name: &str) -> Option<&'static str> {
    match name {
        "fury_open_url" => Some("page.navigate"), "fury_read_page" => Some("page.read"),
        "fury_click" => Some("page.click"), "fury_type" => Some("page.type"),
        "fury_screenshot" => Some("page.screenshot"),
        "fury_set_form_field" => Some("page.form"),
        "fury_use_upload_grant" => Some("page.upload"),
        "fury_read_network" => Some("page.network"),
        "fury_read_console" => Some("page.console"),
        "fury_read_har" => Some("page.har"),
        _ => None,
    }
}

fn tab_schema(action: &str) -> Value {
    let mut schema=json!({"type":"object","properties":{"profile":profile_arg()},"required":["profile"]});
    let mut fields=vec![];
    if action!="list" { fields.push("expected_run_id"); }
    if action=="open" { fields.extend(["url","request_id"]); }
    if action=="select" || action=="close" { fields.push("tab_id"); }
    for field in fields {schema["properties"][field]=json!({"type":"string"});schema["required"].as_array_mut().unwrap().push(json!(field));}
    if action=="close" {schema["properties"]["confirmed"]=json!({"type":"boolean","enum":[true]});schema["required"].as_array_mut().unwrap().push(json!("confirmed"));}
    schema
}

const TOOLS: &[Tool] = &[
    Tool {name:"fury_read_network",description:"Observe network metadata for 500–5000 ms (default 2000) in one exact running local environment/tab from fury_list_tabs. No navigation, browser launch, proxy/cache change, Runtime enable, bodies, cookies, headers, full URLs or raw errors. Only top-level requests started in this window; child frames/workers and earlier requests are excluded. Destination origins identify websites and are shared with the assistant's model. HTTP error responses, transport failures and unfinished requests are different; this is not a proxy-health verdict. no_activity is not proof of healthy connectivity, limited is partial. The existing automation port is required; leave ordinary windows intact. Console and HAR each require separate exact desktop confirmation.",schema:||json!({"type":"object","properties":{
        "profile":profile_arg(),"sample_ms":{"type":"integer"}
    },"required":["profile","expected_run_id","tab_id"]})},
    Tool {name:"fury_read_console",description:"Read one 500–5000 ms sample (default 2000) of console output from one exact running local environment/tab. Requires the UUID grant explicitly created in Fury's desktop for that exact run and tab; MCP cannot create, list or renew grants. Console text may contain page content or secrets and is redacted, then shared with the assistant's model provider. The grant is consumed once. Preserve the same UUID request_id after an uncertain result; never issue a new read. No ordinary Runtime listener is left enabled, no navigation or browser launch occurs, and no raw protocol errors are returned.",schema:||json!({"type":"object","properties":{
        "profile":profile_arg(),"grant_id":{"type":"string","format":"uuid"},"request_id":{"type":"string"},"sample_ms":{"type":"integer"}
    },"required":["profile","expected_run_id","tab_id","grant_id","request_id"]})},
    Tool {name:"fury_read_har",description:"Capture one bounded HAR sample (500–5000 ms, default 2000) from the exact running local environment and top-level tab. Requires a one-time UUID authorization created and confirmed in Fury desktop for this exact run/tab; the selected request/response headers and/or bodies cannot be expanded by MCP. Full URLs may contain sensitive paths and query values. Selected data is shared with the connected assistant's model provider. Up to 1000 requests, 64 KiB per body, 32 body entries and 2 MiB total; limits are reported as partial/truncated. Preserve the same request_id after an uncertain reply. No navigation, launch, proxy/cache change, persistence or raw protocol error.",schema:||json!({"type":"object","properties":{
        "profile":profile_arg(),"grant_id":{"type":"string","format":"uuid"},"request_id":{"type":"string","format":"uuid"}
    },"required":["profile","expected_run_id","tab_id","grant_id","request_id"]})},
    Tool {name:"fury_use_upload_grant",description:"Consume one short-lived file authorization explicitly created in Fury's desktop. Never accepts a local path or creates a grant. The person must confirm the exact website/run/tab and may expose file contents to the website immediately on selection. Supply confirmed=true, its grant_id, exact tab_id/expected_run_id and a fresh UUID request_id. Preserve all arguments and that request id after an uncertain reply; the original receipt is replayed, never another selection. selected confirms native file selection only, not server upload success; unverified/result_unknown require checking the actual website, not a fresh retry. No directory, multiple files or team authority.",schema:||json!({"type":"object","properties":{
        "profile":profile_arg(),"grant_id":{"type":"string","format":"uuid"},"request_id":{"type":"string"},"confirmed":{"type":"boolean","enum":[true]}
    },"required":["profile","expected_run_id","tab_id","grant_id","request_id","confirmed"]})},
    Tool {name:"fury_set_form_field",description:"Set one ordinary field in the exact local run/tab and latest snapshot_id from fury_read_page. Actions: fill replaces ordinary text (empty text clears); select sets enabled native option values; check sets a checkbox/radio state (radio only true). Pass only the matching text/values/checked argument. No submit, files, passwords, payment/OTP fields, frames or custom widgets. applied/unchanged have immediate DOM readback; unverified means a site handler changed or replaced the field: read the exact tab, never blindly repeat. Repeating a matching state dispatches no events; DOM changes reject before writing. Standard DOM input/change events are not human-trusted events.",schema:||json!({"type":"object","properties":{
        "profile":profile_arg(),"snapshot_id":{"type":"string"},"element":{"type":"integer"},
        "action":{"type":"string","enum":["fill","select","check"]},"text":{"type":"string"},
        "values":{"type":"array","items":{"type":"string"}},"checked":{"type":"boolean"}
    },"required":["profile","expected_run_id","tab_id","snapshot_id","element","action"]})},
    Tool {name:"fury_list_tabs",description:"List this local running environment's top-level website tabs, selected tab and run_id. Addresses omit credentials, query and fragment. Requires an existing automation-enabled browser; never launches another browser.",schema:||tab_schema("list")},
    Tool {name:"fury_open_tab",description:"Open and select a website tab in the exact run returned by fury_list_tabs. Use a fresh UUID request_id and preserve that id and identical arguments for uncertain retries. Results distinguish ready from load_failed/not_ready; retrying never creates another tab. Up to 200 creation receipts per run.",schema:||tab_schema("open")},
    Tool {name:"fury_select_tab",description:"Select an exact tab from fury_list_tabs in the same environment run. Subsequent page tools use that selection; an externally closed tab reports missing rather than switching to another page.",schema:||tab_schema("select")},
    Tool {name:"fury_close_tab",description:"Close only the named top-level tab in the exact environment run after the person confirms it. Requires confirmed=true. Keeps the last website tab and leaves other environments running; closing the environment uses fury_stop_profile separately.",schema:||tab_schema("close")},
    Tool {
        name: "fury_status",
        description: "Fury's version, whether the browser is installed, and which profiles are open.",
        schema: || json!({ "type": "object", "properties": {} }),
    },
    Tool {
        name: "fury_list_profiles",
        description: "The profiles on this machine: id, name, tags, stage, project, proxy and whether each is open. \
                      Filter by text, tag or project; with none, everything.",
        schema: || json!({ "type": "object", "properties": {
            "query": { "type": "string", "description": "Part of the name, a tag or a proxy host" },
            "tag": { "type": "string", "description": "Only profiles with this tag" },
            "project": { "type": "string", "description": "Only profiles in this project (name)" },
            "open_only": { "type": "boolean", "description": "Only profiles that are open now" },
        }}),
    },
    Tool {
        name: "fury_list_proxies",
        description: "Saved proxies: name, type, host, port, last seen country and IP. Passwords are never returned.",
        schema: || json!({ "type": "object", "properties": {} }),
    },
    Tool {
        name: "fury_list_personas",
        description: "The machines a profile can be: id, OS, GPU, the machine's own screen, and how common each is among \
                      real users. A desktop profile does not report that screen: unless a size is chosen in the \
                      profile's settings, sites see the monitor it runs on. A phone reports its own. \
                      Prefer common ones; the OS should usually match the person's own computer.",
        schema: || json!({ "type": "object", "properties": {
            "os": { "type": "string", "description": "Only this OS: windows, macos" },
        }}),
    },
    Tool {
        name: "fury_create_profiles",
        description: "Create one profile or a batch on this machine. Each gets its own fingerprint seed. \
                      Without a persona, machines are spread by how common they are (or restricted to `os`). \
                      Give each account its own proxy: profiles sharing one exit are linked by it.",
        schema: || json!({ "type": "object", "properties": {
            "name": { "type": "string", "description": "Name, or a pattern with {n} for a batch, e.g. \"Shop {n}\"" },
            "count": { "type": "integer", "description": "How many, 1-50 (default 1)" },
            "tags": { "type": "array", "items": { "type": "string" } },
            "proxy": { "type": "string", "description": "A saved proxy's id or name (fury_list_proxies)" },
            "proxy_line": { "type": "string", "description": "Or a proxy as a line, e.g. socks5://user:pass@host:port; it is saved first" },
            "persona": { "type": "string", "description": "Persona id from fury_list_personas" },
            "os": { "type": "string", "description": "Or just the OS: windows, macos" },
            "start_urls": { "type": "array", "items": { "type": "string" } },
            "stage": { "type": "string", "description": "The account's stage, e.g. warming" },
        }, "required": ["name"] }),
    },
    Tool {
        name: "fury_update_profile",
        description: "Change a profile on this machine: name, tags, stage, proxy, start pages. \
                      Only the fields given change. The fingerprint is never changed here.",
        schema: || json!({ "type": "object", "properties": {
            "profile": profile_arg(),
            "name": { "type": "string" },
            "tags": { "type": "array", "items": { "type": "string" } },
            "stage": { "type": "string" },
            "proxy": { "type": "string", "description": "A saved proxy's id or name; empty string removes the proxy" },
            "start_urls": { "type": "array", "items": { "type": "string" } },
        }, "required": ["profile"] }),
    },
    Tool {
        name: "fury_add_proxies",
        description: "Save proxies from text, one per line, in any common format (host:port:user:pass, \
                      user:pass@host:port, scheme://...). Returns what was saved and which lines were not understood.",
        schema: || json!({ "type": "object", "properties": {
            "lines": { "type": "string" },
            "name_prefix": { "type": "string", "description": "Optional prefix for their names" },
        }, "required": ["lines"] }),
    },
    Tool {
        name: "fury_move_to_trash",
        description: "Move a profile to Fury's Trash. It can be restored from there; nothing is erased. \
                      Ask the person before doing this.",
        schema: || json!({ "type": "object", "properties": { "profile": profile_arg() }, "required": ["profile"] }),
    },
    Tool {
        name: "fury_start_profile",
        description: "Open a profile's browser window, through its proxy, ready to be driven with the page tools. \
                      A visible window opens on the person's screen; with background it opens behind their \
                      other windows without taking focus, and stays there until they switch to it.",
        schema: || json!({ "type": "object", "properties": {
            "profile": profile_arg(),
            "background": { "type": "boolean", "description": "open the window behind the person's other \
                windows without taking focus, for work they do not need to watch. Not headless: it is an \
                ordinary window, and they can switch to it at any time" },
        }, "required": ["profile"] }),
    },
    Tool {
        name: "fury_stop_profile",
        description: "Close a profile's browser. Cookies and history are kept in the profile.",
        schema: || json!({ "type": "object", "properties": { "profile": profile_arg() }, "required": ["profile"] }),
    },
    Tool {
        name: "fury_open_url",
        description: "Go to an address in an open profile's current tab and wait for it to load.",
        schema: || json!({ "type": "object", "properties": {
            "profile": profile_arg(),
            "url": { "type": "string", "description": "http(s) address; a bare domain is taken as https" },
        }, "required": ["profile", "url"] }),
    },
    Tool {
        name: "fury_read_page",
        description: "The current page of an open profile: address, title, visible text, and a numbered list of \
                      links, buttons and fields. Use the numbers with fury_click and fury_type.",
        schema: || json!({ "type": "object", "properties": {
            "profile": profile_arg(),
            "max_chars": { "type": "integer", "description": "Text to return, default 8000, at most 100000" },
        }, "required": ["profile"] }),
    },
    Tool {
        name: "fury_click",
        description: "Click element N from the last fury_read_page, as a mouse click at its position.",
        schema: || json!({ "type": "object", "properties": {
            "profile": profile_arg(),
            "element": { "type": "integer", "description": "The number from fury_read_page" },
        }, "required": ["profile", "element"] }),
    },
    Tool {
        name: "fury_type",
        description: "Type text into element N (it is clicked first), or into whatever has focus. \
                      submit presses Enter afterwards.",
        schema: || json!({ "type": "object", "properties": {
            "profile": profile_arg(),
            "text": { "type": "string" },
            "element": { "type": "integer", "description": "The number from fury_read_page" },
            "submit": { "type": "boolean" },
        }, "required": ["profile", "text"] }),
    },
    Tool {
        name: "fury_screenshot",
        description: "A picture of what an open profile's tab shows now.",
        schema: || json!({ "type": "object", "properties": { "profile": profile_arg() }, "required": ["profile"] }),
    },
    Tool {
        name: "fury_warm_up",
        description: "Warm profiles: open each, visit sites with human-like pauses and scrolling so it collects \
                      ordinary cookies, optionally close it after. Runs in the background; see fury_warm_status.",
        schema: || json!({ "type": "object", "properties": {
            "profiles": { "type": "array", "items": { "type": "string" }, "description": "Ids or exact names" },
            "urls": { "type": "array", "items": { "type": "string" }, "description": "Sites to visit; default is Fury's list" },
            "close_after": { "type": "boolean", "description": "Close each profile when done (default true)" },
        }, "required": ["profiles"] }),
    },
    Tool {
        name: "fury_warm_status",
        description: "Progress of warm-ups: which site each profile is on, cookies collected, finished or failed.",
        schema: || json!({ "type": "object", "properties": {} }),
    },
    Tool {
        name: "fury_farm_plan",
        description: "Farm profiles on a schedule: every day for a number of days, each opens a few of the sites at \
                      random times within the given hours (in the profile's own timezone), reads them like a warm-up \
                      and closes. Runs while Fury's agent runs; see fury_farm_status.",
        schema: || json!({ "type": "object", "properties": {
            "profiles": { "type": "array", "items": { "type": "string" }, "description": "Ids or exact names" },
            "days": { "type": "integer", "description": "How many days (1-90)" },
            "sites_min": { "type": "integer", "description": "Fewest sites a day (default 5)" },
            "sites_max": { "type": "integer", "description": "Most sites a day (default 12)" },
            "hour_from": { "type": "integer", "description": "Earliest local hour (default 10)" },
            "hour_to": { "type": "integer", "description": "Local hour to stop by (default 22)" },
            "urls": { "type": "array", "items": { "type": "string" }, "description": "Sites to draw from; default is Fury's list" },
            "name": { "type": "string", "description": "A name for the plan" },
        }, "required": ["profiles", "days"] }),
    },
    Tool {
        name: "fury_farm_status",
        description: "Farming plans: for each profile, days done of days, sites read, cookies, when the next session is, \
                      and the last error.",
        schema: || json!({ "type": "object", "properties": {} }),
    },
    Tool {
        name: "fury_list_workflows",
        description: "Published local workflows: ids, version/digest, non-secret input names and whether they are eligible for MCP scheduling. No source code, notes, input defaults or credentials are returned. Trust scripts in the Fury window first.",
        schema: || json!({"type":"object","properties":{}}),
    },
    Tool {
        name: "fury_schedule_workflow",
        description: "Schedule an existing published local workflow using the original task center. Ask the user to confirm the exact code version, environments and schedule before passing confirmed=true. Never grants code trust. Only non-secret inputs; credential-using scripts stay in the Fury window. once/interval require an explicit UTC start_at_ms; daily follows each profile's timezone; on_open borrows only a new user-opened local Chromium window. Reuse request_id and identical arguments after an uncertain response; do not create a new request id to retry a write.",
        schema: || json!({"type":"object","properties":{
            "workflow":{"type":"string"},"version":{"type":"integer"},
            "profiles":{"type":"array","items":{"type":"string"}},
            "name":{"type":"string"},"request_id":{"type":"string","description":"A fresh UUID for this operation; preserve it for an identical retry"},
            "schedule":{"type":"string","enum":["once","daily","interval","on_open"]},
            "start_at_ms":{"type":"integer"},"every_minutes":{"type":"integer"},"runs":{"type":"integer"},
            "days":{"type":"integer"},"hour_from":{"type":"integer"},"hour_to":{"type":"integer"},
            "inputs_json":{"type":"string","description":"A JSON object of ordinary input values. No secret references or credentials; default {}"},
            "confirmed":{"type":"boolean","enum":[true]},
        },"required":["workflow","version","profiles","name","request_id","schedule","confirmed"]}),
    },
    Tool {
        name: "fury_task_status",
        description: "Local workflow tasks with actual state, revision, request id and bounded run statuses. Filters by task_id or request_id. No source code, input values, logs, outputs, credentials or remote task data are returned.",
        schema: || json!({"type":"object","properties":{"task_id":{"type":"string"},"request_id":{"type":"string"}}}),
    },
    Tool {
        name: "fury_task_control",
        description: "Pause, resume or cancel a local workflow task after the user's explicit confirmation. Pass its latest revision from fury_task_status. A stale revision changes nothing; read status again. Pause affects future slots; cancellation requests the original executor to stop. This tool never deletes a task or browser data.",
        schema: || json!({"type":"object","properties":{
            "task_id":{"type":"string"},"revision":{"type":"integer"},"action":{"type":"string","enum":["pause","resume","cancel"]},"confirmed":{"type":"boolean","enum":[true]}
        },"required":["task_id","revision","action","confirmed"]}),
    },
];

pub async fn serve() -> anyhow::Result<()> {
    let backend: Box<Backend> = Box::new(|method, params| Box::pin(agent_call(method, params)));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&*backend, msg).await,
            Err(e) => Some(json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": -32700, "message": format!("not JSON: {e}") },
            })),
        };
        if let Some(reply) = reply {
            let mut bytes = serde_json::to_vec(&reply)?;
            bytes.push(b'\n');
            out.write_all(&bytes).await?;
            out.flush().await?;
        }
    }
    Ok(())
}

/// One message in, at most one out. Notifications get nothing back.
pub async fn handle(backend: &Backend, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or_default();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let ok = |result: Value| Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    let err = |code: i64, message: String| {
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }))
    };
    match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
            let version = PROTOCOLS.iter().find(|v| **v == asked).copied().unwrap_or(PROTOCOLS[0]);
            ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "fury", "title": "Fury", "version": env!("CARGO_PKG_VERSION") },
                "instructions": instructions(),
            }))
        }
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({ "tools": tool_catalog() })),
        // Asked for by some clients whatever the capabilities say; an empty
        // answer is better than an error in their log.
        "resources/list" => ok(json!({ "resources": [] })),
        "prompts/list" => ok(json!({ "prompts": [] })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
            let Some(tool) = TOOLS.iter().find(|t| t.name == name) else {
                return err(-32602, format!("no tool {name:?}"));
            };
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            // A failure is the tool's answer, not a protocol error: the model
            // reads it and can do something about it.
            let result = match validate_arguments(&args, &tool.input_schema(), "arguments") {
                Ok(()) => call_tool(backend, name, &args).await,
                Err(error) => Err(error),
            };
            match result {
                Ok(content) => ok(json!({ "content": content, "isError": false })),
                Err(e) => ok(json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true })),
            }
        }
        _ => err(-32601, format!("no method {method:?}")),
    }
}

fn text(v: &Value) -> Vec<Value> {
    vec![json!({ "type": "text", "text": serde_json::to_string_pretty(v).unwrap_or_default() })]
}

fn s<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty())
}

async fn call_tool(backend: &Backend, name: &str, args: &Value) -> anyhow::Result<Vec<Value>> {
    if name == "fury_read_network" {
        let mut params = args.clone();
        params.as_object_mut().unwrap().remove("profile");
        params["id"] = json!("mcp-validation");
        crate::browse::network::Request::parse(&params)?;
    }
    if name == "fury_read_console" {
        let mut params = args.clone();
        params.as_object_mut().unwrap().remove("profile");
        params["id"] = json!("mcp-validation");
        params["action"] = json!("read");
        crate::browse::console::Request::parse(&params)?;
    }
    if name == "fury_read_har" {
        let mut params=args.clone();
        params.as_object_mut().unwrap().remove("profile");
        params["id"]=json!("mcp-validation");
        params["action"]=json!("read");
        crate::browse::har::Request::parse(&params)?;
    }
    if name == "fury_set_form_field" {
        let mut params = args.clone();
        params.as_object_mut().unwrap().remove("profile");
        params["id"] = json!("mcp-validation");
        crate::browse::form::Request::parse(&params)?;
    }
    match name {
        "fury_status" => {
            let st = backend("status", json!({})).await?;
            Ok(text(&json!({
                "version": st.get("version"),
                "browser_installed": st.get("core").is_some_and(|c| !c.is_null()),
                "browser_problem": st.get("core_problem"),
                "open_profiles": st.get("running"),
            })))
        }
        "fury_list_profiles" => {
            let all = backend("profiles.list", json!({})).await?;
            let rows: Vec<Value> = all
                .as_array()
                .map(|a| a.iter().filter(|p| keep(p, args)).map(summary).collect())
                .unwrap_or_default();
            Ok(text(&json!({ "count": rows.len(), "profiles": rows })))
        }
        "fury_list_proxies" => {
            let all = backend("proxies.list", json!({})).await?;
            let rows: Vec<Value> = all.as_array().map(|a| a.iter().map(proxy_summary).collect()).unwrap_or_default();
            Ok(text(&json!({ "count": rows.len(), "proxies": rows })))
        }
        "fury_list_personas" => {
            let all = backend("personas.list", json!({})).await?;
            let want = s(args, "os").map(os_word);
            let rows: Vec<Value> = all
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|p| want.as_deref().is_none_or(|w| os_word(p.get("os").and_then(Value::as_str).unwrap_or_default()) == w))
                        .map(|p| json!({ "id": p.get("id"), "os": p.get("os"), "gpu": p.get("gpu"), "screen": p.get("screen"), "share": p.get("weight") }))
                        .collect()
                })
                .unwrap_or_default();
            Ok(text(&json!({ "count": rows.len(), "personas": rows })))
        }
        "fury_create_profiles" => {
            let count = args.get("count").and_then(Value::as_u64).unwrap_or(1);
            let name = s(args, "name").ok_or_else(|| anyhow::anyhow!("name is required"))?;
            let proxy_id: Option<String> = match (s(args, "proxy"), s(args, "proxy_line")) {
                (Some(p), _) => Some(proxy_ref(backend, p).await?),
                (None, Some(line)) => Some(import_one_proxy(backend, line).await?),
                (None, None) => None,
            };
            let strings = |k: &str| -> Vec<String> {
                args.get(k)
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default()
            };
            let (tags, start_urls) = (strings("tags"), strings("start_urls"));
            let mut created = Vec::new();
            let mut failed = Vec::new();
            for n in 1..=count {
                let this = if name.contains("{n}") {
                    name.replace("{n}", &n.to_string())
                } else if count == 1 {
                    name.to_string()
                } else {
                    format!("{name} {n}")
                };
                // A persona per profile, not one for the batch: a batch on one
                // persona is a crowd of identical machines, which is the one
                // thing a batch of accounts must not look like.
                let persona = match s(args, "persona") {
                    Some(p) => p.to_string(),
                    None => pick_persona(backend, s(args, "os")).await?,
                };
                // Through profiles.upsert, the window's own path: id and seed
                // left empty are generated by the store, a fresh seed each.
                let profile = json!({
                    "id": "", "project_id": null, "name": this, "notes": "",
                    "tags": tags, "status": s(args, "stage").unwrap_or_default(),
                    "persona_id": persona, "fp_seed": 0, "proxy": null, "proxy_id": proxy_id,
                    "timezone": null, "languages": null, "overrides": {},
                    "start_urls": start_urls, "allow_no_proxy": false, "last_opened_at": null,
                });
                match backend("profiles.upsert", profile).await {
                    Ok(r) => created.push(json!({ "name": this, "id": r.get("id"), "persona": persona })),
                    Err(e) => failed.push(json!({ "name": this, "error": format!("{e:#}") })),
                }
            }
            let mut out = json!({ "created": created, "failed": failed });
            if proxy_id.is_none() {
                out["note"] = json!("No proxy: these profiles will not open until one is set (fury_update_profile).");
            } else if count > 1 {
                out["note"] = json!("All of them share one proxy. Give each account its own exit before using them.");
            }
            Ok(text(&out))
        }
        "fury_update_profile" => {
            let (id, _) = resolve(backend, args).await?;
            let all = backend("profiles.list", json!({})).await?;
            let mut p = all
                .as_array()
                .and_then(|a| a.iter().find(|p| p.get("id").and_then(Value::as_str) == Some(&id)).cloned())
                .ok_or_else(|| anyhow::anyhow!("that profile is not on this machine"))?;
            if p.get("running").and_then(Value::as_bool) == Some(true) {
                anyhow::bail!("the profile is open; close it first (fury_stop_profile)");
            }
            if let Some(n) = s(args, "name") { p["name"] = json!(n); }
            if let Some(t) = args.get("tags").filter(|v| v.is_array()) { p["tags"] = t.clone(); }
            if let Some(st) = args.get("stage").and_then(Value::as_str) { p["status"] = json!(st.trim()); }
            if let Some(u) = args.get("start_urls").filter(|v| v.is_array()) { p["start_urls"] = u.clone(); }
            if let Some(px) = args.get("proxy").and_then(Value::as_str) {
                p["proxy_id"] = if px.trim().is_empty() { Value::Null } else { json!(proxy_ref(backend, px.trim()).await?) };
                p["proxy"] = Value::Null;
            }
            backend("profiles.upsert", p).await?;
            Ok(text(&json!({ "updated": id })))
        }
        "fury_add_proxies" => {
            let lines = s(args, "lines").ok_or_else(|| anyhow::anyhow!("lines is required"))?;
            let r = backend("proxies.importMany", json!({ "text": lines, "name_prefix": s(args, "name_prefix").unwrap_or_default() })).await?;
            Ok(text(&r))
        }
        "fury_move_to_trash" => {
            let (id, name) = resolve(backend, args).await?;
            backend("profiles.delete", json!({ "id": id })).await?;
            Ok(text(&json!({ "moved_to_trash": name, "id": id, "restore": "Fury → Trash → Restore" })))
        }
        "fury_start_profile" => {
            let (id, name) = resolve(backend, args).await?;
            let background = args.get("background").and_then(Value::as_bool).unwrap_or(false);
            let r = backend("profile.launch", json!({ "id": id, "cdp": true, "background": background })).await?;
            if r.get("ws_endpoint").is_none() {
                // The launch worked but the core refused the debugging port: a
                // restriction on this profile, and the page tools will say so.
                return Ok(text(&json!({ "opened": name, "id": id, "page_tools": false,
                    "note": "the window is open, but this profile does not allow automation" })));
            }
            Ok(text(&json!({ "opened": name, "id": id, "page_tools": true, "background": background, "run_id":r.get("run_id"), "engine":r.get("engine") })))
        }
        "fury_stop_profile" => {
            let (id, name) = resolve(backend, args).await?;
            backend("profile.stop", json!({ "id": id })).await?;
            Ok(text(&json!({ "closed": name, "id": id })))
        }
        "fury_list_tabs" | "fury_open_tab" | "fury_select_tab" | "fury_close_tab" => {
            let (id, _) = resolve(backend,args).await?;
            let action=match name {"fury_list_tabs"=>"list","fury_open_tab"=>"open","fury_select_tab"=>"select",_=>"close"};
            let mut command=args.clone();
            command.as_object_mut().unwrap().remove("profile");
            command.as_object_mut().unwrap().remove("expected_run_id");
            command["action"]=json!(action);
            Ok(text(&backend("page.tabs",json!({"id":id,"expected_run_id":args.get("expected_run_id"),"command":command})).await?))
        }
        name if page_method(name).is_some() => {
            let (id, _) = resolve(backend,args).await?;
            let mut params=args.clone();
            params.as_object_mut().unwrap().remove("profile");params["id"]=json!(id);
            if name=="fury_use_upload_grant" {params["action"]=json!("use");}
            if name=="fury_read_console" {params["action"]=json!("read");}
            if name=="fury_read_har" {params["action"]=json!("read");}
            let mut value=backend(page_method(name).unwrap(),params).await?;
            if name!="fury_screenshot" {return Ok(text(&value));}
            let image=value.as_object_mut().and_then(|v|v.remove("image")).unwrap_or(Value::Null);
            let mut content=text(&value);
            if let (Some(data),Some(mime))=(image.get("data"),image.get("mime")) {content.push(json!({"type":"image","data":data,"mimeType":mime}));}
            Ok(content)
        }
        "fury_warm_up" => {
            let names: Vec<String> = args
                .get("profiles")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            if names.is_empty() {
                anyhow::bail!("profiles: name at least one");
            }
            let mut ids = Vec::new();
            for n in &names {
                ids.push(resolve(backend, &json!({ "profile": n })).await?.0);
            }
            let urls: Vec<String> = match args.get("urls").and_then(Value::as_array) {
                Some(a) if !a.is_empty() => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
                _ => backend("warm.defaults", json!({}))
                    .await?
                    .get("urls")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default(),
            };
            let plan = json!({
                "urls": urls,
                "close_after": args.get("close_after").and_then(Value::as_bool).unwrap_or(true),
            });
            Ok(text(&backend("warm.start", json!({ "profile_ids": ids, "plan": plan })).await?))
        }
        "fury_warm_status" => Ok(text(&backend("warm.status", json!({})).await?)),
        "fury_farm_plan" => {
            let names: Vec<String> = args
                .get("profiles")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            if names.is_empty() {
                anyhow::bail!("profiles: name at least one");
            }
            let mut targets = Vec::new();
            for n in &names {
                let (id, name) = resolve(backend, &json!({ "profile": n })).await?;
                targets.push(json!({ "id": id, "name": name, "origin": "local" }));
            }
            let urls: Vec<String> = match args.get("urls").and_then(Value::as_array) {
                Some(a) if !a.is_empty() => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
                _ => backend("warm.defaults", json!({}))
                    .await?
                    .get("urls")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default(),
            };
            let int = |k: &str, d: u64| args.get(k).and_then(Value::as_u64).unwrap_or(d);
            let spec = json!({
                "name": s(args, "name").unwrap_or_default(),
                "urls": urls,
                "days": int("days", 7),
                "sites_per_day": [int("sites_min", 5), int("sites_max", 12)],
                "hours": [int("hour_from", 10), int("hour_to", 22)],
                "follow_link": true,
                "set_stage": true,
            });
            Ok(text(&backend("farm.create", json!({ "spec": spec, "targets": targets })).await?))
        }
        "fury_farm_status" => Ok(text(&farm_summary(&backend("farm.list", json!({})).await?))),
        "fury_list_workflows" | "fury_schedule_workflow" | "fury_task_status" | "fury_task_control" => {
            tasks::call(backend, name, args).await.map(|result| text(&result))
        }
        other => anyhow::bail!("no tool {other:?}"),
    }
}

/// The plans as a model needs them: per profile, where it is and what is
/// next, rather than every session of every day.
fn farm_summary(list: &Value) -> Value {
    let farms = list.get("farms").and_then(Value::as_array).cloned().unwrap_or_default();
    let out: Vec<Value> = farms
        .iter()
        .filter(|farm| farm["spec"]["action"].is_null() || farm["spec"]["action"] == "warm")
        .map(|f| {
            let days = f.pointer("/spec/days").cloned().unwrap_or(Value::Null);
            let profiles: Vec<Value> = f
                .get("targets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|t| {
                    let id = t.get("id").and_then(Value::as_str).unwrap_or_default();
                    let tr = f.pointer(&format!("/tracks/{id}")).cloned().unwrap_or_else(|| json!({}));
                    let next = tr
                        .get("sessions")
                        .and_then(Value::as_array)
                        .and_then(|a| a.iter().find(|s| s.get("started_ms").is_none_or(Value::is_null) && s.get("ended").is_none_or(Value::is_null)))
                        .and_then(|s| s.get("at_ms").cloned());
                    json!({
                        "name": t.get("name"),
                        "days_done": tr.get("days_done").cloned().unwrap_or(json!(0)),
                        "days": days,
                        "sites_read": tr.get("sites").cloned().unwrap_or(json!(0)),
                        "cookies": tr.get("cookies"),
                        "next_session_unix_ms": next,
                        "last_error": tr.get("last_error"),
                    })
                })
                .collect();
            json!({ "id": f.get("id"), "name": f.pointer("/spec/name"), "paused": f.get("paused"), "profiles": profiles })
        })
        .collect();
    json!({ "now_unix_ms": list.get("now_ms"), "plans": out })
}

/// "Windows 11", "windows", "macOS 15", "mac" -> "windows" | "macos".
fn os_word(os: &str) -> String {
    let o = os.to_lowercase();
    if o.contains("win") { "windows".into() } else if o.contains("mac") || o.contains("os x") { "macos".into() } else { o }
}

/// A saved proxy by id or by name.
async fn proxy_ref(backend: &Backend, want: &str) -> anyhow::Result<String> {
    let all = backend("proxies.list", json!({})).await?;
    let all = all.as_array().cloned().unwrap_or_default();
    let field = |p: &Value, k: &str| p.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(p) = all.iter().find(|p| field(p, "id") == want) {
        return Ok(field(p, "id"));
    }
    let by_name: Vec<&Value> = all.iter().filter(|p| field(p, "name").eq_ignore_ascii_case(want)).collect();
    match by_name.as_slice() {
        [one] => Ok(field(one, "id")),
        [] => anyhow::bail!("no saved proxy {want:?}; fury_list_proxies shows them, fury_add_proxies saves new ones"),
        _ => anyhow::bail!("{} proxies are called {want:?}; use the id", by_name.len()),
    }
}

/// Save one proxy line and return its id.
async fn import_one_proxy(backend: &Backend, line: &str) -> anyhow::Result<String> {
    let r = backend("proxies.importMany", json!({ "text": line })).await?;
    if let Some(id) = r.pointer("/saved/0/id").and_then(Value::as_str) {
        return Ok(id.to_string());
    }
    let why = r.pointer("/rejected/0/error").and_then(Value::as_str).unwrap_or("not understood");
    anyhow::bail!("the proxy line was not saved: {why}")
}

/// A persona of this OS, the common ones more likely, as the window does.
async fn pick_persona(backend: &Backend, os: Option<&str>) -> anyhow::Result<String> {
    let want = os.map(os_word);
    let all = backend("personas.list", json!({})).await?;
    let pool: Vec<(String, f64)> = all
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| want.as_deref().is_none_or(|w| os_word(p.get("os").and_then(Value::as_str).unwrap_or_default()) == w))
                .map(|p| {
                    (
                        p.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                        p.get("weight").and_then(Value::as_f64).unwrap_or(1.0).max(0.0001),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    if pool.is_empty() {
        anyhow::bail!("no persona for {:?}; fury_list_personas shows what there is", os.unwrap_or_default());
    }
    let total: f64 = pool.iter().map(|(_, w)| w).sum();
    let mut x = rand::random::<f64>() * total;
    for (id, w) in &pool {
        if x < *w {
            return Ok(id.clone());
        }
        x -= w;
    }
    Ok(pool[pool.len() - 1].0.clone())
}

fn keep(p: &Value, args: &Value) -> bool {
    let field = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or_default().to_lowercase();
    let tags: Vec<String> = p
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_lowercase).collect())
        .unwrap_or_default();
    if let Some(t) = s(args, "tag") {
        if !tags.contains(&t.to_lowercase()) {
            return false;
        }
    }
    if let Some(pr) = s(args, "project") {
        if field("project_name") != pr.to_lowercase() {
            return false;
        }
    }
    if args.get("open_only").and_then(Value::as_bool) == Some(true)
        && p.get("running").and_then(Value::as_bool) != Some(true)
    {
        return false;
    }
    if let Some(q) = s(args, "query") {
        let q = q.to_lowercase();
        let host = p.pointer("/proxy/host").and_then(Value::as_str).unwrap_or_default().to_lowercase();
        if !(field("name").contains(&q) || tags.iter().any(|t| t.contains(&q)) || host.contains(&q)) {
            return false;
        }
    }
    true
}

/// What the model needs to choose a profile, and nothing it should not carry
/// off: no proxy password, no notes (operators keep logins in them).
fn summary(p: &Value) -> Value {
    let proxy = p.get("proxy").filter(|v| !v.is_null()).map(|x| {
        json!({
            "name": x.get("name"), "type": x.get("kind"), "host": x.get("host"), "port": x.get("port"),
            "country": x.get("last_country"),
        })
    });
    json!({
        "id": p.get("id"),
        "name": p.get("name"),
        "tags": p.get("tags"),
        "stage": p.get("status"),
        "project": p.get("project_name"),
        "proxy": proxy,
        "open": p.get("running"),
        "last_opened": p.get("last_opened_at"),
    })
}

fn proxy_summary(x: &Value) -> Value {
    json!({
        "id": x.get("id"), "name": x.get("name"), "type": x.get("kind"),
        "host": x.get("host"), "port": x.get("port"), "username": x.get("username"),
        "country": x.get("last_country"), "ip": x.get("last_ip"),
    })
}

/// An id or an exact name to (id, name). Names are what a person says; ids
/// are what the agent takes.
async fn resolve(backend: &Backend, args: &Value) -> anyhow::Result<(String, String)> {
    let want = s(args, "profile")
        .or_else(|| s(args, "id"))
        .ok_or_else(|| anyhow::anyhow!("profile is required: an id or a name from fury_list_profiles"))?;
    let all = backend("profiles.list", json!({})).await?;
    let all = all.as_array().cloned().unwrap_or_default();
    let name_of = |p: &Value| p.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(p) = all.iter().find(|p| p.get("id").and_then(Value::as_str) == Some(want)) {
        return Ok((want.to_string(), name_of(p)));
    }
    let matches: Vec<&Value> = all.iter().filter(|p| name_of(p).eq_ignore_ascii_case(want)).collect();
    match matches.as_slice() {
        [one] => Ok((one.get("id").and_then(Value::as_str).unwrap_or_default().to_string(), name_of(one))),
        [] => anyhow::bail!("no profile {want:?} on this machine; fury_list_profiles shows the ones there are"),
        _ => anyhow::bail!("{} profiles are called {want:?}; use the id from fury_list_profiles", matches.len()),
    }
}

/// One request to the running agent over its socket, starting it first if
/// nothing answers -- Fury does not have to be open for the assistant to work.
async fn agent_call(method: &'static str, params: Value) -> anyhow::Result<Value> {
    let endpoint = crate::paths::ipc_endpoint();
    let stream = match fury_platform::Stream::connect(&endpoint).await {
        Ok(s) => s,
        Err(_) => {
            start_agent()?;
            let mut tries = 0;
            loop {
                tokio::time::sleep(Duration::from_millis(150)).await;
                match fury_platform::Stream::connect(&endpoint).await {
                    Ok(s) => break s,
                    Err(_) if tries < 60 => tries += 1,
                    Err(e) => anyhow::bail!("Fury's agent did not start: {e}. Open the Fury app once and try again"),
                }
            }
        }
    };
    let (read, mut write) = stream.into_split();
    let mut bytes = serde_json::to_vec(&json!({ "id": 1, "method": method, "params": params }))?;
    bytes.push(b'\n');
    write.write_all(&bytes).await?;
    write.flush().await?;
    let mut line = String::new();
    // Opening a profile pulls nothing over MCP (local profiles only), but a
    // first launch can still take a while; a page load is bounded inside.
    let within = if method == "profile.launch" || method.starts_with("page.") { 120 } else { 30 };
    tokio::time::timeout(Duration::from_secs(within), BufReader::new(read).read_line(&mut line))
        .await
        .map_err(|_| anyhow::anyhow!("Fury's agent did not answer {method}"))??;
    let r: Value = serde_json::from_str(&line)?;
    if let Some(e) = r.get("err").and_then(Value::as_str) {
        anyhow::bail!("{e}");
    }
    Ok(r.get("ok").cloned().unwrap_or(Value::Null))
}

/// The same start the desktop does (desktop/src-tauri/src/agent.rs), with the
/// same reason for CREATE_NO_WINDOW.
fn start_agent() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("serve")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake() -> Box<Backend> {
        Box::new(|method, params| {
            Box::pin(async move {
                Ok(match method {
                    "profiles.list" => json!([
                        { "id": "p1", "name": "Shop DE", "tags": ["warm"], "status": "warming", "project_name": "EU",
                          "notes": "login: me / pass: secret", "running": false,
                          "proxy": { "name": "de1", "kind": "socks5", "host": "de.exit", "port": 1080,
                                     "username": "u", "password": "hunter2", "last_country": "DE" } },
                        { "id": "p2", "name": "Shop FR", "tags": [], "running": true, "proxy": null },
                    ]),
                    "proxies.list" => json!([{ "id": "x", "name": "de1", "kind": "socks5", "host": "de.exit",
                                              "port": 1080, "username": "u", "password": "hunter2" }]),
                    "profile.launch" => json!({ "pid": 1, "ws_endpoint": "ws://127.0.0.1:1/x", "echo": params }),
                    "page.screenshot" => json!({ "url": "https://a", "image": { "mime": "image/jpeg", "data": "QUJD" } }),
                    _ => json!({ "method": method, "params": params }),
                })
            })
        })
    }

    async fn call(b: &Backend, name: &str, args: Value) -> Value {
        handle(b, json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call",
                          "params": { "name": name, "arguments": args } }))
            .await
            .unwrap()["result"]
            .clone()
    }

    #[tokio::test]
    async fn the_handshake_carries_the_skill_and_a_version_the_client_knows() {
        let b = fake();
        let r = handle(&*b, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                                    "params": { "protocolVersion": "2025-03-26" } })).await.unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        let skill = r["result"]["instructions"].as_str().unwrap();
        assert!(skill.contains("fury_read_page") && skill.starts_with("# Fury"), "{skill}");
        let r = handle(&*b, json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize",
                                    "params": { "protocolVersion": "1999-01-01" } })).await.unwrap();
        assert_eq!(r["result"]["protocolVersion"], PROTOCOLS[0]);
        assert!(handle(&*b, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await.is_none());
    }

    #[tokio::test]
    async fn every_tool_is_listed_with_a_schema() {
        let b = fake();
        let r = handle(&*b, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await.unwrap();
        let tools = r["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), TOOLS.len());
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
    }

    #[tokio::test]
    async fn tabs_catalog_requires_generation_and_explicit_close_consent() {
        let b = fake();
        let r = handle(&*b, json!({"id":1,"method":"tools/list"})).await.unwrap();
        for name in ["fury_list_tabs", "fury_open_tab", "fury_select_tab", "fury_close_tab"] {
            let tool = r["result"]["tools"].as_array().unwrap().iter().find(|tool| tool["name"] == name)
                .unwrap_or_else(|| panic!("Missing original AG09 tab tool: {name}"));
            if name != "fury_list_tabs" {
                assert!(tool["inputSchema"]["required"].as_array().unwrap().contains(&json!("expected_run_id")));
            }
        }
        let denied: Box<Backend> = Box::new(|_, _| Box::pin(async {panic!("An invalid tab request reached IPC")}));
        for (name,args) in [
            ("fury_open_tab",json!({"profile":"p1","url":"https://example.com","request_id":"x"})),
            ("fury_select_tab",json!({"profile":"p1","tab_id":" ","expected_run_id":"r"})),
            ("fury_close_tab",json!({"profile":"p1","tab_id":"t","expected_run_id":"r","confirmed":false})),
            ("fury_read_page",json!({"profile":"p1","tab_id":"t"})),
        ] {
            assert_eq!(call(&*denied,name,args).await["isError"],true);
        }
    }

    #[tokio::test]
    async fn network_observation_requires_exact_target_and_bounded_read_only_arguments() {
        let denied: Box<Backend> = Box::new(|_, _| Box::pin(async {panic!("Invalid network observation reached IPC")}));
        let valid = json!({"profile":"p1","tab_id":"t","expected_run_id":uuid::Uuid::now_v7().to_string(),"sample_ms":500});
        for field in ["profile","tab_id","expected_run_id"] {
            let mut args = valid.clone(); args.as_object_mut().unwrap().remove(field);
            assert_eq!(call(&*denied,"fury_read_network",args).await["isError"],true);
        }
        for (field,value) in [("sample_ms",json!(499)),("sample_ms",json!(5001)),("sample_ms",json!("500")),
            ("headers",json!({})),("url",json!("https://other.test")),("path",json!("PRIVATE")),("expected_run_id",json!("old"))] {
            let mut args = valid.clone(); args[field] = value;
            assert_eq!(call(&*denied,"fury_read_network",args).await["isError"],true);
        }
        let out = call(&*fake(),"fury_read_network",valid).await;
        assert_eq!(out["isError"],false);
        let result: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(result["method"],"page.network");
        assert_eq!(result["params"]["id"],"p1");
        assert!(result["params"].get("profile").is_none());
    }

    #[tokio::test]
    async fn console_read_requires_a_desktop_created_one_time_exact_tab_grant() {
        let denied: Box<Backend> = Box::new(|_, _| Box::pin(async {panic!("Invalid console diagnostic reached IPC")}));
        let valid = json!({"profile":"p1","tab_id":"t","expected_run_id":uuid::Uuid::now_v7().to_string(),
            "grant_id":uuid::Uuid::now_v7().to_string(),"request_id":uuid::Uuid::now_v7().to_string(),"sample_ms":500});
        for field in ["profile","tab_id","expected_run_id","grant_id","request_id"] {
            let mut args=valid.clone();args.as_object_mut().unwrap().remove(field);
            assert_eq!(call(&*denied,"fury_read_console",args).await["isError"],true);
        }
        for (field,value) in [("path",json!("PRIVATE_PATH")),("confirmed",json!(true)),("action",json!("grant")),
            ("sample_ms",json!(499)),("sample_ms",json!(5001)),("expected_run_id",json!("old"))] {
            let mut args=valid.clone();args[field]=value;
            assert_eq!(call(&*denied,"fury_read_console",args).await["isError"],true);
        }
        let tools=handle(&*denied,json!({"id":1,"method":"tools/list"})).await.unwrap();
        let tool=tools["result"]["tools"].as_array().unwrap().iter().find(|item|item["name"]=="fury_read_console").unwrap();
        assert!(tool["description"].as_str().unwrap().contains("explicitly created in Fury's desktop"));
        assert!(tool["inputSchema"]["properties"].get("path").is_none());
    }

    #[tokio::test]
    async fn har_capture_only_consumes_the_exact_desktop_selected_grant() {
        let denied:Box<Backend>=Box::new(|_,_|Box::pin(async{panic!("Unconfirmed HAR capture reached IPC")}));
        let valid=json!({"profile":"p1","tab_id":"t","expected_run_id":uuid::Uuid::now_v7().to_string(),
            "grant_id":uuid::Uuid::now_v7().to_string(),"request_id":uuid::Uuid::now_v7().to_string()});
        for key in ["profile","tab_id","expected_run_id","grant_id","request_id"] {
            let mut args=valid.clone();args.as_object_mut().unwrap().remove(key);
            assert_eq!(call(&*denied,"fury_read_har",args).await["isError"],true);
        }
        for (key,value) in [("confirmed",json!(true)),("fields",json!({"response_body":true})),
            ("url",json!("https://other.test")),("sample_ms",json!(500))] {
            let mut args=valid.clone();args[key]=value;
            assert_eq!(call(&*denied,"fury_read_har",args).await["isError"],true);
        }
        let tools=handle(&*denied,json!({"id":1,"method":"tools/list"})).await.unwrap();
        let tool=tools["result"]["tools"].as_array().unwrap().iter().find(|item|item["name"]=="fury_read_har").unwrap();
        assert!(tool["description"].as_str().unwrap().contains("one-time UUID authorization created and confirmed in Fury desktop"));
        assert!(tool["inputSchema"]["properties"].get("fields").is_none());
        let result=call(&*fake(),"fury_read_har",valid).await;
        assert_eq!(result["isError"],false);
        let forwarded:Value=serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(forwarded["method"],"page.har");
        assert_eq!(forwarded["params"]["action"],"read");
        assert_eq!(forwarded["params"]["id"],"p1");
    }

    #[tokio::test]
    async fn malformed_arguments_never_reach_the_agent() {
        let b: Box<Backend> = Box::new(|_, _| Box::pin(async { panic!("invalid MCP arguments reached the agent") }));
        for (tool, args) in [
            ("fury_create_profiles", json!({"name":"Invalid","count":-1})),
            ("fury_create_profiles", json!({"name":"Invalid","count":"2"})),
            ("fury_create_profiles", json!({"name":"Invalid","tags":[1]})),
            ("fury_type", json!({"profile":"p1","text":12})),
            ("fury_click", json!({"profile":"p1","element":-1})),
            ("fury_read_page", json!({"profile":"p1","max_chars":100_001})),
            ("fury_warm_up", json!({"profiles":[]})),
            ("fury_farm_plan", json!({"profiles":["p1"],"days":0})),
            ("fury_update_profile", json!({"profile":"p1","fp_seed":123})),
            ("fury_status", json!([1,2])),
            ("fury_schedule_workflow", json!({"workflow":"x","version":1,"profiles":["p1"],"name":"No consent","request_id":"x","schedule":"once","confirmed":false})),
            ("fury_task_control", json!({"task_id":"x","revision":0,"action":"erase","confirmed":true})),
            ("fury_task_control", json!({"task_id":" ","revision":0,"action":"cancel","confirmed":true})),
        ] {
            let result = call(&*b, tool, args).await;
            assert_eq!(result["isError"], true, "{tool}: {result}");
        }
    }

    #[tokio::test]
    async fn form_contract_requires_exact_context_and_one_matching_action() {
        let denied: Box<Backend> =
            Box::new(|_, _| Box::pin(async { panic!("An invalid form request reached IPC") }));
        let good = json!({"profile":"p1","tab_id":"tab1","expected_run_id":uuid::Uuid::now_v7().to_string(),"snapshot_id":uuid::Uuid::now_v7().to_string(),"element":0,"action":"fill","text":"FORM_SECRET"});
        for key in [
            "tab_id",
            "expected_run_id",
            "snapshot_id",
            "element",
            "action",
            "text",
        ] {
            let mut args = good.clone();
            args.as_object_mut().unwrap().remove(key);
            let result = call(&*denied, "fury_set_form_field", args).await;
            assert_eq!(result["isError"], true);
            assert!(!result.to_string().contains("FORM_SECRET"));
        }
        for (key, value) in [
            ("checked", json!(true)),
            ("element", json!(200)),
            ("action", json!("submit")),
            ("snapshot_id", json!("old")),
        ] {
            let mut args = good.clone();
            args[key] = value;
            assert_eq!(
                call(&*denied, "fury_set_form_field", args).await["isError"],
                true
            );
        }
        let schema = TOOLS
            .iter()
            .find(|t| t.name == "fury_set_form_field")
            .unwrap()
            .input_schema();
        validate_arguments(&good, &schema, "args").unwrap();
        assert_eq!(schema["properties"]["snapshot_id"]["format"], "uuid");
    }

    #[tokio::test]
    async fn upload_tool_never_accepts_a_path_or_creates_a_grant() {
        let denied: Box<Backend> =
            Box::new(|_, _| Box::pin(async { panic!("Invalid upload arguments reached IPC") }));
        let good = json!({"profile":"p1","tab_id":"tab1","expected_run_id":uuid::Uuid::now_v7().to_string(),"grant_id":uuid::Uuid::now_v7().to_string(),"request_id":uuid::Uuid::now_v7().to_string(),"confirmed":true});
        for (key, value) in [
            ("path", json!("PRIVATE_PATH")),
            ("action", json!("grant")),
            ("confirmed", json!(false)),
            ("grant_id", json!("invalid")),
        ] {
            let mut args = good.clone();
            args[key] = value;
            let result = call(&*denied, "fury_use_upload_grant", args).await;
            assert_eq!(result["isError"], true);
            assert!(!result.to_string().contains("PRIVATE_PATH"));
        }
    }

    #[test]
    fn the_legacy_warming_status_does_not_mislabel_workflow_tasks_as_farming() {
        let value=farm_summary(&json!({"farms":[
            {"id":"warm","spec":{"action":"warm"}},
            {"id":"flow","spec":{"action":"workflow","workflow":{"bindings":{"secret":"MCP_INPUT_SECRET"}}}},
        ]}));
        assert_eq!(value["plans"].as_array().unwrap().len(),1);
        assert_eq!(value["plans"][0]["id"],"warm");
        assert!(!value.to_string().contains("MCP_INPUT_SECRET"));
    }

    #[tokio::test]
    async fn no_password_and_no_notes_leave_through_a_list() {
        let b = fake();
        for tool in ["fury_list_profiles", "fury_list_proxies"] {
            let r = call(&*b, tool, json!({})).await.to_string();
            assert!(!r.contains("hunter2"), "{tool}: {r}");
            assert!(!r.contains("secret"), "{tool}: {r}");
        }
    }

    #[tokio::test]
    async fn profiles_filter_by_tag_and_text() {
        let b = fake();
        let r = call(&*b, "fury_list_profiles", json!({ "tag": "WARM" })).await;
        assert!(r.to_string().contains("Shop DE") && !r.to_string().contains("Shop FR"));
        let r = call(&*b, "fury_list_profiles", json!({ "query": "de.exit" })).await;
        assert!(r.to_string().contains("\\\"count\\\": 1"), "{r}");
    }

    #[tokio::test]
    async fn a_profile_is_found_by_name_and_opened_with_the_port() {
        let b = fake();
        let r = call(&*b, "fury_start_profile", json!({ "profile": "shop de" })).await;
        assert_eq!(r["isError"], false, "{r}");
        assert!(r.to_string().contains("p1"));
        let r = call(&*b, "fury_start_profile", json!({ "profile": "nobody" })).await;
        assert_eq!(r["isError"], true);
    }

    #[tokio::test]
    async fn a_background_start_reaches_the_launch_and_is_off_by_default() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let log = seen.clone();
        let b: Box<Backend> = Box::new(move |method, params| {
            let log = log.clone();
            Box::pin(async move {
                Ok(match method {
                    "profiles.list" => json!([{ "id": "p1", "name": "Shop DE", "tags": [], "running": false }]),
                    "profile.launch" => {
                        log.lock().unwrap().push(params);
                        json!({ "pid": 1, "ws_endpoint": "ws://127.0.0.1:1/x" })
                    }
                    _ => json!({}),
                })
            })
        });
        let r = call(&*b, "fury_start_profile", json!({ "profile": "p1", "background": true })).await;
        assert_eq!(r["isError"], false, "{r}");
        call(&*b, "fury_start_profile", json!({ "profile": "p1" })).await;
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0]["background"], true, "{seen:?}");
        assert_eq!(seen[1]["background"], false, "a plain start must stay in front: {seen:?}");
        assert!(seen.iter().all(|p| p["cdp"] == true));
    }

    #[tokio::test]
    async fn a_screenshot_is_an_image() {
        let b = fake();
        let r = call(&*b, "fury_screenshot", json!({ "profile": "p2" })).await;
        let content = r["content"].as_array().unwrap();
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["mimeType"], "image/jpeg");
        assert!(!content[0]["text"].as_str().unwrap().contains("QUJD"), "the picture is not repeated as text");
    }

    #[tokio::test]
    async fn an_unknown_tool_is_refused() {
        let b = fake();
        let r = handle(&*b, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                                    "params": { "name": "profiles.delete", "arguments": {} } })).await.unwrap();
        assert_eq!(r["error"]["code"], -32602);
    }
}
