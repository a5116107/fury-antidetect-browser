// SPDX-License-Identifier: AGPL-3.0-or-later
//! Trusted local code, versioned and scheduled by the original workflow service.
pub mod worker;
use std::{collections::HashSet, path::{Path,PathBuf}, time::Duration};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use super::{error,graph_digest,Graph,Invocation,Library};

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Language { Javascript, Python }
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    pub language: Language,
    pub source: String,
    pub entrypoint: String,
    pub timeout_ms: u64,
    #[serde(default)] pub use_credentials: bool,
}
impl Script {
    pub fn shape(&self)->anyhow::Result<()> {
        if self.source.trim().is_empty() || self.source.len()>48*1024 || self.source.contains('\0')
            || self.entrypoint!="main" || !(1000..=1_800_000).contains(&self.timeout_ms) { return Err(error("script.shape")); }
        Ok(())
    }
    pub fn source_digest(&self)->String { format!("{:x}",Sha256::digest(self.source.as_bytes())) }
}
#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runtime { pub language:Language, pub path:String, pub sha256:String, pub version:String }
#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Trust { pub revision:u64, pub digest:String, pub source_digest:String, pub runtime:Runtime, pub created_ms:u64 }

fn binary_digest(path:&Path)->anyhow::Result<String> {
    use std::io::Read;
    let mut file=std::fs::File::open(path).map_err(|_|error("script.runtimeChanged"))?;
    let metadata=file.metadata().map_err(|_|error("script.runtimeChanged"))?;
    if !metadata.is_file() || metadata.len()>512*1024*1024 { return Err(error("script.runtimeChanged")); }
    let mut hash=Sha256::new();let mut buffer=[0u8;64*1024];
    loop { let size=file.read(&mut buffer).map_err(|_|error("script.runtimeChanged"))?;if size==0{break;}hash.update(&buffer[..size]); }
    Ok(format!("{:x}",hash.finalize()))
}
impl Runtime {
    pub async fn verify(&self)->anyhow::Result<()> {
        let expected=self.clone();
        tokio::task::spawn_blocking(move||{
            let path=Path::new(&expected.path);
            if !path.is_absolute() || path.canonicalize().ok().as_ref()!=Some(&path.to_path_buf()) || binary_digest(path)?!=expected.sha256 {
                return Err(error("script.runtimeChanged"));
            }
            Ok(())
        }).await.map_err(|_|error("script.runtimeChanged"))?
    }
}
pub fn clean_environment(command:&mut tokio::process::Command) {
    command.env_clear();
    // Never inherit Agent keys, tokens, NODE_OPTIONS, PYTHONPATH or proxy secrets.
    for name in ["SystemRoot","WINDIR","TEMP","TMP","TMPDIR"] {
        if let Some(value)=std::env::var_os(name){command.env(name,value);}
    }
    command.env("LANG","C.UTF-8");
    command.current_dir(std::env::temp_dir());
    #[cfg(windows)] command.creation_flags(0x08000000);
}
fn candidates(language:Language)->Vec<PathBuf> {
    let mut paths=Vec::new();
    #[cfg(windows)] {
        if language==Language::Javascript {
            if let Some(root)=std::env::var_os("ProgramFiles"){paths.push(PathBuf::from(root).join("nodejs/node.exe"));}
        }else if let Some(root)=std::env::var_os("LOCALAPPDATA") {
            let base=PathBuf::from(root).join("Programs/Python");
            if let Ok(entries)=std::fs::read_dir(base) {
                let mut installed:Vec<_>=entries.flatten().map(|e|e.path().join("python.exe")).collect();installed.sort();installed.reverse();paths.extend(installed);
            }
        }
    }
    #[cfg(unix)] paths.push(PathBuf::from(if language==Language::Javascript{"/usr/bin/node"}else{"/usr/bin/python3"}));
    let names:&[&str]=match language {
        Language::Javascript=>if cfg!(windows){&["node.exe"]}else{&["node"]},
        Language::Python=>if cfg!(windows){&["python.exe","python3.exe"]}else{&["python3","python"]},
    };
    if let Some(path)=std::env::var_os("PATH") { for dir in std::env::split_paths(&path).filter(|d|d.is_absolute()) { for name in names { paths.push(dir.join(name)); } } }
    paths
}
pub async fn discover(language:Language)->anyhow::Result<Runtime> {
    let mut seen=HashSet::new();
    for path in candidates(language) {
        let Ok(path)=path.canonicalize() else{continue};
        if !seen.insert(path.clone()) || !path.is_file(){continue;}
        #[cfg(windows)] if path.extension().and_then(|s|s.to_str()).is_none_or(|s|!s.eq_ignore_ascii_case("exe")){continue;}
        let mut command=tokio::process::Command::new(&path);clean_environment(&mut command);
        command.arg("--version").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true);
        fury_platform::process_tree::configure(&mut command);
        let Ok(mut child)=command.spawn() else{continue};
        let Some(pid)=child.id() else{continue};
        let tree=match fury_platform::process_tree::Tree::attach(pid,false){Ok(t)=>t,Err(_)=>{let _=child.kill().await;continue;}};
        let mut stdout=child.stdout.take().unwrap();let mut bytes=Vec::new();
        use tokio::io::AsyncReadExt;
        let result=tokio::time::timeout(Duration::from_secs(3),async {
            (&mut stdout).take(256).read_to_end(&mut bytes).await?;
            child.wait().await
        }).await;
        drop(tree);let _=child.wait().await;
        if !matches!(result,Ok(Ok(status)) if status.success()) {continue;}
        let version=String::from_utf8_lossy(&bytes).trim().to_owned();
        let number=version.trim_start_matches("Python ").trim_start_matches('v');
        let mut parts=number.split('.').filter_map(|p|p.parse::<u32>().ok());
        let major=parts.next().unwrap_or(0);let minor=parts.next().unwrap_or(0);
        if match language {Language::Javascript=>major<18,Language::Python=>major!=3||minor<10}{continue;}
        let real=path.clone();let sha256=tokio::task::spawn_blocking(move||binary_digest(&real)).await.map_err(|_|error("script.runtimeMissing"))??;
        return Ok(Runtime{language,path:path.to_string_lossy().into(),sha256,version});
    }
    Err(error("script.runtimeMissing"))
}
impl Library {
    pub fn script_graph(&self,id:&str,revision:u64,version:u32)->anyhow::Result<&Graph> {
        let doc=self.flows.iter().find(|d|d.id==id).ok_or_else(||error("wf.missing"))?;
        if doc.revision!=revision{return Err(error("wf.changed"));}
        let graph=if version==0{&doc.draft}else{&doc.versions.iter().find(|v|v.number==version).ok_or_else(||error("wf.version"))?.graph};
        graph.check()?;if graph.script.is_none(){return Err(error("script.shape"));}Ok(graph)
    }
    pub fn trust_script(&mut self,id:&str,revision:u64,version:u32,digest:&str,runtime:Runtime)->anyhow::Result<()> {
        let graph=self.script_graph(id,revision,version)?;let script=graph.script.as_ref().unwrap();
        if graph_digest(graph)?!=digest || runtime.language!=script.language {return Err(error("script.untrusted"));}
        let source_digest=script.source_digest();let doc=self.document_mut(id,revision)?;
        doc.trust_revision=doc.trust_revision.checked_add(1).ok_or_else(||error("wf.limit"))?;
        doc.script_trust=Some(Trust{revision:doc.trust_revision,digest:digest.into(),source_digest,runtime,created_ms:super::now()});doc.revision+=1;Ok(())
    }
    pub fn revoke_script(&mut self,id:&str,revision:u64)->anyhow::Result<()> {
        let doc=self.document_mut(id,revision)?;doc.script_trust=None;
        doc.trust_revision=doc.trust_revision.checked_add(1).ok_or_else(||error("wf.limit"))?;doc.revision+=1;Ok(())
    }
    pub fn authorize_script(&self,invocation:&Invocation)->anyhow::Result<&Trust> {
        let accepted=invocation.script_trust.as_ref().ok_or_else(||error("script.untrusted"))?;
        let trust=self.flows.iter().find(|d|d.id==invocation.id).and_then(|d|d.script_trust.as_ref()).ok_or_else(||error("script.untrusted"))?;
        if trust.revision!=accepted.revision || trust.digest!=invocation.digest || trust.runtime!=accepted.runtime {return Err(error("script.untrusted"));}
        Ok(trust)
    }
}
