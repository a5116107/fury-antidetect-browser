// SPDX-License-Identifier: AGPL-3.0-or-later
use super::Agent;
use serde_json::{json,Value};
use crate::workflow::{error,Graph,Library};

fn string<'a>(value:&'a Value,key:&str) -> anyhow::Result<&'a str> {
    value[key].as_str().ok_or_else(||error("wf.request"))
}
impl Agent {
    pub(super) async fn workflow_dispatch(&self,method:&str,params:Value) -> anyhow::Result<Value> {
        if method=="import.preview" {
            return Ok(serde_json::to_value(crate::workflow::exchange::import(string(&params,"name")?,string(&params,"text")?.as_bytes())?)?);
        }
        if method=="validate" {
            let graph:Graph=serde_json::from_value(params["graph"].clone()).map_err(|_|error("wf.request"))?;
            return match graph.check() {
                Ok(())=>Ok(json!({"valid":true,"issues":[]})),
                Err(problem)=>Ok(json!({"valid":false,"issues":[{"code":problem.downcast_ref::<crate::ipc::Coded>().map(|e|e.code).unwrap_or("wf.request"),
                    "node":problem.downcast_ref::<crate::workflow::NodeContext>().map(|node|&node.0)}]})),
            }
        }
        if matches!(method,"trace"|"image"|"control"|"clear") {
            let task=string(&params,"task_id")?;let run=string(&params,"run_id")?;
            let (invocation,state)={
                let farms=self.farms.lock().await;
                let farm=farms.list.iter().find(|f|f.id==task).ok_or_else(||error("wf.runMissing"))?;
                let record=farm.history.iter().find(|r|r.id==run).ok_or_else(||error("wf.runMissing"))?;
                (farm.spec.workflow.clone().ok_or_else(||error("wf.runMissing"))?,record.state.clone())
            };
            let invocation=invocation.resolve(&self.store).await?;
            let trace=self.workflows.trace(&self.store,task,run).await?;
            return match method {
                "trace"=>Ok(json!({"trace":trace,"definition":invocation.definition,"debug":invocation.debug,"state":state})),
                "control"=> {
                    if !invocation.debug || state!="running" {return Err(error("wf.debugEnded"));}
                    self.workflows.control(run,string(&params,"action")?).await?;Ok(json!({"accepted":true}))
                },
                "clear"=> {
                    if state=="running" {return Err(error("task.running"));}
                    self.store.clear_workflow_record(run).await?;Ok(json!({"cleared":true}))
                },
                "image"=> {
                    let sequence=params["sequence"].as_u64().ok_or_else(||error("wf.request"))?;
                    if !trace.as_ref().is_some_and(|t|t.steps.iter().any(|s|s.sequence as u64==sequence&&s.image)) {return Err(error("wf.imageMissing"));}
                    self.store.local_value(&format!("workflow_image:{run}:{sequence}")).await?.ok_or_else(||error("wf.imageMissing"))
                }, _=>unreachable!(),
            }
        }
        let _guard=self.workflow_lock.lock().await;
        let mut library=Library::load(&self.store).await?;
        let result=match method {
            "script.inspect"|"script.trust"=> {
                let id=string(&params,"id")?;
                let revision=params["revision"].as_u64().ok_or_else(||error("wf.request"))?;
                let version=params["version"].as_u64().and_then(|n|u32::try_from(n).ok()).unwrap_or(0);
                let graph=library.script_graph(id,revision,version)?;
                let script=graph.script.as_ref().unwrap();
                let digest=crate::workflow::graph_digest(graph)?;
                let source_digest=script.source_digest();
                let runtime=crate::workflow::script::discover(script.language).await?;
                if method=="script.inspect" {return Ok(json!({"digest":digest,"source_digest":source_digest,"runtime":runtime}));}
                if params["confirmed"]!=true || params["digest"]!=digest || params["runtime"]!=json!(runtime) {return Err(error("script.untrusted"));}
                library.trust_script(id,revision,version,&digest,runtime)?;
                json!({"trusted":true})
            },
            "script.revoke"=> {
                library.revoke_script(string(&params,"id")?,params["revision"].as_u64().ok_or_else(||error("wf.request"))?)?;
                json!({"revoked":true})
            },
            "list"=>return Ok(json!({"recoveries":library.recovery_summaries(),"items":library.flows})),
            "recovery.read"=>return Ok(json!({"recovery":library.recovery(string(&params,"id")?,params["revision"].as_u64().ok_or_else(||error("wf.request"))?)?})),
            "recovery.open"|"recovery.save"=> {
                let content=serde_json::from_value(params["content"].clone()).map_err(|_|error("wf.request"))?;
                let item=if method=="recovery.open" {
                    let source=if params["source"].is_null(){None}else{Some(serde_json::from_value(params["source"].clone()).map_err(|_|error("wf.fileInvalid"))?)};
                    library.open_recovery(string(&params,"document_id")?,params["base_revision"].as_u64().ok_or_else(||error("wf.request"))?,source,content)?
                }else{library.update_recovery(string(&params,"id")?,params["revision"].as_u64().ok_or_else(||error("wf.request"))?,content)?};
                json!({"recovery":item})
            },
            "recovery.discard"=> {
                library.discard_recovery(string(&params,"id")?,params["revision"].as_u64().ok_or_else(||error("wf.request"))?)?;
                json!({"discarded":true})
            },
            "export"=>{
                let doc=library.flows.iter().find(|d|Some(d.id.as_str())==params["id"].as_str()).ok_or_else(||error("wf.missing"))?;
                if params["revision"].as_u64()!=Some(doc.revision){return Err(error("wf.changed"));}
                return Ok(json!({"text":crate::workflow::exchange::export(doc,string(&params,"format")?)?}));
            },
            "save"=> {
                if let Some(recovery_id)=params["recovery_id"].as_str() {
                    let id=library.commit_recovery(recovery_id,params["recovery_revision"].as_u64().ok_or_else(||error("wf.request"))?,params["as_copy"]==true)?;
                    library.save(&self.store).await?;
                    return Ok(json!({"id":id,"recoveries":library.recovery_summaries(),"items":library.flows}));
                }
                let graph:Graph=serde_json::from_value(params["graph"].clone()).map_err(|_|error("wf.request"))?;
                let source=if params["id"].as_str().unwrap_or("").is_empty()&&!params["source"].is_null(){
                    let source:crate::workflow::exchange::Source=serde_json::from_value(params["source"].clone()).map_err(|_|error("wf.fileInvalid"))?;source.check()?;Some(source)
                }else{None};
                let id=library.save_draft(params["id"].as_str().unwrap_or(""),params["revision"].as_u64().unwrap_or(0),
                    string(&params,"name")?,params["notes"].as_str().unwrap_or(""),graph)?;
                if let Some(source)=source{library.flows.iter_mut().find(|d|d.id==id).unwrap().source=Some(source);}
                json!({"id":id})
            },
            "publish"=>json!({"version":library.publish(string(&params,"id")?,params["revision"].as_u64().ok_or_else(||error("wf.request"))?)?}),
            "delete"=> {
                library.delete(string(&params,"id")?,params["revision"].as_u64().ok_or_else(||error("wf.request"))?)?;json!({"deleted":true})
            },
            "version.delete"=> {
                let version=params["version"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(||error("wf.request"))?;
                library.remove_version(string(&params,"id")?,params["revision"].as_u64().ok_or_else(||error("wf.request"))?,version)?;
                json!({"deleted":true})
            },
            "secrets.list"=>return Ok(json!({"items":library.secrets()})),
            "secrets.save"=>json!({"id":library.secret_save(params["id"].as_str().unwrap_or(""),string(&params,"name")?,string(&params,"value")?)?}),
            "secrets.delete"=> {
                let id=string(&params,"id")?;
                let snapshots:Vec<_>=self.farms.lock().await.list.iter().filter_map(|f|f.spec.workflow.clone()).collect();
                for snapshot in snapshots {if snapshot.resolve(&self.store).await?.bindings.values().any(|v|v["secret_id"]==id) {
                    return Err(error("wf.secretInUse"));
                }
                }
                library.secret_delete(id);json!({"deleted":true})
            },
            _=>return Err(error("wf.request")),
        };
        library.save(&self.store).await?;
        if matches!(method,"recovery.open"|"recovery.save") {return Ok(result);}
        let mut result=result;
        result["recoveries"]=json!(library.recovery_summaries());
        result["items"]=json!(library.flows);
        Ok(result)
    }
    pub(super) async fn cleanup_workflow_records(&self) -> anyhow::Result<()> {
        let keep=self.farms.lock().await.list.iter().flat_map(|f|f.history.iter().map(|r|r.id.clone())
            .chain(f.spec.workflow.as_ref().and_then(|w|w.snapshot_id.clone()))).collect();
        self.store.cleanup_workflow_records(&keep).await
    }
}
