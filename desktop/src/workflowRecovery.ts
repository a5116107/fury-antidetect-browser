// SPDX-License-Identifier: AGPL-3.0-or-later
import type {WorkflowDocument,WorkflowEdit,WorkflowLibrary,WorkflowRecovery} from "./workflow";
type Call=<T>(action:"recovery.open"|"recovery.save"|"recovery.discard"|"save",params:Record<string,unknown>)=>Promise<T>;
const moved=(error:unknown)=>["wf.recoveryMissing","wf.recoveryChanged"].includes((error as {code?:string}|null)?.code??"");

/** One ordered writer for automatic checkpoints, explicit save and discard. */
export class WorkflowRecoveryWriter {
 private pending:Promise<unknown>=Promise.resolve();
 private retained:string|null;
 private latestCheckpoint?:WorkflowEdit;
 constructor(private call:Call,private document:WorkflowDocument,private recovery?:WorkflowRecovery){this.retained=recovery?JSON.stringify(recovery.content):null;}
 setDocument(document:WorkflowDocument){this.document=document;}
 get recoveryId(){return this.recovery?.id;}
 private ordered<T>(operation:()=>Promise<T>):Promise<T>{const next=this.pending.catch(()=>{}).then(operation);this.pending=next;return next;}
 private async write(content:WorkflowEdit){
  const signature=JSON.stringify(content);
  if(this.recovery&&this.retained===signature)return this.recovery;
  const {recovery}=await this.call<{recovery:WorkflowRecovery}>(this.recovery?"recovery.save":"recovery.open",this.recovery?
   {id:this.recovery.id,revision:this.recovery.revision,content}:
   {document_id:this.document.id,base_revision:this.document.revision,source:this.document.source,content});
  this.recovery=recovery;this.retained=signature;return recovery;
 }
 checkpoint(content:WorkflowEdit){this.latestCheckpoint=content;return this.ordered(()=>this.write(this.latestCheckpoint!));}
 discard(){return this.ordered(async()=>{if(this.recovery){
  try{await this.call("recovery.discard",{id:this.recovery.id,revision:this.recovery.revision});}catch(error){if(!moved(error))throw error;}
  this.recovery=undefined;this.retained=null;
 }});}
 commit(content:WorkflowEdit,asCopy=false){this.latestCheckpoint=content;return this.ordered(async()=>{
  const independent=async()=>{this.recovery=undefined;this.retained=null;this.document={...this.document,id:"",revision:0};return this.write(content);};
  let recovery:WorkflowRecovery;
  try{recovery=await this.write(content);}catch(error){
   if(!asCopy||!moved(error))throw error;
   // Another editor owns the changed buffer. Keep it and save this input independently.
   recovery=await independent();
  }
  const save=()=>this.call<WorkflowLibrary&{id:string}>("save",{recovery_id:recovery.id,recovery_revision:recovery.revision,as_copy:asCopy});
  let result:WorkflowLibrary&{id:string};
  try{result=await save();}catch(error){if(!asCopy||!moved(error))throw error;recovery=await independent();result=await save();}
  const document=result.items.find(d=>d.id===result.id);if(!document)throw new Error("wf.storage");
  this.document=document;this.recovery=undefined;this.retained=null;return {...result,document};
 });}
}
