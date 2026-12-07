// SPDX-License-Identifier: AGPL-3.0-or-later
//! Portable source/graph files contain no local identity, bindings or trust.
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use super::{error,Document,Graph,Type,script::{Language,Script}};
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Portable { pub format:String, pub version:u32, pub name:String, pub notes:String, pub graph:Graph }
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source { pub name:String, pub sha256:String }
#[derive(Serialize)]
pub struct Preview { pub name:String, pub notes:String, pub graph:Graph, pub source:Source }
fn filename(name:&str)->anyhow::Result<&str> {
    if name.trim().is_empty() || name.len()>240 || name.contains(['/', '\\']) || name.chars().any(char::is_control) {return Err(error("wf.fileInvalid"));}Ok(name)
}
impl Source {
    pub fn check(&self)->anyhow::Result<()> {filename(&self.name)?;if self.sha256.len()!=64||!self.sha256.bytes().all(|b|b.is_ascii_hexdigit()){return Err(error("wf.fileInvalid"));}Ok(())}
}
pub fn import(name:&str,bytes:&[u8])->anyhow::Result<Preview> {
    filename(name)?;let source_name=name.to_owned();
    if bytes.is_empty()||bytes.len()>96*1024{return Err(error("wf.fileLimit"));}
    let text=std::str::from_utf8(bytes).map_err(|_|error("wf.fileEncoding"))?.trim_start_matches('\u{feff}');
    let (stem,extension)=name.rsplit_once('.').ok_or_else(||error("wf.fileInvalid"))?;
    let (name,notes,mut graph)=match extension.to_ascii_lowercase().as_str(){
        "js"|"py"=>{
            let graph=Graph{script:Some(Script{language:if extension.eq_ignore_ascii_case("js"){Language::Javascript}else{Language::Python},
                source:text.into(),entrypoint:"main".into(),timeout_ms:60000,use_credentials:false}),..Default::default()};
            (stem.trim().chars().take(100).collect::<String>(),String::new(),graph)
        },
        "json"=>{
            let data:Portable=serde_json::from_str(text).map_err(|_|error("wf.fileInvalid"))?;
            if data.format!="fury.workflow"||data.version!=1{return Err(error("wf.fileVersion"));}
            (data.name,data.notes,data.graph)
        },_=>return Err(error("wf.fileInvalid")),
    };
    if name.trim().is_empty()||name.len()>120||name.chars().any(char::is_control)||notes.len()>2000{return Err(error("wf.nameInvalid"));}
    if let Some(script)=&mut graph.script{script.use_credentials=false;}
    graph.shape()?;
    if graph.inputs.iter().any(|i|i.kind==Type::Secret&&i.default.is_some()) {return Err(error("wf.fileInvalid"));}
    Ok(Preview{name,notes,graph,source:Source{name:source_name,sha256:format!("{:x}",Sha256::digest(bytes))}})
}
pub fn export(doc:&Document,format:&str)->anyhow::Result<String> {
    doc.draft.shape()?;
    match format {
        "json"=>{
            let mut graph=doc.draft.clone();for input in &mut graph.inputs {if input.kind==Type::Secret{input.default=None;}}
            Ok(serde_json::to_string_pretty(&Portable{format:"fury.workflow".into(),version:1,name:doc.name.clone(),notes:doc.notes.clone(),graph})?+"\n")
        },
        "javascript"|"python"=>{
            let script=doc.draft.script.as_ref().ok_or_else(||error("wf.fileInvalid"))?;
            if (format=="javascript")!=(script.language==Language::Javascript){return Err(error("wf.fileInvalid"));}
            Ok(script.source.clone())
        },_=>Err(error("wf.fileInvalid")),
    }
}
