// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {readFileSync} from 'node:fs';
import {randomInt} from 'node:crypto';
import {evaluateWebKit} from './webkit-native.mjs';

function workflowBounds(el) {
  if (!el) return null;
  const r=el.getBoundingClientRect(),columns=el.querySelector('.wfEditorColumns'),canvas=columns.getBoundingClientRect();
  return {x:r.x,y:r.y,right:r.right,bottom:r.bottom,width:innerWidth,height:innerHeight,canvasHeight:canvas.height,columns:getComputedStyle(columns).display,
    cssWidth:getComputedStyle(el).width,clientWidth:el.clientWidth,zoom:getComputedStyle(document.documentElement).zoom,container:getComputedStyle(el).containerType};
}

function exposedControl(el) {
  if (!el) return null;
  const r=el.getBoundingClientRect();let left=Math.max(0,r.left),top=Math.max(0,r.top),right=Math.min(innerWidth,r.right),bottom=Math.min(innerHeight,r.bottom);
  for(let parent=el.parentElement;parent;parent=parent.parentElement){const style=getComputedStyle(parent),rect=parent.getBoundingClientRect();
    if(/auto|scroll|hidden|clip/.test(style.overflowX)){left=Math.max(left,rect.left);right=Math.min(right,rect.right);}
    if(/auto|scroll|hidden|clip/.test(style.overflowY)){top=Math.max(top,rect.top);bottom=Math.min(bottom,rect.bottom);}
    if(style.position==='fixed')break;
  }
  const target=document.elementFromPoint((left+right)/2,(top+bottom)/2);
  return {focused:document.activeElement===el,hit:!!target&&(el===target||el.contains(target)),region:el.matches('textarea,pre'),visibleWidth:right-left,visibleHeight:bottom-top,controlWidth:r.width,controlHeight:r.height};
}

function stepLabelBounds(el) {
  return el && {width:el.clientWidth,scroll:el.scrollWidth,right:el.getBoundingClientRect().right,actions:el.closest('.wfStepHead').querySelector('.wfStepActions').getBoundingClientRect().left};
}

function workflowEditorSnapshot(bounds,exposure,stepBounds) {
  const editor=document.querySelector('.wfEditor'),ask=document.querySelector('.askScrim [role=dialog]');
  const buttons=[...editor?.querySelectorAll('button')??[]],button=name=>buttons.find(el=>el.textContent.trim()===name);
  const controls={name:editor?.querySelector('.wfEditorMeta input'),notes:editor?.querySelector('.wfEditorMeta label:last-child input'),
    source:editor?.querySelector('.wfScriptSource'),step:editor?.querySelector('.wfStepSelect'),remove:editor?.querySelector('.wfStepActions button:last-child'),
    prepare:button('Prepare script message'),send:button('Review and send'),diff:editor?.querySelector('pre[aria-label="Script changes"]'),
    apply:button('Keep version and apply draft'),close:editor?.querySelector('.wfEditorFoot button'),
    cancel:[...ask?.querySelectorAll('button')??[]].find(el=>el.textContent.trim()==='Cancel')};
  return {bounds:bounds(editor),controls:Object.fromEntries(Object.entries(controls).map(([key,el])=>[key,exposure(el)])),
    step:stepBounds(editor?.querySelector('.wfStep strong')),source:controls.source?.value??null,confirmation:ask?.innerText??null,
    choice:editor?.querySelector('.modelWorkspace select')?.value??null,reference:JSON.parse(localStorage.getItem('fury.ai.latest')||'null'),
    activeText:document.activeElement?.textContent?.trim(),scripts:[...document.querySelectorAll('script[type=module]')].map(el=>el.getAttribute('src')),
    errors:window.__editorErrors??[]};
}

const [endpoint,mode,,baseUrl,theme='dark']=process.argv.slice(2);
if(mode==='webkit-editor'){
  const request=JSON.parse(readFileSync(0,'utf8'));
  const operations={
    install:`(() => {window.__editorErrors=[];addEventListener('error',e=>window.__editorErrors.push(e.message));addEventListener('unhandledrejection',e=>window.__editorErrors.push(String(e.reason)));return true;})()`,
    snapshot:`(${workflowEditorSnapshot})(${workflowBounds},${exposedControl},${stepLabelBounds})`,
    zoom:`(() => {document.documentElement.style.zoom=${JSON.stringify(String(request.zoom??''))};return true;})()`,
  };
  assert.ok(Object.hasOwn(operations,request.operation),'Known editor inspection operation');
  if(request.operation==='zoom')assert.ok(['',1,1.5,2].includes(request.zoom),'Only the agreed editor zoom matrix');
  const result=await evaluateWebKit(endpoint,operations[request.operation]);
  if(request.operation==='snapshot'){
    const index=process.env.FURY_WORKSPACE_INDEX||new URL('../desktop/dist/index.html',import.meta.url);
    const entry=readFileSync(index,'utf8').match(/src="\/assets\/([^"/]+\.js)"/)?.[1];
    assert.ok(entry,'Expected embedded Vite entry exists');
    assert.deepEqual(result.scripts,['/assets/'+entry],'Inspect the actual matching GTK editor');
    assert.deepEqual(result.errors,[],'No editor page errors or unhandled rejections');
  }
  console.log(JSON.stringify(result));process.exit(0);
}
if(mode==='webkit-layout'){
  const metrics=await evaluateWebKit(endpoint,`({
    viewport:innerWidth,root:document.documentElement.scrollWidth,
    selects:[...document.querySelectorAll('.modelWorkspace select')].map(el=>({width:el.getBoundingClientRect().width,parent:el.parentElement.clientWidth,overflow:getComputedStyle(el).overflowX})),
    scrollers:[...document.querySelectorAll('.modelWorkspace,.modelWorkspace *')].filter(el=>el.clientWidth>0&&el.scrollWidth>el.clientWidth+1).map(el=>({tag:el.tagName,cls:el.className,width:el.clientWidth,scroll:el.scrollWidth,right:el.getBoundingClientRect().right,overflow:getComputedStyle(el).overflowX}))
  })`);
  console.log('AI_LINUX_WEBKIT_LAYOUT:',JSON.stringify(metrics));
  assert.ok(metrics.root<=metrics.viewport+1,'No root horizontal overflow');
  assert.ok(metrics.selects.every(el=>el.width<=el.parent+1),'Long connection selectors stay within their parent');
  assert.ok(!metrics.scrollers.some(el=>el.cls==='modelWorkspace settings'&&el.scroll>el.width+1),'Model workspace has no horizontal overflow');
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
  const confirmation=()=>page.locator('.askScrim').getByRole('dialog');
  const cancel=async()=>{await confirmation().getByRole('button',{name:'Cancel',exact:true}).click();};
  const approve=async name=>{const dialog=confirmation();await dialog.getByRole('button',{name,exact:true}).focus();await page.keyboard.press('Enter');};
  if(mode==='editor-zoom'){
    const width=await page.evaluate(()=>innerWidth),original='export async function main(ctx) { return {result:1}; }\n';
    const workflows=(action,params={})=>invoke('workflows',{action,params});
    const editor=page.getByRole('dialog',{name:'Edit workflow',exact:true});
    const graph=script=>({inputs:[],outputs:[],steps:script?[]:[{id:crypto.randomUUID(),kind:'wait',label:'Retained graph step '+'long-name-'.repeat(8),milliseconds:50}],...(script?{script:{language:'javascript',source:original,entrypoint:'main',timeout_ms:30000,use_credentials:false}}:{})});
    const documents=[];
    for(const script of [false,true]){
      const saved=await workflows('save',{id:'',revision:0,name:script?'Zoom script fixture':'Zoom graph fixture',notes:'',graph:graph(script)});
      documents.push(saved.items.find(item=>item.id===saved.id));
    }
    await button('Add connection').click();await area.getByLabel('Connection name',{exact:true}).fill('Zoom connection '+ 'long-name-'.repeat(10));
    await area.getByLabel('Base URL',{exact:true}).fill(baseUrl);await area.getByLabel('Model name',{exact:true}).fill('repair');await button('Save connection').click();
    await area.getByText('Connection saved',{exact:true}).waitFor();
    const connectionId=await area.getByRole('combobox').inputValue(),retainedReference=await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.ai.latest')||'null'));
    assert.ok(connectionId,'The new connection is selected');
    if(retainedReference)assert.notEqual(connectionId,retainedReference.connection_id,'The old receipt refers to the removed connection');
    const hit=async(locator,name)=>{
      await locator.scrollIntoViewIfNeeded();
      const result=await locator.evaluate(exposedControl);
      const width=result.region?Math.min(result.controlWidth,120):result.controlWidth,height=result.region?Math.min(result.controlHeight,48):result.controlHeight;
      assert.ok(result.hit&&result.visibleWidth>=width-2&&result.visibleHeight>=height-2,`${name} is reachable: ${JSON.stringify(result)}`);return result;
    };
    const tabTo=async(locator,name)=>{
      for(let i=0;i<100;i++){
        if(await locator.evaluate(el=>document.activeElement===el)){await hit(locator,name);return;}
        await page.keyboard.press('Tab');
      }
      assert.fail('Keyboard reaches '+name);
    };
    try{
      await button('Tasks').click();await button('Workflows').click();
      for(const doc of documents){
        await button(doc.name).click();
        const script=!!doc.draft.script,source=editor.getByRole('textbox',{name:'Script source',exact:true});
        if(script){
          await editor.locator('.wfModelPanel > summary').click();
          await page.waitForFunction(id=>document.querySelector('.wfEditor .modelWorkspace select')?.value===id,connectionId);
          assert.equal((await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.ai.latest')||'null')))?.request_id,retainedReference?.request_id,'Remounting preserves the receipt without resending');
          console.log('AI_WINDOWS_MODEL_SELECTION: PASS current connection restored after remount; previous receipt retained without resending');
          await area.getByRole('button',{name:'Prepare script message',exact:true}).click();
          await area.getByRole('button',{name:'Review and send',exact:true}).click();await approve('Review and send');
          await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();await area.getByRole('button',{name:'Preview script changes',exact:true}).click();
        }
        for(const zoom of [1,1.5,2]){
          await page.evaluate(value=>document.documentElement.style.zoom=String(value),zoom);
          const bounds=await editor.evaluate(workflowBounds);
          console.log('AI_EDITOR_ZOOM_BOUNDS:',JSON.stringify({theme,width,script,zoom,...bounds}));
          assert.ok(bounds.x>=-1&&bounds.y>=-1&&bounds.right<=bounds.width+1&&bounds.bottom<=bounds.height+1,'Workflow editor stays inside the window');
          assert.ok(bounds.canvasHeight>=80,'The workflow canvas remains available');
          if((bounds.right-bounds.x)/zoom<=980)assert.equal(bounds.columns,'block','Narrow editor uses one column at its actual CSS width');
          const name=editor.getByRole('textbox',{name:'Workflow name',exact:true});await name.focus();await hit(name,'Workflow name');
          await tabTo(editor.getByRole('textbox',{name:'Description',exact:true}),'Description');
          if(script){
            await tabTo(source,'Script source');assert.equal(await source.inputValue(),original);
            await tabTo(area.getByRole('button',{name:'Prepare script message',exact:true}),'Prepare script message');await page.keyboard.press('Enter');
            await tabTo(area.getByRole('button',{name:'Review and send',exact:true}),'Review and send');await page.keyboard.press('Enter');
            assert.ok((await confirmation().innerText()).includes(original.trim()));await hit(confirmation().getByRole('button',{name:'Cancel',exact:true}),'Cancel send');await page.keyboard.press('Escape');
            assert.equal(await confirmation().count(),0);assert.ok(await editor.isVisible());
            const previous=await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.ai.latest')||'null')?.request_id);
            await area.getByRole('button',{name:'Review and send',exact:true}).click();await approve('Review and send');
            await page.waitForFunction(previous=>JSON.parse(localStorage.getItem('fury.ai.latest')||'null')?.request_id!==previous,previous);await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();
            await area.getByRole('button',{name:'Preview script changes',exact:true}).click();
            const diff=area.getByLabel('Script changes',{exact:true});await hit(diff,'Script diff');
            await page.screenshot({path:resolve(`dist-win/ai-workspace-windows-editor-zoom-${theme}-${width}-${zoom}-diff.png`)});
            const apply=area.getByRole('button',{name:'Keep version and apply draft',exact:true});await tabTo(apply,'Apply repair');await page.keyboard.press('Enter');
            await hit(confirmation().getByRole('button',{name:'Cancel',exact:true}),'Cancel apply');await page.keyboard.press('Escape');
            assert.equal(await source.inputValue(),original);assert.ok(await apply.evaluate(el=>document.activeElement===el),'Cancelling restores focus to Apply');
            const retained=(await workflows('list')).items.find(item=>item.id===doc.id);assert.equal(retained.versions.length,0);assert.equal(retained.draft.script.source,original);
          }else{
            const step=editor.locator('.wfStep').first();
            await tabTo(step.locator('.wfStepSelect'),'Workflow step');
            const label=await step.locator('strong').evaluate(stepLabelBounds);
            assert.ok(label.scroll<=label.width+1&&label.right<=label.actions+1,`Step label stays clear of actions: ${JSON.stringify(label)}`);
            await tabTo(step.getByRole('button',{name:'Remove step',exact:true}),'Remove step');
            await page.screenshot({path:resolve(`dist-win/ai-workspace-windows-editor-zoom-${theme}-${width}-${zoom}-graph.png`)});
            await tabTo(editor.getByRole('button',{name:'Close',exact:true}),'Close graph editor');
          }
          console.log(`AI_WINDOWS_EDITOR_ZOOM: PASS ${theme}/${width}/${zoom*100}%/${script?'script':'graph'} keyboard, ordinary confirmation cancel, no source/version writes`);
        }
        await editor.locator('.wfEditorFoot').getByRole('button',{name:'Close',exact:true}).focus();await page.keyboard.press('Escape');await editor.waitFor({state:'detached'});
        assert.ok(await button(doc.name).evaluate(el=>document.activeElement===el),'Closing restores focus to workflow opener');
        await page.evaluate(()=>document.documentElement.style.zoom='');
        await workflows('delete',{id:doc.id,revision:doc.revision});
      }
      await button('AI assistants').click();await button('Model workspace').click();await button('Remove connection').click();await approve('Remove connection');await area.getByText('Add your model connection to start.',{exact:true}).waitFor();
      assert.equal((await invoke('profiles')).length,0);assert.equal((await invoke('farm_list')).farms.length,0);
      assert.deepEqual(await workflows('list'),{items:[],recoveries:[]});
    }catch(error){await page.screenshot({path:resolve(`dist-win/ai-workspace-windows-editor-zoom-${theme}-${width}-failure.png`)});throw error;}
    finally{await page.evaluate(()=>document.documentElement.style.zoom='');}
  } else if(mode==='live'){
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
  } else if(mode==='script'){
    const original='export async function main(ctx) { return {result:1}; }\n',replacement=original.replace('result:1','result:2');
    const graph=source=>({inputs:[],outputs:[],steps:[],script:{language:'javascript',source,entrypoint:'main',timeout_ms:30000,use_credentials:false}});
    const workflows=(action,params={})=>invoke('workflows',{action,params});
    const saved=await workflows('save',{id:'',revision:0,name:'AI repair fixture',notes:'',graph:graph(original)});
    const limited=await workflows('save',{id:'',revision:0,name:'AI repair version limit',notes:'',graph:graph(original)});let doc=limited.items.find(item=>item.id===limited.id);
    for(let i=0;i<20;i++){
      let result=await workflows('save',{id:doc.id,revision:doc.revision,name:doc.name,notes:'',graph:graph(original+`// retained version ${i}\n`)});doc=result.items.find(item=>item.id===doc.id);
      result=await workflows('publish',{id:doc.id,revision:doc.revision});doc=result.items.find(item=>item.id===doc.id);
    }
    await workflows('save',{id:doc.id,revision:doc.revision,name:doc.name,notes:'',graph:graph(original)});
    await button('Tasks').click();await button('Workflows').click();
    const editor=page.getByRole('dialog',{name:'Edit workflow',exact:true}),source=editor.getByRole('textbox',{name:'Script source',exact:true});
    const open=async name=>{await button(name).click();await editor.locator('.wfModelPanel > summary').click();await area.getByRole('heading',{name:'Model connections',exact:true}).waitFor();};
    const edit=async model=>{await area.getByRole('button',{name:'Edit connection',exact:true}).click();await area.getByLabel('Model name',{exact:true}).fill(model);await area.getByRole('button',{name:'Save connection',exact:true}).click();await area.getByLabel('Model name',{exact:true}).waitFor({state:'detached'});};
    const send=async()=>{
      await area.getByRole('button',{name:'Prepare script message',exact:true}).click();
      const previous=await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.ai.latest')||'null')?.request_id);
      await area.getByRole('button',{name:'Review and send',exact:true}).click();
      assert.ok((await confirmation().innerText()).includes(original.trim()),'Send review contains the full original source');
      await approve('Review and send');await page.waitForFunction(previous=>JSON.parse(localStorage.getItem('fury.ai.latest')||'null')?.request_id!==previous,previous);
      await task.getByRole('status').filter({hasText:/^Completed$/}).waitFor();
    };
    const preview=()=>area.getByRole('button',{name:'Preview script changes',exact:true}),apply=()=>area.getByRole('button',{name:'Keep version and apply draft',exact:true});
    const read=async id=>(await workflows('list')).items.find(item=>item.id===id);
    await open('AI repair version limit');await edit('repair');await send();await preview().click();await apply().click();await approve('Keep version and apply draft');
    await editor.locator('.wfEditorFeedback[role=alert]').waitFor();
    assert.equal((await read(doc.id)).versions.length,20);assert.equal((await read(doc.id)).draft.script.source,original);
    assert.equal(await source.inputValue(),original);assert.ok(await area.getByLabel('Script changes',{exact:true}).isVisible(),'Failed retention keeps the candidate diff');
    assert.match(await editor.locator('.wfEditorFeedback').innerText(),/20|version/i,'Actual retained-version limit is reported');
    await editor.locator('.wfEditorFoot').getByRole('button',{name:'Close',exact:true}).click();await editor.waitFor({state:'detached'});
    console.log('AI_WINDOWS_SCRIPT_FAILURE: PASS actual 20-version limit prevents replacement; original and reviewed candidate retained');
    await open('AI repair fixture');await source.fill('// '+'界'.repeat(12000));await area.getByRole('button',{name:'Prepare script message',exact:true}).click();
    await area.getByRole('alert').filter({hasText:/message limit/}).waitFor();assert.equal((await read(saved.id)).draft.script.source,original);
    await source.fill(original);await edit('repair_bad');await area.getByRole('button',{name:'Prepare script message',exact:true}).click();
    const prepared=await area.getByLabel('Message',{exact:true}).inputValue();assert.ok(prepared.includes('result:1'));
    await editor.locator('.wfModelPanel > summary').click();await editor.locator('.wfModelPanel > summary').click();assert.equal(await area.getByLabel('Message',{exact:true}).inputValue(),prepared,'Collapsing preserves input');
    await area.getByRole('button',{name:'Review and send',exact:true}).click();assert.ok((await confirmation().innerText()).includes(original.trim()));await cancel();
    assert.equal(await area.getByLabel('Message',{exact:true}).inputValue(),prepared);await send();await preview().click();
    await area.getByRole('alert').filter({hasText:/JSON object/}).waitFor();assert.equal(await source.inputValue(),original);assert.equal((await read(saved.id)).versions.length,0);
    await edit('repair_truncated');await send();assert.ok(await preview().isDisabled(),'Truncated response never enables a script preview');assert.equal(await source.inputValue(),original);
    await edit('repair');await send();await source.fill(original+'// edited while reviewing\n');assert.ok(await preview().isDisabled());
    await area.getByText('The script has changed. Prepare and review a new request before applying a result.',{exact:true}).waitFor();
    await source.fill(original);await send();await preview().click();
    const diff=area.getByLabel('Script changes',{exact:true});assert.ok((await diff.innerText()).includes('-'+original.trim()));assert.ok((await diff.innerText()).includes('+'+replacement.trim()));
    await diff.scrollIntoViewIfNeeded();await page.screenshot({path:resolve('dist-win/ai-workspace-windows-script-diff-light.png')});
    await apply().click();await cancel();assert.equal((await read(saved.id)).versions.length,0);assert.equal(await source.inputValue(),original);
    await apply().click();await approve('Keep version and apply draft');await editor.locator('.wfEditorFeedback[role=status]').filter({hasText:/Original version retained/}).waitFor();
    assert.equal(await source.inputValue(),replacement);const retained=await read(saved.id);assert.equal(retained.versions.length,1);assert.equal(retained.versions[0].graph.script.source,original);assert.equal(retained.draft.script.source,original);
    const recovery=(await workflows('list')).recoveries.find(item=>item.name==='AI repair fixture');assert.ok(recovery);
    const buffer=(await workflows('recovery.read',{id:recovery.id,revision:recovery.revision})).recovery;
    assert.equal(buffer.content.graph.script.source,replacement);assert.equal(buffer.content.reset_trust,true);assert.equal(retained.script_trust,undefined);
    assert.equal((await invoke('profiles')).length,1);assert.equal((await invoke('farm_list')).farms.length,0,'Repair never creates an execution task');
    console.log('AI_WINDOWS_SCRIPT_REPAIR: PASS ordinary prepare/collapse/review/cancel, malformed/oversize/truncated/stale rejection, exact diff, separate apply confirmation, original version and untrusted candidate independently read back');
  } else if(mode==='script-reopen'){
    const original='export async function main(ctx) { return {result:1}; }\n',replacement=original.replace('result:1','result:2');
    const workflows=(action,params={})=>invoke('workflows',{action,params});
    await button('Tasks').click();await button('Workflows').click();
    const row=page.locator('.wfRecoveryList > li').filter({hasText:'AI repair fixture'});await row.getByRole('button',{name:'Review and recover',exact:true}).click();
    const editor=page.getByRole('dialog',{name:'Edit workflow',exact:true}),source=editor.getByRole('textbox',{name:'Script source',exact:true});assert.equal(await source.inputValue(),replacement);
    await editor.locator('.wfModelPanel > summary').click();await area.getByRole('heading',{name:'Model connections',exact:true}).waitFor();
    await area.getByRole('button',{name:'Prepare script message',exact:true}).click();
    await area.locator('.modelComposerActions > button:not(:disabled)').waitFor();
    assert.ok((await area.getByLabel('Message',{exact:true}).inputValue()).includes(replacement.trim()));
    await area.getByLabel('Message',{exact:true}).press('Control+Enter');
    assert.ok((await confirmation().innerText()).includes('result:2'));await cancel();
    await area.getByRole('heading',{name:'Model connections',exact:true}).scrollIntoViewIfNeeded();await page.screenshot({path:resolve('dist-win/ai-workspace-windows-script-recovery-dark.png')});
    await editor.locator('.wfVersionHistory > summary').click();await editor.getByRole('button',{name:'Use as draft',exact:true}).click();await approve('Use as draft');assert.equal(await source.inputValue(),original);
    await editor.locator('.wfEditorFoot').getByRole('button',{name:'Save draft',exact:true}).click();
    await editor.locator('.wfEditorHead [role=status]').filter({hasText:/^Draft saved/}).waitFor();
    await editor.locator('.wfEditorFoot').getByRole('button',{name:'Close',exact:true}).click();await editor.waitFor({state:'detached'});
    const library=await workflows('list'),doc=library.items.find(item=>item.name==='AI repair fixture');assert.equal(doc.draft.script.source,original);assert.equal(doc.versions[0].graph.script.source,original);assert.equal(doc.script_trust,undefined);
    assert.ok(!library.recoveries.some(item=>item.name==='AI repair fixture'),'Saving restored original consumes its recovery');
    assert.equal((await invoke('profiles')).length,1);
    await button('AI assistants').click();await button('Model workspace').click();
    console.log('AI_WINDOWS_SCRIPT_REOPEN: PASS actual native restart recovers the untrusted replacement; ordinary version history restores the original, saved draft independently read back without replay or execution');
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
  const message=area.getByLabel('Message',{exact:true});if(await message.isEnabled()&&await area.getByLabel('Choose a connection',{exact:true}).count()){await message.fill('Keyboard focus fixture draft.');await message.focus();await page.keyboard.press('Tab');await area.getByRole('button',{name:'Review and send',exact:true}).evaluate(el=>{if(document.activeElement!==el)throw new Error('Tab reaches the enabled send review action');});}
  await area.getByRole('heading',{name:'Model connections',exact:true}).scrollIntoViewIfNeeded();
  await page.screenshot({path:resolve(`dist-win/ai-workspace-windows-${mode}-${theme}.png`)});
  if(mode==='flow'||mode==='layout'){await area.locator('.modelComposer').scrollIntoViewIfNeeded();await page.screenshot({path:resolve(`dist-win/ai-workspace-windows-${mode}-${theme}-composer.png`)});}
  assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
  console.log(`AI_WINDOWS_NATIVE_LAYOUT: PASS ${mode}/${theme}; keyboard, no overflow, no page/network errors`);
}finally{await browser.close();}
