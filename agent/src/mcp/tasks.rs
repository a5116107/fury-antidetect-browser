// SPDX-License-Identifier: AGPL-3.0-or-later
//! Narrow MCP adapters over the original workflow library and task executor.
use super::{resolve, s, Backend};
use anyhow::{ensure, Result};
use serde_json::{json, Value};

fn local_task(task: &Value) -> bool {
    task["spec"]["action"] == "workflow"
        && task["targets"].as_array().is_some_and(|targets| {
            !targets.is_empty()
                && targets.iter().all(|target| {
                    target["origin"] == "local"
                        && target.get("server").is_none_or(Value::is_null)
                        && target["resource"].as_str().is_none_or(|r| r == "profile")
                })
        })
}

fn eligible(version: &Value, doc: &Value) -> bool {
    let graph = &version["graph"];
    !graph["inputs"]
        .as_array()
        .is_some_and(|items| items.iter().any(|input| input["kind"] == "secret"))
        && graph["script"]["use_credentials"] != true
        && (graph["script"].is_null() || doc["script_trust"]["digest"] == version["digest"])
}

fn summary(task: &Value) -> Value {
    let runs = task["history"].as_array().map(|items| items.iter().rev().take(20).map(|run| json!({
        "id":run["id"],"profile_id":run["profile_id"],"state":run["state"],"phase":run["phase"],
        "done":run["done"],"total":run["total"],"code":run["code"].as_str().filter(|code|
            code.len()<=96 && code.bytes().all(|c|c.is_ascii_alphanumeric()||b"._".contains(&c))
                && ["task.","script.","wf.","hc.","err."].iter().any(|prefix|code.starts_with(prefix))),
        "planned_ms":run["planned_ms"],"started_ms":run["started_ms"],"finished_ms":run["finished_ms"],
    })).collect::<Vec<_>>()).unwrap_or_default();
    json!({"id":task["id"],"name":task["spec"]["name"],"revision":task["revision"],
        "request_id":task["spec"]["request_id"],"workflow":{
            "id":task["spec"]["workflow"]["id"],"version":task["spec"]["workflow"]["version"],"digest":task["spec"]["workflow"]["digest"]},
        "paused":task["paused"],"cancelled":task["cancelled"],"review_required":task["review_required"],
        "trigger":task["spec"]["trigger"],"once_at_ms":task["spec"]["once_at_ms"],"days":task["spec"]["days"],"hours":task["spec"]["hours"],
        "profiles":task["targets"].as_array().map(|items|items.iter().map(|target|json!({"id":target["id"],"name":target["name"]})).collect::<Vec<_>>()).unwrap_or_default(),
        "runs":runs})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_task_projection_omits_sources_bindings_notes_and_raw_errors() {
        let task = json!({"id":"t","revision":1,"spec":{"action":"workflow","name":"Named task","request_id":"r",
            "workflow":{"id":"w","version":1,"digest":"d","definition":{"script":{"source":"MCP_SOURCE_SECRET"}},"bindings":{"password":"MCP_BINDING_SECRET"}}},
            "targets":[{"id":"p","name":"Profile","origin":"local"}],
            "notes":"MCP_NOTES_SECRET","history":[{"id":"run","state":"failed","code":"MCP_RAW_SECRET https://user:pass@host"}]});
        assert!(local_task(&task));
        let text = summary(&task).to_string();
        for secret in [
            "MCP_SOURCE_SECRET",
            "MCP_BINDING_SECRET",
            "MCP_NOTES_SECRET",
            "MCP_RAW_SECRET",
            "user:pass",
        ] {
            assert!(!text.contains(secret));
        }
        let mut remote = task.clone();
        remote["targets"][0]["origin"] = json!("team");
        assert!(!local_task(&remote));
        remote = task.clone();
        remote["targets"][0]["resource"] = json!("device");
        assert!(!local_task(&remote));
    }

    #[test]
    fn only_matching_trusted_non_secret_versions_are_eligible() {
        let mut version = json!({"digest":"a","graph":{"inputs":[],"script":{"source":"hidden","use_credentials":false}}});
        assert!(!eligible(&version, &json!({})));
        let doc = json!({"script_trust":{"digest":"a"}});
        assert!(eligible(&version, &doc));
        version["graph"]["script"]["use_credentials"] = json!(true);
        assert!(!eligible(&version, &doc));
        version["graph"]["script"] = Value::Null;
        version["graph"]["inputs"] = json!([{"kind":"secret"}]);
        assert!(!eligible(&version, &doc));
    }
}

pub(super) async fn call(backend: &Backend, method: &str, args: &Value) -> Result<Value> {
    match method {
        "fury_list_workflows" => {
            let library = backend("workflows.list", json!({})).await?;
            let items = library["items"].as_array().map(|docs|docs.iter().flat_map(|doc|
                doc["versions"].as_array().into_iter().flatten().map(move |version|json!({
                    "id":doc["id"],"name":doc["name"],"version":version["number"],"digest":version["digest"],
                    "language":version["graph"]["script"]["language"],"eligible":eligible(version,doc),
                    "inputs":version["graph"]["inputs"].as_array().map(|items|items.iter().map(|input|json!({
                        "name":input["name"],"kind":input["kind"],"required":input["required"]})).collect::<Vec<_>>()).unwrap_or_default(),
                }))
            ).collect::<Vec<_>>()).unwrap_or_default();
            Ok(json!({"workflows":items}))
        }
        "fury_schedule_workflow" => {
            // Check consent and coherent parameters before even reading data.
            ensure!(
                args["confirmed"] == true,
                "Confirm the workflow, profiles and schedule first"
            );
            let request = uuid::Uuid::parse_str(s(args, "request_id").unwrap_or_default())?;
            let schedule = s(args, "schedule").unwrap_or_default();
            let start = args["start_at_ms"].as_u64();
            ensure!(
                !matches!(schedule, "once" | "interval") || start.is_some(),
                "This schedule requires an explicit start_at_ms"
            );
            ensure!(
                schedule == "daily"
                    || ["days", "hour_from", "hour_to"]
                        .iter()
                        .all(|key| args.get(key).is_none()),
                "Daily-only fields do not apply to this schedule"
            );
            ensure!(
                schedule == "interval" || args.get("every_minutes").is_none(),
                "every_minutes applies only to interval schedules"
            );
            ensure!(
                matches!(schedule, "interval" | "on_open") || args.get("runs").is_none(),
                "runs applies only to interval and on_open schedules"
            );
            ensure!(
                matches!(schedule, "once" | "interval") || start.is_none(),
                "start_at_ms does not apply to this schedule"
            );
            let bindings: Value = serde_json::from_str(s(args, "inputs_json").unwrap_or("{}"))
                .map_err(|_| {
                    anyhow::anyhow!("inputs_json must be a JSON object of non-secret inputs")
                })?;
            ensure!(bindings.is_object(), "inputs_json must be a JSON object");
            let library = backend("workflows.list", json!({})).await?;
            let doc = library["items"]
                .as_array()
                .and_then(|items| items.iter().find(|doc| doc["id"] == args["workflow"]))
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Select an existing published workflow from fury_list_workflows"
                    )
                })?;
            let version = doc["versions"]
                .as_array()
                .and_then(|items| {
                    items
                        .iter()
                        .find(|version| version["number"] == args["version"])
                })
                .ok_or_else(|| anyhow::anyhow!("The published workflow version was not found"))?;
            ensure!(eligible(version,doc), "Review code trust in Fury; secret inputs and credential-using scripts stay in the Fury window");
            let graph: crate::workflow::Graph = serde_json::from_value(version["graph"].clone())?;
            let input: std::collections::BTreeMap<String, Value> =
                serde_json::from_value(bindings.clone())?;
            graph.bindings(&input)?;
            let mut targets = Vec::new();
            for profile in args["profiles"].as_array().unwrap() {
                let (id, name) = resolve(backend, &json!({"profile":profile})).await?;
                ensure!(
                    !targets.iter().any(|target: &Value| target["id"] == id),
                    "Each profile may appear only once"
                );
                targets.push(json!({"id":id,"name":name,"origin":"local"}));
            }
            let number = |key: &str, default: u64| args[key].as_u64().unwrap_or(default);
            let trigger = match schedule {
                "interval" => {
                    json!({"kind":"interval","start_at_ms":start,"every_minutes":number("every_minutes",1),"runs":number("runs",1)})
                }
                "on_open" => json!({"kind":"on_open","runs":number("runs",1)}),
                _ => Value::Null,
            };
            let spec = json!({"request_id":request.to_string(),"action":"workflow","workflow":{"id":doc["id"],"version":args["version"],"bindings":bindings,"debug":false},
                "name":s(args,"name").unwrap_or_default(),"once_at_ms":if schedule=="once"{json!(start)}else{Value::Null},"trigger":trigger,
                "close_after":schedule!="on_open","urls":[],"days":if schedule=="daily"{number("days",1)}else{1},"sites_per_day":[1,1],
                "hours":[number("hour_from",10),number("hour_to",22)],"dwell_seconds":[1,1],"follow_link":false,"at_once":1,"set_stage":false});
            let created = backend("farm.create", json!({"spec":spec,"targets":targets})).await?;
            Ok(
                json!({"id":created["id"],"request_id":request,"accepted":true,"note":"Accepted by the original task center; query fury_task_status for actual execution results"}),
            )
        }
        "fury_task_status" | "fury_task_control" => {
            if method == "fury_task_control" {
                ensure!(args["confirmed"] == true, "Confirm the task action first");
                ensure!(
                    s(args, "task_id").is_some(),
                    "Select the exact local workflow task first"
                );
            }
            let all = backend("farm.list", json!({})).await?;
            ensure!(
                all["error"].is_null(),
                "Task storage needs attention in Fury; current state is not verified"
            );
            let tasks: Vec<_> = all["farms"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|task| local_task(task))
                .filter(|task| {
                    s(args, "task_id").is_none_or(|id| task["id"] == id)
                        && s(args, "request_id").is_none_or(|id| task["spec"]["request_id"] == id)
                })
                .collect();
            if method == "fury_task_status" {
                return Ok(json!({"tasks":tasks.into_iter().map(summary).collect::<Vec<_>>()}));
            }
            let task = tasks
                .first()
                .ok_or_else(|| anyhow::anyhow!("No matching local workflow task"))?;
            ensure!(
                task["revision"] == args["revision"],
                "Task changed; refresh fury_task_status before confirming again"
            );
            if args["action"] == "resume" {
                // Resuming somebody else's desktop task also grants execution.
                // Apply the same source/secret gate as creating a new schedule.
                let library = backend("workflows.list", json!({})).await?;
                let doc = library["items"]
                    .as_array()
                    .and_then(|items| {
                        items
                            .iter()
                            .find(|doc| doc["id"] == task["spec"]["workflow"]["id"])
                    })
                    .ok_or_else(|| {
                        anyhow::anyhow!("Review this workflow task in Fury before resuming it")
                    })?;
                let version = doc["versions"]
                    .as_array()
                    .and_then(|items| {
                        items.iter().find(|version| {
                            version["number"] == task["spec"]["workflow"]["version"]
                                && version["digest"] == task["spec"]["workflow"]["digest"]
                        })
                    })
                    .ok_or_else(|| {
                        anyhow::anyhow!("Review this workflow version in Fury before resuming it")
                    })?;
                ensure!(eligible(version, doc), "Review this task in Fury; MCP does not resume untrusted or credential-using workflows");
            }
            let id = task["id"].clone();
            match s(args, "action").unwrap_or_default() {
                "pause" | "resume" => {
                    backend("farm.pause",json!({"id":id,"paused":args["action"]=="pause","expected_revision":args["revision"]})).await?;
                }
                "cancel" => {
                    backend(
                        "farm.cancel",
                        json!({"id":id,"expected_revision":args["revision"]}),
                    )
                    .await?;
                }
                _ => anyhow::bail!("Unsupported task action"),
            }
            Ok(
                json!({"id":id,"accepted":true,"action":args["action"],"note":"Read actual state with fury_task_status; cancellation is not a completion receipt"}),
            )
        }
        _ => anyhow::bail!("Unsupported workflow tool"),
    }
}
