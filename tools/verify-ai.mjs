// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {readFileSync} from 'node:fs';
import {randomInt} from 'node:crypto';

const [endpoint,mode,,baseUrl,theme='dark']=process.argv.slice(2);
if(mode==='webkit-layout'){
  const {createRequire}=await import('node:module');
  const WebSocket=globalThis.WebSocket??createRequire(import.meta.url)('undici').WebSocket;
  const html=await(await fetch(endpoint)).text(),path=html.match(/\/socket\/\d+\/\d+\/WebPage/)?.[0];
  assert.ok(path,'Owned WebKit page is advertised');
  const socket=new WebSocket(new URL(path,endpoint.replace(/^http/,'ws'))),pending=new Map();let sequence=0,target;
  const call=(method,params={})=>new Promise((resolve,reject)=>{const id=++sequence;pending.set(id,{resolve,reject});socket.send(JSON.stringify({id:++sequence,method:'Target.sendMessageToTarget',params:{targetId:target,message:JSON.stringify({id,method,params})}}));});
  const timeout=setTimeout(()=>{console.error('WebKit layout inspection timed out');process.exit(1);},15000);
  try{
    const result=await new Promise((resolve,reject)=>{
      socket.onerror=()=>reject(Error('Owned WebKit layout inspection failed'));
      socket.onmessage=async event=>{try{
        const outer=JSON.parse(event.data);
        if(outer.method==='Target.targetCreated'&&!target){
          target=outer.params.targetInfo.targetId;await call('Inspector.enable');await call('Page.enable');await call('Inspector.initialized');
          resolve(await call('Runtime.evaluate',{returnByValue:true,expression:`JSON.stringify({viewport:innerWidth,root:document.documentElement.scrollWidth,scrollers:[...document.querySelectorAll('.modelWorkspace,.modelWorkspace *')].filter(el=>el.clientWidth>0&&el.scrollWidth>el.clientWidth+1).map(el=>({tag:el.tagName,cls:el.className,width:el.clientWidth,scroll:el.scrollWidth,right:el.getBoundingClientRect().right,overflow:getComputedStyle(el).overflowX}))})`}));
        }
        const message=outer.method==='Target.dispatchMessageFromTarget'?JSON.parse(outer.params.message):outer,request=pending.get(message.id);
        if(request){pending.delete(message.id);message.error?request.reject(Error(message.error.message)):request.resolve(message.result);}
      }catch(error){reject(error);}};
    });
    const metrics=JSON.parse(result.result.value);console.log('AI_LINUX_WEBKIT_LAYOUT:',JSON.stringify(metrics));
    assert.ok(metrics.root<=metrics.viewport+1,'No root horizontal overflow');
    assert.ok(!metrics.scrollers.some(el=>el.cls==='modelWorkspace settings'&&el.scroll>el.width+1),'Model workspace has no horizontal overflow');
  }finally{clearTimeout(timeout);socket.close();}
  process.exit(0);
}
console.log(`AI_WINDOWS_NATIVE_START: ${mode}/${theme}`);
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const browser=await chromium.connectOverCDP(endpoint);
try {
  const page=browser.contexts()[0].pages()[0];page.setDefaultTimeout(15000);
  const errors=[],failed=[];page.on('pageerror',error=>errors.push(error.message));page.on('requestfailed',request=>failed.push(request.url()));
  const button=name=>page.getByRole('button',{name,exact:true});
  const invoke=(command,params={})=>page.evaluate(({command,params})=>window.__TAURI_INTERNALS__.invoke(command,params),{command,params});
  await page.waitForFunction(()=>window.__TAURI_INTERNALS__);
  await button('Settings').or(button('设置')).click();
  await page.getByRole('combobox',{name:/^(Language|语言)$/}).selectOption('en');
  await button(theme==='dark'?'Dark':'Light').click();await button('Done').click();
  await button('AI assistants').click();await button('Model workspace').click();
  const area=page.locator('.modelWorkspace'),task=area.getByRole('region',{name:'Task result',exact:true});
  const cancel=async()=>{await page.getByRole('dialog').getByRole('button',{name:'Cancel',exact:true}).click();};
  const approve=async name=>{const dialog=page.getByRole('dialog');await dialog.getByRole('button',{name,exact:true}).focus();await page.keyboard.press('Enter');};
  if(mode==='live'){
    const spec=JSON.parse(readFileSync(0,'utf8'));
    await button('Add connection').click();await area.getByLabel('Connection name',{exact:true}).fill('Selected live acceptance');
    await area.getByLabel('Base URL',{exact:true}).fill(baseUrl);await area.getByLabel('Model name',{exact:true}).fill(spec.model);
    await area.getByLabel('API key',{exact:true}).fill(spec.key);await button('Save connection').click();await approve('Save connection');spec.key='';
    await area.getByText('Connection saved',{exact:true}).waitFor();
    const final=async(previous=null)=>{
      const deadline=Date.now()+125000;let turn;
      while(Date.now()<deadline){
        const ref=await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.ai.latest')||'null'));
        if(ref&&ref.request_id!==previous){try{turn=await invoke('assistants_model',{method:'turn.status',request:{request_id:ref.request_id}});}catch{}if(turn&&['completed','failed','cancelled','unknown','awaiting_confirmation'].includes(turn.state))break;}
        await new Promise(resolve=>setTimeout(resolve,250));
      }
      assert.ok(turn&&['completed','failed','cancelled','unknown','awaiting_confirmation'].includes(turn.state),'Bounded real model completion');
      console.log('AI_LIVE_RECEIPT:',JSON.stringify({request_id:turn.request_id,model:turn.model,state:turn.state,code:turn.code,steps:turn.steps,tools:turn.tools.map(t=>({name:t.name,state:t.state}))}));return turn;
    };
    const send=async text=>{const previous=await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.ai.latest')||'null')?.request_id);await area.getByLabel('Message',{exact:true}).fill(text);await button('Review and send').click();await approve('Review and send');return final(previous);};
    await button('Test model').click();await approve('Test model');assert.equal((await final()).state,'completed','Actual selected model connection test');
    const a=randomInt(1000,9999),b=randomInt(1000,9999),marker='NATIVE_'+randomInt(100000,999999);
    const result=await send(`Calculate ${a}+${b}. Reply exactly with ${marker}:${a+b}, without any other text.`);
    assert.equal(result.state,'completed');assert.ok(result.text.includes(`${marker}:${a+b}`),'Real model produces the requested arithmetic result and nonce');
    console.log('AI_LIVE_INFERENCE: PASS actual selected model SSE arithmetic/nonce response, ordinary native review and send');
    await area.getByRole('checkbox',{name:'fury_create_profiles',exact:true}).check();
    let turn=await send('Call fury_create_profiles exactly once with name "Live AI acceptance fixture" and count 1. This is an isolated local test. After its result reply DONE. Do not call any other tool.');
    assert.equal(turn.state,'awaiting_confirmation','Real model offers the selected environment creation tool');
    assert.equal(turn.pending.name,'fury_create_profiles');assert.equal(turn.pending.arguments.name,'Live AI acceptance fixture');
    assert.equal((await invoke('profiles')).length,0);await button('Review tool call').click();await cancel();assert.equal((await invoke('profiles')).length,0);
    await button('Review tool call').click();await approve('Execute confirmed tool');await button('Review tool call').waitFor({state:'detached'});turn=await final();assert.equal(turn.state,'completed');
    assert.deepEqual(turn.tools.map(tool=>({name:tool.name,state:tool.state})),[{name:'fury_create_profiles',state:'completed'}]);
    assert.equal((await invoke('profiles')).length,1);assert.equal((await invoke('profiles'))[0].name,'Live AI acceptance fixture');
    console.log('AI_LIVE_CONFIRMED_MCP: PASS actual inference chose allowed tool, cancel made zero writes, confirm created exactly one actual local environment, result returned to model');
    await button('Remove connection').click();await approve('Remove connection');await area.getByText('Add your model connection to start.',{exact:true}).waitFor();
    assert.deepEqual((await invoke('assistants_model',{method:'connections.list',request:{}})).connections,[]);
  } else if(mode==='flow'){
    await area.getByText('Add your model connection to start.',{exact:true}).waitFor();
    assert.ok(await button('Review and send').isDisabled());
    await button('Add connection').click();
    await area.getByLabel('Connection name',{exact:true}).fill('Native model '+ 'long-name-'.repeat(10));
    await area.getByLabel('Base URL',{exact:true}).fill(baseUrl);
    await area.getByLabel('Model name',{exact:true}).fill('plain');
    await area.getByLabel('API key',{exact:true}).fill('AI_NATIVE_PRIVATE_KEY_987654');
    await button('Save connection').click();await area.getByText('Connection saved',{exact:true}).waitFor();
    assert.equal(await area.getByLabel('API key',{exact:true}).count(),0,'Key editor is discarded after save');
    let connections=(await invoke('assistants_model',{method:'connections.list',request:{}})).connections;
    assert.equal(connections.length,1);assert.equal(connections[0].has_key,true);assert.equal(connections[0].key,undefined);
    await button('Test model').click();await cancel();assert.equal(await task.getByRole('status').count(),0,'Cancelled test sends nothing');
    await button('Test model').click();await approve('Test model');await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();
    const text='Read the fixture and preserve <script>globalThis.MODEL_INJECTION=true</script> as text.';
    await area.getByLabel('Message',{exact:true}).fill(text);
    await button('Review and send').click();const preview=page.getByRole('dialog');assert.ok((await preview.innerText()).includes(text));assert.ok((await preview.innerText()).includes(baseUrl));
    await cancel();assert.equal(await area.getByLabel('Message',{exact:true}).inputValue(),text);
    await area.getByLabel('Message',{exact:true}).focus();await page.keyboard.press('Control+Enter');await approve('Review and send');
    await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();await task.getByText('Model fixture complete',{exact:true}).waitFor();
    assert.equal(await page.evaluate(()=>globalThis.MODEL_INJECTION),undefined);
    await button('Edit connection').click();await area.getByLabel('Model name',{exact:true}).fill('tool');await button('Save connection').click();
    await area.getByRole('checkbox',{name:'fury_create_profiles',exact:true}).check();
    await area.getByLabel('Message',{exact:true}).fill('Create the explicitly confirmed local fixture.');
    await button('Review and send').click();await approve('Review and send');
    await button('Review tool call').waitFor();
    assert.equal((await invoke('profiles')).length,0,'No profile before confirmation');
    await button('Review tool call').click();await cancel();assert.equal((await invoke('profiles')).length,0,'Cancelled tool makes no write');
    await button('Review tool call').click();await approve('Execute confirmed tool');
    await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();
    const profiles=await invoke('profiles');assert.equal(profiles.length,1);assert.equal(profiles[0].name,'AI confirmed fixture');
    const reference=await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.ai.latest')));
    assert.deepEqual(Object.keys(reference).sort(),['connection_id','request_id']);
    const state=await invoke('assistants_model',{method:'turn.status',request:{request_id:reference.request_id}});
    assert.equal(state.tools.length,1);assert.equal(state.tools[0].state,'completed');
    assert.equal(await page.evaluate(()=>Object.values(localStorage).some(value=>value.includes('PRIVATE_KEY')||value.includes('explicitly confirmed'))),false);
    console.log('AI_WINDOWS_NATIVE_FLOW: PASS saved/tested model through ordinary controls; full send preview/cancel; keyboard send; per-tool confirm/cancel; one native profile independently read back; no key/prompt in localStorage');
  } else if(mode==='failures'){
    const edit=async model=>{await button('Edit connection').click();await area.getByLabel('Model name',{exact:true}).fill(model);await button('Save connection').click();};
    const send=async text=>{await area.getByLabel('Message',{exact:true}).fill(text);await button('Review and send').click();await approve('Review and send');};
    await edit('slow');await send('Stop this local delayed request.');await button('Stop task').waitFor();await button('Stop task').click();
    await task.getByRole('status').filter({hasText:/^Cancelled$/}).waitFor();
    await edit('tool');await area.getByRole('checkbox',{name:'fury_create_profiles',exact:true}).check();await send('Revoke this pending tool by editing its connection.');
    await button('Review tool call').waitFor();await edit('plain');await task.getByRole('status').filter({hasText:/^Cancelled$/}).waitFor();
    assert.equal((await invoke('profiles')).length,1,'Configuration changes revoke the pending tool');
    const long='Full review text '.repeat(900)+' REVIEW_END';
    await area.getByLabel('Message',{exact:true}).fill(long);await button('Review and send').click();
    const preview=page.getByRole('dialog');assert.ok((await preview.innerText()).includes(long));
    const rect=await preview.boundingBox();const viewport=page.viewportSize()||await page.evaluate(()=>({height:innerHeight}));assert.ok(rect.y>=0&&rect.y+rect.height<=viewport.height+1,'Long review is contained in the window');
    await page.screenshot({path:resolve('dist-win/ai-workspace-windows-review-light.png')});
    await cancel();assert.equal(await area.getByLabel('Message',{exact:true}).inputValue(),long);
    await edit('rate');await send('Inspect this local rate-limit response.');await task.getByRole('status').filter({hasText:/^Failed$/}).waitFor();
    await task.getByText('The model service rate limited this request.',{exact:true}).waitFor();
    await edit('drop');await send('Inspect a partial disconnected response.');await task.getByRole('status').filter({hasText:/^Result unknown$/}).waitFor();
    await button('New task').click();await cancel();await task.getByRole('status').filter({hasText:/^Result unknown$/}).waitFor();
    await button('New task').click();await approve('New task');
    await edit('plain');await send('Final receipt before the native desktop and Agent restart.');await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();
    assert.equal((await invoke('profiles')).length,1);
    console.log('AI_WINDOWS_NATIVE_FAILURES: PASS stop; connection edit revokes pending tool; long full preview/cancel; 429; disconnected unknown; new-task confirmation; no repeated profile');
  } else if(mode==='reopen'){
    await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();
    assert.equal((await invoke('profiles')).length,1);await button('Check this receipt').click();
    await task.getByText('The receipt is retained; full conversation text is no longer in memory.',{exact:true}).waitFor();
    await area.getByLabel('Message',{exact:true}).fill('PRESERVED_DRAFT');
    await button('External assistants').click();await page.getByRole('heading',{name:'Local MCP connection',exact:true}).waitFor();
    await button('Model workspace').click();await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();
    console.log('AI_WINDOWS_NATIVE_REOPEN: PASS same persisted reference queries original receipt, no model resend or duplicate profile; original MCP screen remains available');
  } else if(mode==='remove'){
    await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();
    await button('Remove connection').click();await cancel();assert.equal((await invoke('assistants_model',{method:'connections.list',request:{}})).connections.length,1);
    await button('Edit connection').click();await area.getByLabel('Remove the saved key',{exact:true}).check();await button('Save connection').click();
    await button('Save connection').waitFor({state:'detached'});
    assert.equal((await invoke('assistants_model',{method:'connections.list',request:{}})).connections[0].has_key,false);
    await button('Remove connection').click();await approve('Remove connection');await area.getByText('Add your model connection to start.',{exact:true}).waitFor();
    assert.equal((await invoke('profiles')).length,1);
    console.log('AI_WINDOWS_NATIVE_REMOVE: PASS cancel preserves connection; key removed and independently read back; explicit removal retains browser inventory');
  }
  const layout=await page.evaluate(()=>({overflow:document.documentElement.scrollWidth>innerWidth+1,wide:[...document.querySelectorAll('.modelWorkspace input:not([type=checkbox]),.modelComposer,.modelPending')].filter(el=>el.getBoundingClientRect().right>innerWidth+1).length}));
  assert.deepEqual(layout,{overflow:false,wide:0});
  const message=area.getByLabel('Message',{exact:true});if(await message.isEnabled()&&await area.getByLabel('Choose a connection',{exact:true}).count()){await message.fill('Keyboard focus fixture draft.');await message.focus();await page.keyboard.press('Tab');await button('Review and send').evaluate(el=>{if(document.activeElement!==el)throw new Error('Tab reaches the enabled send review action');});}
  await area.getByRole('heading',{name:'Model connections',exact:true}).scrollIntoViewIfNeeded();
  await page.screenshot({path:resolve(`dist-win/ai-workspace-windows-${mode}-${theme}.png`)});
  if(mode==='flow'||mode==='layout'){await area.locator('.modelComposer').scrollIntoViewIfNeeded();await page.screenshot({path:resolve(`dist-win/ai-workspace-windows-${mode}-${theme}-composer.png`)});}
  assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
  console.log(`AI_WINDOWS_NATIVE_LAYOUT: PASS ${mode}/${theme}; keyboard, no overflow, no page/network errors`);
}finally{await browser.close();}
