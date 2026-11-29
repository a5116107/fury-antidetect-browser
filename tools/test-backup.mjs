// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import test from 'node:test';
const ts=await import(pathToFileURL(resolve('desktop/node_modules/typescript/lib/typescript.js')));
const source=readFileSync('desktop/src/backup.ts','utf8');
const code=ts.default.transpileModule(source,{compilerOptions:{target:ts.default.ScriptTarget.ES2022,module:ts.default.ModuleKind.ESNext}}).outputText;
const {backupPreferenceKey,backupPreferences,applyBackupPreferences,backupTarget,backupRunning}=await import('data:text/javascript;base64,'+Buffer.from(code).toString('base64'));
const storage=entries=>{
  const values=new Map(entries);
  return {get length(){return values.size},key:index=>[...values.keys()][index]??null,getItem:key=>values.get(key)??null,setItem:(key,value)=>values.set(key,value),values};
};
test('collection and restore share one non-account preference whitelist',()=>{
  const input=storage([['fury.theme','light'],['fury.language','zh'],['fury.workspace.profiles:local','{}'],['fury.token','SECRET'],['fury.org_key','PRIVATE'],['fury.proxy.password','PRIVATE']]);
  const values=backupPreferences(input);assert.deepEqual(Object.keys(values).sort(),['fury.language','fury.theme','fury.workspace.profiles:local']);
  const restored=storage([]);applyBackupPreferences({...values,'fury.token':'NEVER_APPLY'},restored);
  assert.deepEqual(Object.fromEntries(restored.values),values);assert.equal(backupPreferenceKey('fury.server'),false);
  applyBackupPreferences({},restored);assert.equal(restored.length,3);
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
