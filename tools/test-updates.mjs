// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with node tools/test-updates.mjs. Exercise the real window and About dialog
// without a publisher, network requests, or an executable installer.
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {homedir} from 'node:os';
import {join} from 'node:path';
import {after, test} from 'node:test';
import {fileURLToPath, pathToFileURL} from 'node:url';

const {build} = createRequire(new URL('../desktop/package.json', import.meta.url))('esbuild');
const {chromium} = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT ||
  join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const bundle = await build({stdin: {contents: `
  import {StrictMode} from 'react';
  import {createRoot} from 'react-dom/client';
  import {App} from './src/App';
  import {api, ApiError} from './src/api';
  const shell = api.shell().then(value => ({...value,mode:'local'}));
  api.shell = () => window.failShell ? Promise.reject(new Error('Shell unavailable')) : shell;
  api.projects = async () => [];
  window.calls = {network:[], config:[], install:[], progress:[]};
  const pending = kind => new Promise((resolve,reject) => calls[kind].push({
    resolve, fail:code => reject(new ApiError(0,'fixture error',null,code))
  }));
  api.checkUpdate = (network=true) => pending(network?'network':'config');
  api.updateProgress = () => pending('progress');
  api.installUpdate = () => pending('install');
  window.root = createRoot(document.getElementById('root'));
  window.mount = strict => root.render(strict ? <StrictMode><App/></StrictMode> : <App/>);
`, loader:'tsx', resolveDir:fileURLToPath(new URL('../desktop/', import.meta.url))},
  jsx:'automatic', bundle:true, write:false, format:'iife'});
const browser = await chromium.launch({channel:'msedge', headless:true});
after(() => browser.close());
const period = 6*60*60*1000;
const version = (status,latest=null) => ({current:'1.0.0',status,latest,notes:null});
const release = version('available','2.0.0');
const download = {stage:'downloading',received:40,total:100,error:null};

async function setup(t, {auto='on',strict=false,dismissed=false,failShell=false}={}) {
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  t.after(async () => { await page.close(); assert.deepEqual(errors, []); });
  page.setDefaultTimeout(3000);
  await page.route('**/*', r => r.request().isNavigationRequest()
    ? r.fulfill({contentType:'text/html',body:'<div id="root"></div>'}) : r.abort());
  await page.goto('http://update.fixture/');
  await page.clock.install();
  await page.evaluate(({auto,dismissed}) => {
    localStorage.setItem('fury.language','en');
    localStorage.setItem('fury.update.auto',auto);
    if (dismissed) localStorage.setItem('fury.update.dismissed','2.0.0');
  }, {auto,dismissed});
  const mountApp = async () => {
    await page.addScriptTag({content:bundle.outputFiles[0].text});
    await page.evaluate(strict => mount(strict),strict);
  };
  if (failShell) await page.evaluate(() => {window.failShell=true});
  await mountApp();
  const button = name => page.getByRole('button',{name,exact:true});
  await button(failShell?'Try again':'Settings').waitFor();
  const count = kind => page.evaluate(k => calls[k].length,kind);
  const reply = async (kind,index,value,error=false) => {
    await page.evaluate(([k,i,v,fail]) => calls[k][i][fail?'fail':'resolve'](v),[kind,index,value,error]);
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  };
  const about = async () => {
    await button('Settings').click();
    await page.getByRole('tab',{name:'About',exact:true}).click();
    await button('Check for updates').waitFor();
  };
  const toggle = page.getByRole('checkbox',{name:/Fury/});
  return {page,button,about,toggle,count,reply,mountApp,install:button('Update')};
}

test('a failed initial shell read keeps the error and keyboard retry available',async t => {
  const {page,button,mountApp} = await setup(t,{strict:true,failShell:true});
  await page.getByText('Shell unavailable',{exact:true}).waitFor();
  await Promise.all([page.waitForEvent('load'),button('Try again').press('Enter')]);
  await mountApp();
  await button('Settings').waitFor();
  assert.equal(await button('Try again').count(),0);
});

test('StrictMode starts one check and slow checks do not overlap',async t => {
  const {page,count,reply} = await setup(t,{strict:true});
  assert.equal(await count('network'),1);
  await page.clock.fastForward(period);
  assert.equal(await count('network'),1);
  await reply('network',0,version('current'));
  await page.clock.fastForward(period);
  assert.equal(await count('network'),2);
});

test('off retires pending results and the timer, on checks immediately and every six hours',async t => {
  const {page,about,toggle,count,reply,install} = await setup(t);
  await about();
  await reply('config',0,version('unchecked'));
  await toggle.uncheck();
  await reply('network',0,release);
  await page.keyboard.press('Escape');
  assert.equal(await install.count(),0);
  await page.clock.fastForward(period);
  assert.equal(await count('network'),1);
  await about();
  await reply('config',1,version('unchecked'));
  assert.equal(await toggle.isChecked(),false);
  await toggle.check();
  assert.equal(await count('network'),2);
  await reply('network',1,version('current'));
  await page.clock.fastForward(period);
  assert.equal(await count('network'),3);
  assert.equal(await page.evaluate(() => localStorage.getItem('fury.update.auto')),'on');
});

test('no channel keeps both controls inactive without rewriting preferences',async t => {
  const {page,about,button,toggle,reply,count} = await setup(t);
  await reply('network',0,version('unconfigured'));
  await about();
  assert.ok(await button('Check for updates').isDisabled());
  await reply('config',0,version('unconfigured'));
  assert.ok(await button('Check for updates').isDisabled());
  assert.ok(await toggle.isDisabled());
  assert.equal(await toggle.isChecked(),false);
  assert.equal(await page.evaluate(() => localStorage.getItem('fury.update.auto')),'on');
  await page.clock.fastForward(period);
  assert.equal(await count('network'),1);
});

test('manual check with auto off can reopen a postponed update without starting installation',async t => {
  const {page,about,button,reply,count,install} = await setup(t,{auto:'off',dismissed:true});
  await about();
  await reply('config',0,version('unchecked'));
  await button('Check for updates').click();
  await reply('network',0,release);
  await page.getByText('Version 2.0.0 is out.').waitFor();
  await page.keyboard.press('Escape');
  assert.equal(await install.count(),1);
  assert.equal(await count('install'),0);
  await button('Later').click();
  assert.equal(await install.count(),0);
  await page.clock.fastForward(period);
  assert.equal(await count('network'),1);
});

test('late progress cannot disable a retry after a profiles-open error',async t => {
  const {page,install,reply,count} = await setup(t);
  await reply('network',0,release);
  await install.click();
  await page.clock.fastForward(300);
  await reply('install',0,'profiles_open',true);
  await page.getByText(/Close the open profiles first/).waitFor();
  await reply('progress',0,download);
  assert.ok(await install.isEnabled());
  await install.click();
  assert.equal(await count('install'),2);
  await reply('install',1,'update.stateUnavailable',true);
  await page.getByText(/The update did not install: Environment state/).waitFor();
  assert.ok(await install.isEnabled());
});

test('progress is single-flight and unmount stops polling during an install',async t => {
  const {page,install,reply,count} = await setup(t);
  await reply('network',0,release);
  await install.click();
  assert.ok(await install.isDisabled());
  await page.clock.fastForward(300);
  await page.clock.fastForward(300);
  assert.equal(await count('progress'),1);
  await reply('progress',0,download);
  await page.getByText('Downloading... 40%').waitFor();
  await page.evaluate(() => root.unmount());
  await page.clock.fastForward(period);
  assert.equal(await count('progress'),1);
  assert.equal(await count('network'),1);
});

test('configuration retry stays offline and a manual check survives disabling the timer',async t => {
  const {page,about,button,toggle,count,reply,install} = await setup(t,{strict:true});
  await about();
  assert.equal(await count('config'),1);
  await reply('config',0,'update.channelInvalid',true);
  assert.ok(await toggle.isDisabled());
  await button('Try again').click();
  assert.equal(await count('network'),1);
  await reply('config',1,version('unchecked'));
  await button('Check for updates').click();
  await toggle.uncheck();
  assert.equal(await count('network'),1);
  await reply('network',0,release);
  await page.getByText('Version 2.0.0 is out.').waitFor();
  await page.keyboard.press('Escape');
  assert.ok(await install.isEnabled());
  await page.clock.fastForward(period);
  assert.equal(await count('network'),1);
});

test('session preference survives About remount when storage rejects writes',async t => {
  const {page,about,toggle,count,reply} = await setup(t,{auto:'off'});
  await page.evaluate(() => {
    const set = Storage.prototype.setItem;
    window.restoreStorage = () => { Storage.prototype.setItem = set; };
    Storage.prototype.setItem = function(key,value) {
      if (key === 'fury.update.auto') throw new DOMException('quota exceeded');
      set.call(this,key,value);
    };
  });
  await about();
  await reply('config',0,version('unchecked'));
  await toggle.check();
  assert.equal(await count('network'),1);
  await page.keyboard.press('Escape');
  await about();
  await reply('config',1,version('unchecked'));
  assert.equal(await toggle.isChecked(),true);
  assert.equal(await page.evaluate(() => localStorage.getItem('fury.update.auto')),'off');
  const retry = page.getByRole('dialog').getByRole('button',{name:'Retry saving preferences'});
  assert.equal(await retry.count(),1);
  await retry.click();
  assert.equal(await retry.count(),1);
  await page.evaluate(() => restoreStorage());
  await retry.focus();
  await page.keyboard.press('Enter');
  await retry.waitFor({state:'detached'});
  assert.equal(await page.evaluate(() => localStorage.getItem('fury.update.auto')),'on');
  assert.equal(await count('network'),1);
  await reply('network',0,version('unreachable'));
  await page.getByText('Could not reach the release feed.').waitFor();
  await page.clock.fastForward(period);
  assert.equal(await count('network'),2);
});

test('a retry owns its progress through read failure, recovery and restart',async t => {
  const {page,install,reply,count} = await setup(t);
  await reply('network',0,release);
  await install.evaluate(button => { button.click(); button.click(); });
  assert.equal(await count('install'),1);
  await page.clock.fastForward(300);
  await reply('install',0,'update.inProgress',true);
  await page.getByText('An update is already in progress.',{exact:true}).waitFor();
  await install.click();
  await reply('progress',0,download);
  await page.getByText('Checking the update...').waitFor();
  await page.clock.fastForward(300);
  await reply('progress',1,'update_failed',true);
  await page.clock.fastForward(300);
  await reply('progress',2,{...download,received:70});
  await page.getByText('Downloading... 70%').waitFor();
  await page.clock.fastForward(300);
  await reply('install',1,null);
  await reply('progress',3,download);
  await page.getByText('Restarting...').waitFor();
  assert.ok(await install.isDisabled());
  await page.clock.fastForward(period);
  assert.equal(await count('progress'),4);
  assert.equal(await count('network'),1);
});

test('background results cannot replace the announcement during installation',async t => {
  const {page,install,reply,count} = await setup(t);
  await reply('network',0,release);
  await page.clock.fastForward(period);
  await install.click();
  await reply('network',1,version('current'));
  assert.ok(await install.isDisabled());
  await page.clock.fastForward(period);
  assert.equal(await count('network'),2);
  await reply('install',0,'profiles_open',true);
  assert.ok(await install.isEnabled());
});
