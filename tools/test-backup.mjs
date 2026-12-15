// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {homedir} from 'node:os';
import {join} from 'node:path';
import test from 'node:test';
const {build}=createRequire(new URL('../desktop/package.json',import.meta.url))('esbuild');
const {outputFiles}=await build({entryPoints:[fileURLToPath(new URL('../desktop/src/backup.ts',import.meta.url))],bundle:true,write:false,format:'esm'});
const {backupPreferences,applyBackupPreferences,backupDirectory,backupTarget,backupRunning}=await import('data:text/javascript;base64,'+Buffer.from(outputFiles[0].contents).toString('base64'));
const storage=entries=>{
  const values=new Map(entries);
  return {get length(){return values.size},getItem:key=>values.get(key)??null,setItem:(key,value)=>values.set(key,value),removeItem:key=>values.delete(key),values};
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
test('restore undoes changed and newly added preferences after a late write failure',()=>{
  const original=[['fury.theme','dark'],['fury.language','en'],['unrelated','keep']];
  const target=storage(original), values={'fury.theme':'light','fury.language':'en','fury.when':'relative','fury.update.auto':'false'};
  const write=target.setItem,changed=[];
  target.setItem=(key,value)=>{
    changed.push(key);
    if(key==='fury.update.auto')throw new DOMException('Fixture quota','QuotaExceededError');
    write(key,value);
  };
  assert.throws(()=>applyBackupPreferences(values,target),{name:'QuotaExceededError'});
  assert.deepEqual([...target.values],original);
  assert.ok(!changed.includes('fury.language'),'Unchanged values need no write');
  target.setItem=write;applyBackupPreferences(values,target);
  assert.deepEqual(backupPreferences(target),values);
});
test('one failed rollback does not prevent restoring other keys or mask the original error',()=>{
  const target=storage([['fury.theme','dark']]),write=target.setItem;
  const quota=new DOMException('Fixture quota','QuotaExceededError');
  target.setItem=(key,value)=>{if(key==='fury.when')throw quota;write(key,value)};
  target.removeItem=()=>{throw new DOMException('Fixture busy','SecurityError')};
  assert.throws(()=>applyBackupPreferences({'fury.theme':'light','fury.language':'zh','fury.when':'date'},target),e=>e===quota);
  assert.equal(target.getItem('fury.theme'),'dark');
});
test('restore reads only allowed keys and finishes reading before any write',()=>{
  const target=storage([]),read=target.getItem;
  target.getItem=key=>{
    if(key==='fury.language')throw new DOMException('Fixture busy','SecurityError');
    assert.equal(key,'fury.theme');return read(key);
  };
  assert.throws(()=>applyBackupPreferences({'other':'skip','fury.theme':'dark','fury.language':'en'},target),{name:'SecurityError'});
  assert.equal(target.length,0);
});
test('copy names stay one ordinary component on Windows and Linux',()=>{
  for(const name of ['..','../out','a/b','a\\b','a:stream','NUL','COM1.txt','name.',' name','name ','','x'.repeat(101)])assert.equal(backupTarget('/backups',name).target,null,name);
  assert.equal(backupTarget('/backups/','独立副本').target,'/backups/独立副本');
  assert.equal(backupTarget('/','Copy').target,'/Copy');
  assert.equal(backupTarget('C:\\Backups\\','Copy').target,'C:\\Backups\\Copy');
  assert.equal(backupTarget('\\\\HOST\\Backups','Copy').target,'\\\\HOST\\Backups\\Copy');
});
test('history only reuses complete archive paths and preserves roots',()=>{
  for(const [path,parent] of [
    ['C:\\file.furybackup','C:\\'],['C:/file.furybackup','C:/'],['/file.furybackup','/'],
    ['C:\\Backups\\file.furybackup','C:\\Backups'],['\\\\HOST\\share\\file.furybackup','\\\\HOST\\share'],
    ['/data/a\\b/file.furybackup','/data/a\\b'],['/data/a\\b.furybackup','/data'],
  ])assert.equal(backupDirectory(path),parent,path);
  for(const path of ['','file.furybackup','C:file.furybackup','backups/file.furybackup','/tmp/','C:\\','\\\\HOST\\share','/tmp/..'])
    assert.equal(backupDirectory(path),'',path);
  assert.equal(backupTarget('/data/a\\b','Copy').target,'/data/a\\b/Copy');
  assert.deepEqual(backupTarget('C:','Copy'),{target:null,invalidName:false});
  assert.deepEqual(backupTarget('','CON'),{target:null,invalidName:true});
});
test('only running and cancelling operations disable new work',()=>{
  for(const state of ['idle','complete','failed','cancelled','interrupted'])assert.equal(backupRunning({state}),false);
  for(const state of ['running','cancelling'])assert.equal(backupRunning({state}),true);
  assert.equal(backupRunning(null),false);
});

if(process.argv.includes('--hooks')) test('backup settings in Edge',async t=>{
  const playwright=process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs');
  const {chromium}=await import(pathToFileURL(playwright));
  const bundle=await build({stdin:{contents:`
    import {createRoot} from 'react-dom/client';
    import {api} from './src/api';
    import {BackupSettings} from './src/components/BackupSettings';
    import {useTheme} from './src/theme';
    import {useI18n} from './src/i18n';
    function StartupPreferences(){
      const [theme]=useTheme(),{language}=useI18n();
      return <output>{theme+':'+language}</output>;
    }
    window.checkStartup=()=>createRoot(document.getElementById('root')).render(<StartupPreferences/>);
    localStorage.setItem('fury.language','zh');
    window.mount=({state='idle',historyFailure,path,delay,selection,finishOnRefresh,unknownStatus,pendingSave})=>{
      const status={id:'fixture',operation:'create',state,stage:state==='running'?'creating':'cancelling'};
      const result={path:'fixture.furybackup',profiles:0,proxies:0,cookie_profiles:0,files:1,bytes:50};
      window.reads=0;window.historyReads=0;
      window.choices=[];window.starts=[];
      api.backupChoose=async(kind,initial)=>{window.choices.push({kind,initial});return selection??null};
      api.backupStart=async({operation,directory,target})=>{
        window.starts.push({operation,directory,target});
        return {...status,state:'cancelled',stage:'cancelled'};
      };
      api.backupHistory=async()=>{
        if(path){
          if(delay)await new Promise(resolve=>{window.releaseHistory=resolve});
          return {items:[{...result,path,id:'recent',created_at:'2026-12-14T00:00:00Z'}],restored:false};
        }
        const count=++window.historyReads;
        if(finishOnRefresh)return {items:window.completed?[{...result,id:'completed',created_at:'2026-12-14T00:00:00Z'}]:[],restored:false};
        if(historyFailure&&count===1){
          if(historyFailure==='delayed')await new Promise(resolve=>{window.failHistory=resolve});
          throw Error('backup.failed');
        }
        if(state==='running'&&count===4){
          await new Promise(resolve=>{window.failHistory=resolve});
          throw Error('backup.failed');
        }
        const items=state==='running'?[{...result,path:count>4?result.path:'prior.furybackup',id:'recent',created_at:'2026-12-14T00:00:00Z'}]:[];
        return {items,restored:false};
      };
      api.backupStatus=async()=>{
        if(pendingSave)return {...status,stage:state,result:state==='complete'?result:null,
          error:state==='failed'?'backup.invalidArchive':null,status_saved:++window.reads<3?false:undefined};
        if(state==='complete')return {...status,stage:'complete',result:{...result,history_saved:false}};
        if(unknownStatus)return {...status,stage:'futureStage',error:state==='failed'?'backup.futureError':null};
        if(state==='idle')return {state:'idle',stage:'idle',id:null};
        const n=++window.reads;
        if(finishOnRefresh&&n===3){
          await Promise.resolve();
          window.completed=true;
          return {...status,state:'complete',stage:'complete',result};
        }
        if(historyFailure)return n===1?{...status}:{...status,state:'cancelled',stage:'cancelled'};
        if(n===2||n===4)throw Error('backup.failed');
        if(n<6)return {...status};
        return state==='running'?{...status,state:'complete',stage:'complete',result}:{...status,state:'cancelled',stage:'cancelled'};
      };
      createRoot(document.getElementById('root')).render(<BackupSettings onBusy={()=>{}} onDirty={()=>{}}/>);
    };
  `,resolveDir:fileURLToPath(new URL('../desktop/',import.meta.url)),loader:'tsx'},jsx:'automatic',bundle:true,write:false,format:'iife'});
  const browser=await chromium.launch({channel:'msedge',headless:true});
  t.after(()=>browser.close());
  const open=async (options,mount=true)=>{
    const page=await browser.newPage();
    page.setDefaultTimeout(3000);
    await page.route('https://backup.fixture/**',route=>route.fulfill({contentType:'text/html',body:'<div id="root"></div>'}));
    await page.goto('https://backup.fixture/');
    await page.addScriptTag({content:bundle.outputFiles[0].text});
    if(mount)await page.evaluate(value=>window.mount(value),options);
    return page;
  };
  await t.test('startup survives unreadable theme and language without rewriting either',async()=>{
    const page=await open({},false),errors=[];
    page.on('pageerror',e=>errors.push(e.message));
    await page.evaluate(()=>{
      localStorage.setItem('fury.theme','light');
      const get=Storage.prototype.getItem;
      Storage.prototype.getItem=function(key){
        if(['fury.theme','fury.language'].includes(key))throw new DOMException('Fixture busy','SecurityError');
        return get.call(this,key);
      };
      window.restoreReads=()=>{Storage.prototype.getItem=get};
      window.checkStartup();
    });
    await page.waitForFunction(()=>document.querySelector('output')?.textContent==='dark:system');
    await page.evaluate(()=>window.restoreReads());
    assert.deepEqual(await page.evaluate(()=>[localStorage.getItem('fury.theme'),localStorage.getItem('fury.language')]),['light','zh']);
    assert.deepEqual(errors,[]);await page.close();
  });
  await t.test('root folder survives picker cancellation, create and restore preview',async()=>{
    const page=await open({path:'C:\\file.furybackup'});
    const directory=page.locator('#backup-directory');
    await directory.waitFor();
    assert.equal(await directory.inputValue(),'C:\\');
    await page.locator('.backupLocation button').click();
    assert.deepEqual(await page.evaluate(()=>window.choices),[{kind:'directory',initial:'C:\\'}]);
    assert.equal(await directory.inputValue(),'C:\\');
    await page.locator('#backup-password').fill('fixture pass');
    await page.locator('#backup-confirm').fill('fixture pass');
    await page.locator('.backupActions button').click();
    await page.waitForFunction(()=>window.starts.length===1);
    assert.equal(await page.evaluate(()=>window.starts[0].directory),'C:\\');
    await page.locator('.backupHistory summary').click();
    await page.locator('.backupHistory button').click();
    await page.getByRole('button',{name:'恢复独立副本',exact:true}).click();
    await page.locator('#backup-copy-name').fill('CON');
    assert.equal(await page.locator('#backup-copy-name').getAttribute('aria-invalid'),'true');
    await page.locator('#backup-copy-name').fill('Copy');
    assert.equal(await page.locator('#backup-name-hint').textContent(),'C:\\Copy');
    await page.locator('#backup-password').fill('fixture pass');
    await page.locator('.backupActions button').click();
    await page.locator('#ask-confirm').click();
    await page.waitForFunction(()=>window.starts.length===2);
    assert.equal(await page.evaluate(()=>window.starts[1].target),'C:\\Copy');
    await page.close();
  });
  await t.test('unavailable workspace preferences prevent a partial backup and allow explicit retry',async()=>{
    const page=await open({path:'/data/file.furybackup'});
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    await page.evaluate(()=>{
      const get=Storage.prototype.getItem;
      Storage.prototype.getItem=function(key){
        if(key==='fury.workspace.profiles:local')throw new DOMException('Fixture private detail','SecurityError');
        return get.call(this,key);
      };
      window.restoreReads=()=>{Storage.prototype.getItem=get};
    });
    const submit=page.locator('.backupActions button');
    await page.locator('#backup-password').fill('fixture pass');
    await page.locator('#backup-confirm').fill('fixture pass');
    await submit.click();
    const alert=page.getByRole('alert');await alert.waitFor();
    assert.deepEqual(errors,[]);
    assert.equal(await page.evaluate(()=>window.starts.length),0);
    assert.match(await alert.innerText(),/未开始备份/);
    assert.doesNotMatch(await alert.innerText(),/Fixture private detail/);
    await page.evaluate(()=>window.restoreReads());
    await submit.focus();await page.keyboard.press('Enter');
    await page.waitForFunction(()=>window.starts.length===1);
    await alert.waitFor({state:'detached'});
    assert.equal(await page.locator('#backup-password').inputValue(),'');
    assert.deepEqual(errors,[]);await page.close();
  });
  await t.test('late history keeps the manually selected directory',async()=>{
    const page=await open({path:'/file.furybackup',delay:true,selection:'/selected'});
    await page.locator('.backupLocation button').click();
    await page.evaluate(()=>window.releaseHistory());
    await page.locator('.backupHistory strong').waitFor({state:'attached'});
    assert.equal(await page.locator('#backup-directory').inputValue(),'/selected');
    await page.close();
  });
  await t.test('passphrase byte limit applies to create, verify and restore without truncation',async()=>{
    const page=await open({path:'/data/file.furybackup'});
    const submit=page.locator('.backupActions button'),password=page.locator('#backup-password');
    const limit='界'.repeat(1365)+'a';
    for(const operation of ['create','verify','restore']){
      if(operation==='verify'){
        await page.locator('.backupHistory summary').click();
        await page.locator('.backupHistory button').click();
      }
      if(operation==='restore')await page.getByRole('button',{name:'恢复独立副本',exact:true}).click();
      await password.fill(limit+'b');
      if(operation==='create')await page.locator('#backup-confirm').fill(limit+'b');
      assert.equal(await submit.isEnabled(),false,operation);
      await page.getByRole('alert').filter({hasText:'4096'}).waitFor();
      assert.equal(await password.getAttribute('aria-invalid'),'true');
      await password.fill(limit);
      if(operation==='create')await page.locator('#backup-confirm').fill(limit);
      assert.equal(await submit.isEnabled(),true,operation);
      await password.fill('x'.repeat(4097));
      assert.equal(await password.evaluate(el=>el.value.length),4097);
      assert.equal(await submit.isEnabled(),false);
    }
    assert.equal(await page.evaluate(()=>window.starts.length),0);
    await page.close();
  });
  await t.test('unknown backup stages and errors have readable labels',async()=>{
    for(const state of ['running','failed']){
      const page=await open({state,unknownStatus:true});
      const heading=page.locator('#backup-stage');await heading.waitFor();
      if(state==='running'){
        assert.equal(await heading.innerText(),'正在处理备份任务…');
        assert.equal(await page.getByRole('progressbar').getAttribute('aria-label'),await heading.innerText());
      }else{
        assert.equal(await heading.innerText(),'操作未完成');
        assert.match(await page.locator('.backupStatus .error').innerText(),/磁盘空间/);
      }
      await page.close();
    }
  });
  await t.test('refresh retries terminal status storage without resubmitting or hiding the outcome',async()=>{
    for(const state of ['complete','failed','cancelled']){
      const page=await open({state,pendingSave:true,historyFailure:state==='complete'});
      const refresh=page.getByRole('button',{name:'刷新状态'});
      await page.getByRole('alert').filter({hasText:'重启'}).waitFor();
      const status=page.locator('.backupStatus'),before=await status.innerText();
      assert.match(before,{complete:/fixture\.furybackup/,failed:/口令/,cancelled:/已取消/}[state]);
      if(state==='complete')await page.getByRole('alert').filter({hasText:'读取最近的备份'}).waitFor();
      await refresh.press('Enter');await page.waitForFunction(()=>window.reads===2&&window.historyReads===2);
      assert.match(await page.getByRole('alert').innerText(),/重启/);
      assert.doesNotMatch(await page.getByRole('alert').innerText(),/读取最近的备份/);
      await refresh.press('Enter');await page.getByRole('alert').waitFor({state:'detached'});
      assert.equal(await status.innerText(),before);
      assert.deepEqual(await page.evaluate(()=>[window.reads,window.starts.length]),[3,0]);
      await page.close();
    }
  });
  await t.test('published archives remain visible when history cannot be written or read',async()=>{
    const page=await open({state:'complete',historyFailure:true});
    await page.getByRole('heading',{name:'备份已创建并完成校验'}).waitFor();
    const status=page.locator('.backupStatus');
    assert.match(await status.innerText(),/未能保存到最近的备份/);
    assert.equal(await status.locator('.backupPath').innerText(),'fixture.furybackup');
    await page.locator('.backupHistory summary').click();
    const alert=page.getByRole('alert');await alert.waitFor();
    assert.match(await alert.innerText(),/读取最近的备份/);
    assert.doesNotMatch(await page.locator('.backupHistory').innerText(),/还没有|暂无|0/);
    await page.getByRole('button',{name:'刷新状态'}).press('Enter');
    await alert.waitFor({state:'detached'});
    await page.locator('.backupHistory').getByText('暂无备份记录。').waitFor();
    assert.match(await status.innerText(),/未能保存到最近的备份/);
    assert.deepEqual(await page.evaluate(()=>[window.historyReads,window.starts.length]),[2,0]);
    await page.close();
  });
  await t.test('refresh sees a backup published while the status request was in flight',async()=>{
    const page=await open({state:'running',finishOnRefresh:true});
    await page.getByRole('button',{name:'刷新状态'}).click();
    await page.getByRole('heading',{name:'备份已创建并完成校验'}).waitFor();
    await page.locator('.backupHistory summary').click();
    assert.deepEqual(await page.locator('.backupHistory strong').allTextContents(),['fixture.furybackup']);
    assert.deepEqual(await page.evaluate(()=>[window.reads,window.historyReads,window.starts.length]),[3,2,0]);
    await page.close();
  });
  await t.test('refresh resumes progress for the same running or cancelling job',async()=>{
    for(const [state,historyFailure] of [['running',false],['cancelling',false],['cancelling','error'],['cancelling','delayed']]){
      const title=state==='running'?'备份已创建并完成校验':'已取消，现有数据未改动';
      const page=await open({state,historyFailure});
      const refresh=page.getByRole('button',{name:'刷新状态'});
      for(const n of historyFailure?[]:[2,4]){
        await refresh.waitFor().catch(async()=>assert.fail(`${state} expected error at read ${n}, actual reads ${await page.evaluate(()=>window.reads)}`));
        assert.equal(await page.evaluate(()=>window.reads),n);
        await refresh.click();
        await refresh.waitFor({state:'detached'});
      }
      await page.getByRole('heading',{name:title}).waitFor();
      assert.equal(await page.getByRole('progressbar').count(),0);
      assert.equal(await page.evaluate(()=>window.reads),historyFailure?2:6);
      if(historyFailure==='delayed'){
        await page.evaluate(()=>window.failHistory());
        await refresh.waitFor();
      }
      if(state==='running'){
        await page.evaluate(()=>window.failHistory());
        await refresh.waitFor();
        await page.locator('.backupHistory summary').click();
        assert.deepEqual(await page.locator('.backupHistory strong').allTextContents(),['prior.furybackup']);
        assert.equal(await page.locator('.backupHistory summary span').count(),0);
        await refresh.click();
        await page.locator('.backupHistory strong',{hasText:'fixture.furybackup'}).waitFor();
        assert.equal(await page.evaluate(()=>window.historyReads),5);
        await page.getByRole('heading',{name:title}).waitFor();
      } else assert.equal(await page.evaluate(()=>window.historyReads),historyFailure?1:3);
      await page.close();
    }
  });
});
