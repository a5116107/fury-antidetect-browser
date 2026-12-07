#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real stdio MCP -> owned IPC -> local Chromium acceptance; no user data."""
import argparse
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import queue
import runpy
import subprocess
import sys
import threading
import time
import uuid

HERE = Path(__file__).resolve().parent
wf = runpy.run_path(str(HERE / 'verify-workflows.py'))
helpers, wait, linux = wf['helpers'], wf['wait'], wf['linux']
LEGACY_TOOLS = {
    'fury_status', 'fury_list_profiles', 'fury_list_proxies', 'fury_list_personas',
    'fury_create_profiles', 'fury_update_profile', 'fury_add_proxies',
    'fury_move_to_trash', 'fury_start_profile', 'fury_stop_profile', 'fury_open_url',
    'fury_read_page', 'fury_click', 'fury_type', 'fury_screenshot', 'fury_warm_up',
    'fury_warm_status', 'fury_farm_plan', 'fury_farm_status',
}
WORKFLOW_TOOLS = {'fury_list_workflows', 'fury_schedule_workflow', 'fury_task_status', 'fury_task_control'}


@contextlib.contextmanager
def origin():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            body = b'''<!doctype html><meta charset="utf-8"><title>MCP fixture</title>
<h1>MCP browser verified</h1><label>Message <input id="message"></label>
<label>Password <input type="password" value="MCP_FORM_SECRET"></label>
<input autocomplete="current-password" value="MCP_CURRENT_SECRET">
<input autocomplete="new-password" value="MCP_NEW_SECRET">
<input autocomplete="one-time-code" value="MCP_OTP_SECRET">
<button onclick="document.querySelector('h1').textContent=document.querySelector('input').value">Apply</button>'''
            self.send_response(200)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Set-Cookie', 'mcp_fixture=1; Path=/; SameSite=Lax')
            self.end_headers()
            with contextlib.suppress(OSError):
                self.wfile.write(body)

        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    server.daemon_threads = True
    with helpers['serve'](server):
        yield f'http://127.0.0.1:{server.server_port}'


class Mcp:
    def __init__(self, agent):
        self.agent = agent
        self.pending = queue.Queue()
        self.id = 0
        self.used = set()

    def __enter__(self):
        self.log = (self.agent.home / 'mcp.log').open('wb')
        self.process = subprocess.Popen(
            [str(self.agent.executable), 'mcp'], env=self.agent.env,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.log,
            creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))

        def read():
            for line in self.process.stdout:
                self.pending.put(line)
            self.pending.put(None)

        self.reader = threading.Thread(target=read, daemon=True)
        self.reader.start()
        return self

    def send(self, value):
        self.process.stdin.write((json.dumps(value) + '\n').encode())
        self.process.stdin.flush()

    def request(self, method, params=None):
        self.id += 1
        self.send(dict(jsonrpc='2.0', id=self.id, method=method, params=params or {}))
        raw = self.pending.get(timeout=130)
        assert raw is not None, 'MCP closed before its JSON-RPC response'
        response = json.loads(raw)
        assert response.get('jsonrpc') == '2.0' and response.get('id') == self.id
        return response

    def call(self, name, args=None, error=False):
        result = self.request('tools/call', dict(name=name, arguments=args or {}))
        assert 'result' in result, 'Expected a tool result, not a JSON-RPC failure'
        result = result['result']
        assert result['isError'] == error, f'{name}: {result}'
        self.used.add(name)
        if error:
            return result
        content = result['content']
        if len(content) > 1:
            return content
        return json.loads(content[0]['text'])

    def __exit__(self, *exc):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=8)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            self.process.wait(timeout=8)
        self.reader.join(timeout=3)
        self.process.stdout.close()
        self.log.close()


def run(args):
    assert args.agent.is_file() and args.core.is_file(), 'Reuse the actual agent and browser executable, not their parent directory'
    with helpers['fixture_home']('fury-mcp-') as name, origin() as url:
        home = Path(name)
        agent = helpers['Agent'](args.agent.resolve(), args.core.resolve(), home)
        agent.start()
        try:
            print('MCP_AGENT_SHA256', hashlib.sha256(args.agent.read_bytes()).hexdigest(), flush=True)
            if args.native_only:
                assert args.desktop, 'Native-only acceptance requires the actual desktop executable'
                native(args, agent, home)
                return
            with Mcp(agent) as mcp:
                init = mcp.request('initialize', dict(protocolVersion='2025-03-26', capabilities={}, clientInfo=dict(name='fury-acceptance', version='1')))
                assert init['result']['protocolVersion'] == '2025-03-26'
                assert 'fury_read_page' in init['result']['instructions']
                mcp.send(dict(jsonrpc='2.0', method='notifications/initialized'))
                assert mcp.request('ping')['result'] == {}, 'Notification produces no extra response'
                tools = mcp.request('tools/list')['result']['tools']
                assert LEGACY_TOOLS <= {t['name'] for t in tools}
                assert mcp.request('resources/list')['result']['resources'] == []
                assert mcp.request('tools/call', dict(name='profiles.purge'))['error']['code'] == -32602
                before = agent.call('profiles.list')
                for arguments in [dict(name='No negative creation', count=-1), dict(name='No type coercion', count='2'), dict(name='No unlisted write', fp_seed=123)]:
                    mcp.call('fury_create_profiles', arguments, error=True)
                assert agent.call('profiles.list') == before, 'Rejected MCP arguments have no persisted side effect'
                assert mcp.call('fury_status')['browser_installed']
                personas = mcp.call('fury_list_personas', dict(os='windows' if os.name == 'nt' else 'macos'))['personas']
                assert personas
                imported = mcp.call('fury_add_proxies', dict(lines='http://MCP_USER:MCP_PROXY_SECRET@127.0.0.1:18765', name_prefix='MCP fixture'))
                assert len(imported['saved']) == 1
                proxies = mcp.call('fury_list_proxies')['proxies']
                proxy_id = proxies[0]['id']
                assert 'MCP_PROXY_SECRET' not in json.dumps(proxies)
                created = mcp.call('fury_create_profiles', dict(name='MCP {n}', count=2, persona=personas[0]['id'], proxy=proxy_id, tags=['mcp']))
                assert not created['failed'] and len(created['created']) == 2
                ids = [p['id'] for p in created['created']]
                profiles = [agent.call('profiles.get', dict(id=id)) for id in ids]
                assert profiles[0]['fp_seed'] and profiles[0]['fp_seed'] != profiles[1]['fp_seed']
                p = profiles[0]
                p.update(notes='MCP_NOTE_SECRET', allow_no_proxy=True, proxy_id=None, proxy=None)
                agent.call('profiles.upsert', p)
                for id in ids:
                    mcp.call('fury_update_profile', dict(profile=id, name='MCP environment' if id == ids[0] else 'MCP trash', tags=['regression'], stage='ready', proxy='', start_urls=[url]))
                saved = agent.call('profiles.get', dict(id=ids[0]))
                assert saved['fp_seed'] == p['fp_seed'] and saved['notes'] == p['notes']
                listed = mcp.call('fury_list_profiles', dict(tag='regression'))
                assert listed['count'] == 2 and 'MCP_NOTE_SECRET' not in json.dumps(listed)
                started = mcp.call('fury_start_profile', dict(profile='MCP environment', background=True))
                assert started['page_tools'], 'Actual Chromium launch exposes the page tools without its endpoint'
                assert 'ws://' not in json.dumps(started)
                mcp.call('fury_update_profile', dict(profile=ids[0], name='Must not change while open'), error=True)
                mcp.call('fury_open_url', dict(profile=ids[0], url=url + '/browser'))
                page = mcp.call('fury_read_page', dict(profile=ids[0]))
                assert 'MCP browser verified' in json.dumps(page)
                assert all(v not in json.dumps(page) for v in ['MCP_FORM_SECRET', 'MCP_CURRENT_SECRET', 'MCP_NEW_SECRET', 'MCP_OTP_SECRET']), 'Page reads must never serialize password or one-time-code input values'
                fields = page['elements']
                field = next(e['n'] for e in fields if e.get('tag') == 'input')
                button = next(e['n'] for e in fields if e.get('tag') == 'button')
                mcp.call('fury_type', dict(profile=ids[0], element=field, text='MCP actual form result'))
                mcp.call('fury_click', dict(profile=ids[0], element=button))
                assert 'MCP actual form result' in mcp.call('fury_read_page', dict(profile=ids[0]))['text']
                shot = mcp.call('fury_screenshot', dict(profile=ids[0]))
                assert shot[1]['type'] == 'image' and len(shot[1]['data']) > 100
                mcp.call('fury_stop_profile', dict(profile=ids[0]))
                mcp.call('fury_read_page', dict(profile=ids[0]), error=True)
                mcp.call('fury_warm_up', dict(profiles=[ids[0]], urls=[url + '/warm'], close_after=True))
                warmed = wait(lambda: next((v for v in mcp.call('fury_warm_status') if v['profile_id'] == ids[0] and v['finished']), None), 'Actual MCP warm-up finished', 70)
                assert warmed['done'] == 1 and not warmed.get('error'), warmed
                wait(lambda: not agent.call('status')['running'], 'Warm-up browser closed by its original owner', 12)
                plan = mcp.call('fury_farm_plan', dict(profiles=[ids[0]], days=1, sites_min=1, sites_max=1, hour_from=23, hour_to=24, urls=[url + '/farm'], name='MCP daily plan'))
                agent.call('farm.pause', dict(id=plan['id'], paused=True))
                farming = mcp.call('fury_farm_status')
                assert farming['plans'][0]['id'] == plan['id'] and farming['plans'][0]['paused']
                stored = next(f for f in agent.call('farm.list')['farms'] if f['id'] == plan['id'])
                assert stored['spec']['urls'] == [url + '/farm'] and stored['targets'][0]['id'] == ids[0]
                mcp.call('fury_move_to_trash', dict(profile=ids[1]))
                assert not any(p['id'] == ids[1] for p in agent.call('profiles.list'))
                assert LEGACY_TOOLS <= mcp.used
                print('MCP_LEGACY_19: PASS real stdio handshake/catalog; profiles/proxy/fresh identity/preservation; actual browser navigation/read/type/click/image/stop; warm-up; durable daily plan/trash', flush=True)
                print('MCP_SECRET_BOUNDARIES: PASS actual password/new-password/OTP values absent from page reads; proxy and notes absent from lists; malformed calls never write', flush=True)
                schedules(mcp, agent, ids[0], url)
                if args.codex:
                    codex_home = home / 'codex'
                    codex_home.mkdir()
                    config = codex_home / 'config.toml'
                    config.write_text('[mcp_servers.existing]\ncommand = "fixture-existing"\n', encoding='utf-8')
                    env = {**agent.env, 'CODEX_HOME': str(codex_home)}
                    for command in [['mcp', 'add', 'fury', '--', str(args.agent.resolve()), 'mcp'], ['mcp', 'get', 'fury', '--json'], ['mcp', 'remove', 'fury']]:
                        result = subprocess.run([str(args.codex.resolve()), *command], env=env, capture_output=True, timeout=30, creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
                        assert result.returncode == 0, 'Actual Codex CLI accepts the generated MCP connection command'
                        if command[1] == 'get':
                            configured = json.loads(result.stdout)
                            assert configured['transport']['command'] == str(args.agent.resolve()) and configured['transport']['args'] == ['mcp']
                    assert '[mcp_servers.existing]' in config.read_text(encoding='utf-8')
                    assert '[mcp_servers.fury]' not in config.read_text(encoding='utf-8')
                    print('MCP_CODEX_CONFIG: PASS installed CLI add/get/remove with isolated CODEX_HOME; existing server retained; no model call or user configuration change', flush=True)
                if args.desktop:
                    native(args, agent, home)
        finally:
            try:
                profiles = []
                if agent.process.poll() is None:
                    try:
                        profiles = agent.call('profiles.list')
                    except OSError:
                        assert agent.process.wait(timeout=5) == 0, 'An idle Agent exits normally after the last desktop client leaves'
                else:
                    assert agent.process.returncode == 0, 'The owned Agent did not crash during native close'
                for profile in profiles:
                    if profile.get('running'):
                        with contextlib.suppress(Exception):
                            agent.call('profile.stop', dict(id=profile['id']))
            finally:
                agent.stop()
    assert not home.exists(), 'Owned MCP fixture reclaimed after all consumers exit'
    print('MCP_CLEANUP: PASS owned stdio process, browser, agent and scratch reclaimed', flush=True)


def schedules(mcp, agent, profile, url):
    def task(id):
        return mcp.call('fury_task_status', dict(task_id=id))['tasks'][0]

    def completed(id, count=1, timeout=55):
        def terminal():
            value = task(id)
            assert not any(run['state'] not in ('running', 'done') for run in value['runs']), 'Actual MCP workflow must not hide a failed run'
            return value if len(value['runs']) == count and all(run['state'] == 'done' for run in value['runs']) else None
        return wait(terminal, 'Actual MCP scheduled browser result', timeout)

    def create(flow, language, schedule, **extra):
        value = dict(workflow=flow, version=1, profiles=[profile], name='MCP ' + language + ' ' + schedule,
                     request_id=str(uuid.uuid4()), schedule=schedule, confirmed=True,
                     inputs_json=json.dumps(dict(url=url + '/script-' + language)))
        if schedule in ('once', 'interval'):
            value['start_at_ms'] = int(time.time() * 1000) + 1500
        return {**value, **extra}

    def control(id, action):
        return mcp.call('fury_task_control', dict(task_id=id, revision=task(id)['revision'], action=action, confirmed=True))

    def trust(flow):
        doc = next(d for d in agent.call('workflows.list')['items'] if d['id'] == flow)
        params = dict(id=flow, revision=doc['revision'], version=1)
        inspected = agent.call('workflows.script.inspect', params)
        agent.call('workflows.script.trust', dict(**params, confirmed=True, **inspected))

    flows = {}
    for language in ['javascript', 'python']:
        source = "async function main(c){/* MCP_SOURCE_SECRET */await c.browser.navigate({url:c.inputs.url});console.log('MCP_LOG_SECRET');return {result:await c.browser.read({selector:'h1'})};}" if language == 'javascript' else "def main(c):\n    # MCP_SOURCE_SECRET\n    c['browser'].navigate({'url':c['inputs']['url']})\n    print('MCP_LOG_SECRET')\n    return {'result':c['browser'].read({'selector':'h1'})}\n"
        graph = dict(inputs=[dict(name='url', label='URL', kind='text', required=True, default='MCP_DEFAULT_SECRET')], outputs=['result'], steps=[],
                     script=dict(language=language, source=source, entrypoint='main', timeout_ms=30000, use_credentials=False))
        flow = agent.call('workflows.save', dict(id='', revision=0, name='MCP ' + language, notes='MCP_NOTES_SECRET', graph=graph))['id']
        agent.call('workflows.publish', dict(id=flow, revision=1))
        base = create(flow, language, 'once')
        before = len(agent.call('farm.list')['farms'])
        mcp.call('fury_schedule_workflow', {**base, 'confirmed': False}, error=True)
        mcp.call('fury_schedule_workflow', base, error=True)
        assert len(agent.call('farm.list')['farms']) == before, 'MCP grants neither consent nor script trust'
        trust(flow)
        published = mcp.call('fury_list_workflows')['workflows']
        assert next(v for v in published if v['id'] == flow)['eligible']
        assert all(secret not in json.dumps(published) for secret in ['MCP_SOURCE_SECRET', 'MCP_DEFAULT_SECRET', 'MCP_NOTES_SECRET'])
        request = create(flow, language, 'once')
        rejected_before = len(agent.call('farm.list')['farms'])
        for patch in [dict(source='Never accept uploaded code'), dict(inputs_json='["MCP_INVALID_SECRET"]'), dict(days=2)]:
            response = mcp.call('fury_schedule_workflow', {**request, **patch}, error=True)
            assert 'MCP_INVALID_SECRET' not in json.dumps(response)
        assert len(agent.call('farm.list')['farms']) == rejected_before
        accepted = mcp.call('fury_schedule_workflow', request)
        assert accepted['accepted']
        assert mcp.call('fury_schedule_workflow', request)['id'] == accepted['id'], 'An identical retry keeps one durable task'
        mcp.call('fury_schedule_workflow', {**request, 'name': 'Different request body'}, error=True)
        actual = completed(accepted['id'])
        trace = agent.call('workflows.trace', dict(task_id=accepted['id'], run_id=actual['runs'][0]['id']))['trace']
        assert trace['outputs']['result']['value'] == 'MCP browser verified', 'Independent original trace proves actual browser action'
        assert all(marker not in json.dumps(mcp.call('fury_task_status')) for marker in ['MCP_SOURCE_SECRET', 'MCP_LOG_SECRET', 'MCP_DEFAULT_SECRET'])
        assert mcp.call('fury_task_status', dict(request_id=request['request_id']))['tasks'][0]['id'] == accepted['id']
        flows[language] = flow
    print('MCP_WORKFLOW_ONCE: PASS JS/Python actual published/trusted/browser results; explicit consent; untrusted denied; immutable request id retry; no source/defaults/notes/log/output disclosure', flush=True)

    day = create(flows['javascript'], 'javascript', 'daily', days=2, hour_from=(time.gmtime().tm_hour + 2) % 24)
    day['hour_to'] = day['hour_from'] + 1
    daily = mcp.call('fury_schedule_workflow', day)['id']
    old = task(daily)
    control(daily, 'pause')
    agent.call('farm.cancel', dict(id=daily, expected_revision=old['revision']), error=True, code='task.changed')
    mcp.call('fury_task_control', dict(task_id=daily, revision=old['revision'], action='cancel', confirmed=True), error=True)
    assert task(daily)['paused'] and not task(daily)['cancelled']
    control(daily, 'resume')
    assert not task(daily)['paused']
    control(daily, 'cancel')
    assert task(daily)['cancelled']
    print('MCP_TASK_CONTROL: PASS real daily schedule and state readback; pause/resume/cancel; stale revision rejected at MCP and atomic Agent mutation without side effects', flush=True)

    graph = dict(inputs=[dict(name='password', label='Password', kind='secret', required=True, default=None)], outputs=['result'], steps=[],
                 script=dict(language='javascript', source="async function main(){return {result:'MCP_CREDENTIAL_SECRET'}}", entrypoint='main', timeout_ms=30000, use_credentials=True))
    secret_flow = agent.call('workflows.save', dict(id='', revision=0, name='Desktop-only secret workflow', notes='', graph=graph))['id']
    agent.call('workflows.publish', dict(id=secret_flow, revision=1))
    trust(secret_flow)
    before = len(agent.call('farm.list')['farms'])
    mcp.call('fury_schedule_workflow', create(secret_flow, 'javascript', 'once'), error=True)
    assert len(agent.call('farm.list')['farms']) == before
    assert not next(v for v in mcp.call('fury_list_workflows')['workflows'] if v['id'] == secret_flow)['eligible']
    # The existing desktop may have accepted a credential-using schedule. MCP
    # must not gain that authority merely by listing and resuming its task id.
    secret = agent.call('workflows.secrets.save', dict(id='', name='MCP desktop-only credential', value='MCP_CREDENTIAL_SECRET'))['id']
    credential_task = agent.call('farm.create', dict(spec=dict(request_id=str(uuid.uuid4()), name='Desktop credential task', action='workflow',
        workflow=dict(id=secret_flow, version=1, bindings={'password': {'secret_id': secret}}, debug=False),
        once_at_ms=int(time.time() * 1000) + 120000, close_after=True, urls=[], days=1,
        sites_per_day=[1, 1], hours=[0, 24], dwell_seconds=[1, 1], follow_link=False, at_once=1, set_stage=False),
        targets=[dict(id=profile, name='MCP environment', origin='local')]))['id']
    control(credential_task, 'pause')
    mcp.call('fury_task_control', dict(task_id=credential_task, revision=task(credential_task)['revision'], action='resume', confirmed=True), error=True)
    assert task(credential_task)['paused'] and 'MCP_CREDENTIAL_SECRET' not in json.dumps(task(credential_task))
    control(credential_task, 'cancel')

    interval = mcp.call('fury_schedule_workflow', create(flows['javascript'], 'javascript', 'interval', every_minutes=1, runs=2))['id']
    twice = completed(interval, 2, 100)
    assert abs(twice['runs'][0]['planned_ms'] - twice['runs'][1]['planned_ms']) == 60000
    opened = mcp.call('fury_schedule_workflow', create(flows['python'], 'python', 'on_open', runs=2))['id']
    for count in (1, 2):
        mcp.call('fury_start_profile', dict(profile=profile, background=True))
        completed(opened, count)
        assert profile in agent.call('status')['running'], 'Open trigger preserves the user-opened browser'
        mcp.call('fury_stop_profile', dict(profile=profile))
    assert not agent.call('status')['running']
    doc = next(d for d in agent.call('workflows.list')['items'] if d['id'] == flows['python'])
    agent.call('workflows.script.revoke', dict(id=doc['id'], revision=doc['revision']))
    before = len(agent.call('farm.list')['farms'])
    mcp.call('fury_schedule_workflow', create(doc['id'], 'python', 'once'), error=True)
    assert len(agent.call('farm.list')['farms']) == before
    assert WORKFLOW_TOOLS <= mcp.used
    print('MCP_WORKFLOW_TRIGGERS: PASS real fixed two-slot 1-minute interval and two explicit open events; original executor; no duplicate requests or browser takeover; trust revocation blocks later acceptance', flush=True)

    graph = dict(inputs=[], outputs=['result'], steps=[], script=dict(language='javascript', source="async function main(){console.log('MCP_RUNNING_SIGNAL');await new Promise(r=>setTimeout(r,20000));return {result:'late'}}", entrypoint='main', timeout_ms=30000, use_credentials=False))
    flow = agent.call('workflows.save', dict(id='', revision=0, name='MCP cancellation', notes='', graph=graph))['id']
    agent.call('workflows.publish', dict(id=flow, revision=1))
    trust(flow)
    request = create(flow, 'javascript', 'on_open', runs=2, inputs_json='{}')
    pending = mcp.call('fury_schedule_workflow', request)['id']
    mcp.call('fury_start_profile', dict(profile=profile, background=True))

    def actually_running():
        runs = task(pending)['runs']
        if not runs:
            return False
        trace = agent.call('workflows.trace', dict(task_id=pending, run_id=runs[0]['id']))['trace']
        return trace if trace and 'MCP_RUNNING_SIGNAL' in json.dumps(trace) else None

    wait(actually_running, 'Actual trusted script running before MCP cancellation', 35)
    control(pending, 'cancel')
    wait(lambda: task(pending) if all(v['state'] != 'running' for v in task(pending)['runs']) else None, 'Original executor finishes cancellation', 35)
    assert any(v['state'] == 'cancelled' for v in task(pending)['runs']), 'Cancellation reaches the original terminal state, not a generic failure'
    assert profile in agent.call('status')['running']
    mcp.call('fury_stop_profile', dict(profile=profile))
    print('MCP_WORKFLOW_CANCEL: PASS actual running trusted script stopped through MCP; original task state terminal; borrowed user browser retained; secret-input and credential-using versions excluded even when trusted', flush=True)


def native(args, agent, home):
    if os.name != 'nt':
        return native_linux(args, agent, home)
    app = None
    endpoint = 'http://127.0.0.1:9336'
    with (home / 'native.log').open('wb') as log:
        try:
            env = {**agent.env, 'FURY_AGENT': str(args.agent.resolve()),
                   'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS': '--remote-debugging-port=9336',
                   'WEBVIEW2_USER_DATA_FOLDER': str(home / 'webview')}
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)

            def ready():
                import urllib.request
                assert app.poll() is None, 'MCP native desktop stays open'
                try:
                    with urllib.request.urlopen(endpoint + '/json/version', timeout=1):
                        return True
                except OSError:
                    return False

            wait(ready, 'MCP native WebView', 30)
            script = r'''
import assert from 'node:assert/strict';
import {homedir} from 'node:os';import {join} from 'node:path';import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,theme,picture]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[],failed=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const button=name=>page.getByRole('button',{name,exact:true});
try{
 await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button(theme==='light'?'浅色':'深色').click();await button('完成').click();
 await button('AI 助手').click();const test=button('检测本地连接');await test.focus();await page.keyboard.press('Enter');await page.getByRole('status').filter({hasText:/连接已验证.*23 个工具/}).waitFor({timeout:25000});
 const codex=page.getByRole('region',{name:'Codex',exact:true});await codex.scrollIntoViewIfNeeded();assert.match(await codex.innerText(),/codex mcp add fury --/);
 await codex.getByRole('button',{name:'复制 Codex 命令',exact:true}).focus();await page.keyboard.press('Tab');await page.keyboard.press('Shift+Tab');assert.equal(await codex.getByRole('button',{name:'复制 Codex 命令',exact:true}).evaluate(e=>e===document.activeElement),true);
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1),false,'No horizontal document overflow');
 await test.scrollIntoViewIfNeeded();await page.screenshot({path:picture});assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
 console.log('MCP_WINDOWS_NATIVE: PASS actual local handshake/catalog/IPC status; visible version/23 tools; Codex command; '+theme+' keyboard/no overflow/no console or network errors');
}finally{await browser.close()}
'''
            resize = runpy.run_path(str(HERE / 'verify-proxy-session.py'))['window_size']
            for theme in ['dark', 'light']:
                for width, height in [(900, 560), (1280, 800)]:
                    resize(app.pid, width, height)
                    picture = HERE.parent / f'dist-win/mcp-windows-{theme}-{width}.png'
                    subprocess.run(['node', '--input-type=module', '-', endpoint, theme, str(picture)], input=script, text=True, encoding='utf-8', check=True, timeout=65)
            assert not agent.call('status')['running'], 'Connection test does not launch any browser'
        finally:
            if app and app.poll() is None:
                subprocess.run(['pwsh', '-NoProfile', '-Command', f'(Get-Process -Id {app.pid} -ErrorAction SilentlyContinue).CloseMainWindow() | Out-Null'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW, timeout=8)
                try:
                    app.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=8)
            if app:
                helpers['wait_windows_webview_exit'](home / 'webview', app.pid)


def native_linux(args, agent, home):
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi, GLib
    Atspi.init()
    Atspi.set_timeout(1500, 1500)
    app = None
    with (home / 'native.log').open('wb') as log:
        try:
            env = {**agent.env, 'FURY_AGENT': str(args.agent.resolve()), 'GDK_BACKEND': 'x11', 'GTK_IM_MODULE': 'gtk-im-context-simple', 'XMODIFIERS': '@im=none', 'WEBKIT_DISABLE_DMABUF_RENDERER': '1'}
            env.pop('WAYLAND_DISPLAY', None)
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log)

            def find(name, roles=None, contains=False):
                observed = []

                def locate():
                    assert app.poll() is None, 'MCP GTK desktop stays open'
                    try:
                        root = Atspi.get_desktop(0)
                        pending = [root.get_child_at_index(i) for i in range(root.get_child_count())]
                        pending = [n for n in pending if n and n.get_process_id() == app.pid]
                        seen = 0
                        observed.clear()
                        while pending and seen < 2500:
                            node = pending.pop(0)
                            if node is None:
                                continue
                            seen += 1
                            title, role, states = node.get_name(), node.get_role(), node.get_state_set()
                            if not title and (text := node.get_text_iface()):
                                title = Atspi.Text.get_text(text, 0, -1)
                            if title:
                                observed.append((title, node.get_role_name()))
                            if (title == name or contains and name in title) and (not roles or role in roles):
                                if roles and not states.contains(Atspi.StateType.ENABLED):
                                    continue
                                if not states.contains(Atspi.StateType.SHOWING):
                                    node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                                if node.get_state_set().contains(Atspi.StateType.SHOWING):
                                    return node
                            pending.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(), 2500 - seen)))
                    except GLib.GError as error:
                        if error.domain != 'atspi_error':
                            raise

                try:
                    return wait(locate, 'MCP GTK control ' + name, 30)
                except AssertionError:
                    print('MCP_GTK_CONTROLS', observed[-35:], flush=True)
                    raise

            def click(name):
                assert find(name, (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON)).get_action_iface().do_action(0)

            for theme, label in [('dark', 'Dark'), ('light', 'Light')]:
                click('Settings')
                click(label)
                click('Done')
                click('AI assistants')
                for width, height in [(900, 560), (1280, 800)]:
                    control = find('Test local connection', (Atspi.Role.PUSH_BUTTON,))
                    assert control.get_component_iface().grab_focus()
                    linux['owned_window'](app.pid, key=0xff0d)
                    find('Connection verified', contains=True)
                    find('23 tools', contains=True)
                    find('codex mcp add fury --', contains=True)
                    copy = find('Copy Codex command', (Atspi.Role.PUSH_BUTTON,))
                    assert copy.get_component_iface().grab_focus()
                    linux['owned_window'](app.pid, key=0xff09)
                    find('Test local connection', (Atspi.Role.PUSH_BUTTON,)).get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                    linux['capture_window'](app.pid, width, height, HERE.parent / f'dist-win/mcp-linux-{theme}-{width}.png')
            assert not agent.call('status')['running']
            print('MCP_LINUX_NATIVE: PASS actual GTK keyboard test action; local handshake/catalog/IPC result/version/23 tools; Codex command; dark/light 900/1280; no browser started', flush=True)
        finally:
            if app and app.poll() is None:
                with contextlib.suppress(Exception):
                    linux['owned_window'](app.pid, close=True)
                try:
                    app.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=8)


if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8', errors='replace')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', type=Path, required=True)
    parser.add_argument('--core', type=Path, required=True)
    parser.add_argument('--codex', type=Path)
    parser.add_argument('--desktop', type=Path)
    parser.add_argument('--session-root', type=Path)
    parser.add_argument('--native-only', action='store_true')
    args = parser.parse_args()
    if linux and not args.session_root:
        with linux['native_display'](True), helpers['fixture_home']('fury-mcp-session-') as name:
            root, env = Path(name), dict(os.environ)
            for key in ('DBUS_SESSION_BUS_ADDRESS', 'FURY_HOME', 'FURY_SOCKET', 'GNOME_KEYRING_CONTROL', 'SSH_AUTH_SOCK'):
                env.pop(key, None)
            for key, folder in dict(HOME='user', XDG_DATA_HOME='data', XDG_CONFIG_HOME='config', XDG_CACHE_HOME='cache', XDG_RUNTIME_DIR='runtime', TMPDIR='tmp').items():
                path = root / folder
                path.mkdir(mode=0o700)
                env[key] = str(path)
            command = ['dbus-run-session', '--', sys.executable, str(Path(__file__).resolve()), '--agent', str(args.agent.resolve()), '--core', str(args.core.resolve()), '--session-root', str(root)]
            if args.desktop:
                command.extend(['--desktop', str(args.desktop.resolve())])
            if args.codex:
                command.extend(['--codex', str(args.codex.resolve())])
            if args.native_only:
                command.append('--native-only')
            process = subprocess.Popen(command, env=env, start_new_session=True)
            try:
                assert process.wait(timeout=360) == 0, 'Isolated Linux MCP acceptance'
            finally:
                if process.poll() is None:
                    import signal
                    os.killpg(process.pid, signal.SIGTERM)
                    process.wait(timeout=8)
                linux['stop_fixture_processes'](root)
    elif linux:
        with runpy.run_path(str(HERE / 'verify-backup.py'))['secret_service'](args.session_root):
            run(args)
    else:
        run(args)
