// SPDX-License-Identifier: AGPL-3.0-or-later
use std::{collections::{BTreeMap, HashMap, VecDeque}, sync::Arc, time::Duration};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{Mutex, Notify};
use super::{error, now, render, Action, Invocation, Variables, Variable};
use crate::{browse::Page, farm::{Farms, Outcome}, store::Store};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepResult {
    pub sequence: usize, pub node: String, pub label: String, pub kind: String,
    pub path: String, pub state: String, pub started_ms: u64, pub finished_ms: Option<u64>,
    pub code: Option<String>, pub detail: Option<String>, pub image: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Trace {
    pub task_id: String, pub run_id: String, pub workflow_id: String, pub version: u32,
    pub digest: String, pub debug: bool, pub state: String, pub started_ms: u64,
    pub finished_ms: Option<u64>, pub code: Option<String>, pub current: Option<String>,
    pub steps: Vec<StepResult>, pub variables: BTreeMap<String, Value>, pub outputs: BTreeMap<String, Value>,
}
#[derive(Default)]
struct Mode { paused: bool, checkpoint: bool, one: bool }
struct Control { mode: Mutex<Mode>, wake: Notify }
#[derive(Default)]
pub struct Hub { jobs: Mutex<HashMap<String, Arc<Control>>> }

fn key(id: &str) -> anyhow::Result<String> {
    uuid::Uuid::parse_str(id).map_err(|_|error("wf.runMissing"))?;
    Ok(format!("workflow_run:{id}"))
}
pub fn views(vars: &Variables) -> BTreeMap<String, Value> {
    vars.iter().map(|(name,var)| (name.clone(), if var.sensitive { json!({"sensitive":true}) }
        else { json!({"sensitive":false,"value":var.value}) })).collect()
}
impl Trace {
    async fn save(&mut self,store:&Store,vars:&Variables) -> anyhow::Result<()> {
        self.variables=views(vars);
        store.save_local_value(&key(&self.run_id)?,Some(&serde_json::to_value(&*self)?)).await
    }
}
impl Hub {
    pub async fn trace(&self,store:&Store,task:&str,run:&str) -> anyhow::Result<Option<Trace>> {
        let Some(value)=store.local_value(&key(run)?).await? else { return Ok(None) };
        let mut trace:Trace=serde_json::from_value(value).map_err(|_|error("wf.storage"))?;
        if trace.task_id!=task { return Err(error("wf.runMissing")); }
        if matches!(trace.state.as_str(),"running"|"paused") && !self.jobs.lock().await.contains_key(run) {
            trace.state="interrupted".into();trace.code=Some("wf.interrupted".into());
            trace.finished_ms=Some(now());
            if let Some(step)=trace.steps.last_mut().filter(|s|s.state=="running") {
                step.state="interrupted".into();step.code=trace.code.clone();
            }
            store.save_local_value(&key(run)?,Some(&serde_json::to_value(&trace)?)).await?;
        }
        Ok(Some(trace))
    }
    pub async fn control(&self,run:&str,action:&str) -> anyhow::Result<()> {
        let control=self.jobs.lock().await.get(run).cloned().ok_or_else(||error("wf.debugEnded"))?;
        let mut mode=control.mode.lock().await;
        match action {
            "pause" => { mode.paused=true; mode.one=false; },
            "resume" => { mode.paused=false;mode.checkpoint=false;mode.one=false; },
            "step" if mode.paused && mode.checkpoint && !mode.one => { mode.one=true;mode.checkpoint=false; },
            _ => return Err(error("wf.debugState")),
        }
        control.wake.notify_one();Ok(())
    }
    pub async fn execute(&self,store:Store,farms:Arc<Mutex<Farms>>,task:&str,run:&str,pid:&str,
        invocation:Invocation,ws:&str,mut vars:Variables) -> Outcome {
        let control=Arc::new(Control { mode:Mutex::new(Mode{paused:invocation.debug,..Default::default()}),wake:Notify::new() });
        self.jobs.lock().await.insert(run.into(),control.clone());
        let mut trace=Trace { task_id:task.into(),run_id:run.into(),workflow_id:invocation.id.clone(),
            version:invocation.version,digest:invocation.digest.clone(),debug:invocation.debug,state:"running".into(),
            started_ms:now(),finished_ms:None,code:None,current:None,steps:Vec::new(),variables:BTreeMap::new(),outputs:BTreeMap::new() };
        let deadline=tokio::time::Instant::now()+Duration::from_secs(30*60);
        let result=async {
            trace.save(&store,&vars).await?;
            let mut page=Page::attach(ws).await.map_err(|_|error("wf.browser"))?;
            let result=drive(&mut page,&store,&farms,task,run,pid,&invocation,&control,&mut trace,&mut vars,deadline).await;
            page.detach().await;
            result
        }.await;
        let outcome=match result {
            Ok(()) => { trace.state="complete".into(); Outcome::Done {sites:trace.steps.len(),cookies:0} },
            Err(problem) => {
                let code=problem.downcast_ref::<crate::ipc::Coded>().map(|e|e.code).unwrap_or("wf.execute");
                trace.code=Some(code.into());trace.state=if code=="wf.cancelled" {"cancelled"} else {"failed"}.into();
                if let Some(step)=trace.steps.last_mut().filter(|s|s.state=="running") {
                    step.state=trace.state.clone();step.code=trace.code.clone();step.finished_ms=Some(now());
                }
                if code=="wf.cancelled" { Outcome::Cancelled } else { Outcome::Failed {error:code.into()} }
            },
        };
        trace.finished_ms=Some(now());trace.current=None;
        let outcome=if trace.save(&store,&vars).await.is_ok() {outcome} else { Outcome::Failed{error:"wf.storage".into()} };
        self.jobs.lock().await.remove(run);
        outcome
    }
}
struct Pending { step: super::Step, locals: Variables, path: String }
async fn active(farms:&Mutex<Farms>,task:&str,run:&str,pid:&str,deadline:tokio::time::Instant) -> anyhow::Result<()> {
    if !farms.lock().await.active(task,pid,run) { return Err(error("wf.cancelled")); }
    if tokio::time::Instant::now()>=deadline { return Err(error("wf.timeout")); } Ok(())
}
async fn checkpoint(control:&Control,trace:&mut Trace,store:&Store,vars:&Variables,farms:&Mutex<Farms>,
    task:&str,run:&str,pid:&str,deadline:tokio::time::Instant) -> anyhow::Result<()> {
    loop {
        active(farms,task,run,pid,deadline).await?;
        let mut mode=control.mode.lock().await;
        if !mode.paused || mode.one {
            mode.one=false;mode.checkpoint=false;trace.state="running".into();return Ok(());
        }
        if !mode.checkpoint {
            trace.state="paused".into();trace.save(store,vars).await?;mode.checkpoint=true;
        }
        drop(mode);
        tokio::select! { _=control.wake.notified()=>{}, _=tokio::time::sleep(Duration::from_millis(100))=>{} }
    }
}
async fn locate(page:&mut Page,selector:&str,within:u64) -> anyhow::Result<Value> {
    let end=tokio::time::Instant::now()+Duration::from_millis(within);
    let selector=serde_json::to_string(selector)?;
    loop {
        let value=page.eval(&format!(r#"(() => {{ const e=document.querySelector({selector}); if(!e)return null;
            e.scrollIntoView({{block:'center',inline:'center'}}); const r=e.getBoundingClientRect();
            if(!r.width||!r.height||getComputedStyle(e).visibility==='hidden'||e.disabled)return null;
            return {{x:r.x+r.width/2,y:r.y+r.height/2,password:e.type==='password',readonly:!!e.readOnly}}; }})()"#)).await.map_err(|_|error("wf.selector"))?;
        if !value.is_null() { return Ok(value); }
        if tokio::time::Instant::now()>=end { return Err(error("wf.selectorMissing")); }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
async fn operation(page:&mut Page,step:&super::Step,vars:&Variables,store:&Store,run:&str,sequence:usize) -> anyhow::Result<(Option<Variable>,Option<String>,bool)> {
    match &step.action {
        Action::Navigate { url } => {
            let url=render(url,vars,false)?;
            if !super::valid_url(&url) { return Err(error("wf.url")); }
            page.navigate(&url).await.map_err(|_|error("wf.navigation"))?;
        },
        Action::Click { selector,timeout_ms } => {
            let selector=render(selector,vars,false)?;let at=locate(page,&selector,*timeout_ms).await?;
            page.click_at(at["x"].as_f64().unwrap(),at["y"].as_f64().unwrap()).await.map_err(|_|error("wf.execute"))?;
        },
        Action::Type { selector,text,clear,submit,timeout_ms } => {
            let selector=render(selector,vars,false)?;let at=locate(page,&selector,*timeout_ms).await?;
            if at["readonly"]==true { return Err(error("wf.readOnly")); }
            page.click_at(at["x"].as_f64().unwrap(),at["y"].as_f64().unwrap()).await.map_err(|_|error("wf.execute"))?;
            if *clear {
                for kind in ["keyDown","keyUp"] { page.call("Input.dispatchKeyEvent",json!({"type":kind,"key":"a","code":"KeyA","windowsVirtualKeyCode":65,"modifiers":if cfg!(target_os="macos"){4}else{2}})).await.map_err(|_|error("wf.execute"))?; }
            }
            let text=render(text,vars,true)?;
            page.type_text(None,&text,*submit).await.map_err(|_|error("wf.execute"))?;
        },
        Action::Wait { milliseconds } => tokio::time::sleep(Duration::from_millis(*milliseconds)).await,
        Action::Read { selector,sensitive,timeout_ms,.. } => {
            let selector=render(selector,vars,false)?;let at=locate(page,&selector,*timeout_ms).await?;
            if at["password"]==true { return Err(error("wf.secretPlacement")); }
            let selector=serde_json::to_string(&selector)?;
            let value=page.eval(&format!("(() => {{ const e=document.querySelector({selector}); return e ? (e.innerText || e.textContent || '') : null; }})()"))
                .await.map_err(|_|error("wf.execute"))?;
            if !value.as_str().is_some_and(|s|s.len()<=16_384) { return Err(error("wf.valueLimit")); }
            let echoed_secret=vars.values().filter(|v|v.sensitive).filter_map(|v|v.value.as_str())
                .any(|secret|!secret.is_empty()&&value.as_str().unwrap().contains(secret));
            return Ok((Some(Variable{value,sensitive:*sensitive||echoed_secret}),None,false));
        },
        Action::Branch { variable,equals,.. } => {
            let value=vars.get(variable).ok_or_else(||error("wf.variableMissing"))?;
            if value.sensitive { return Err(error("wf.secretPlacement")); }
            return Ok((None,Some(if value.value==*equals {"yes"}else{"no"}.into()),false));
        },
        Action::Assert { variable,equals } => {
            let value=vars.get(variable).ok_or_else(||error("wf.variableMissing"))?;
            if value.sensitive || value.value!=*equals { return Err(error("wf.assert")); }
        },
        Action::Screenshot => {
            let shot=page.screenshot().await.map_err(|_|error("wf.execute"))?;
            let image=shot["image"].clone();
            if !image["data"].as_str().is_some_and(|s|s.len()<=2*1024*1024) { return Err(error("wf.imageLimit")); }
            store.save_local_value(&format!("workflow_image:{run}:{sequence}"),Some(&image)).await?;
            return Ok((None,None,true));
        },
        _ => {},
    }
    Ok((None,None,false))
}
async fn drive(page:&mut Page,store:&Store,farms:&Mutex<Farms>,task:&str,run:&str,pid:&str,
    invocation:&Invocation,control:&Control,trace:&mut Trace,vars:&mut Variables,deadline:tokio::time::Instant) -> anyhow::Result<()> {
    let mut queue:VecDeque<_>=invocation.definition.steps.iter().cloned().map(|step|Pending{step,locals:BTreeMap::new(),path:String::new()}).collect();
    let mut screenshots=0;
    while let Some(pending)=queue.pop_front() {
        if trace.steps.len()>=1000 { return Err(error("wf.stepLimit")); }
        let mut context=vars.clone();context.extend(pending.locals.clone());
        trace.current=Some(pending.step.id.clone());
        checkpoint(control,trace,store,&context,farms,task,run,pid,deadline).await?;
        let sequence=trace.steps.len()+1;
        trace.steps.push(StepResult {sequence,node:pending.step.id.clone(),label:pending.step.label.clone(),kind:pending.step.action.kind().into(),
            path:pending.path.clone(),state:"running".into(),started_ms:now(),finished_ms:None,code:None,detail:None,image:false});
        trace.save(store,&context).await?;
        if matches!(pending.step.action,Action::Screenshot) && screenshots>=20 { return Err(error("wf.imageLimit")); }
        let op=tokio::time::timeout(Duration::from_secs(60),operation(page,&pending.step,&context,store,run,sequence));
        tokio::pin!(op);
        let (value,detail,image)=loop {
            tokio::select! {
                result=&mut op => break result.map_err(|_|error("wf.timeout"))??,
                _=tokio::time::sleep(Duration::from_millis(100)) => active(farms,task,run,pid,deadline).await?,
            }
        };
        let mut children=Vec::new();
        match &pending.step.action {
            Action::Read { variable,.. } => { vars.insert(variable.clone(),value.unwrap()); },
            Action::Branch { yes,no,.. } => {
                let selected=if detail.as_deref()==Some("yes"){yes}else{no};
                children.extend(selected.iter().cloned().map(|step|Pending{step,locals:pending.locals.clone(),path:format!("{}/{}={}",pending.path,pending.step.id,detail.as_deref().unwrap())}));
            },
            Action::Repeat { count,steps } => {
                if queue.len()+steps.len()*(*count as usize)+trace.steps.len()>1000 { return Err(error("wf.stepLimit")); }
                for index in 1..=*count { children.extend(steps.iter().cloned().map(|step|Pending{step,locals:pending.locals.clone(),path:format!("{}/{}:{index}",pending.path,pending.step.id)})); }
            },
            Action::ForEach { variable,item,steps } => {
                let list=context.get(variable).and_then(|v|v.value.as_array()).ok_or_else(||error("wf.variableType"))?;
                if queue.len()+steps.len()*list.len()+trace.steps.len()>1000 { return Err(error("wf.stepLimit")); }
                for (index,value) in list.iter().enumerate() {
                    let mut locals=pending.locals.clone();locals.insert(item.clone(),Variable{value:value.clone(),sensitive:false});
                    children.extend(steps.iter().cloned().map(|step|Pending{step,locals:locals.clone(),path:format!("{}/{}:{}",pending.path,pending.step.id,index+1)}));
                }
            }, _ => {},
        }
        for child in children.into_iter().rev() { queue.push_front(child); }
        let step=trace.steps.last_mut().unwrap();step.state="done".into();step.finished_ms=Some(now());step.detail=detail;step.image=image;
        if image { screenshots+=1; }
        trace.save(store,vars).await?;
        farms.lock().await.workflow_progress(task,run,trace.steps.len())?;
    }
    trace.outputs=invocation.definition.outputs.iter().map(|name|vars.get(name).cloned().map(|v|(name.clone(),v)).ok_or_else(||error("wf.output"))).collect::<anyhow::Result<Variables>>().map(|v|views(&v))?;
    Ok(())
}
