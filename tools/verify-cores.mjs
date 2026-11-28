// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {execFile} from 'node:child_process';
import {promisify} from 'node:util';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
if(process.argv[2]==='--engines'){
  for(const [index,endpoint] of process.argv.slice(3).entries()){
    const browser=await chromium.connectOverCDP(endpoint);
    try{
      const version=['157.0.8103.39','158.0.8127.89'][index];
      const session=await browser.newBrowserCDPSession();const actual=await session.send('Browser.getVersion');assert.equal(actual.product,`Chrome/${version}`);
      const page=browser.contexts()[0].pages().find(p=>p.url().includes('/probe/'))??browser.contexts()[0].pages()[0];
      const identity=await page.evaluate(async()=>({ua:navigator.userAgent,hints:await navigator.userAgentData?.getHighEntropyValues(['fullVersionList','uaFullVersion'])}));
      assert.match(identity.ua,new RegExp(`Chrome/${version.split('.')[0]}\\.`));
      assert.equal(identity.hints?.uaFullVersion,version,'Actual UA Client Hints match selected binary');
      assert.ok(identity.hints.fullVersionList.some(b=>b.brand==='Chromium'&&b.version===version));
      await session.detach();console.log(`CORE_REAL_IDENTITY: PASS (${actual.product}; page UA and high-entropy Client Hints match)`);
    }finally{await browser.close();}
  }
}else{
  const browser=await chromium.connectOverCDP(process.argv[2]);const page=browser.contexts()[0].pages()[0];const errors=[];
  page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});
  const button=name=>page.getByRole('button',{name,exact:true});
  const row=()=>page.locator('.coreRow').filter({hasText:'157.0.8103.39'});
  const until=async(check,label,ms=120000)=>{const end=Date.now()+ms;while(Date.now()<end){if(await check())return;await page.waitForTimeout(120);}assert.fail(label);};
  const choose=async path=>{
    const script=`$Path=$env:FURY_TEST_CORE_PATH; $AppId=[int]$env:FURY_TEST_APP_ID
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$end=[DateTime]::UtcNow.AddSeconds(25);$dialog=$null
while([DateTime]::UtcNow -lt $end){
 $children=@(Get-CimInstance Win32_Process | Where-Object {$_.ParentProcessId -eq $AppId -and $_.Name -eq 'powershell.exe'} | Select-Object -ExpandProperty ProcessId)
 $windows=[System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children,[System.Windows.Automation.Condition]::TrueCondition)
 foreach($window in $windows){if($children -contains $window.Current.ProcessId -and $window.Current.ClassName -eq '#32770'){$dialog=$window;break}}
 if($dialog){break};Start-Sleep -Milliseconds 100
}
if(!$dialog){throw 'Owned native file picker did not open'}
$scope=[System.Windows.Automation.TreeScope]::Descendants
$editCondition=[System.Windows.Automation.AndCondition]::new([System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,'1148'),[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Edit))
$edit=$dialog.FindFirst($scope,$editCondition)
if(!$edit){throw 'Native filename field not found'}
$value=$edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern);$value.SetValue($Path)
$openCondition=[System.Windows.Automation.AndCondition]::new([System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,'1'),[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Button))
$open=$dialog.FindFirst($scope,$openCondition)
$open.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
Write-Output 'CORE_NATIVE_FILE_PICKER: PASS (owned standard filename field and Open action)'
`;
    // The script is fixed; filenames are parameters, never command fragments.
    const {stdout}=await promisify(execFile)('pwsh',['-NoProfile','-EncodedCommand',Buffer.from(script,'utf16le').toString('base64')],{windowsHide:true,timeout:35000,env:{...process.env,FURY_TEST_CORE_PATH:path,FURY_TEST_APP_ID:process.argv[4]}});
    assert.match(stdout,/CORE_NATIVE_FILE_PICKER: PASS/);
  };
  const importArchive=async(path)=>{
    const picker=choose(path);await row().getByRole('button',{name:'导入安装包',exact:true}).click();await picker;
    await page.locator('#ask-confirm').click();
  };
  try{
    if(process.argv[3]==='--installed'){
      await button('编辑').first().click();
      const picker=page.getByLabel('Chromium 版本',{exact:true});
      await until(async()=>await picker.isEnabled(),'Original environment engine inventory loads');
      assert.equal(await picker.inputValue(),'','Existing environment still follows its unchanged default');
      assert.equal(await picker.getByRole('option',{name:'Chromium 158.0.8127.89',exact:true}).count(),1);
      await page.getByRole('dialog').getByRole('button',{name:'取消',exact:true}).click();
      await button('设置').click();await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();
      await until(async()=>await page.locator('.coreRow').count()===2,'Installed native engine manager loads');
      const current=page.locator('.coreRow').filter({hasText:'158.0.8127.89'});
      await current.getByText('当前默认',{exact:true}).waitFor();
      assert.equal(await current.getByRole('button',{name:'已安装',exact:true}).isDisabled(),true);
      assert.equal(await row().getByRole('button',{name:'下载',exact:true}).isEnabled(),true);
      assert.equal(await page.locator('.coreDefault').count(),0,'No duplicate current-default card');
      await button('完成').click();assert.deepEqual(errors,[]);
      console.log('CORE_INSTALLED_READBACK: PASS (original environment keeps default 158; exact installed choices; manager catalogue/default/no duplicate; no install, switch or network request submitted)');
    }else{
    await button('设置').click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();
    await until(async()=>await row().count()===1,'Real catalogue row');
    await row().getByText('内核文件已损坏，请修复后再启动。',{exact:true}).waitFor();
    assert.equal(await row().getByRole('button',{name:'卸载',exact:true}).isDisabled(),true,'Saved pin prevents removal');
    await importArchive(process.argv[5]);await page.getByText('文件大小与官方发布不符，请选择对应的安装包或重新下载。',{exact:true}).waitFor();
    await importArchive(process.argv[3]);await page.getByText('安装完成，可供选择',{exact:false}).waitFor({timeout:90000});
    await until(async()=>await row().getByRole('button',{name:'已安装',exact:true}).count()===1,'Actual archive repair persists');
    await button('完成').click();await button('设置').click();await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();
    await until(async()=>await row().getByRole('button',{name:'已安装',exact:true}).count()===1,'Installed version read back after reopening');
    for(const theme of ['深色','浅色']){
      await page.getByRole('tab',{name:'常规',exact:true}).click();await button(theme).click();await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();
      for(const size of [{width:1280,height:800},{width:900,height:560}]){
        const view=await page.evaluate(()=>({width:innerWidth,height:innerHeight}));const session=await browser.contexts()[0].newCDPSession(page);
        try{const {windowId,bounds}=await session.send('Browser.getWindowForTarget');await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-view.width,height:bounds.height+size.height-view.height}});}finally{await session.detach();}
        await page.waitForTimeout(120);assert.ok(await page.locator('.coreManager').evaluate(e=>e.scrollWidth<=e.clientWidth+1));
        await page.locator('.coreManager summary').first().focus();await page.keyboard.press('Enter');
        assert.equal(await page.locator('.coreManager details').first().getAttribute('open'),'','Archive integrity details are keyboard accessible');
        await page.keyboard.press('Enter');await page.keyboard.press('Tab');
        assert.ok(await page.evaluate(()=>document.activeElement?.tagName==='SUMMARY'||document.activeElement?.tagName==='BUTTON'),'Keyboard reaches the next native action');
        const labels=await page.locator('.coreHead p,.coreIdentity strong,.coreIdentity p,.coreIdentity .hint,.coreDefaultTag,.coreProgress strong').evaluateAll(elements=>{
          const lum=color=>color.match(/[\d.]+/g).slice(0,3).map(Number).map(x=>x/255).map(x=>x<=.04045?x/12.92:((x+.055)/1.055)**2.4).reduce((sum,x,i)=>sum+x*[.2126,.7152,.0722][i],0);
          return elements.map(element=>{const style=getComputedStyle(element);let p=element;while(p.parentElement&&getComputedStyle(p).backgroundColor==='rgba(0, 0, 0, 0)')p=p.parentElement;const [lo,hi]=[lum(style.color),lum(getComputedStyle(p).backgroundColor)].sort((a,b)=>a-b);return {text:element.textContent,size:parseFloat(style.fontSize),contrast:(hi+.05)/(lo+.05)};});
        });
        assert.ok(labels.length>=7);assert.ok(labels.every(v=>v.size>=12&&v.contrast>=4.5),JSON.stringify(labels));
        await page.screenshot({path:resolve(`dist-win/cores-${theme==='深色'?'dark':'light'}-${size.width}.png`)});
      }
    }
    assert.deepEqual(errors,[]);
    console.log('CORE_NATIVE_UI: PASS (actual native file picker; bad archive/retry; verified repair; pinned-reference guard; reopen readback; two themes/two widths; console=0)');
    await button('完成').click();
    const profileRow=page.locator('.tableWrap tr[data-row]').filter({hasText:'Core fixture 0'});
    await profileRow.getByRole('button',{name:'编辑',exact:true}).click();
    const picker=page.getByLabel('Chromium 版本',{exact:true});await until(async()=>await picker.getByRole('option',{name:'Chromium 158.0.8127.89',exact:true}).count()===1,'Installed version choices load');await picker.selectOption('158.0.8127.89');
    assert.equal(await button('保存').isDisabled(),true,'Direct save does not bypass the backed-up version switch');
    await button('验证并切换').click();await page.locator('#ask-confirm').click();
    await page.getByText('已保留原版本和数据，可恢复。恢复会舍弃切换版本之后产生的浏览数据。',{exact:true}).waitFor({timeout:90000});
    await button('恢复原版本').click();await page.locator('#ask-confirm').click();
    await until(async()=>!(await button('恢复原版本').count()),'Native restoration completes');
    assert.equal(await picker.inputValue(),'157.0.8103.39');
    await page.getByRole('dialog').getByRole('button',{name:'取消',exact:true}).click();
    console.log('CORE_NATIVE_PROFILE_SWITCH: PASS (ordinary profile editor controls; explicit backup/trial switch; direct-save guard; restore; original version read back)');
    await button('设置').click();await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();
    // Leave one task-owned chooser open deliberately. The parent fixture then
    // closes the desktop normally and proves the production exit hook reaps it.
    void page.evaluate(()=>window.__TAURI_INTERNALS__.invoke('choose_core_archive')).catch(()=>{});
    await page.waitForTimeout(1200);
    const children=await promisify(execFile)('pwsh',['-NoProfile','-Command',`@(Get-CimInstance Win32_Process | Where-Object {$_.ParentProcessId -eq ${Number(process.argv[4])} -and $_.Name -eq 'powershell.exe'}).Count`],{windowsHide:true,timeout:10000});
    assert.equal(children.stdout.trim(),'1','One actual owned native chooser is open before closing the desktop');
    }
  }catch(error){await page.screenshot({path:resolve('dist-win/cores-failed.png')}).catch(()=>{});throw error;}
  finally{await browser.close();}
}
