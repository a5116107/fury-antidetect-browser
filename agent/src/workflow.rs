// SPDX-License-Identifier: AGPL-3.0-or-later
//! Versioned local workflows; execution uses the existing farm claim and CDP.
mod runner;
pub use runner::RunContext;
pub mod exchange;
pub mod recovery;
pub mod script;
#[cfg(test)]
mod tests;
pub use runner::Hub;

use std::collections::{BTreeMap, HashSet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use crate::store::Store;

pub const MAX_STEPS: usize = 100;
const LIBRARY_KEY: &str = "workflow_library";
pub fn error(code: &'static str) -> anyhow::Error {
    crate::ipc::Coded { code, message: code.into() }.into()
}
fn name(value: &str) -> bool {
    !value.is_empty() && value.len() <= 64 && value.as_bytes()[0].is_ascii_alphabetic()
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn now() -> u64 { chrono::Utc::now().timestamp_millis().max(0) as u64 }
#[derive(Debug, thiserror::Error)]
#[error("Workflow step {0}")]
pub struct NodeContext(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Type { Text, Number, Boolean, List, Secret }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Input {
    pub name: String,
    pub label: String,
    pub kind: Type,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(default)]
    pub default: Option<Value>,
}
fn yes() -> bool { true }
fn timeout() -> u64 { 15_000 }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(flatten)]
    pub action: Action,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Navigate { url: String },
    Click { selector: String, #[serde(default = "timeout")] timeout_ms: u64 },
    Type { selector: String, text: String, #[serde(default = "yes")] clear: bool,
        #[serde(default)] submit: bool, #[serde(default = "timeout")] timeout_ms: u64 },
    Wait { milliseconds: u64 },
    Read { selector: String, variable: String, #[serde(default)] sensitive: bool,
        #[serde(default = "timeout")] timeout_ms: u64 },
    Branch { variable: String, equals: Value, yes: Vec<Step>, no: Vec<Step> },
    Repeat { count: u32, steps: Vec<Step> },
    ForEach { variable: String, item: String, steps: Vec<Step> },
    Assert { variable: String, equals: Value },
    Screenshot,
}
impl Action {
    pub fn kind(&self) -> &'static str { match self {
        Self::Navigate { .. } => "navigate", Self::Click { .. } => "click", Self::Type { .. } => "type",
        Self::Wait { .. } => "wait", Self::Read { .. } => "read", Self::Branch { .. } => "branch",
        Self::Repeat { .. } => "repeat", Self::ForEach { .. } => "for_each", Self::Assert { .. } => "assert",
        Self::Screenshot => "screenshot",
    } }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    #[serde(default)] pub inputs: Vec<Input>,
    #[serde(default)] pub outputs: Vec<String>,
    #[serde(default)] pub steps: Vec<Step>,
    #[serde(default,skip_serializing_if="Option::is_none")] pub script: Option<script::Script>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version { pub number: u32, pub created_ms: u64, pub digest: String, pub graph: Graph }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub id: String, pub name: String, pub notes: String, pub revision: u64,
    pub draft: Graph, pub versions: Vec<Version>,
    pub next_version: u32,
    #[serde(default,skip_serializing_if="Option::is_none")] pub source: Option<exchange::Source>,
    #[serde(default)] pub trust_revision: u64,
    #[serde(default,skip_serializing_if="Option::is_none")] pub script_trust: Option<script::Trust>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Invocation {
    pub id: String,
    pub version: u32,
    #[serde(default)] pub bindings: BTreeMap<String, Value>,
    #[serde(default)] pub debug: bool,
    #[serde(default)] pub draft_revision: Option<u64>,
    #[serde(default)] pub digest: String,
    #[serde(default)] pub definition: Graph,
    #[serde(default,skip_serializing_if="Option::is_none")] pub script_trust: Option<script::Trust>,
    #[serde(default,skip_serializing_if="Option::is_none")] pub snapshot_id: Option<String>,
}
#[derive(Clone)]
pub struct Variable { pub value: Value, pub sensitive: bool }
pub type Variables = BTreeMap<String, Variable>;
#[derive(Clone, Serialize, Deserialize)]
struct Secret { id: String, name: String, value: String }
#[derive(Default, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)] pub flows: Vec<Document>,
    #[serde(default)] secrets: Vec<Secret>,
    #[serde(default,skip_serializing_if="Vec::is_empty")] pub recoveries: Vec<recovery::Recovery>,
}

pub fn references(text: &str) -> anyhow::Result<Vec<&str>> {
    let mut rest = text; let mut out = Vec::new();
    while let Some((before, after)) = rest.split_once("{{") {
        if before.contains("}}") { return Err(error("wf.template")); }
        let (key, tail) = after.split_once("}}").ok_or_else(|| error("wf.template"))?;
        if !name(key) { return Err(error("wf.template")); }
        out.push(key); rest = tail;
    }
    if rest.contains("}}") { return Err(error("wf.template")); }
    Ok(out)
}
pub fn render(text: &str, vars: &Variables, sensitive: bool) -> anyhow::Result<String> {
    let mut out = String::new();let mut rest=text;
    for key in references(text)? {
        let value = vars.get(key).ok_or_else(|| error("wf.variableMissing"))?;
        if value.sensitive && !sensitive { return Err(error("wf.secretPlacement")); }
        let part = match &value.value { Value::String(s) => s.clone(), Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(), _ => return Err(error("wf.variableType")) };
        let (prefix,tail)=rest.split_once("{{").unwrap();
        out.push_str(prefix);out.push_str(&part);rest=tail.split_once("}}").unwrap().1;
    }
    out.push_str(rest);
    if out.len() > 32_768 { return Err(error("wf.valueLimit")); }
    Ok(out)
}
fn fits(kind: Type, value: &Value) -> bool {
    match kind {
        Type::Text => value.as_str().is_some_and(|s| s.len() <= 16_384),
        Type::Number => value.as_f64().is_some_and(f64::is_finite),
        Type::Boolean => value.is_boolean(),
        Type::List => value.as_array().is_some_and(|a| a.len() <= 100 && a.iter().all(|v| v.as_str().is_some_and(|s| s.len() <= 2048))),
        Type::Secret => value.as_object().is_some_and(|o| o.len() == 1 && o.get("secret_id").and_then(Value::as_str).is_some_and(|s| uuid::Uuid::parse_str(s).is_ok())),
    }
}
impl Graph {
    pub fn shape(&self) -> anyhow::Result<()> {
        if serde_json::to_vec(self)?.len() > 64 * 1024 || self.inputs.len() > 30 || self.outputs.len() > 30 {
            return Err(error("wf.limit"));
        }
        fn visit(steps: &[Step], depth: usize, ids: &mut HashSet<String>) -> anyhow::Result<()> {
            if depth > 8 { return Err(error("wf.limit")); }
            for step in steps {
                if uuid::Uuid::parse_str(&step.id).is_err() || !ids.insert(step.id.clone()) || ids.len() > MAX_STEPS
                    || step.label.len() > 160 || step.label.chars().any(char::is_control) { return Err(error("wf.node")); }
                match &step.action {
                    Action::Branch { yes, no, .. } => { visit(yes, depth+1, ids)?; visit(no, depth+1, ids)?; },
                    Action::Repeat { steps, .. } | Action::ForEach { steps, .. } => visit(steps, depth+1, ids)?,
                    _ => {},
                }
            }
            Ok(())
        }
        if let Some(script)=&self.script {
            if !self.steps.is_empty() { return Err(error("script.shape")); }
            script.shape()?;
        }
        visit(&self.steps, 1, &mut HashSet::new())
    }
    pub fn check(&self) -> anyhow::Result<()> {
        self.shape()?;
        if self.steps.is_empty() && self.script.is_none() { return Err(error("wf.empty")); }
        let mut vars = BTreeMap::new();
        for input in &self.inputs {
            if !name(&input.name) || input.label.len() > 120 || vars.insert(input.name.clone(), input.kind).is_some()
                || input.default.as_ref().is_some_and(|v| input.kind == Type::Secret || !fits(input.kind, v)) {
                return Err(error("wf.input"));
            }
        }
        if let Some(script)=&self.script {
            if !script.use_credentials && self.inputs.iter().any(|i|i.kind==Type::Secret) { return Err(error("script.credentials")); }
            let mut seen=HashSet::new();
            if self.outputs.iter().any(|key| !name(key) || !seen.insert(key)) { return Err(error("wf.output")); }
            return Ok(());
        }
        fn template(text: &str, vars: &BTreeMap<String, Type>, allow_secret: bool) -> anyhow::Result<()> {
            if text.len() > 16_384 { return Err(error("wf.valueLimit")); }
            for key in references(text)? {
                let kind = vars.get(key).ok_or_else(|| error("wf.variableMissing"))?;
                if *kind == Type::List { return Err(error("wf.variableType")); }
                if *kind == Type::Secret && !allow_secret { return Err(error("wf.secretPlacement")); }
            }
            Ok(())
        }
        fn walk(steps: &[Step], vars: &mut BTreeMap<String, Type>) -> anyhow::Result<()> {
            for step in steps {
                let result=(||->anyhow::Result<()> { match &step.action {
                    Action::Navigate { url } => {
                        template(url, vars, false)?;
                        let sample = references(url)?.iter().fold(url.clone(), |s,k| s.replace(&format!("{{{{{k}}}}}"), "https://example.invalid/"));
                        if references(url)?.is_empty() && !valid_url(&sample) { return Err(error("wf.url")); }
                        if url.trim().is_empty() { return Err(error("wf.url")); }
                    },
                    Action::Click { selector, timeout_ms } | Action::Type { selector, timeout_ms, .. } |
                    Action::Read { selector, timeout_ms, .. } => {
                        if selector.trim().is_empty() || selector.len() > 512 || !(100..=60_000).contains(timeout_ms) { return Err(error("wf.selector")); }
                        template(selector, vars, false)?;
                        match &step.action {
                            Action::Type { text, .. } => template(text, vars, true)?,
                            Action::Read { variable, sensitive, .. } => {
                                if !name(variable) || vars.contains_key(variable) { return Err(error("wf.variable")); }
                                vars.insert(variable.clone(), if *sensitive { Type::Secret } else { Type::Text });
                            }, _ => {},
                        }
                    },
                    Action::Wait { milliseconds } if *milliseconds > 60_000 => return Err(error("wf.timeout")),
                    Action::Branch { variable, equals, yes, no } => {
                        let kind = *vars.get(variable).ok_or_else(|| error("wf.variableMissing"))?;
                        if kind == Type::Secret || !fits(kind, equals) { return Err(error("wf.variableType")); }
                        let mut left=vars.clone(); let mut right=vars.clone(); walk(yes,&mut left)?; walk(no,&mut right)?;
                        *vars=left.into_iter().filter(|(key,kind)| right.get(key)==Some(kind)).collect();
                    },
                    Action::Repeat { count, steps } => {
                        if !(1..=100).contains(count) || steps.is_empty() { return Err(error("wf.loop")); }
                        walk(steps, vars)?;
                    },
                    Action::ForEach { variable, item, steps } => {
                        if vars.get(variable) != Some(&Type::List) || !name(item) || vars.contains_key(item) || steps.is_empty() { return Err(error("wf.loop")); }
                        let mut local=vars.clone(); local.insert(item.clone(),Type::Text); walk(steps,&mut local)?;
                    },
                    Action::Assert { variable, equals } => {
                        let kind=*vars.get(variable).ok_or_else(|| error("wf.variableMissing"))?;
                        if kind==Type::Secret || !fits(kind,equals) { return Err(error("wf.variableType")); }
                    },
                    _ => {},
                } Ok(()) })();
                result.map_err(|problem|if problem.downcast_ref::<NodeContext>().is_some(){problem}else{problem.context(NodeContext(step.id.clone()))})?;
            }
            Ok(())
        }
        walk(&self.steps, &mut vars)?;
        let mut seen=HashSet::new();
        if self.outputs.iter().any(|key| !vars.contains_key(key) || !seen.insert(key)) { return Err(error("wf.output")); }
        Ok(())
    }
    pub fn bindings(&self, supplied: &BTreeMap<String, Value>) -> anyhow::Result<BTreeMap<String, Value>> {
        if supplied.keys().any(|key| !self.inputs.iter().any(|i| &i.name == key)) { return Err(error("wf.input")); }
        self.inputs.iter().map(|input| {
            let value=supplied.get(&input.name).cloned().or_else(|| input.default.clone()).unwrap_or_else(|| match input.kind {
                Type::Text => json!(""), Type::Number => json!(0), Type::Boolean => json!(false), Type::List => json!([]), Type::Secret => Value::Null,
            });
            if input.required && (value.is_null() || value.as_str().is_some_and(|v| v.is_empty()) || value.as_array().is_some_and(|v| v.is_empty()))
                || !(fits(input.kind,&value) || input.kind==Type::Secret && !input.required && value.is_null()) { return Err(error("wf.input")); }
            Ok((input.name.clone(),value))
        }).collect()
    }
}
pub fn valid_url(value: &str) -> bool {
    value.len() <= 2048 && fury_shared::proxy_list::validate_http_url(value).is_ok()
}
pub fn graph_digest(graph: &Graph) -> anyhow::Result<String> { Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(graph)?))) }
impl Invocation {
    pub fn check(&self) -> anyhow::Result<()> {
        if let Some(snapshot)=&self.snapshot_id {
            if uuid::Uuid::parse_str(snapshot).is_err() || uuid::Uuid::parse_str(&self.id).is_err() || self.version==0 && !self.debug
                || self.digest.len()!=64 || !self.digest.bytes().all(|b|b.is_ascii_hexdigit()) || !self.bindings.is_empty()
                || self.definition.script.is_some() || self.script_trust.is_some() || !self.definition.steps.is_empty() || !self.definition.inputs.is_empty() || !self.definition.outputs.is_empty() {
                return Err(error("wf.version"));
            }
            return Ok(());
        }
        if uuid::Uuid::parse_str(&self.id).is_err() || self.version==0 && !self.debug || self.digest!=graph_digest(&self.definition)? { return Err(error("wf.version")); }
        self.definition.check()?; self.definition.bindings(&self.bindings)?;
        if let Some(script)=&self.definition.script {
            let trust=self.script_trust.as_ref().ok_or_else(||error("script.untrusted"))?;
            if trust.digest!=self.digest || trust.source_digest!=script.source_digest() || trust.runtime.language!=script.language { return Err(error("script.untrusted")); }
        } else if self.script_trust.is_some() { return Err(error("script.shape")); }
        Ok(())
    }
    pub async fn persist(mut self,store:&Store,snapshot_id:String) -> anyhow::Result<Self> {
        self.snapshot_id=None;self.check()?;
        uuid::Uuid::parse_str(&snapshot_id).map_err(|_|error("wf.request"))?;
        store.save_local_value(&format!("workflow_snapshot:{snapshot_id}"),Some(&serde_json::to_value(&self)?)).await?;
        self.snapshot_id=Some(snapshot_id);self.bindings.clear();self.definition=Graph::default();self.script_trust=None;Ok(self)
    }
    pub async fn resolve(&self,store:&Store) -> anyhow::Result<Self> {
        self.check()?;
        let Some(snapshot_id)=&self.snapshot_id else{return Ok(self.clone())};
        let value=store.local_value(&format!("workflow_snapshot:{snapshot_id}")).await?.ok_or_else(||error("wf.version"))?;
        let invocation:Self=serde_json::from_value(value).map_err(|_|error("wf.storage"))?;
        if invocation.snapshot_id.is_some() || invocation.id!=self.id || invocation.version!=self.version || invocation.debug!=self.debug || invocation.digest!=self.digest || invocation.draft_revision!=self.draft_revision {return Err(error("wf.version"));}
        invocation.check()?;Ok(invocation)
    }
}
impl Library {
    pub async fn load(store: &Store) -> anyhow::Result<Self> {
        store.local_value(LIBRARY_KEY).await?.map(serde_json::from_value).transpose().map(|v|v.unwrap_or_default()).map_err(|_|error("wf.storage"))
    }
    pub async fn save(&self, store: &Store) -> anyhow::Result<()> {
        let value=serde_json::to_value(self)?;
        if serde_json::to_vec(&value)?.len()>8*1024*1024 { return Err(error("wf.limit")); }
        store.save_local_value(LIBRARY_KEY,Some(&value)).await
    }
    pub fn secrets(&self) -> Value { json!(self.secrets.iter().map(|s|json!({"id":s.id,"name":s.name})).collect::<Vec<_>>()) }
    pub fn secret_save(&mut self,id:&str,label:&str,value:&str) -> anyhow::Result<String> {
        if label.trim().is_empty() || label.len()>120 || value.is_empty() || value.len()>16_384 { return Err(error("wf.secret")); }
        if id.is_empty() {
            if self.secrets.len()>=100 { return Err(error("wf.limit")); }
            let id=uuid::Uuid::now_v7().to_string(); self.secrets.push(Secret{id:id.clone(),name:label.trim().into(),value:value.into()}); Ok(id)
        } else {
            let secret=self.secrets.iter_mut().find(|s|s.id==id).ok_or_else(||error("wf.secret"))?;
            secret.name=label.trim().into();secret.value=value.into();Ok(id.into())
        }
    }
    pub fn secret_delete(&mut self,id:&str) { self.secrets.retain(|s|s.id!=id); }
    pub fn save_draft(&mut self,id:&str,revision:u64,label:&str,notes:&str,graph:Graph) -> anyhow::Result<String> {
        graph.shape()?;
        if label.trim().is_empty() || label.len()>120 || notes.len()>2000 || label.chars().any(char::is_control) { return Err(error("wf.nameInvalid")); }
        if id.is_empty() {
            if revision!=0 || self.flows.len()>=100 { return Err(error("wf.limit")); }
            let id=uuid::Uuid::now_v7().to_string();
            self.flows.push(Document{id:id.clone(),name:label.trim().into(),notes:notes.into(),revision:1,draft:graph,versions:Vec::new(),next_version:1,source:None,trust_revision:0,script_trust:None});Ok(id)
        } else {
            let doc=self.document_mut(id,revision)?;
            if graph_digest(&doc.draft)?!=graph_digest(&graph)? {
                doc.script_trust=None;doc.trust_revision=doc.trust_revision.checked_add(1).ok_or_else(||error("wf.limit"))?;
            }
            doc.name=label.trim().into();doc.notes=notes.into();doc.draft=graph;doc.revision+=1;Ok(id.into())
        }
    }
    fn document_mut(&mut self,id:&str,revision:u64) -> anyhow::Result<&mut Document> {
        let doc=self.flows.iter_mut().find(|f|f.id==id).ok_or_else(||error("wf.missing"))?;
        if doc.revision!=revision { return Err(error("wf.changed")); } Ok(doc)
    }
    pub fn publish(&mut self,id:&str,revision:u64) -> anyhow::Result<u32> {
        let doc=self.document_mut(id,revision)?;doc.draft.check()?;
        let digest=graph_digest(&doc.draft)?;
        if let Some(v)=doc.versions.last().filter(|v|v.digest==digest) { return Ok(v.number); }
        if doc.versions.len()>=20 { return Err(error("wf.versionLimit")); }
        let number=doc.next_version;
        doc.next_version=number.checked_add(1).ok_or_else(||error("wf.versionLimit"))?;
        doc.versions.push(Version{number,created_ms:now(),digest,graph:doc.draft.clone()});doc.revision+=1;Ok(number)
    }
    pub fn delete(&mut self,id:&str,revision:u64) -> anyhow::Result<()> {
        self.document_mut(id,revision)?;self.flows.retain(|f|f.id!=id);Ok(())
    }
    pub fn remove_version(&mut self,id:&str,revision:u64,version:u32) -> anyhow::Result<()> {
        let doc=self.document_mut(id,revision)?;doc.versions.retain(|v|v.number!=version);doc.revision+=1;Ok(())
    }
    pub fn pin(&self, mut request:Invocation) -> anyhow::Result<Invocation> {
        request.snapshot_id=None;
        let doc=self.flows.iter().find(|f|f.id==request.id).ok_or_else(||error("wf.missing"))?;
        let (graph,digest)=if request.version==0 && request.debug {
                if request.draft_revision!=Some(doc.revision) {return Err(error("wf.changed"));}
                (doc.draft.clone(),graph_digest(&doc.draft)?)
            }
            else { let v=doc.versions.iter().find(|v|v.number==request.version).ok_or_else(||error("wf.version"))?; (v.graph.clone(),v.digest.clone()) };
        request.script_trust=if graph.script.is_some() {
            Some(doc.script_trust.clone().filter(|t|t.digest==digest).ok_or_else(||error("script.untrusted"))?)
        }else{None};
        request.bindings=graph.bindings(&request.bindings)?;request.definition=graph;request.digest=digest;request.check()?;
        self.variables(&request)?; Ok(request)
    }
    pub fn variables(&self,invocation:&Invocation) -> anyhow::Result<Variables> {
        invocation.definition.inputs.iter().map(|input| {
            let binding=invocation.bindings.get(&input.name).ok_or_else(||error("wf.input"))?;
            let value=if input.kind==Type::Secret {
                if binding.is_null() && !input.required {json!("")}else{
                    let id=binding["secret_id"].as_str().ok_or_else(||error("wf.secret"))?;
                    json!(self.secrets.iter().find(|s|s.id==id).ok_or_else(||error("wf.secret"))?.value)
                }
            } else { binding.clone() };
            Ok((input.name.clone(),Variable{value,sensitive:input.kind==Type::Secret}))
        }).collect()
    }
}
