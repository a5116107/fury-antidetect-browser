// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';
import test from 'node:test';
const {build}=createRequire(new URL('../desktop/package.json',import.meta.url))('esbuild');
const {outputFiles}=await build({entryPoints:[fileURLToPath(new URL('../desktop/src/backup.ts',import.meta.url))],bundle:true,write:false,format:'esm'});
const {backupPreferences,applyBackupPreferences,backupTarget,backupRunning}=await import('data:text/javascript;base64,'+Buffer.from(outputFiles[0].contents).toString('base64'));
const storage=entries=>{
  const values=new Map(entries);
  return {get length(){return values.size},getItem:key=>values.get(key)??null,setItem:(key,value)=>values.set(key,value),values};
};
test('collection and restore share one non-account preference whitelist',()=>{
  const input=storage([['fury.theme','light'],['fury.language','zh'],['fury.workspace.profiles:local','{}'],['fury.token','SECRET'],['fury.org_key','PRIVATE'],['fury.proxy.password','PRIVATE']]);
  const values=backupPreferences(input);assert.deepEqual(Object.keys(values).sort(),['fury.language','fury.theme','fury.workspace.profiles:local']);
  const restored=storage([]);applyBackupPreferences({...values,'fury.token':'NEVER_APPLY','fury.server':'NEVER_APPLY'},restored);
  assert.deepEqual(Object.fromEntries(restored.values),values);
  applyBackupPreferences({},restored);assert.equal(restored.length,3);
});
test('collection and restore require exact local preference names',()=>{
  const allowed=['fury.theme','fury.language','fury.when','fury.update.auto','fury.sort.proxies','fury.sort.profiles','fury.workspace.profiles:local'];
  const other=['fury.sort.','fury.sort.retired','fury.workspace.profiles:local-old','fury.workspace.profiles:local:other','fury.workspace.profiles:team:example'];
  const source=storage([...allowed,...other].map(k=>[k,'fixture']));
  const restored=storage([['fury.sort.retired','keep']]);
  assert.deepEqual(Object.keys(backupPreferences(source)).sort(),[...allowed].sort());
  applyBackupPreferences(Object.fromEntries(source.values),restored);
  assert.equal(restored.getItem('fury.sort.retired'),'keep');
  assert.equal(restored.length,allowed.length+1);
  for(const k of allowed) assert.equal(restored.getItem(k),'fixture');
});
test('copy names stay one ordinary component on Windows and Linux',()=>{
  for(const name of ['..','../out','a/b','a\\b','a:stream','NUL','COM1.txt','name.',' name','name ','','x'.repeat(101)])assert.equal(backupTarget('/backups',name),null,name);
  assert.equal(backupTarget('/backups/','独立副本'),'/backups/独立副本');
  assert.equal(backupTarget('/','Copy'),'/Copy');
  assert.equal(backupTarget('C:\\Backups\\','Copy'),'C:\\Backups\\Copy');
  assert.equal(backupTarget('\\\\HOST\\Backups','Copy'),'\\\\HOST\\Backups\\Copy');
});
test('only running and cancelling operations disable new work',()=>{
  for(const state of ['idle','complete','failed','cancelled','interrupted'])assert.equal(backupRunning({state}),false);
  for(const state of ['running','cancelling'])assert.equal(backupRunning({state}),true);
  assert.equal(backupRunning(null),false);
});
