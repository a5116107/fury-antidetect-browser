// SPDX-License-Identifier: AGPL-3.0-or-later
//! Unsaved editor buffers in the original encrypted library, never runnable documents.
use super::{error,now,exchange::Source,Graph,Library};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};

#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub name:String,pub notes:String,pub graph:Graph,
    #[serde(default)] pub reset_trust:bool,
}
impl Content {
    fn check(&self)->anyhow::Result<()> {
        // An unfinished editor is deliberately not required to pass Graph::shape/check.
        if self.name.len()>480 || self.notes.len()>8000 || serde_json::to_vec(&self.graph)?.len()>64*1024
            || serde_json::to_vec(self)?.len()>96*1024 {return Err(error("wf.recoveryLimit"));}
        Ok(())
    }
}
#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Recovery {
    pub id:String,pub document_id:String,pub base_revision:u64,pub revision:u64,pub updated_ms:u64,
    #[serde(default,skip_serializing_if="Option::is_none")] pub source:Option<Source>,
    pub content:Content,
}
impl Library {
    pub fn recovery(&self,id:&str,revision:u64)->anyhow::Result<&Recovery> {
        let item=self.recoveries.iter().find(|r|r.id==id).ok_or_else(||error("wf.recoveryMissing"))?;
        if item.revision!=revision {return Err(error("wf.recoveryChanged"));}Ok(item)
    }
    pub fn recovery_summaries(&self)->Vec<Value> {
        let mut items:Vec<_>=self.recoveries.iter().map(|r| {
            let state=if r.document_id.is_empty(){"new"}else{match self.flows.iter().find(|d|d.id==r.document_id){
                Some(d) if d.revision==r.base_revision=>"available",Some(_)=>"changed",None=>"deleted",
            }};
            json!({"id":r.id,"revision":r.revision,"name":r.content.name,"updated_ms":r.updated_ms,"state":state})
        }).collect();
        items.sort_by_key(|r|std::cmp::Reverse(r["updated_ms"].as_u64().unwrap_or(0)));items
    }
    pub fn open_recovery(&mut self,document_id:&str,base_revision:u64,source:Option<Source>,content:Content)->anyhow::Result<Recovery> {
        if document_id.is_empty() && base_revision!=0 || !document_id.is_empty() && (uuid::Uuid::parse_str(document_id).is_err() || base_revision==0) {
            return Err(error("wf.request"));
        }
        content.check()?;if let Some(source)=&source{source.check()?;}
        if self.recoveries.len()>=20 {return Err(error("wf.recoveryLimit"));}
        let item=Recovery{id:uuid::Uuid::now_v7().to_string(),document_id:document_id.into(),base_revision,
            revision:1,updated_ms:now(),source,content};
        self.recoveries.push(item.clone());Ok(item)
    }
    pub fn update_recovery(&mut self,id:&str,revision:u64,content:Content)->anyhow::Result<Recovery> {
        self.recovery(id,revision)?;content.check()?;
        let next=revision.checked_add(1).ok_or_else(||error("wf.recoveryLimit"))?;
        let item=self.recoveries.iter_mut().find(|r|r.id==id).unwrap();
        item.content=content;item.revision=next;item.updated_ms=now();Ok(item.clone())
    }
    pub fn discard_recovery(&mut self,id:&str,revision:u64)->anyhow::Result<()> {
        self.recovery(id,revision)?;self.recoveries.retain(|r|r.id!=id);Ok(())
    }
    pub fn commit_recovery(&mut self,id:&str,revision:u64,as_copy:bool)->anyhow::Result<String> {
        let item=self.recovery(id,revision)?.clone();
        let (document_id,base_revision)=if as_copy{("",0)}else{(item.document_id.as_str(),item.base_revision)};
        if item.content.reset_trust && !document_id.is_empty() {
            self.document_mut(document_id,base_revision)?.trust_revision.checked_add(2).ok_or_else(||error("wf.limit"))?;
        }
        let result=self.save_draft(document_id,base_revision,&item.content.name,&item.content.notes,item.content.graph)?;
        let doc=self.flows.iter_mut().find(|d|d.id==result).unwrap();
        if document_id.is_empty(){doc.source=item.source;}
        if item.content.reset_trust && doc.draft.script.is_some() && doc.script_trust.is_some() {
            doc.script_trust=None;doc.trust_revision+=1;
        }
        self.recoveries.retain(|r|r.id!=id);Ok(result)
    }
}
