// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {createRequire} from 'node:module';
import {homedir, tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import test from 'node:test';
import {spawn} from 'node:child_process';
import {access, mkdtemp, rm, writeFile} from 'node:fs/promises';
import {evaluateWebKit} from './webkit-native.mjs';

const playwright = process.env.FURY_PLAYWRIGHT || join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs');
const {wsServer} = createRequire(pathToFileURL(playwright))('./lib/utilsBundle.js');

async function fixture(scenario, check, value = {checks:9, entry:'index-fixture.js'}) {
  const server = new wsServer({noServer: true}), calls = [];
  const http = createServer((_request, response) => {
    response.statusCode = scenario === 'http-error' ? 503 : 200;
    response.end(scenario === 'missing-page' ? '<p>No page</p>' : '<a href="/socket/1/1/WebPage">Owned page</a>');
  });
  http.on('upgrade', (request, socket, head) => server.handleUpgrade(request, socket, head, peer => server.emit('connection', peer)));
  server.on('connection', peer => {
    peer.send(JSON.stringify({method:'Target.targetCreated', params:{targetInfo:{targetId:'owned', type:'page'}}}));
    peer.on('message', raw => {
      const outer = JSON.parse(raw), inner = JSON.parse(outer.params.message);
      assert.equal(outer.params.targetId, 'owned');
      calls.push(inner);
      if (scenario === 'closed') {peer.close(); return;}
      if (scenario === 'timeout') return;
      if (scenario === 'outer-error') {peer.send(JSON.stringify({id:outer.id, error:{message:'outer failure'}})); return;}
      let answer = {result:{}};
      if (scenario === 'inner-error') answer = {error:{message:'inner failure'}};
      else if (inner.method === 'Runtime.evaluate') {
        if (scenario === 'thrown') answer = {result:{wasThrown:true, result:{subtype:'error', description:'evaluation failed'}}};
        else if (scenario === 'undefined') answer = {result:{result:{type:'undefined'}}};
        else answer = {result:{result:{value:scenario === 'bad-json' ? '{invalid' : JSON.stringify(value)}}};
      }
      peer.send(JSON.stringify({method:'Target.dispatchMessageFromTarget', params:{targetId:'owned', message:JSON.stringify({id:inner.id, ...answer})}}));
    });
  });
  await new Promise(resolve => http.listen(0, '127.0.0.1', resolve));
  try {await check(`http://127.0.0.1:${http.address().port}`, calls);}
  finally {
    for (const peer of server.clients) peer.terminate();
    await new Promise(resolve => server.close(resolve));
    await new Promise(resolve => http.close(resolve));
  }
}

test('inspect the advertised owned WebView through its initialized target', async () => {
  await fixture('valid', async (endpoint, calls) => {
    assert.deepEqual(await evaluateWebKit(endpoint, '({checks:9})'), {checks:9, entry:'index-fixture.js'});
    assert.deepEqual(calls.map(call => call.method), ['Inspector.enable', 'Page.enable', 'Inspector.initialized', 'Runtime.evaluate']);
    assert.equal(calls.at(-1).params.expression, 'JSON.stringify((({checks:9})))');
    assert.equal(calls.at(-1).params.returnByValue, true);
  });
});

for (const [scenario, error] of [
  ['http-error', /503/], ['missing-page', /not advertised/], ['outer-error', /outer failure/],
  ['inner-error', /inner failure/], ['thrown', /evaluation failed/], ['undefined', /no JSON/],
  ['bad-json', /JSON/], ['closed', /closed before/], ['timeout', /timed out/],
]) test(`preserve ${scenario} as failure and close the observer`, async () => {
  await fixture(scenario, async endpoint => {
    await assert.rejects(evaluateWebKit(endpoint, 'true', {timeout:scenario === 'timeout' ? 300 : 3000}), error);
  });
});

test('reject endpoints outside the fixture loopback', async () => {
  await assert.rejects(evaluateWebKit('http://192.0.2.1:80', 'true'), /owned loopback/);
});

for (const [script, mode, stale, error, operation] of [
  ['verify-health.mjs', '--webkit', /real matching GTK embedded UI/, /No native page errors/, /Known health inspection operation/],
  ['verify-ai.mjs', 'webkit-editor', /actual matching GTK editor/, /No editor page errors/, /Known editor inspection operation/],
]) test(`${script} CLI preserves matching-source, stale, page-error and unknown-operation results`, async () => {
  const root = await mkdtemp(join(tmpdir(), 'fury-webkit-test-')), index = join(root, 'index.html');
  await writeFile(index, '<script type="module" src="/assets/index-fixture.js"></script>');
  try {
    for (const scenario of ['valid', 'stale-entry', 'page-error', 'unknown-operation']) {
      const value = {scripts:[`/assets/${scenario === 'stale-entry' ? 'index-stale.js' : 'index-fixture.js'}`], errors:scenario === 'page-error' ? ['fixture page failure'] : []};
      await fixture('valid', async endpoint => {
        const child = spawn(process.execPath, [fileURLToPath(new URL('./' + script, import.meta.url)), endpoint, mode],
          {env:{...process.env, FURY_WORKSPACE_INDEX:index}, windowsHide:true});
        let stdout = '', stderr = '';
        child.stdout.on('data', data => stdout += data);
        child.stderr.on('data', data => stderr += data);
        child.stdin.end(JSON.stringify({operation:scenario === 'unknown-operation' ? 'not-a-health-operation' : 'snapshot'}));
        const timer = setTimeout(() => child.kill(), 10000);
        const code = await new Promise((resolve, reject) => {child.once('error',reject); child.once('close',resolve);}).finally(() => clearTimeout(timer));
        if (scenario === 'valid') {assert.equal(code,0,stderr); assert.deepEqual(JSON.parse(stdout),value);}
        else {
          assert.equal(code,1,stderr);
          assert.match(stderr, scenario === 'stale-entry' ? stale : scenario === 'page-error' ? error : operation);
        }
      }, value);
    }
  } finally {await rm(root, {recursive:true, force:true});}
  await assert.rejects(access(root), {code:'ENOENT'});
});
