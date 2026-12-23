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
TAB_TOOLS = {'fury_list_tabs', 'fury_open_tab', 'fury_select_tab', 'fury_close_tab'}
FORM_TOOLS = {'fury_set_form_field'}
UPLOAD_TOOLS = {'fury_use_upload_grant'}
NETWORK_TOOLS = {'fury_read_network'}
CONSOLE_TOOLS = {'fury_read_console'}
HAR_TOOLS = {'fury_read_har'}
TOOL_COUNT = len(LEGACY_TOOLS | WORKFLOW_TOOLS | TAB_TOOLS | FORM_TOOLS | UPLOAD_TOOLS | NETWORK_TOOLS | CONSOLE_TOOLS | HAR_TOOLS)
VISITED = set()
FORM_EVENTS = []
UPLOADS = []
NETWORK_READY = set()
HAR_POSTS = []
CREDENTIAL_EVENTS = []
CREDENTIAL_PASSWORD = 'FILL_PASSWORD_FIXTURE_"\\中文'


@contextlib.contextmanager
def origin():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            VISITED.add(self.path.split('?')[0])
            if self.path.startswith('/network-'):
                return self.network()
            if self.path.startswith('/credential-product'):
                body = '''<!doctype html><meta charset="utf-8"><title>Credential fixture</title>
<form onsubmit="event.preventDefault();submits++;report('submit')">
<label>Password <input id="credential" type="password" autocomplete="current-password"></label>
<label>Other <input id="other"></label></form>
<button onclick="pwd().focus()">Focus password</button>
<button onclick="pwd().replaceWith(pwd().cloneNode(true));pwd().focus()">Replace password</button>
<button onclick="pwd().setAttribute('name','changed');pwd().focus()">Change descriptor</button>
<button onclick="pwd().autocomplete='new-password';pwd().focus()">New password</button>
<button onclick="pwd().autocomplete='one-time-code';pwd().focus()">Code field</button>
<button onclick="pwd().readOnly=true;pwd().focus()">Read only password</button>
<button onclick="rewrite=true;pwd().focus()">Rewrite on input</button>
<button onclick="replaceOnInput=true;pwd().focus()">Replace on input</button>
<button onclick="document.querySelector('#other').focus();pwd().focus()">Move focus and return</button>
<button onclick="report('inspect')">Inspect credential state</button>
<iframe title="Embedded credential" srcdoc="<input type=password id=embedded>"></iframe>
<button onclick="document.querySelector('iframe').contentWindow.document.querySelector('input').focus()">Focus embedded password</button>
<script>
const expected=__CREDENTIAL_PASSWORD__;
const pwd=()=>document.querySelector('#credential');
let setterCalls=0,inputs=0,changes=0,submits=0,messages=0,rewrite=false,replaceOnInput=false;
const native=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');
Object.defineProperty(HTMLInputElement.prototype,'value',{...native,set(v){setterCalls++;native.set.call(this,v)}});
window.addEventListener('message',()=>messages++);
document.addEventListener('input',e=>{if(e.target.id!=='credential')return;inputs++;
  if(rewrite)native.set.call(e.target,'site rewrote it');
  if(replaceOnInput)e.target.replaceWith(e.target.cloneNode(true));report('input');});
document.addEventListener('change',e=>{if(e.target.id==='credential'){changes++;report('change')}});
function report(kind){fetch('/credential-state',{method:'POST',body:JSON.stringify({kind,inputs,changes,submits,messages,setterCalls,
  matches:pwd().value===expected,empty:pwd().value==='',rewritten:pwd().value==='site rewrote it',
  isolated:typeof globalThis.__furyCredentialTarget==='undefined',otherEmpty:document.querySelector('#other').value===''})});}
</script>'''.replace('__CREDENTIAL_PASSWORD__', json.dumps(CREDENTIAL_PASSWORD, ensure_ascii=True)).encode('utf-8')
                self.send_response(200)
                self.send_header('Content-Type', 'text/html; charset=utf-8')
                self.send_header('Content-Length', str(len(body)))
                self.end_headers()
                with contextlib.suppress(OSError): self.wfile.write(body)
                return
            if self.path == '/console-product':
                body = b'''<!doctype html><meta charset="utf-8"><title>Console fixture</title><h1>Console fixture loaded</h1>
<script>setInterval(()=>{
console.error('password=CONSOLE_PASSWORD_SECRET', 'console-safe-output');
console.warn('Authorization: Bearer CONSOLE_AUTH_SENTINEL');
console.info('password = CONSOLE_AUTH_SENTINEL');
console.info(JSON.stringify({safe:true,nested:{token:'CONSOLE_AUTH_SENTINEL'}}));
},100)</script>'''
                self.send_response(200)
                self.send_header('Content-Type','text/html; charset=utf-8')
                self.send_header('Content-Length',str(len(body)))
                self.end_headers()
                with contextlib.suppress(OSError): self.wfile.write(body)
                return
            if self.path in ('/console-long', '/console-empty'):
                title = 'Console large fixture' if self.path == '/console-long' else 'Console empty fixture'
                script = "<script>setInterval(()=>console.info('\\u754c'.repeat(2000)),100)</script>" if self.path == '/console-long' else ''
                body = f'<!doctype html><meta charset="utf-8"><title>{title}</title><h1>{title}</h1>{script}'.encode()
                self.send_response(200)
                self.send_header('Content-Type', 'text/html; charset=utf-8')
                self.send_header('Content-Length', str(len(body)))
                self.end_headers()
                with contextlib.suppress(OSError): self.wfile.write(body)
                return
            if self.path == '/har-product':
                body=b'''<!doctype html><meta charset="utf-8"><title>HAR fixture</title><h1>HAR fixture loaded</h1>
<script>setInterval(()=>fetch('/har-probe?query=HAR_QUERY_SECRET',{method:'POST',headers:{'X-HAR-Request':'HAR_REQUEST_HEADER_SECRET','Content-Type':'text/plain'},body:'HAR_REQUEST_BODY_SECRET'}).then(r=>r.text()).catch(()=>{}),350)</script>'''
                self.send_response(200)
                self.send_header('Content-Type','text/html; charset=utf-8')
                self.send_header('Content-Length',str(len(body)))
                self.end_headers()
                with contextlib.suppress(OSError): self.wfile.write(body)
                return
            body = b'''<!doctype html><meta charset="utf-8"><title>MCP fixture</title>
<h1>MCP browser verified</h1><label>Message <input id="message"></label>
<label>Password <input type="password" value="MCP_FORM_SECRET"></label>
<input autocomplete="current-password" value="MCP_CURRENT_SECRET">
<input autocomplete="new-password" value="MCP_NEW_SECRET">
<input autocomplete="one-time-code" value="MCP_OTP_SECRET">
<button onclick="document.querySelector('h1').textContent=document.querySelector('input').value">Apply</button>
<button onclick="window.close()">Close this page</button>
<form id="fixture-form" onsubmit="event.preventDefault(); document.title='UNEXPECTED SUBMIT'">
<label>Country <select id="country"><option value="us">US</option><option value="sg">SG</option><option value="blocked" disabled>Unavailable</option></select></label>
<label>Regions <select id="regions" multiple><option value="a">A</option><option value="b">B</option><optgroup label="Blocked" disabled><option value="c">C</option></optgroup></select></label>
<label>Agree <input id="agree" type="checkbox"></label>
<label>Plan A <input id="plan-a" type="radio" name="plan" value="a" checked></label>
<label>Plan B <input id="plan-b" type="radio" name="plan" value="b"></label>
<label>Notes <textarea id="notes"></textarea></label>
<div id="editor" contenteditable="true" aria-label="Editor"></div>
<input id="locked" value="locked" readonly aria-label="Read only">
<input id="disabled" value="disabled" disabled aria-label="Disabled">
<input id="upload" type="file" aria-label="Upload">
<input id="unlabelled-upload" type="file">
<input id="payment" autocomplete="cc-number" aria-label="Payment">
<input id="rewritten" aria-label="Rewritten" oninput="this.value='site changed it'">
<input id="handler-replaced" aria-label="Handler replaced" oninput="this.replaceWith(this.cloneNode(true))">
<div inert><input aria-label="Inert field"></div>
<div role="checkbox" aria-label="Custom checkbox">Custom control</div>
<select aria-label="Ambiguous options"><option value="x">First</option><option value="x">Second</option></select>
</form>
<button onclick="document.querySelector('#notes').replaceWith(document.querySelector('#notes').cloneNode(true))">Replace notes node</button>
<button onclick="document.querySelector('#fixture-form').prepend(document.createElement('input'))">Insert field</button>
<button onclick="document.querySelector('#notes').setAttribute('autocomplete','one-time-code')">Change notes type</button>
<button onclick="document.querySelector('#upload').replaceWith(document.querySelector('#upload').cloneNode(true))">Replace upload node</button>
<script>
document.addEventListener('input',report);document.addEventListener('change',report);
document.querySelectorAll('input[type=file]').forEach(input=>input.addEventListener('change',e=>{if(e.target.files[0])fetch('/upload-state',{method:'POST',body:e.target.files[0]});}));
function report(e){fetch('/form-state',{method:'POST',body:JSON.stringify({path:location.pathname,event:e.type,target:e.target.id,
message:document.querySelector('#message').value,notes:document.querySelector('#notes').value,
editor:document.querySelector('#editor').textContent,country:document.querySelector('#country').value,
regions:Array.from(document.querySelector('#regions').selectedOptions,o=>o.value),agree:document.querySelector('#agree').checked,
planA:document.querySelector('#plan-a').checked,planB:document.querySelector('#plan-b').checked})});}
</script>'''
            self.send_response(200)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Set-Cookie', 'mcp_fixture=1; Path=/; SameSite=Lax')
            self.end_headers()
            with contextlib.suppress(OSError):
                self.wfile.write(body)

        def do_POST(self):
            if self.path == '/credential-state':
                CREDENTIAL_EVENTS.append(json.loads(self.rfile.read(int(self.headers['Content-Length']))))
                self.send_response(204)
                self.end_headers()
                return
            if self.path.startswith('/network-'):
                self.rfile.read(int(self.headers.get('Content-Length', 0)))
                return self.network()
            if self.path.startswith('/har-probe'):
                HAR_POSTS.append(self.rfile.read(int(self.headers.get('Content-Length',0))))
                body=b'HAR_RESPONSE_BODY_SECRET'
                self.send_response(200)
                self.send_header('Content-Type','text/plain; charset=utf-8')
                self.send_header('Content-Length',str(len(body)))
                self.send_header('X-HAR-Response','HAR_RESPONSE_HEADER_SECRET')
                self.send_header('Set-Cookie','har_secret=HAR_COOKIE_SECRET; Path=/; HttpOnly')
                self.end_headers()
                with contextlib.suppress(OSError): self.wfile.write(body)
                return
            if self.path == '/upload-state':
                UPLOADS.append(self.rfile.read(int(self.headers['Content-Length'])))
                self.send_response(204)
                self.end_headers()
                return
            assert self.path == '/form-state'
            FORM_EVENTS.append(json.loads(self.rfile.read(int(self.headers['Content-Length']))))
            self.send_response(204)
            self.end_headers()

        def network(self):
            path = self.path.split('?')[0]
            if path=='/network-ready':
                import urllib.parse
                NETWORK_READY.add((self.headers.get('Host','').split(':',1)[0].casefold(),
                    urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query).get('source',[''])[0]))
            if path == '/network-wait':
                time.sleep(2.5)
            if path in ('/network-product', '/network-peer', '/network-quiet', '/network-close'):
                kind = 'text/html'
                body = b'''<!doctype html><title>Network fixture</title><link rel="icon" href="data:,"><h1>Original page retained</h1>
                <button onclick="window.close()">Close this diagnostic tab</button>
                <script>document.cookie='network_cookie=NETWORK_COOKIE_SECRET; Path=/';
                window.addEventListener('load',()=>fetch('/network-ready?source='+encodeURIComponent(location.pathname)).then(r=>r.text()));
                if(location.pathname==='/network-product'){let frame=document.createElement('iframe');frame.src='http://mcp.peer.invalid/network-peer';document.body.append(frame);}
                if(location.pathname!='/network-quiet')setInterval(()=>{
                  if(location.pathname==='/network-peer'){fetch('http://mcp.peer.invalid/network-ok').then(r=>r.text()).catch(()=>{});return;}
                  for(const path of ['ok','error','redirect'])fetch('/network-'+path+'?token=NETWORK_QUERY_SECRET',
                    {method:'POST',headers:{'Authorization':'Bearer NETWORK_AUTH_SECRET'},body:'NETWORK_BODY_SECRET'}).then(r=>r.text()).catch(()=>{});
                  fetch('https://mcp.forms.invalid/network-tls?token=NETWORK_QUERY_SECRET').then(r=>r.text()).catch(()=>{});
                  fetch('http://mcp.wait.invalid/network-wait?token=NETWORK_QUERY_SECRET').then(r=>r.text()).catch(()=>{});
                },250);</script>'''
            else:
                kind, body = 'text/plain', b'NETWORK_RESPONSE_SECRET'
            self.send_response(503 if path == '/network-error' else 302 if path == '/network-redirect' else 200)
            if path == '/network-redirect':
                self.send_header('Location', '/network-ok?token=NETWORK_REDIRECT_SECRET')
            self.send_header('Content-Type', kind)
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Cache-Control', 'no-store')
            self.send_header('Set-Cookie', 'network_response=NETWORK_HEADER_SECRET; Path=/')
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


def uploads(mcp,agent,url,engine,overrides,proxy_id,cli_args):
    import concurrent.futures
    UPLOADS.clear()
    source=agent.home/'approved-upload.txt';payload=b'One-use approved file\x00\xff\r\n'+bytes(range(256));source.write_bytes(payload)
    persona=agent.call('personas.list')[0]['id']
    profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='One-use upload '+engine,notes='',tags=[],status='ready',persona_id=persona,fp_seed=7195,
        proxy_id=proxy_id,proxy=None,timezone='Etc/UTC',languages=['en'],overrides=overrides,start_urls=[url+'/upload-product'],allow_no_proxy=False,last_opened_at=None))['id']
    mcp.call('fury_start_profile',dict(profile=profile,background=True))
    def ready_tab():
        listing=mcp.call('fury_list_tabs',dict(profile=profile))
        target=next((t for t in listing['tabs'] if t['url']==url+'/upload-product'),None)
        return (listing,target) if target else None
    initial,target=wait(ready_tab,'Exact requested upload website reached its current native tab',20)
    mcp.call('fury_select_tab',dict(profile=profile,tab_id=target['id'],expected_run_id=initial['run_id']))
    read=lambda:mcp.call('fury_read_page',dict(profile=profile))
    snapshot=wait(lambda:(p if any(e.get('type')=='file' for e in p['elements']) else None) if (p:=read()) else None,'Actual upload form loaded')
    context=dict(id=profile,tab_id=snapshot['tab_id'],expected_run_id=snapshot['run_id'])
    file_element=next(e['n'] for e in snapshot['elements'] if e.get('type')=='file')
    def grant():
        page=wait(lambda:(p if any(e.get('type')=='file' for e in p['elements']) else None) if (p:=read()) else None,
            'The exact upload document is available before desktop authorization',30)
        assert page['tab_id']==context['tab_id'] and page['run_id']==context['expected_run_id']
        current_field=next(e['n'] for e in page['elements'] if e.get('type')=='file')
        return agent.call('page.upload',dict(**context,action='grant',snapshot_id=page['snapshot_id'],element=current_field,path=str(source),confirmed=True))
    def use(g,request_id=None):
        return dict(profile=profile,tab_id=context['tab_id'],expected_run_id=context['expected_run_id'],grant_id=g['grant_id'],request_id=request_id or str(uuid.uuid4()),confirmed=True)
    g=grant();assert g['state']=='pending' and not UPLOADS
    args=use(g)
    for extra in [dict(path=str(source)),dict(confirmed=False),dict(request_id='invalid')]:
        result=mcp.call('fury_use_upload_grant',{**args,**extra},error=True)
        assert str(source) not in json.dumps(result)
    read()  # A normal newer page read never destroys the separate file-node grant.
    with Mcp(agent) as other,concurrent.futures.ThreadPoolExecutor(2) as pool:
        results=list(pool.map(lambda client:client.request('tools/call',dict(name='fury_use_upload_grant',arguments=args))['result'],[mcp,other]))
    assert any(not r['isError'] for r in results)
    receipt=mcp.call('fury_use_upload_grant',args)
    assert receipt['status']=='selected',receipt
    assert set(receipt)<= {'grant_id','status','tab_id','run_id','engine'}
    assert str(source) not in json.dumps(receipt)
    wait(lambda:bool(UPLOADS),'Approved native file bytes reached the independent server',12)
    assert UPLOADS==[payload]
    time.sleep(.2);assert mcp.call('fury_use_upload_grant',args)==receipt
    mcp.call('fury_use_upload_grant',use(g),error=True)
    assert UPLOADS==[payload], 'Receipt replays and conflicts never dispatch a second file selection'
    next_tab=mcp.call('fury_open_tab',dict(profile=profile,expected_run_id=context['expected_run_id'],url=url+'/upload-other-tab',request_id=str(uuid.uuid4())))
    mcp.call('fury_close_tab',dict(profile=profile,expected_run_id=context['expected_run_id'],tab_id=context['tab_id'],confirmed=True))
    assert mcp.call('fury_use_upload_grant',args)==receipt, 'A consumed receipt remains readable after its old tab closed; no retarget or second upload'
    context['tab_id']=next_tab['opened']
    next_grant=grant()
    mcp.call('fury_use_upload_grant',{**use(next_grant),'request_id':args['request_id']},error=True)
    agent.call('page.upload',dict(**context,action='revoke',grant_id=next_grant['grant_id']))
    g=grant();agent.call('page.upload',dict(**context,action='revoke',grant_id=g['grant_id']))
    mcp.call('fury_use_upload_grant',use(g),error=True)
    g=grant();source.write_bytes(b'Changed original content')
    mcp.call('fury_use_upload_grant',use(g),error=True)
    source.write_bytes(payload)
    agent.call('page.upload',dict(**context,action='revoke',grant_id=g['grant_id']))
    page=read();unlabelled=next(e['n'] for e in page['elements'] if e.get('type')=='file' and not e['label'])
    unnamed=agent.call('page.upload',dict(**context,action='grant',snapshot_id=page['snapshot_id'],element=unlabelled,path=str(source),confirmed=True))
    mcp.call('fury_use_upload_grant',use(unnamed))
    page=read();assert next(e for e in page['elements'] if e['n']==unlabelled)['label']=='', 'The fallback label never exports a native file input fakepath or filename'
    assert str(source) not in json.dumps(page)
    g=grant();page=read()
    replacement=next(e['n'] for e in page['elements'] if e['label']=='Replace upload node')
    mcp.call('fury_click',dict(profile=profile,element=replacement))
    mcp.call('fury_use_upload_grant',use(g),error=True)
    agent.call('page.upload',dict(**context,action='revoke',grant_id=g['grant_id']))
    g=grant()
    mcp.call('fury_open_url',dict(profile=profile,url=url+'/upload-next-document'))
    mcp.call('fury_use_upload_grant',use(g),error=True)
    agent.call('page.upload',dict(**context,action='revoke',grant_id=g['grant_id']))
    # A grant to a normal text input and an oversized source both fail before selection.
    page=read()
    for element,path in [(next(e['n'] for e in page['elements'] if e.get('type')=='text'),source),
                         (file_element,agent.home)]:
        agent.call('page.upload',dict(**context,action='grant',snapshot_id=page['snapshot_id'],element=element,path=str(path),confirmed=True),error=True)
    oversized=agent.home/'oversized-upload.bin'
    with oversized.open('wb') as file:file.truncate(20*1024*1024+1)
    agent.call('page.upload',dict(**context,action='grant',snapshot_id=page['snapshot_id'],element=file_element,path=str(oversized),confirmed=True),error=True)
    g=grant();previous=use(g)
    mcp.call('fury_stop_profile',dict(profile=profile));mcp.call('fury_start_profile',dict(profile=profile,background=True))
    mcp.call('fury_use_upload_grant',previous,error=True)
    if cli_args.desktop:
        native(cli_args,agent,agent.home,dict(profile=profile,source=source,mcp=mcp))
    if not cli_args.upload_expiry:
        restarted,target=wait(ready_tab,'The new upload run restores its exact requested fixture tab',20)
        context['expected_run_id']=restarted['run_id']
        context['tab_id']=target['id']
        mcp.call('fury_select_tab',dict(profile=profile,tab_id=target['id'],expected_run_id=restarted['run_id']))
        stored=agent.call('page.upload',dict(**context,action='list'))['grants']
        for _ in range(20-len(stored)):grant()
        page=read()
        agent.call('page.upload',dict(**context,action='grant',snapshot_id=page['snapshot_id'],element=file_element,path=str(source),confirmed=True),error=True)
        assert len(agent.call('page.upload',dict(**context,action='list'))['grants'])==20
    if cli_args.upload_expiry:
        import tempfile
        temp=Path(tempfile.gettempdir());baseline=set(temp.glob('fury-upload-*'))
        context['expected_run_id']=mcp.call('fury_list_tabs',dict(profile=profile))['run_id']
        current=read();context['tab_id']=current['tab_id']
        g=grant();roots=set(temp.glob('fury-upload-*'))-baseline
        assert len(roots)==1 and next(iter(roots)).is_dir(),'One grant owns exactly one private snapshot directory'
        print('UPLOAD_EXPIRY: waiting for the actual five-minute independent timer; no metadata polling or shortened product TTL',flush=True)
        time.sleep(302)
        assert not any(p.exists() for p in roots),'Unused expiry releases actual bytes without a follow-up request'
        state=agent.call('page.upload',dict(**context,action='list'))
        assert next(v for v in state['grants'] if v['grant_id']==g['grant_id'])['state']=='expired'
        mcp.call('fury_use_upload_grant',use(g),error=True)
        print('UPLOAD_EXPIRY: PASS actual 300-second TTL; snapshot bytes reclaimed without another request; later status expired and MCP use rejected',flush=True)
    # SQLite is not the authorization store; no local filepath is persisted.
    for db in set(agent.home.glob('*.sqlite*')) | set(agent.home.glob('*.db*')):
        assert str(source).encode() not in db.read_bytes()
    print('MCP_UPLOAD_'+engine.upper()+': PASS explicit grant -> native selection -> independent exact file bytes; no path authority; UUID replay/two-client race; newer read retained; revoke/file-change/document/run/size/type guards; source and environment retained',flush=True)


def qualify_upload(mcp,agent,url,engine,overrides,proxy_id):
    """Native protocol qualification only; not an MCP upload authorization."""
    UPLOADS.clear()
    persona=agent.call('personas.list')[0]['id']
    profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='Upload protocol '+engine,notes='',tags=[],status='ready',persona_id=persona,fp_seed=7195,
        proxy_id=proxy_id,proxy=None,timezone='Etc/UTC',languages=['en'],overrides=overrides,start_urls=[url+'/upload-qualification'],allow_no_proxy=False,last_opened_at=None))['id']
    mcp.call('fury_start_profile',dict(profile=profile,background=True))
    folder=agent.home/'profiles'/profile
    if engine=='firefox':
        info=json.loads((folder/'WebDriverBiDiServer.json').read_text());endpoint=f"ws://127.0.0.1:{info['ws_port']}/session"
    else:
        port,path=(folder/'DevToolsActivePort').read_text().splitlines()[:2];endpoint=f'ws://127.0.0.1:{port}{path}'
    payload=b'Fury native upload fixture\x00\xff\r\n'+bytes(range(256))
    selected=agent.home/'fixture-upload.txt';selected.write_bytes(payload)
    package=Path(os.environ.get('FURY_PLAYWRIGHT',str(Path.home()/'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')))
    if os.name!='nt' and not package.exists():package=Path('/mnt/c/Users/Administrator/AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')
    code=r'''
const assert=require('node:assert/strict');
const [bundle,endpoint,engine,file]=process.argv.slice(1),WebSocket=require(bundle).ws,socket=new WebSocket(endpoint),pending=new Map();let next=0,session;
socket.on('message',raw=>{let value=JSON.parse(raw);if(pending.has(value.id)){let [resolve,reject]=pending.get(value.id);pending.delete(value.id);if(value.error||value.type==='error')reject(Error('Native upload protocol rejected '+(typeof value.error==='string'?value.error:'command')));else resolve(value.result)}});
const call=(method,params)=>new Promise((resolve,reject)=>{let id=++next;pending.set(id,[resolve,reject]);socket.send(JSON.stringify({id,method,params,...(session?{sessionId:session}:{})}))});
(async()=>{await new Promise((resolve,reject)=>{socket.once('open',resolve);socket.once('error',reject)});
try{
 if(engine==='firefox'){
  await call('session.new',{capabilities:{}});
  const tree=await call('browsingContext.getTree',{maxDepth:0}),context=tree.contexts.find(c=>c.url.endsWith('/upload-qualification')).context;
  const target={context,sandbox:'fury'};let node;
  for(let i=0;i<50;i++){node=await call('script.evaluate',{expression:"document.querySelector('#upload')",target,awaitPromise:true,resultOwnership:'none'});if(node.result?.sharedId)break;await new Promise(r=>setTimeout(r,100));}
  assert.ok(node.result.sharedId);await call('input.setFiles',{context,element:{sharedId:node.result.sharedId},files:[file]});
  const read=await call('script.evaluate',{expression:"({count:document.querySelector('#upload').files.length,size:document.querySelector('#upload').files[0]?.size})",target,awaitPromise:true,resultOwnership:'none'});
  assert.equal(read.type,'success');
 }else{
  const targets=await call('Target.getTargets',{}),target=targets.targetInfos.find(t=>t.url.endsWith('/upload-qualification'));
  assert.ok(target);session=(await call('Target.attachToTarget',{targetId:target.targetId,flatten:true})).sessionId;
  let node;
  for(let i=0;i<50;i++){node=await call('Runtime.evaluate',{expression:"document.querySelector('#upload')",returnByValue:false});if(node.result?.objectId)break;await new Promise(r=>setTimeout(r,100));}
  assert.ok(node.result.objectId);await call('DOM.setFileInputFiles',{objectId:node.result.objectId,files:[file]});
  const read=await call('Runtime.evaluate',{expression:"document.querySelector('#upload').files.length",returnByValue:true});assert.equal(read.result.value,1);
 }
 console.log('NATIVE_FILE_SELECTION: PASS');
}finally{if(engine==='firefox')await call('session.end',{});else if(session){const targetSession=session;session=undefined;await call('Target.detachFromTarget',{sessionId:targetSession});}socket.close();}
})().catch(error=>{console.error(String(error.message));socket.close();process.exitCode=1});
'''
    checked=subprocess.run(['node','-e',code,str(package.parent/'lib/utilsBundle.js'),endpoint,engine,str(selected)],capture_output=True,timeout=35)
    assert checked.returncode==0,checked.stderr.decode(errors='replace')[-800:]
    wait(lambda:bool(UPLOADS),'Native file selection reached the independent actual HTTP server',12)
    assert UPLOADS==[payload],'Exactly one native selection delivered the complete original binary file'
    print('UPLOAD_QUALIFICATION_'+engine.upper()+': PASS native '+('BiDi input.setFiles' if engine=='firefox' else 'CDP DOM.setFileInputFiles')+'; exact binary bytes observed by independent server; no generic file authority or MCP product claim',flush=True)


def credential_fill(mcp, agent, url, engine, overrides, proxy_id, args):
    """Actual native-only IPC and independently observed browser password writes."""
    CREDENTIAL_EVENTS.clear()
    persona = agent.call('personas.list')[0]['id']
    def create(name):
        return agent.call('profiles.upsert', dict(id='', project_id=None, name=name+' '+engine,
            notes='', tags=[], status='ready', persona_id=persona, fp_seed=7195, proxy_id=proxy_id,
            proxy=None, timezone='Etc/UTC', languages=['en'], overrides=overrides,
            start_urls=[url+'/credential-product'], allow_no_proxy=False, last_opened_at=None))['id']
    profile, peer = create('Credential main'), create('Credential peer')
    credential = dict(id='', profile_id=profile, label='Synthetic account', site=url,
        username='synthetic-user', password=CREDENTIAL_PASSWORD, totp=None, notes='retained')
    credential['id'] = agent.call('credentials.upsert', credential)['id']
    for id in (profile, peer): mcp.call('fury_start_profile', dict(profile=id, background=True))
    def page():
        return mcp.call('fury_read_page', dict(profile=profile))
    def click(label):
        snapshot = page()
        element = next(e['n'] for e in snapshot['elements'] if e['label'] == label)
        return mcp.call('fury_click', dict(profile=profile, element=element))
    def load(path='/credential-product'):
        mcp.call('fury_open_url', dict(profile=profile, url=url+path))
        wait(lambda:any(e['label']=='Focus password' for e in page()['elements']), 'Credential product fixture loaded')
    def context():
        snapshot = page()
        return dict(id=profile, tab_id=snapshot['tab_id'], expected_run_id=snapshot['run_id'])
    def run_native():
        def reset():
            load();click('Focus password')
        reset()
        target=context()
        tabs=agent.call('page.tabs',dict(id=profile,command=dict(action='list')))['tabs']
        native(args,agent,agent.home,credential=dict(profile=profile,engine=engine,reset=reset,inspect=inspect,
            tab_id=target['tab_id'],tab_count=len(tabs),tab_index=next(i for i,t in enumerate(tabs) if t['id']==target['tab_id']),
            edit=lambda:agent.call('credentials.upsert',credential)))
    def prepare():
        target = context()
        preview = agent.call('credentials.fill', {**target, 'command':dict(action='prepare', credential_id=credential['id'])})
        assert preview['status']=='pending' and preview['origin']==url and preview['frame']=='top'
        assert 0 < preview['expires_at_ms']-time.time()*1000 <= 30_100
        assert CREDENTIAL_PASSWORD not in json.dumps(preview) and 'synthetic-user' not in json.dumps(preview)
        return target, preview
    def use(target, preview, request=None, error=False):
        return agent.call('credentials.fill', {**target, 'command':dict(action='use', grant_id=preview['grant_id'],
            request_id=request or str(uuid.uuid4()), confirmed=True)}, error=error)
    def inspect():
        before = len(CREDENTIAL_EVENTS)
        click('Inspect credential state')
        result = wait(lambda:next((e for e in CREDENTIAL_EVENTS[before:] if e['kind']=='inspect'),None), 'Independent website state', 10)
        assert result['submits']==0 and result['messages']==0 and result['setterCalls']==0 and result['isolated'] and result['otherEmpty'], result
        return result
    load()
    if args.credentials_ui_only:
        mcp.call('fury_stop_profile',dict(profile=peer))
        run_native()
        return
    click('Focus password')
    target, preview = prepare()
    # No MCP alias, raw-method fallback or ordinary-form credential authority.
    assert mcp.request('tools/call', dict(name='credentials.fill', arguments={**target, 'command':dict(action='prepare', credential_id=credential['id'])}))['error']['code']==-32602
    snap = page(); password = next(e for e in snap['elements'] if e['label']=='Password')
    mcp.call('fury_set_form_field', dict(profile=profile, tab_id=snap['tab_id'], expected_run_id=snap['run_id'],
        snapshot_id=snap['snapshot_id'], element=password['n'], action='fill', text='ORDINARY_FORM_FIXTURE'), error=True)
    for changed in ({'id':peer}, {'tab_id':'missing-tab'}, {'expected_run_id':str(uuid.uuid4())}):
        use({**target, **changed}, preview, error=True)
    for command in (dict(action='use', grant_id=preview['grant_id'], request_id=str(uuid.uuid4()), confirmed=False),
                    dict(action='use', grant_id=preview['grant_id'], request_id=str(uuid.uuid4()), confirmed=True, password='INJECTED_SECRET')):
        agent.call('credentials.fill', {**target, 'command':command}, error=True)
    rid = str(uuid.uuid4())
    filled = use(target, preview, rid)
    assert filled['status']=='filled', filled
    assert CREDENTIAL_PASSWORD not in json.dumps(filled)
    assert use(target, preview, rid)==filled, 'Same request reads a receipt, never writes twice'
    use(target, preview, error=True)
    observed = inspect()
    assert observed['matches'] and observed['inputs']==1 and observed['changes']==1, observed
    # Close the real authenticated IPC client before reading its fill reply.
    # Retrying the exact id reads the original receipt, not another page write.
    load(); click('Focus password'); target, preview=prepare()
    rid=str(uuid.uuid4())
    request={**target,'command':dict(action='use',grant_id=preview['grant_id'],request_id=rid,confirmed=True)}
    with agent.connect() as stream:
        helpers['write_all'](stream,(json.dumps(dict(id=81,method='credentials.fill',params=request))+'\n').encode())
    def lost_reply():
        try:
            return agent.call('credentials.fill',request)
        except AssertionError as error:
            if str(error)=='profile.operationBusy':return None
            raise
    receipt=wait(lost_reply,'Lost client fill acknowledgement resolves to one receipt',15)
    assert receipt['status']=='filled',receipt
    assert use(target,preview,rid)==receipt
    state=inspect();assert state['matches'] and state['inputs']==1 and state['changes']==1,state
    # Revocation is exact, idempotent and never writes into the page.
    load(); click('Focus password'); target, preview=prepare()
    revoked=agent.call('credentials.fill', {**target,'command':dict(action='revoke',grant_id=preview['grant_id'])})
    assert revoked['status']=='revoked'
    use(target, preview, error=True)
    assert inspect()['empty']
    # Gecko sanitizes unsupported autocomplete tokens to an empty DOM property.
    # Reject a field already marked OTP/payment before creating any grant, not
    # just a later attribute change which would invalidate a descriptor anyway.
    for label in ('New password', 'Code field'):
        load(); click(label)
        agent.call('credentials.fill', {**context(), 'command':dict(action='prepare', credential_id=credential['id'])}, error=True, code='cred.fillTarget')
        state=inspect(); assert state['empty'] and state['inputs']==0 and state['changes']==0, (label,state)
    # Native one-shot write rejects every changed target before its setter runs.
    for label in ('Replace password', 'Change descriptor', 'New password', 'Code field', 'Read only password', 'Other', 'Focus embedded password', 'Move focus and return'):
        load(); click('Focus password'); target, preview=prepare(); click(label)
        rejected=use(target, preview)
        assert rejected['status']=='rejected', (label,rejected)
        state=inspect(); assert state['empty'] and state['inputs']==0 and state['changes']==0, (label,state)
    # Same-origin navigation retires the document, not just the URL label.
    load(); click('Focus password'); target, preview=prepare(); load('/credential-product?new-document')
    assert use(target, preview)['status']=='rejected'
    assert inspect()['empty']
    # An entirely different origin must not receive the original password.
    load(); click('Focus password'); target, preview=prepare()
    mcp.call('fury_open_url', dict(profile=profile,url=url.replace('mcp.forms.invalid','mcp.peer.invalid')+'/credential-product'))
    assert use(target, preview)['status']=='rejected'; assert inspect()['empty']
    # A wrong saved protocol/port/origin never creates a candidate.
    load(); click('Focus password')
    for site in (url+':81', url.replace('http:', 'https:'), url.replace('mcp.forms.invalid','mcp.peer.invalid')):
        agent.call('credentials.upsert', {**credential,'site':site})
        agent.call('credentials.fill', {**context(),'command':dict(action='prepare',credential_id=credential['id'])},error=True)
    agent.call('credentials.upsert', {**credential,'password':'LINE\nFIXTURE'})
    agent.call('credentials.fill', {**context(),'command':dict(action='prepare',credential_id=credential['id'])},error=True)
    agent.call('credentials.upsert', credential)
    assert inspect()['empty']
    # A sealed revision, even of an identical plaintext save, retires old consent.
    for change in ('identical-save','edit-back','delete-recreate'):
        load(); click('Focus password'); target, preview=prepare()
        if change=='edit-back': agent.call('credentials.upsert', {**credential,'password':'OTHER_FIXTURE'})
        if change=='delete-recreate': agent.call('credentials.delete',dict(profile_id=profile,id=credential['id']))
        agent.call('credentials.upsert',credential)
        assert use(target,preview)['status']=='rejected', change
        assert inspect()['empty']
    # Site event handlers are not grounds to retry a write or notify a new node.
    for label, key in (('Rewrite on input','rewritten'),('Replace on input','matches')):
        load();click(label);target,preview=prepare()
        assert use(target,preview)['status']=='unverified'
        state=inspect();assert state[key] and state['inputs']==1 and state['changes']==0, state
    # Expiry is exercised with the real production 30-second window.
    load();click('Focus password');target,preview=prepare()
    time.sleep(max(0,(preview['expires_at_ms']-time.time()*1000)/1000)+.3)
    use(target,preview,error=True);assert inspect()['empty']
    # A previous run id cannot be reused when the same profile reopens.
    mcp.call('fury_stop_profile',dict(profile=profile))
    mcp.call('fury_start_profile',dict(profile=profile,background=True))
    use(target,preview,error=True)
    mcp.call('fury_stop_profile',dict(profile=peer))
    if args.desktop:
        run_native()
    runtime=(agent.home/'runtime.log').read_text(encoding='utf-8',errors='replace')
    assert CREDENTIAL_PASSWORD not in runtime and 'INJECTED_SECRET' not in runtime
    assert agent.call('credentials.get',dict(profile_id=profile,id=credential['id']))['password']==CREDENTIAL_PASSWORD
    print('CREDENTIAL_FILL_'+engine.upper()+': PASS actual one-shot IPC/vault -> isolated browser setter; independent website value/event counts; exact owner/run/tab/origin/document/node/descriptor/focus; revoke/expiry/replay/sealed revision; no page messages/setter interception/submit/log or response secrets; ordinary sensitive form remains denied',flush=True)


def forms(mcp, agent, url, engine, overrides, proxy_id):
    FORM_EVENTS.clear()
    persona = agent.call('personas.list')[0]['id']
    def create(name):
        return agent.call('profiles.upsert', dict(id='',project_id=None,name=name,notes='',tags=[],status='ready',persona_id=persona,fp_seed=7195,
            proxy_id=proxy_id,proxy=None,timezone='Etc/UTC',languages=['en'],overrides=overrides,start_urls=[url+'/forms'],allow_no_proxy=False,last_opened_at=None))['id']
    profile,peer=create('Forms '+engine),create('Forms peer '+engine)
    for id in [profile,peer]:mcp.call('fury_start_profile',dict(profile=id,background=True))
    page=lambda:mcp.call('fury_read_page',dict(profile=profile))
    wait(lambda:any(e['label']=='Notes' for e in page()['elements']),'Actual ordinary form loaded')
    def field(snapshot,label):
        return next(e for e in snapshot['elements'] if e['label']==label)
    def arguments(snapshot,label,**kw):
        return dict(profile=profile,tab_id=snapshot['tab_id'],expected_run_id=snapshot['run_id'],snapshot_id=snapshot['snapshot_id'],element=field(snapshot,label)['n'],**kw)
    def set_field(snapshot,label,**kw):
        result=mcp.call('fury_set_form_field',arguments(snapshot,label,**kw))
        assert set(result)<= {'element','status','tab_id','run_id','engine'},result
        assert result['status'] in ['applied','unchanged'],result
        assert result['tab_id']==snapshot['tab_id'] and result['run_id']==snapshot['run_id']
        return result
    def observation(target,**expected):
        return wait(lambda:next((v for v in reversed(FORM_EVENTS) if v['target']==target and all(v[k]==value for k,value in expected.items())),None),'Independent actual HTTP form result '+target,12)
    snapshot=page()
    assert field(snapshot,'Country')['form']['actions']==['select']
    assert field(snapshot,'Agree')['form']['checked'] is False
    for secret in ['MCP_FORM_SECRET','MCP_CURRENT_SECRET','MCP_NEW_SECRET','MCP_OTP_SECRET']:
        assert secret not in json.dumps(snapshot), 'Secret field value leaked in '+','.join(str(e['n']) for e in snapshot['elements'] if secret in json.dumps(e))
    for label,value in [('Notes','line one\nline two \u4e2d\u6587 "quote"'),('Editor','editable text'),('Notes','')]:
        result=set_field(snapshot,label,action='fill',text=value);assert result['status']=='applied'
        key='editor' if label=='Editor' else 'notes'
        observation('editor' if label=='Editor' else 'notes',**{key:value})
    for values in [['sg'],['us']]:
        assert set_field(snapshot,'Country',action='select',values=values)['status']=='applied'
        observation('country',country=values[0])
    for values in [['a','b'],[]]:
        assert set_field(snapshot,'Regions',action='select',values=values)['status']=='applied'
        observation('regions',regions=values)
    for checked in [True,False]:
        assert set_field(snapshot,'Agree',action='check',checked=checked)['status']=='applied'
        observation('agree',agree=checked)
    set_field(snapshot,'Plan B',action='check',checked=True)
    observation('plan-b',planA=False,planB=True)
    # A matching target state returns without toggling or dispatching again.
    time.sleep(.2);before=len(FORM_EVENTS)
    for label,kwargs in [('Plan B',dict(action='check',checked=True)),('Agree',dict(action='check',checked=False)),('Notes',dict(action='fill',text='')),
                         ('Country',dict(action='select',values=['us'])),('Regions',dict(action='select',values=[]))]:
        assert set_field(snapshot,label,**kwargs)['status']=='unchanged'
    time.sleep(.2);assert len(FORM_EVENTS)==before
    # Rejected arguments and unsupported fields never emit input/change events.
    for label,kwargs in [('Country',dict(action='select',values=['blocked'])),('Country',dict(action='select',values=['us','sg'])),
        ('Regions',dict(action='select',values=['c'])),('Regions',dict(action='select',values=['a','a'])),
        ('Plan A',dict(action='check',checked=False)),('Read only',dict(action='fill',text='x')),('Disabled',dict(action='fill',text='x')),
        ('Upload',dict(action='fill',text='PRIVATE_FILE')),('Payment',dict(action='fill',text='PAYMENT_SECRET')),('Password',dict(action='fill',text='PASSWORD_SECRET')),
        ('Inert field',dict(action='fill',text='x')),('Custom checkbox',dict(action='check',checked=True)),
        ('Ambiguous options',dict(action='select',values=['x'])),('Notes',dict(action='fill',text='x',checked=True)),('Notes',dict(action='fill'))]:
        result=mcp.call('fury_set_form_field',arguments(snapshot,label,**kwargs),error=True)
        assert all(secret not in json.dumps(result) for secret in ['PRIVATE_FILE','PAYMENT_SECRET','PASSWORD_SECRET'])
    time.sleep(.2);assert len(FORM_EVENTS)==before
    newer=page()
    mcp.call('fury_set_form_field',arguments(snapshot,'Notes',action='fill',text='stale'),error=True)
    with Mcp(agent) as other:
        other.call('fury_read_page',dict(profile=profile))
    mcp.call('fury_set_form_field',arguments(newer,'Notes',action='fill',text='other client stale'),error=True)
    # Same labels/order are insufficient after an actual node replacement.
    for button in ['Replace notes node','Insert field','Change notes type']:
        snapshot=page()
        mcp.call('fury_click',dict(profile=profile,element=field(snapshot,button)['n']))
        mcp.call('fury_set_form_field',arguments(snapshot,'Notes',action='fill',text='stale replacement'),error=True)
    mcp.call('fury_open_url',dict(profile=profile,url=url+'/forms-fresh'))
    snapshot=page()
    result=mcp.call('fury_set_form_field',arguments(snapshot,'Rewritten',action='fill',text='requested text'))
    assert result['status']=='unverified',result
    assert 'requested text' not in json.dumps(result)
    result=mcp.call('fury_set_form_field',arguments(snapshot,'Handler replaced',action='fill',text='handler request'))
    assert result['status']=='unverified',result
    snapshot=page()
    # Same browser run but another exact tab or a new document rejects old references.
    other=mcp.call('fury_open_tab',dict(profile=profile,expected_run_id=snapshot['run_id'],url=url+'/forms-other',request_id=str(uuid.uuid4())))
    mcp.call('fury_set_form_field',{**arguments(snapshot,'Notes',action='fill',text='wrong tab'),'tab_id':other['opened']},error=True)
    mcp.call('fury_set_form_field',{**arguments(snapshot,'Notes',action='fill',text='wrong profile'),'profile':peer},error=True)
    mcp.call('fury_open_url',dict(profile=profile,tab_id=snapshot['tab_id'],expected_run_id=snapshot['run_id'],url=url+'/forms-navigation'))
    mcp.call('fury_set_form_field',arguments(snapshot,'Notes',action='fill',text='old document'),error=True)
    assert 'UNEXPECTED SUBMIT' not in page()['title']
    mcp.call('fury_stop_profile',dict(profile=profile))
    mcp.call('fury_start_profile',dict(profile=profile,background=True))
    mcp.call('fury_set_form_field',arguments(snapshot,'Notes',action='fill',text='old run'),error=True)
    assert all(v.get('notes') not in ['stale','other client stale','stale replacement','wrong tab','wrong profile','old document','old run'] for v in FORM_EVENTS)
    print('MCP_FORMS_'+engine.upper()+': PASS real text/clear/multiline/editable/select/multiselect/check/radio; independent HTTP readback; unchanged has no events; stale/DOM-replace/insert/type/document/tab/client/run rejected; disabled/readonly/secrets/files/options guarded; site rewrite unverified; no submit',flush=True)


def network(mcp, agent, url, engine, overrides, proxy_id):
    persona = agent.call('personas.list')[0]['id']
    def create(name, path):
        return agent.call('profiles.upsert', dict(id='', project_id=None, name=name, notes='', tags=[], status='ready',
            persona_id=persona, fp_seed=7195, proxy_id=proxy_id, proxy=None, timezone='Etc/UTC', languages=['en'],
            overrides=overrides, start_urls=[url+path], allow_no_proxy=False, last_opened_at=None))['id']
    profile, peer = create('Network '+engine, '/network-product'), create('Network peer '+engine, '/network-peer')
    raw = dict(id=profile, expected_run_id=str(uuid.uuid4()), tab_id='closed', sample_ms=500)
    agent.call('page.network', raw, error=True, code='err.pageNotOpen')
    assert not agent.call('status')['running'], 'Diagnostics never launches a closed browser'
    VISITED.discard('/network-product')
    NETWORK_READY.discard(('mcp.forms.invalid','/network-product'))
    ordinary = agent.call('profile.launch', dict(id=profile, cdp=False))
    wait(lambda:('mcp.forms.invalid','/network-product') in NETWORK_READY, 'Ordinary non-automation document completed its actual load',30)
    agent.call('page.network', {**raw, 'expected_run_id':ordinary['run_id']}, error=True, code='err.pageNoCdp')
    agent.call('profile.stop', dict(id=profile))
    NETWORK_READY.discard(('mcp.forms.invalid','/network-peer'))
    for id in (profile, peer):
        mcp.call('fury_start_profile', dict(profile=id, background=True))
    wait(lambda:('mcp.forms.invalid','/network-peer') in NETWORK_READY,
        'The actual peer top-level document completed load, not an early replaced renderer or another-origin frame',30)
    listing = mcp.call('fury_list_tabs', dict(profile=profile)); run = listing['run_id']
    target = next(tab['id'] for tab in listing['tabs'] if tab['url'].endswith('/network-product'))
    def peer_ready():
        value = mcp.call('fury_read_page', dict(profile=peer))
        return value['title']=='Network fixture' and 'Original page retained' in value['text']
    wait(peer_ready, 'The actual peer page has completed its initial document load',30)
    peer_listing = mcp.call('fury_list_tabs', dict(profile=peer))
    extra = mcp.call('fury_open_tab', dict(profile=profile, expected_run_id=run, request_id=str(uuid.uuid4()), url=url+'/network-peer'))['opened']
    args = dict(profile=profile, expected_run_id=run, tab_id=target, sample_ms=1500)
    mcp.call('fury_select_tab', dict(profile=profile, expected_run_id=run, tab_id=target))
    wait(lambda:mcp.call('fury_read_page',dict(profile=profile,expected_run_id=run,tab_id=target))['title']=='Network fixture',
        'The chosen network fixture document is really loaded, not a lazy restored tab',30)
    stored = agent.call('profiles.get', dict(id=profile))
    snapshot = mcp.call('fury_list_tabs', dict(profile=profile))
    for patch in (dict(sample_ms=499), dict(sample_ms=5001), dict(sample_ms='1500'), dict(headers={}), dict(path='PRIVATE_NETWORK_PATH')):
        response = mcp.call('fury_read_network', {**args, **patch}, error=True)
        assert 'PRIVATE_NETWORK_PATH' not in json.dumps(response)
    for patch in (dict(expected_run_id=str(uuid.uuid4())), dict(tab_id=peer_listing['tabs'][0]['id']), dict(tab_id='missing-tab')):
        mcp.call('fury_read_network', {**args, **patch}, error=True)
    agent.call('page.network', {**raw, 'expected_run_id':run, 'tab_id':target, 'body':'PRIVATE_NETWORK_BODY'}, error=True, code='page.networkArguments')
    result = mcp.call('fury_read_network', args)
    assert result['state']=='observed' and result['run_id']==run and result['tab_id']==target and result['engine']==engine, result
    assert result['requests']>0 and result['totals']['completed']>0 and result['totals']['failed']>0 and result['totals']['in_flight']>0, result
    assert {200, 302, 503} <= {group['status'] for group in result['groups']}, result
    assert {group['origin'] for group in result['groups']}=={url, url.replace('http:','https:'), 'http://mcp.wait.invalid'}, ('Other tabs/environments/third-party frames are outside the sample', result)
    assert result['observed_ms']>=1450 and result['observed_ms']<4500, result
    assert sum(result['totals'].values())==result['requests']
    assert sum(group['requests'] for group in result['groups'])==result['requests']
    for secret in ('NETWORK_QUERY_SECRET','NETWORK_AUTH_SECRET','NETWORK_BODY_SECRET','NETWORK_RESPONSE_SECRET',
                   'NETWORK_COOKIE_SECRET','NETWORK_HEADER_SECRET','NETWORK_REDIRECT_SECRET','/network-','ws://'):
        assert secret not in json.dumps(result), 'Diagnostic output contains forbidden request data'
    assert mcp.call('fury_list_tabs', dict(profile=profile))==snapshot, 'Explicit diagnostic does not change tab selection or focus'
    peer_after = mcp.call('fury_list_tabs', dict(profile=peer))
    assert peer_after==peer_listing, ('Peer state remains intact', peer_listing, peer_after)
    assert agent.call('profiles.get', dict(id=profile))==stored, 'No profile, proxy or fingerprint rewrite'
    actual = mcp.call('fury_read_page', dict(profile=profile, expected_run_id=run, tab_id=target))
    assert 'Original page retained' in actual['text'] and actual['url'].endswith('/network-product')
    cookies = agent.call('profile.cookies.export', dict(id=profile))['cookies']
    assert any(c['name']=='network_cookie' and c['value']=='NETWORK_COOKIE_SECRET' for c in cookies), 'Native Cookie value survives observation'
    NETWORK_READY.discard(('mcp.forms.invalid','/network-quiet'))
    mcp.call('fury_open_url', dict(profile=profile, expected_run_id=run, tab_id=target, url=url+'/network-quiet'))
    wait(lambda:('mcp.forms.invalid','/network-quiet') in NETWORK_READY,'The exact quiet document completed its load',30)
    mcp.call('fury_select_tab', dict(profile=profile, expected_run_id=run, tab_id=extra))
    background_snapshot = mcp.call('fury_list_tabs', dict(profile=profile))
    quiet = mcp.call('fury_read_network', {**args, 'sample_ms':500})
    assert quiet['state']=='no_activity' and quiet['requests']==0 and quiet['groups']==[], quiet
    # Repeat is another explicit bounded observation, not a replayed old buffer.
    repeated = mcp.call('fury_read_network', {**args, 'sample_ms':500})
    assert repeated['state']=='no_activity' and repeated['requests']==0
    assert mcp.call('fury_list_tabs', dict(profile=profile))==background_snapshot, 'An explicit background observation never changes selection or includes the selected tab traffic'
    closing = mcp.call('fury_open_tab', dict(profile=profile, expected_run_id=run, request_id=str(uuid.uuid4()), url=url+'/network-close'))['opened']
    if engine=='chromium':
        folder=agent.home/'profiles'/profile
        port,path=(folder/'DevToolsActivePort').read_text().splitlines()[:2]
        WS=runpy.run_path(str(HERE.parent/'core/verify/cdp.py'))['WS']
        with contextlib.closing(WS(f'ws://127.0.0.1:{port}{path}')) as observer:
            import concurrent.futures
            with concurrent.futures.ThreadPoolExecutor(1) as pool:
                future=pool.submit(mcp.call,'fury_read_network',{**args,'tab_id':closing,'sample_ms':3000},True)
                time.sleep(.7)
                assert observer.call('Target.closeTarget',dict(targetId=closing))['success']
                future.result(timeout=35)
    else:
        page = mcp.call('fury_read_page', dict(profile=profile, expected_run_id=run, tab_id=closing))
        close = next(item['n'] for item in page['elements'] if item.get('tag')=='button' and 'Close this diagnostic tab' in item['label'])
        mcp.call('fury_click', dict(profile=profile, expected_run_id=run, tab_id=closing, element=close))
        mcp.call('fury_read_network', {**args, 'tab_id':closing, 'sample_ms':500}, error=True)
    now = mcp.call('fury_list_tabs', dict(profile=profile))
    assert target in {tab['id'] for tab in now['tabs']} and closing not in {tab['id'] for tab in now['tabs']}, now
    assert now['selection_missing'], 'An externally closed diagnostic tab never retargets a surviving page'
    mcp.call('fury_stop_profile', dict(profile=profile))
    mcp.call('fury_start_profile', dict(profile=profile, background=True))
    mcp.call('fury_read_network', args, error=True)
    latest = mcp.call('fury_list_tabs', dict(profile=profile))
    assert latest['run_id']!=run
    selected = next(tab['id'] for tab in latest['tabs'] if tab['url'].endswith('/network-product'))
    mcp.call('fury_select_tab', dict(profile=profile, expected_run_id=latest['run_id'], tab_id=selected))
    wait(lambda:mcp.call('fury_read_page',dict(profile=profile,expected_run_id=latest['run_id'],tab_id=selected))['title']=='Network fixture',
        'Restarted fixture document really loaded',30)
    restarted = mcp.call('fury_read_network', {**args, 'expected_run_id':latest['run_id'], 'tab_id':selected, 'sample_ms':500})
    assert restarted['requests']>0 and restarted['run_id']==latest['run_id'], restarted
    print('MCP_NETWORK_'+engine.upper()+': PASS actual 200/503/redirect/transport-error/in-flight and empty/repeated windows; exact run/tab/peer/child-frame isolation; no URL/header/body/Cookie/raw-error disclosure; original page/data/selection retained; close/restart/strict IPC/MCP guards; no browser takeover', flush=True)


def disconnected_diagnostic_receipt(mcp, agent, kind, args, grant_args):
    """A disconnected IPC client is not proof of cancelling its server future."""
    def finished(value):
        if kind == 'har':
            return value.get('log', {}).get('_fury', {}).get('state') in ('complete', 'partial', 'no_activity')
        return value.get('state') in ('observed', 'limited', 'no_activity')
    profile = args['profile']
    target = dict(id=profile, expected_run_id=args['expected_run_id'], tab_id=args['tab_id'])
    method, tool = 'page.' + kind, 'fury_read_' + kind
    agent.call('profile.cookies.import', dict(id=profile, cookies=[dict(
        name='diagnostic_retained', value='owned-fixture-value', domain='mcp.forms.invalid', path='/',
        expires=int(time.time()) + 3600)]))
    cookies = agent.call('profile.cookies.export', dict(id=profile))['cookies']
    assert any(row['name']=='diagnostic_retained' for row in cookies)
    selected = mcp.call('fury_list_tabs', dict(profile=profile))['selected_tab']
    grant = agent.call(method, {**grant_args, **({'sample_ms':5000} if kind == 'har' else {})})
    read = {**target, 'action':'read', 'grant_id':grant['grant_id'], 'request_id':str(uuid.uuid4())}
    if kind == 'console':
        read['sample_ms'] = 5000

    def active():
        try:
            agent.call(method, {**target, 'action':'list'})
        except AssertionError as error:
            if str(error) == 'profile.operationBusy':
                return True
            raise
        return False

    with agent.connect() as stream:
        helpers['write_all'](stream, (json.dumps(dict(id=82, method=method, params=read)) + '\n').encode())
        # Yield the initial dispatch turn so the probing list does not win
        # its lease first. Only the observed busy response proves readiness.
        time.sleep(.1)
        try:
            wait(active, 'The original diagnostic owns its profile operation before client disconnect', 10)
        except AssertionError as error:
            original = json.loads(stream.readline())
            raise AssertionError('Diagnostic barrier missed; original response code=' +
                                 str(original.get('code', 'none')) + '; state=' +
                                 str(original.get('ok', {}).get('state', 'none'))) from error

    def receipt():
        try:
            return agent.call(method, read)
        except AssertionError as error:
            if str(error) == 'profile.operationBusy':
                return None
            raise

    result = wait(receipt, 'The disconnected diagnostic resolves to its original receipt', 30)
    assert finished(result), 'Normal client disconnect still allows the bounded server operation to finish'
    replay = {key:value for key,value in read.items() if key not in ('id', 'action')}
    replay['profile'] = profile
    assert mcp.call(tool, replay) == result
    mcp.call(tool, {**replay, 'request_id':str(uuid.uuid4())}, error=True)
    assert agent.call('profile.cookies.export', dict(id=profile))['cookies'] == cookies
    assert mcp.call('fury_list_tabs', dict(profile=profile))['selected_tab'] == selected
    assert mcp.call('fury_read_page', dict(profile=profile, expected_run_id=target['expected_run_id'], tab_id=target['tab_id']))['tab_id'] == target['tab_id']
    fresh = agent.call(method, {**grant_args, **({'sample_ms':1000} if kind == 'har' else {})})
    next_read = {**replay, 'grant_id':fresh['grant_id'], 'request_id':str(uuid.uuid4())}
    if kind == 'console':
        next_read['sample_ms'] = 1000
    assert finished(mcp.call(tool, next_read))
    print('MCP_' + kind.upper() + '_DISCONNECT_' + result['engine'].upper() +
          ': PASS live-operation client close; exact original receipt/no-recapture; independent new grant; original run/tab/selection/Cookie session retained', flush=True)


def console(mcp, agent, url, engine, overrides, proxy_id):
    persona = agent.call('personas.list')[0]['id']
    profile = agent.call('profiles.upsert', dict(id='', project_id=None, name='Console '+engine,
        notes='CONSOLE_NOTE_SECRET', tags=[], status='ready', persona_id=persona, fp_seed=7196,
        proxy_id=proxy_id, proxy=None, timezone='Etc/UTC', languages=['en'],
        overrides=overrides, start_urls=[url+'/console-product'], allow_no_proxy=False, last_opened_at=None))['id']
    started = mcp.call('fury_start_profile', dict(profile=profile, background=True))
    listing = mcp.call('fury_list_tabs', dict(profile=profile)); run = listing['run_id']
    tab = next(row['id'] for row in listing['tabs'] if row['url'].endswith('/console-product'))
    wait(lambda: mcp.call('fury_read_page',dict(profile=profile,expected_run_id=run,tab_id=tab))['title']=='Console fixture',
        'The actual console fixture document finished loading',30)
    assert started['page_tools'] and started['run_id']==run
    args=dict(profile=profile,expected_run_id=run,tab_id=tab,grant_id=str(uuid.uuid4()),request_id=str(uuid.uuid4()),sample_ms=3000)
    denied=mcp.call('fury_read_console',args,error=True)
    assert denied['isError'], denied
    grant=agent.call('page.console',dict(id=profile,expected_run_id=run,tab_id=tab,action='grant',confirmed=True))
    args['grant_id']=grant['grant_id']
    other=mcp.call('fury_open_tab',dict(profile=profile,expected_run_id=run,request_id=str(uuid.uuid4()),url=url+'/console-product'))['opened']
    selected_before=mcp.call('fury_list_tabs',dict(profile=profile))['selected_tab']
    mcp.call('fury_read_console',{**args,'tab_id':other,'request_id':str(uuid.uuid4())},error=True)
    first=mcp.call('fury_read_console',args)
    assert first['state']=='observed' and first['engine']==engine and first['tab_id']==tab and first['run_id']==run,first
    serialized=json.dumps(first)
    assert 'console-safe-output' in serialized and 'password=[redacted]' in serialized, first
    assert all(secret not in serialized for secret in ('CONSOLE_PASSWORD_SECRET', 'CONSOLE_NOTE_SECRET', 'CONSOLE_AUTH_SENTINEL')), 'Known secret assignment and authorization formats are redacted on the actual browser path'
    replay=mcp.call('fury_read_console',args)
    assert replay==first, 'The same grant/request id returns its original read-once receipt'
    mcp.call('fury_read_console',{**args,'sample_ms':500},error=True)
    assert mcp.call('fury_read_console',args)==first, 'A changed-duration rejection preserves the original receipt'
    mcp.call('fury_read_console',{**args,'request_id':str(uuid.uuid4())},error=True)
    assert 'fury_read_console' in mcp.used
    assert mcp.call('fury_list_tabs',dict(profile=profile))['selected_tab']==selected_before
    disconnected_diagnostic_receipt(mcp, agent, 'console', args,
        dict(id=profile, expected_run_id=run, tab_id=tab, action='grant', confirmed=True))
    for route,title,state in (('/console-long','Console large fixture','limited'),('/console-empty','Console empty fixture','no_activity')):
        mcp.call('fury_open_url',dict(profile=profile,expected_run_id=run,tab_id=tab,url=url+route))
        wait(lambda:mcp.call('fury_read_page',dict(profile=profile,expected_run_id=run,tab_id=tab))['title']==title,
             'The exact console regression document finished loading',30)
        grant=agent.call('page.console',dict(id=profile,expected_run_id=run,tab_id=tab,action='grant',confirmed=True))
        # The exact observed tab deliberately stays unselected. Firefox may
        # throttle that tab's timers to one second; do not assume a 100 ms
        # fixture timer will fire inside a 500 ms sample in a real browser.
        sample_ms=5000 if state=='limited' else 500
        result=mcp.call('fury_read_console',{**args,'grant_id':grant['grant_id'],'request_id':str(uuid.uuid4()),'sample_ms':sample_ms})
        assert result['state']==state, f"{engine}/{route}: expected {state}, got {result['state']}; entries={len(result.get('entries',[]))}, text_bytes={result.get('text_bytes')}, observed_ms={result.get('observed_ms')}"
        encoded=[entry['text'].encode('utf-8') for entry in result['entries']]
        assert all(len(value)<=4096 for value in encoded) and sum(map(len,encoded))<=100000
        assert result['text_bytes']==sum(map(len,encoded)) and result['entry_text_limit']==4096
        assert result['count']==sum(len(entry['text']) for entry in result['entries'])
        assert mcp.call('fury_list_tabs',dict(profile=profile))['selected_tab']==selected_before
    print('MCP_CONSOLE_'+engine.upper()+': PASS exact desktop IPC grant; no-grant/cross-tab/second-request/changed-duration rejection; identical replay; spaced/auth/structured-value redaction; UTF-8 clipping marked limited; empty sample; unchanged browser selection',flush=True)


def har(mcp, agent, url, engine, overrides, proxy_id):
    persona=agent.call('personas.list')[0]['id']
    profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='HAR '+engine,notes='HAR_NOTE_SECRET',tags=[],status='ready',
        persona_id=persona,fp_seed=7210,proxy_id=proxy_id,proxy=None,timezone='Etc/UTC',languages=['en'],overrides=overrides,
        start_urls=[url+'/har-product'],allow_no_proxy=False,last_opened_at=None))['id']
    started=mcp.call('fury_start_profile',dict(profile=profile,background=True))
    listing=mcp.call('fury_list_tabs',dict(profile=profile));run=listing['run_id']
    tab=next(row['id'] for row in listing['tabs'] if row['url'].endswith('/har-product'))
    wait(lambda:mcp.call('fury_read_page',dict(profile=profile,expected_run_id=run,tab_id=tab))['title']=='HAR fixture',
        'The actual HAR fixture document finished loading',30)
    assert started['page_tools'] and started['run_id']==run
    before=len(HAR_POSTS)
    wait(lambda:len(HAR_POSTS)>before,'The HAR fixture issued its independent POST request')
    fields=dict(request_headers=True,response_headers=True,request_body=True,response_body=True)
    grant_args=dict(id=profile,expected_run_id=run,tab_id=tab,action='grant',fields=fields,sample_ms=2000,confirmed=True)
    agent.call('page.har',{**grant_args,'confirmed':False},error=True,code='page.harConsent')
    grant=agent.call('page.har',grant_args)
    args=dict(profile=profile,expected_run_id=run,tab_id=tab,grant_id=grant['grant_id'],request_id=str(uuid.uuid4()))
    mcp.call('fury_read_har',{**args,'fields':fields},error=True)
    mcp.call('fury_read_har',{**args,'tab_id':str(uuid.uuid4()),'request_id':str(uuid.uuid4())},error=True)
    selected_before=mcp.call('fury_list_tabs',dict(profile=profile))['selected_tab']
    result=mcp.call('fury_read_har',args)
    assert result['log']['_fury']['state'] in ('complete','partial'),result
    assert result['grant_id']==grant['grant_id'] and result['engine']==engine and result['tab_id']==tab and result['run_id']==run,result
    rows=result['log']['entries']
    matching=[row for row in rows if '/har-probe?' in row['request']['url']]
    assert matching, result
    entry=matching[0]
    assert any(h['name'].lower()=='x-har-request' and h['value']=='HAR_REQUEST_HEADER_SECRET' for h in entry['request']['headers']),entry
    assert any(h['name'].lower()=='x-har-response' and h['value']=='HAR_RESPONSE_HEADER_SECRET' for h in entry['response']['headers']),entry
    assert entry['request']['postData']['text']=='HAR_REQUEST_BODY_SECRET',entry
    assert entry['response']['content']['text']=='HAR_RESPONSE_BODY_SECRET',entry
    assert 'HAR_QUERY_SECRET' in entry['request']['url']
    serialized=json.dumps(result)
    assert 'HAR_NOTE_SECRET' not in serialized
    assert mcp.call('fury_read_har',args)==result,'The same grant/request id replays the exact in-memory receipt'
    mcp.call('fury_read_har',{**args,'request_id':str(uuid.uuid4())},error=True)
    before=len(HAR_POSTS)
    wait(lambda:len(HAR_POSTS)>before,'A second, separately confirmed HAR sample has fresh requests')
    selected_fields=dict(request_headers=True,response_headers=False,request_body=False,response_body=False)
    grant2=agent.call('page.har',{**grant_args,'fields':selected_fields,'sample_ms':1000})
    partial_fields=mcp.call('fury_read_har',{**args,'grant_id':grant2['grant_id'],'request_id':str(uuid.uuid4())})
    entry2=next(row for row in partial_fields['log']['entries'] if '/har-probe?' in row['request']['url'])
    assert any(h['name'].lower()=='x-har-request' and h['value']=='HAR_REQUEST_HEADER_SECRET' for h in entry2['request']['headers'])
    assert not any(h['name'].lower()=='x-har-response' for h in entry2['response']['headers'])
    assert 'postData' not in entry2['request'] and 'text' not in entry2['response']['content']
    assert mcp.call('fury_list_tabs',dict(profile=profile))['selected_tab']==selected_before
    disconnected_diagnostic_receipt(mcp, agent, 'har', args, grant_args)
    print('MCP_HAR_'+engine.upper()+': PASS exact run/tab desktop IPC grant; selected URL/headers/bodies; no MCP field expansion; cross-tab/no-grant/second-use rejection; same-request replay; unchanged selection',flush=True)


def tabs(mcp, agent, url, engine, overrides):
    import concurrent.futures
    persona = agent.call('personas.list')[0]['id']
    def create(name, path):
        return agent.call('profiles.upsert', dict(id='', project_id=None, name=name, notes='TAB_NOTE_SECRET', tags=[], status='ready', persona_id=persona, fp_seed=7195,
            proxy_id=None, proxy=None, timezone='Etc/UTC', languages=['en'], overrides=overrides, start_urls=[url + path], allow_no_proxy=True, last_opened_at=None))['id']
    profile, peer = create('Tabs '+engine, '/original'), create('Peer '+engine, '/peer')
    mcp.call('fury_list_tabs', dict(profile=profile), error=True)
    VISITED.discard('/original')
    agent.call('profile.launch', dict(id=profile, cdp=False))
    wait(lambda:'/original' in VISITED,'The normal no-debugger browser reached its own fixture page')
    mcp.call('fury_list_tabs', dict(profile=profile), error=True)
    agent.call('profile.stop', dict(id=profile))
    for id in [profile, peer]:mcp.call('fury_start_profile', dict(profile=id, background=True))
    listing = lambda id=profile:mcp.call('fury_list_tabs', dict(profile=id))
    initial = listing(); run = initial['run_id']; original = next(tab['id'] for tab in initial['tabs'] if tab['url'].endswith('/original'))
    wait(lambda:any(tab['url']==url+'/peer' and (engine=='firefox' or tab['title']=='MCP fixture') for tab in listing(peer)['tabs']),
         'The peer tab has its actual fixture document before the first page evaluation',30)
    wait(lambda:'MCP browser verified' in mcp.call('fury_read_page',dict(profile=peer))['text'],'The peer browser finished its original page load')
    peer_before = listing(peer); before = agent.call('profiles.get', dict(id=profile))
    mutate = lambda name, **kw:mcp.call(name, dict(profile=profile, expected_run_id=run, **kw))
    new_args = dict(profile=profile, expected_run_id=run, url=url+'/second?token=TAB_QUERY_SECRET#TAB_FRAGMENT_SECRET', request_id=str(uuid.uuid4()))
    created = mcp.call('fury_open_tab', new_args); target = created['opened']; assert created['load_state']=='ready', created
    assert mcp.call('fury_open_tab', new_args)==created
    mcp.call('fury_open_tab', {**new_args, 'url':url+'/different'}, error=True)
    snapshot = listing(); assert len(snapshot['tabs'])==len(initial['tabs'])+1
    assert all(secret not in json.dumps(snapshot) for secret in ['TAB_QUERY_SECRET','TAB_FRAGMENT_SECRET','TAB_NOTE_SECRET','ws://'])
    read = lambda **kw:mcp.call('fury_read_page', dict(profile=profile, **kw))
    page = read(); assert page['tab_id']==target and '/second' in page['url']
    field = next(item['n'] for item in page['elements'] if item.get('tag')=='input')
    button = next(item['n'] for item in page['elements'] if item.get('tag')=='button')
    mcp.call('fury_type', dict(profile=profile, text='SECOND TAB UPDATED', element=field))
    if engine=='chromium':
        folder=agent.home/'profiles'/profile
        port,path=(folder/'DevToolsActivePort').read_text().splitlines()[:2]
        WS=runpy.run_path(str(HERE.parent/'core/verify/cdp.py'))['WS']
        with contextlib.closing(WS(f'ws://127.0.0.1:{port}{path}')) as observer:
            session=observer.call('Target.attachToTarget',dict(targetId=target,flatten=True))['sessionId']
            state=observer.call('Runtime.evaluate',dict(expression="({value:document.querySelector('#message').value,active:document.activeElement.id,focused:document.hasFocus(),rect:document.querySelector('#message').getBoundingClientRect().toJSON()})",returnByValue=True),session=session)['result']['value']
            observer.call('Target.detachFromTarget',dict(sessionId=session))
        assert state['value']=='SECOND TAB UPDATED', ('Native typed field/focus observer',state)
    mcp.call('fury_click', dict(profile=profile, element=button))
    after=read()
    assert 'SECOND TAB UPDATED' in after['text'], ('Exact tab form readback',engine,after)
    mutate('fury_select_tab', tab_id=original); assert 'SECOND TAB UPDATED' not in read()['text']
    explicit = read(tab_id=target, expected_run_id=run); assert 'SECOND TAB UPDATED' in explicit['text']
    assert read()['tab_id']==original, 'An explicitly targeted read does not silently change the selected tab'
    shot = mcp.call('fury_screenshot', dict(profile=profile, tab_id=target, expected_run_id=run)); assert shot[1]['type']=='image'
    mutate('fury_select_tab', tab_id=original)
    mcp.call('fury_close_tab', dict(profile=profile, expected_run_id=run, tab_id=target, confirmed=False), error=True)
    mcp.call('fury_close_tab', dict(profile=peer, expected_run_id=peer_before['run_id'], tab_id=target, confirmed=True), error=True)
    assert listing(peer)==peer_before, (peer_before, listing(peer))
    mutate('fury_close_tab', tab_id=target, confirmed=True); assert read()['tab_id']==original
    mcp.call('fury_read_page', dict(profile=profile, tab_id=target, expected_run_id=run), error=True)
    # A closed creation receipt remains its original receipt, not a new tab.
    assert mcp.call('fury_open_tab', new_args)==created
    assert len(listing()['tabs'])==len(initial['tabs'])
    invalid = dict(profile=profile, expected_run_id=run, request_id=str(uuid.uuid4()))
    for address in ['about:config','file:///PRIVATE_FIXTURE','javascript:alert(1)','http://u:URL_SECRET@127.0.0.1/']:
        result=mcp.call('fury_open_tab', {**invalid,'url':address}, error=True)
        assert 'URL_SECRET' not in json.dumps(result)
    assert len(listing()['tabs'])==len(initial['tabs'])
    # Independent stdio clients race the same real IPC operation and UUID.
    concurrent_args = {**new_args,'url':url+'/concurrent','request_id':str(uuid.uuid4())}
    with Mcp(agent) as other, concurrent.futures.ThreadPoolExecutor(2) as pool:
        def attempt(client):return client.request('tools/call',dict(name='fury_open_tab',arguments=concurrent_args))['result']
        outcomes=list(pool.map(attempt,[mcp,other]))
    assert any(not result['isError'] for result in outcomes)
    winner=mcp.call('fury_open_tab', concurrent_args)
    assert len(listing()['tabs'])==len(initial['tabs'])+1
    mutate('fury_select_tab',tab_id=winner['opened'])
    # Close from an independent native protocol session, not Fury's selection.
    folder=agent.home/'profiles'/profile
    if engine=='firefox':
        page=read();close=next(item['n'] for item in page['elements'] if item.get('tag')=='button' and 'Close this page' in item['label'])
        mcp.call('fury_click',dict(profile=profile,element=close))
        print('GECKO_PAGE_OWN_CLOSE: actual page click/window.close, not the tab manager close command',flush=True)
    else:
        port,path=(folder/'DevToolsActivePort').read_text().splitlines()[:2]
        WS=runpy.run_path(str(HERE.parent/'core/verify/cdp.py'))['WS']
        with contextlib.closing(WS(f'ws://127.0.0.1:{port}{path}', timeout=35)) as observer:
            assert observer.call('Target.closeTarget', dict(targetId=winner['opened']))['success']
        print('NATIVE_EXTERNAL_CLOSE: PASS independent CDP connection', flush=True)
    wait(lambda:listing()['selection_missing'],'Externally closed selected tab is reported missing')
    mcp.call('fury_read_page',dict(profile=profile),error=True)
    assert len(listing()['tabs'])==len(initial['tabs'])
    mutate('fury_select_tab',tab_id=original)
    for tab in listing()['tabs']:
        if tab['id']!=original:mutate('fury_close_tab',tab_id=tab['id'],confirmed=True)
    mcp.call('fury_close_tab',dict(profile=profile,expected_run_id=run,tab_id=original,confirmed=True),error=True)
    assert len(listing()['tabs'])==1 and read()['tab_id']==original
    assert listing(peer)==peer_before
    mcp.call('fury_stop_profile',dict(profile=profile));mcp.call('fury_start_profile',dict(profile=profile,background=True))
    def restored():
        current=listing()
        # BiDi getTree does not include document titles; only CDP does.
        return current if current['tabs'] and (engine=='firefox' or all(tab['title']=='MCP fixture' for tab in current['tabs'])) else None
    new_run=wait(restored,'Restored tabs finish their actual document load before checking rejected old-run commands',30)
    assert new_run['run_id']!=run
    mcp.call('fury_open_tab',new_args,error=True)
    mcp.call('fury_close_tab',dict(profile=profile,expected_run_id=run,tab_id=original,confirmed=True),error=True)
    after_rejected=listing()
    assert after_rejected==new_run, (new_run,after_rejected)
    failure_args=dict(profile=profile,expected_run_id=new_run['run_id'],url='http://127.0.0.1:1/fixture-unavailable',request_id=str(uuid.uuid4()))
    failure=mcp.call('fury_open_tab',failure_args)
    assert failure['load_state'] in ('load_failed','not_ready') and failure['opened'], 'A failed load reports its already-created tab, not ready or a retryable fresh creation'
    failed_snapshot=listing();assert mcp.call('fury_open_tab',failure_args)==failure
    assert {tab['id'] for tab in listing()['tabs']}=={tab['id'] for tab in failed_snapshot['tabs']},'Retrying failed navigation creates no extra target; page title may finish loading independently'
    after=agent.call('profiles.get',dict(id=profile))
    assert all(after[k]==before[k] for k in ['name','notes','fp_seed','overrides','proxy_id'])
    if engine=='firefox':
        mcp.call('fury_read_page',dict(profile=profile))
        agent.call('profile.cookies.export',dict(id=profile))
        assert listing()['run_id']==new_run['run_id'],'Original cookie service coexists with the retained native page session'
    assert TAB_TOOLS <= mcp.used
    print('MCP_TABS_'+engine.upper()+': PASS actual list/open/select/close; exact default/explicit tab form+image; cross-profile and privileged-page refusal; consent/last-tab guards; UUID replay/conflict/two-client race; external close never retargets; old-run reject; identities/peer retained',flush=True)


def run_fixture(args):
    assert args.agent.is_file() and args.core.is_file(), 'Reuse the actual agent and browser executable, not their parent directory'
    with helpers['fixture_home']('fury-mcp-') as name, origin() as url, contextlib.ExitStack() as resources:
        home = Path(name)
        engines=[('chromium',{})]
        if args.gecko_root:
            manifest=resources.enter_context(helpers['fixture_core'](home,args.gecko_root))
            engines.append(('firefox',dict(core_version=manifest['version'])))
        agent = helpers['Agent'](args.agent.resolve(), args.core.resolve(), home)
        agent.start()
        try:
            print('MCP_AGENT_SHA256', hashlib.sha256(args.agent.read_bytes()).hexdigest(), flush=True)
            form_proxy = None
            if args.desktop or args.credentials_only or args.page_regression or args.forms_only or args.upload_qualify or args.uploads_only or args.network_only or args.console_only or args.har_only:
                # Normal website traffic must use the existing owned route.
                # The production relay deliberately rejects page POSTs to loopback.
                proxy=resources.enter_context(helpers['serve'](helpers['proxy']('forms-user','forms-secret',
                    {**{host+':80':('127.0.0.1',int(url.rsplit(':',1)[1])) for host in ('mcp.forms.invalid','mcp.peer.invalid','mcp.wait.invalid')},
                     'mcp.forms.invalid:443':('127.0.0.1',int(url.rsplit(':',1)[1]))})))
                form_proxy=agent.call('proxies.upsert',dict(id='',name='Owned form fixture route',kind='http',
                    host='127.0.0.1',port=proxy.server_address[1],username='forms-user',password='forms-secret'))['id']
            if args.gecko_archive:
                agent.call('core.installVersion',dict(version='camoufox-159.0-beta.43',path=str(args.gecko_archive.resolve())))
                def installed():
                    state=agent.call('core.downloadStatus');assert state['stage']!='error',state
                    return state['stage']=='complete'
                wait(installed,'Reuse verified local Gecko archive',180)
                engines.append(('firefox',dict(core_version='camoufox-159.0-beta.43')))
            if args.credentials_only or args.page_regression or args.tabs_only or args.forms_only or args.upload_qualify or args.uploads_only or args.network_only or args.console_only or args.har_only:
                for engine,overrides in engines:
                    if args.upload_expiry and engine!='chromium':continue
                    modes = ('network','forms','uploads','tabs','console','har') if args.page_regression else (
                        'credentials' if args.credentials_only else 'har' if args.har_only else 'console' if args.console_only else 'network' if args.network_only else 'uploads' if args.uploads_only else
                        'qualify' if args.upload_qualify else 'forms' if args.forms_only else 'tabs',)
                    for mode in modes:
                        with Mcp(agent) as mcp:
                            catalog = {tool['name'] for tool in mcp.request('tools/list')['result']['tools']}
                            assert TAB_TOOLS <= catalog
                            if mode=='credentials':
                                credential_fill(mcp,agent,'http://mcp.forms.invalid',engine,overrides,form_proxy,args)
                            elif mode=='network':
                                assert NETWORK_TOOLS <= catalog, 'AG09 network diagnostic tool is absent from the real catalog'
                                network(mcp,agent,'http://mcp.forms.invalid',engine,overrides,form_proxy)
                            elif mode=='console':
                                assert CONSOLE_TOOLS <= catalog, 'AG09 console diagnostic tool is absent from the real catalog'
                                console(mcp,agent,'http://mcp.forms.invalid',engine,overrides,form_proxy)
                            elif mode=='har':
                                assert HAR_TOOLS <= catalog, 'AG09 HAR capture tool is absent from the real catalog'
                                har(mcp,agent,'http://mcp.forms.invalid',engine,overrides,form_proxy)
                            elif mode=='uploads':
                                assert UPLOAD_TOOLS <= catalog
                                uploads(mcp,agent,'http://mcp.forms.invalid',engine,overrides,form_proxy,args)
                            elif mode=='qualify':
                                qualify_upload(mcp,agent,'http://mcp.forms.invalid',engine,overrides,form_proxy)
                            elif mode=='forms':
                                assert FORM_TOOLS <= catalog, 'AG09 form-field tool is absent from the real catalog'
                                forms(mcp,agent,'http://mcp.forms.invalid',engine,overrides,form_proxy)
                            else:
                                tabs(mcp,agent,url,engine,overrides)
                        rows=agent.call('profiles.list');assert len([p for p in rows if p['running']])==(1 if mode in ('qualify','uploads','console','har','credentials') else 2),'Disconnecting stdio preserves all borrowed browsers'
                        for profile in rows:
                            if profile['running']:agent.call('profile.stop',dict(id=profile['id']))
                return home
            if args.native_only:
                assert args.desktop, 'Native-only acceptance requires the actual desktop executable'
                for engine,overrides in engines:
                    native(args, agent, home, url='http://mcp.forms.invalid', proxy_id=form_proxy, engine=engine, overrides=overrides)
                return home
            with Mcp(agent) as mcp:
                init = mcp.request('initialize', dict(protocolVersion='2025-03-26', capabilities={}, clientInfo=dict(name='fury-acceptance', version='1')))
                assert init['result']['protocolVersion'] == '2025-03-26'
                assert 'fury_read_page' in init['result']['instructions']
                mcp.send(dict(jsonrpc='2.0', method='notifications/initialized'))
                assert mcp.request('ping')['result'] == {}, 'Notification produces no extra response'
                tools = mcp.request('tools/list')['result']['tools']
                assert len(tools)==TOOL_COUNT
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
                proxy_id = imported['saved'][0]['id']
                assert any(proxy['id']==proxy_id for proxy in proxies),'The newly imported proxy is listed by its own identity'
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
                wait(lambda:mcp.call('fury_read_page',dict(profile=ids[0]))['title']=='MCP fixture', 'Initial MCP website document is actually available before another navigation',30)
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
                    for engine,overrides in engines:
                        native(args, agent, home, url='http://mcp.forms.invalid', proxy_id=form_proxy, engine=engine, overrides=overrides)
        except BaseException:
            if args.credentials_only or args.page_regression or args.tabs_only or args.forms_only or args.upload_qualify or args.uploads_only or args.network_only or args.console_only or args.har_only:
                source=home/'runtime.log'
                if source.exists():(HERE.parent/'dist-win'/('mcp-'+('page-regression' if args.page_regression else 'credentials' if args.credentials_only else 'har' if args.har_only else 'console' if args.console_only else 'network' if args.network_only else 'upload' if args.uploads_only else 'forms' if args.forms_only else 'tabs')+'-'+os.name+'-failure-runtime.log')).write_bytes(source.read_bytes()[-32768:])
            if args.native_only:
                sources=[home/name for name in ('native.log','native-processes.log') if (home/name).exists()]
                if sources:
                    evidence=native_failure_evidence(home)
                    (HERE.parent/'dist-win'/('mcp-native-'+os.name+'-failure-desktop.log')).write_text(evidence,encoding='utf-8')
            raise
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
                if args.page_regression:
                    # Preserve fixed-category shutdown evidence, never the full
                    # page/proxy log. A successful protocol reply is distinct
                    # from the following process-exit observation.
                    import re
                    lines=(home/'runtime.log').read_text(encoding='utf-8',errors='replace').splitlines()
                    summaries=[]
                    for line in lines:
                        clean=re.sub(r'\x1b\[[0-9;]*m','',line)
                        if 'protocol_close=' not in clean:continue
                        fields={key:json.loads(re.search(r'\b'+key+r'=([^ ]+)',clean).group(1)) for key in ('protocol_close','protocol_close_ms','close_ms','asked')}
                        fields['exit']='normal' if 'browser closed' in clean else 'forced' if 'was terminated' in clean else 'unknown'
                        summaries.append(fields)
                    (HERE.parent/'dist-win'/('close-lifecycle-compound-'+os.name+'.json')).write_text(json.dumps(summaries,indent=2)+'\n',encoding='utf-8')
    return home


def run(args):
    home=run_fixture(args)
    assert not home.exists(), 'Owned MCP fixture reclaimed after all consumers exit'
    print('MCP_CLEANUP: PASS owned stdio process, browser, agent and scratch reclaimed', flush=True)


def schedules(mcp, agent, profile, url):
    def task(id):
        return mcp.call('fury_task_status', dict(task_id=id))['tasks'][0]

    def completed(id, count=1, timeout=55):
        def terminal():
            value = task(id)
            if any(run['state'] not in ('running','done') for run in value['runs']):
                for run in value['runs']:
                    trace=agent.call('workflows.trace',dict(task_id=id,run_id=run['id']))
                    print('MCP_WORKFLOW_FAILURE_DIAGNOSTIC',json.dumps(trace,ensure_ascii=True)[-5000:],flush=True)
                raise AssertionError('Actual MCP workflow must not hide a failed run')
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


def native_upload_windows(agent,app,endpoint,home,upload):
    """Actual WebView controls plus the original owner-bound OS chooser helper."""
    profile,source,mcp=upload['profile'],upload['source'],upload['mcp']
    resize=runpy.run_path(str(HERE/'verify-proxy-session.py'))['window_size'];resize(app.pid,900,560)
    tabs=mcp.call('fury_list_tabs',dict(profile=profile));context=dict(profile=profile,expected_run_id=tabs['run_id'],tab_id=tabs['tabs'][0]['id'])
    def read_clipboard():
        return subprocess.run(['powershell','-NoProfile','-Command','[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Console]::Write((Get-Clipboard -Raw))'],capture_output=True,check=True,timeout=5,creationflags=subprocess.CREATE_NO_WINDOW).stdout
    clipboard=read_clipboard()
    def picker(cancel):
        env={**agent.env,'FURY_NATIVE_OWNER_PID':str(app.pid),'FURY_NATIVE_DIALOG_TITLE':'Authorize a website upload',
            'FURY_NATIVE_SAVE_CANCEL':'1' if cancel else '0','FURY_NATIVE_SAVE_PATH':str(source),'FURY_NATIVE_FILE_HOME':str(home)}
        result=subprocess.run(['powershell','-NoProfile','-File',str(HERE/'verify-cookie-export-dialog.ps1')],env=env,capture_output=True,timeout=25,creationflags=subprocess.CREATE_NO_WINDOW)
        assert result.returncode==0,'Owned native upload chooser failed: '+result.stderr.decode(errors='replace')[-500:]
        print('UPLOAD_NATIVE_CHOOSER: PASS '+('cancel' if cancel else 'file choice'),flush=True)
    code=r'''
import assert from 'node:assert/strict';import {verifyEntry} from '__NATIVE_ENTRY_MODULE__';import {execFileSync} from 'node:child_process';import {homedir} from 'node:os';import {join} from 'node:path';import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,profile,tab,source,home]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[];
page.on('pageerror',e=>errors.push(e.message));
const nativeClipboard=()=>execFileSync('powershell',['-NoProfile','-Command','[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Console]::Write((Get-Clipboard -Raw))'],{encoding:'utf8',windowsHide:true,timeout:5000});
try{
 const entry=await verifyEntry(page);console.log('UPLOAD_NATIVE_LOADED_ENTRY: PASS '+entry);
 await browser.contexts()[0].grantPermissions(['clipboard-write']);
 const button=name=>page.getByRole('button',{name,exact:true});
 await button('Settings').or(button('设置')).click();await page.getByRole('combobox',{name:/^(Language|语言)$/}).selectOption('en');await button('Done').click();await button('AI assistants').click();
 const panel=page.getByRole('region',{name:'One-time website file access',exact:true}),choose=panel.getByRole('button',{name:'Choose file and authorize once',exact:true});
 await panel.getByRole('combobox',{name:'Running environment',exact:true}).selectOption(profile);
 await panel.getByRole('combobox',{name:'Website tab',exact:true}).selectOption(tab);
 await panel.getByRole('combobox',{name:'Website file field',exact:true}).selectOption({index:1});
 assert.equal(await choose.isDisabled(),true);
 const consent=panel.getByRole('checkbox',{name:'I authorize this website field to receive the file I choose.',exact:true});
 await consent.check();console.log('UPLOAD_PICKER_READY:cancel');await choose.click();console.log('UPLOAD_NATIVE_STEP: first chooser clicked');await page.waitForFunction(()=>!document.querySelector('section[aria-label="One-time website file access"] input[type=checkbox]').checked,{},{timeout:25000});
 assert.equal(await panel.locator('code').count(),0,'Cancelling the native chooser creates no authorization');
 await consent.check();console.log('UPLOAD_PICKER_READY:file');await choose.click();console.log('UPLOAD_NATIVE_STEP: confirmed chooser clicked');
 const copy=panel.getByRole('button',{name:'Copy authorization code',exact:true});
 await Promise.race([copy.waitFor({timeout:25000}),panel.getByRole('alert').waitFor().then(async()=>{throw Error('Native authorization error: '+await panel.getByRole('alert').innerText())})]);
 const row=copy.locator('..').locator('..'),grant=await row.locator('code').innerText();assert.match(grant,/^[0-9a-f-]{36}$/i);
 console.log('UPLOAD_NATIVE_STEP: authorization visible');
 await copy.click();await panel.getByRole('status').waitFor();console.log('UPLOAD_NATIVE_STEP: copy completed');
 assert.equal(nativeClipboard(),grant,'Actual native clipboard contains only the authorization code');
 console.log('UPLOAD_GRANT:'+grant);
 const refresh=panel.getByRole('heading',{name:"This tab's authorizations",exact:true}).locator('..').getByRole('button',{name:'Refresh status',exact:true});
 for(let i=0;i<30;i++){await refresh.click();if(await panel.getByText('File selected · website upload still needs checking',{exact:true}).count())break;await page.waitForTimeout(200);}
 await panel.getByText('File selected · website upload still needs checking',{exact:true}).waitFor();
 await consent.check();console.log('UPLOAD_PICKER_READY:file');await choose.click();await panel.getByRole('button',{name:'Revoke authorization',exact:true}).waitFor({timeout:25000});
 await panel.getByRole('button',{name:'Revoke authorization',exact:true}).click();await panel.getByText('Revoked · no future use',{exact:true}).waitFor();
 assert.equal((await panel.innerText()).includes(source),false,'The private original path never appears in webview data');
 for(const width of [900,1280]){
  if(width===1280){console.log('UPLOAD_RESIZE:1280');await page.waitForFunction(()=>innerWidth>=1200);}
  for(const theme of ['Dark','Light']){
   await button('Settings').click();await button(theme).click();await button('Done').click();await button('AI assistants').click();
   await panel.scrollIntoViewIfNeeded();assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1),false);await page.screenshot({path:join(home,'upload-'+theme+'-'+width+'.png')});
  }
 }
 assert.deepEqual(errors,[]);console.log('UPLOAD_WINDOWS_NATIVE: PASS real profile/tab/field selection; disabled-before-consent; native chooser cancel/choose; clipboard code; native MCP consume and status refresh; revoke; two themes and no horizontal overflow');
}finally{await browser.contexts()[0].clearPermissions().catch(()=>{});await browser.close()}
'''
    code=code.replace('__NATIVE_ENTRY_MODULE__',(HERE/'cookie-native.mjs').as_uri())
    with (home/'upload-native-error.log').open('wb',buffering=0) as log:
        process=subprocess.Popen(['node','--input-type=module','-',endpoint,profile,context['tab_id'],str(source),str(home)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,text=True,encoding='utf-8')
        process.stdin.write(code);process.stdin.close()
        messages=queue.Queue()
        def reader():
            for line in process.stdout:messages.put(line.strip())
            messages.put(None)
        thread=threading.Thread(target=reader,daemon=True);thread.start();deadline=time.monotonic()+150
        try:
            while time.monotonic()<deadline:
                try:line=messages.get(timeout=2)
                except queue.Empty:continue
                if line is None:break
                if line in ('UPLOAD_PICKER_READY:cancel','UPLOAD_PICKER_READY:file'):
                    picker(line.endswith(':cancel'))
                elif line.startswith('UPLOAD_RESIZE:'):
                    resize(app.pid,1280,800)
                elif line.startswith('UPLOAD_GRANT:'):
                    before=len(UPLOADS);grant=line.split(':',1)[1]
                    result=mcp.call('fury_use_upload_grant',dict(**context,grant_id=grant,request_id=str(uuid.uuid4()),confirmed=True));assert result['status']=='selected'
                    wait(lambda:len(UPLOADS)==before+1,'Native desktop authorization caused exactly one actual server upload',12)
                    assert UPLOADS[-1]==source.read_bytes()
                else:print(line,flush=True)
            assert process.wait(timeout=5)==0,(home/'upload-native-error.log').read_text(encoding='utf-8',errors='replace')[-1200:]
            for theme in ['Dark','Light']:
                for width in [900,1280]:(HERE.parent/'dist-win'/f'mcp-upload-windows-{theme.lower()}-{width}.png').write_bytes((home/f'upload-{theme}-{width}.png').read_bytes())
        finally:
            try:
                if process.poll() is None:process.terminate();process.wait(timeout=8)
                thread.join(timeout=3);process.stdout.close()
                failure=home/'upload-native-error.log'
                if failure.exists() and failure.stat().st_size:
                    log.flush()
                    (HERE.parent/'dist-win/mcp-upload-windows-native-error.log').write_bytes(failure.read_bytes())
            finally:
                subprocess.run(['powershell','-NoProfile','-Command','[Console]::InputEncoding=[Text.UTF8Encoding]::new($false); Set-Clipboard -Value ([Console]::In.ReadToEnd())'],input=clipboard,check=True,timeout=5,stdout=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
                assert read_clipboard()==clipboard,'Native clipboard text restored after the owned upload flow'
                print('UPLOAD_NATIVE_CLIPBOARD_RESTORED: PASS',flush=True)


def native_upload_linux(agent,app,home,upload,find,click):
    from gi.repository import Atspi
    profile,source,mcp=upload['profile'],upload['source'],upload['mcp']
    click('AI assistants')
    def combo(name):
        node=find(name,(Atspi.Role.COMBO_BOX,));assert node.get_component_iface().grab_focus()
        for key in [0xff50,0xff54,0xff0d]:linux['owned_window'](app.pid,key=key)
    combo('Running environment');combo('Website tab');combo('Website file field')
    consent='I authorize this website field to receive the file I choose.'
    def checkbox():assert find(consent,(Atspi.Role.CHECK_BOX,)).get_action_iface().do_action(0)
    def choose(cancel=False):
        title='Authorize a website upload';find(title)
        if cancel:click('Cancel');return
        linux['owned_window'](app.pid,key=ord('l'),modifiers=(0xffe3,),title=title)
        root=Atspi.get_desktop(0)
        def location():
            pending=[root.get_child_at_index(i) for i in range(root.get_child_count())];seen=0
            while pending and seen<3000:
                node=pending.pop(0);seen+=1
                if not node:continue
                if node.get_process_id()==app.pid and node.get_role() in (Atspi.Role.ENTRY,Atspi.Role.TEXT) and node.get_state_set().contains(Atspi.StateType.FOCUSED):return node
                pending.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(),3000-seen)))
        entry=wait(location,'Owned GTK chooser location',10)
        linux['type_input'](app.pid,entry,str(source),window_title=title);click('Open')
    checkbox();click('Choose file and authorize once');choose(cancel=True)
    tabs=mcp.call('fury_list_tabs',dict(profile=profile));context=dict(id=profile,tab_id=tabs['tabs'][0]['id'],expected_run_id=tabs['run_id'])
    assert not agent.call('page.upload',dict(**context,action='list'))['grants']
    checkbox();click('Choose file and authorize once');choose()
    def pending():
        try:return next((g for g in agent.call('page.upload',dict(**context,action='list'))['grants'] if g['state']=='pending'),None)
        except AssertionError as error:
            if str(error)=='profile.operationBusy':return None
            raise
    grant=wait(pending,'Native GTK file authorization saved',15);click('Copy authorization code');find('Authorization code copied.',contains=True)
    before=len(UPLOADS)
    result=mcp.call('fury_use_upload_grant',dict(profile=profile,tab_id=context['tab_id'],expected_run_id=context['expected_run_id'],grant_id=grant['grant_id'],request_id=str(uuid.uuid4()),confirmed=True));assert result['status']=='selected'
    wait(lambda:len(UPLOADS)==before+1,'GTK-authorized actual server bytes',12);assert UPLOADS[-1]==source.read_bytes()
    click('Read website again');find('File selected · website upload still needs checking');combo('Website file field')
    checkbox();click('Choose file and authorize once');choose();wait(pending,'Second GTK authorization',15);click('Revoke authorization');find('Revoked · no future use')
    for theme,label in [('dark','Dark'),('light','Light')]:
        click('Settings');click(label);click('Done');click('AI assistants')
        find('One-time website file access').get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        for width,height in [(900,560),(1280,800)]:linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/mcp-upload-linux-{theme}-{width}.png')
    print('UPLOAD_LINUX_NATIVE: PASS actual GTK profile/tab/field controls; native chooser cancel/choose; code copy; actual MCP/native server bytes; refresh/revoke; dark/light 900/1280',flush=True)


def assistant_test_environment(agent, home):
    root=home/'assistant-clients'
    user=root/'user'; roaming=root/'roaming'; local=root/'local'; codex=root/'codex'; claude=root/'claude'; bindir=root/'bin'
    for path in (user,roaming,local,codex,claude,bindir):path.mkdir(parents=True,exist_ok=True)
    if os.name=='nt':
        # WebView2 also resolves the Windows profile folders independently of
        # APPDATA. Keep a coherent, isolated profile instead of restoring the
        # real USERPROFILE and risking writes to the person's Cursor config.
        for folder in ('AppData/Local','AppData/LocalLow','AppData/Roaming','Desktop','Documents','Downloads'):
            (user/folder).mkdir(parents=True,exist_ok=True)
        (roaming/'Claude').mkdir(parents=True,exist_ok=True)
        (user/'.cursor').mkdir(parents=True,exist_ok=True)
        (bindir/'codex.cmd').write_text('@exit /b 0\n',encoding='utf-8')
        (bindir/'claude.cmd').write_text('@exit /b 0\n',encoding='utf-8')
        claude_desktop=roaming/'Claude'/'claude_desktop_config.json'
    else:
        (user/'.config'/'Claude').mkdir(parents=True,exist_ok=True)
        (user/'.cursor').mkdir(parents=True,exist_ok=True)
        for name in ('codex','claude'):
            binary=bindir/name;binary.write_text('#!/bin/sh\nexit 0\n',encoding='utf-8');binary.chmod(0o700)
        claude_desktop=user/'.config'/'Claude'/'claude_desktop_config.json'
    cursor=user/'.cursor'/'mcp.json'
    claude_code=claude/'.claude.json'
    codex_config=codex/'config.toml'
    claude_desktop.write_text(json.dumps({'preferences':{'keep':True},'mcpServers':{'existing':{'command':'fixture-existing','args':[]}}}),encoding='utf-8')
    cursor.write_text(json.dumps({'mcpServers':{'existing':{'command':'fixture-existing','args':[]}}}),encoding='utf-8')
    claude_code.write_text(json.dumps({'mcpServers':{'existing':{'command':'fixture-existing','args':[]}}}),encoding='utf-8')
    codex_config.write_text('[mcp_servers.existing]\ncommand = "fixture-existing"\nargs = []\n',encoding='utf-8')
    env={**agent.env,'HOME':str(user),'USERPROFILE':str(user),'APPDATA':str(roaming),'LOCALAPPDATA':str(local),
         'CODEX_HOME':str(codex),'CLAUDE_CONFIG_DIR':str(claude),'PATH':str(bindir)+os.pathsep+agent.env.get('PATH','')}
    if os.name=='nt':
        env.update(HOMEDRIVE=user.drive,HOMEPATH=str(user)[len(user.drive):])
        env['FURY_PLAYWRIGHT']=os.environ.get('FURY_PLAYWRIGHT',str(Path.home()/'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs'))
    return env,{'claude_desktop':claude_desktop,'cursor':cursor,'claude_code':claude_code,'codex_cli':codex_config}


def assistant_fixture_has_fury(configs,key):
    if key=='codex_cli':return '[mcp_servers.fury]' in configs[key].read_text(encoding='utf-8')
    return bool(json.loads(configs[key].read_text(encoding='utf-8')).get('mcpServers',{}).get('fury'))


def native_credential_windows(agent, app, endpoint, home, fixture):
    code = r'''
import assert from 'node:assert/strict';
import { createInterface } from 'node:readline';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { verifyEntry } from '__NATIVE_ENTRY_MODULE__';
const { chromium }=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT || join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,engine,tabId]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0];
const responses=createInterface({input:process.stdin}),queue=[];responses.on('line',v=>queue.shift()?.(v));
const host=action=>new Promise(resolve=>{queue.push(resolve);console.log('CREDENTIAL_NATIVE:'+action)});
const errors=[];page.on('pageerror',e=>errors.push(e.message));
try {
 await verifyEntry(page);await page.bringToFront();
 const button=name=>page.getByRole('button',{name,exact:true});
 await button('设置').click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
 await page.getByRole('button',{name:'完成',exact:true}).click();
 const row=page.getByRole('row').filter({hasText:'Credential main '+engine});await row.getByRole('button',{name:'编辑',exact:true}).click();
 await page.getByRole('tab',{name:'账号',exact:true}).click();
 const logins=page.locator('.logins'),panel=logins.getByRole('region',{name:'填充密码',exact:true});
 const open=async()=>{await logins.getByRole('button',{name:'填充密码',exact:true}).click();const tabs=panel.getByRole('combobox',{name:'网站标签',exact:true});await tabs.selectOption(tabId);};
 const read=()=>panel.getByRole('button',{name:'读取已聚焦密码框',exact:true});
 const once=()=>panel.getByRole('button',{name:'确认并填充一次',exact:true});
 const confirm=()=>panel.getByRole('checkbox');
 await open();await read().click();await once().waitFor();assert.equal(await once().isDisabled(),true);
 assert.equal(await confirm().isChecked(),false);await panel.getByText('此网站使用未加密的 HTTP，网站运营方和网络观察者可能读取密码。',{exact:true}).waitFor();
 await confirm().check();await panel.getByRole('button',{name:'取消',exact:true}).click();
 assert.equal(await logins.getByRole('button',{name:'填充密码',exact:true}).evaluate(e=>document.activeElement===e),true,'Cancel restores the original row focus');
 await host('empty');await host('reset');await open();await read().click();await once().waitFor();
 assert.equal(await confirm().isChecked(),false);await confirm().focus();await page.keyboard.press('Space');
 await once().focus();await page.keyboard.press('Enter');
 await panel.getByText('密码已填入确认的字段，未提交登录。',{exact:true}).waitFor();
 assert.equal(await once().count(),0,'Spent confirmation is not reusable');await host('filled');
 await host('reset');await read().click();await once().waitFor();await host('edit');
 await confirm().check();await once().click();
 await panel.getByText('确认已不再匹配当前目标，请重新读取字段并独立确认。',{exact:true}).waitFor();await host('empty');
 await host('reset');await read().click();await once().waitFor();assert.equal(await confirm().isChecked(),false);
 await confirm().check();await once().click();await panel.getByText('密码已填入确认的字段，未提交登录。',{exact:true}).waitFor();await host('filled');
 await host('reset');await read().click();await once().waitFor();await host('steal');
 await confirm().check();await once().click();await panel.getByText('确认已不再匹配当前目标，请重新读取字段并独立确认。',{exact:true}).waitFor();await host('empty');
 await host('reset');await read().click();await once().waitFor();
 assert.equal(await panel.locator('.loginFillConsent input').evaluate(e=>e.getBoundingClientRect().width),15);
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1),false,'No horizontal viewport overflow');
 await page.screenshot({path:'dist-win/ag15-fill-windows-'+engine+'.png'});
 await panel.getByRole('button',{name:'取消',exact:true}).click();await page.keyboard.press('Escape');
 await page.getByRole('dialog').waitFor({state:'hidden'});
 assert.deepEqual(errors,[]);
 console.log('CREDENTIAL_WINDOWS_NATIVE: PASS '+engine+' real account controls; explicit unchecked consent and HTTP warning; keyboard one-shot fill; cancel/focus return; sealed-edit and focus rejection; recovery; no submit; no UI errors');
} finally {responses.close();await browser.close()}
'''
    code=code.replace('__NATIVE_ENTRY_MODULE__',(HERE/'cookie-native.mjs').as_uri())
    script=home/'credential-native.mjs';script.write_text(code,encoding='utf-8')
    with (home/'credential-native-error.log').open('w',encoding='utf-8') as log:
        process=subprocess.Popen(['node',str(script),endpoint,fixture['engine'],fixture['tab_id']],stdin=subprocess.PIPE,stdout=subprocess.PIPE,
            stderr=log,text=True,encoding='utf-8')
        messages=queue.Queue()
        def reader():
            for line in process.stdout: messages.put(line.strip())
            messages.put(None)
        threading.Thread(target=reader,daemon=True).start()
        deadline=time.monotonic()+140
        try:
            while time.monotonic()<deadline:
                try: line=messages.get(timeout=2)
                except queue.Empty: continue
                if line is None: break
                if line.startswith('CREDENTIAL_NATIVE:'):
                    action=line.split(':',1)[1]
                    if action=='reset': fixture['reset']()
                    elif action=='edit': fixture['edit']()
                    elif action=='steal':
                        page=agent.call('page.read',dict(id=fixture['profile']))
                        element=next(e['n'] for e in page['elements'] if e['label']=='Other')
                        agent.call('page.click',dict(id=fixture['profile'],element=element))
                    else:
                        state=fixture['inspect']()
                        assert state['matches' if action=='filled' else 'empty'],state
                        assert state['inputs']==(1 if action=='filled' else 0),state
                    process.stdin.write('ok\n');process.stdin.flush()
                else: print(line,flush=True)
            assert process.wait(timeout=8)==0, 'Actual native credential controls: '+(home/'credential-native-error.log').read_text(encoding='utf-8')[-2500:]
        finally:
            if process.poll() is None: process.terminate();process.wait(timeout=5)
            process.stdin.close();process.stdout.close()


def native_credential_linux(app, fixture, find, click):
    from gi.repository import Atspi
    engine=fixture['engine']
    def descendants(root):
        pending=[root]
        while pending:
            n=pending.pop(0)
            if n is None:continue
            yield n
            pending.extend(n.get_child_at_index(i) for i in range(n.get_child_count()))
    profile_name=fixture.get('profile_name','Credential main '+engine)
    root=find(profile_name,contains=True)
    while root.get_role()!=Atspi.Role.TABLE:
        root=root.get_parent();assert root, 'Actual environment table'
    table=root.get_table_iface();edit=None
    for row in range(table.get_n_rows()):
        nodes=[n for col in range(table.get_n_columns()) for n in descendants(table.get_accessible_at(row,col)) if n]
        if any(profile_name in (n.get_name() or '') for n in nodes):
            edit=next((n for n in nodes if n.get_role()==Atspi.Role.PUSH_BUTTON and n.get_name()==fixture.get('entry_label','Edit')),None);break
    assert edit, 'Exact named environment edit control'
    assert edit.get_action_iface().do_action(0)
    assert find('Logins',(Atspi.Role.PAGE_TAB,)).get_action_iface().do_action(0)
    if fixture.get('review'):fixture['review']()
    click('Fill password')
    def select_target():
        panel=find('Read focused password field',(Atspi.Role.PUSH_BUTTON,),enabled=None).get_parent()
        combos=[n for n in descendants(panel) if n.get_role()==Atspi.Role.COMBO_BOX]
        assert len(combos)==1, 'The native password section owns exactly one website selector'
        combo=combos[0]
        assert combo.get_action_iface().do_action(0)
        menu=find('Choose the exact tab',(Atspi.Role.MENU_ITEM,)).get_parent()
        options=[n for n in descendants(menu) if n.get_role()==Atspi.Role.MENU_ITEM]
        assert len(options)==fixture['tab_count']+1, 'Native options retain the exact tab inventory and placeholder'
        assert options[fixture['tab_index']+1].get_action_iface().do_action(0)
        find('Read focused password field',(Atspi.Role.PUSH_BUTTON,))
    select_target()
    read=lambda:find('Read focused password field',(Atspi.Role.PUSH_BUTTON,))
    confirm=lambda:find('I confirm this account, website and field.',(Atspi.Role.CHECK_BOX,),contains=True)
    once=lambda:find('Confirm and fill once',(Atspi.Role.PUSH_BUTTON,),enabled=None)
    def press(node):
        node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert node.get_component_iface().grab_focus()
        linux['owned_window'](app.pid,key=0xff0d)
    press(read());confirm()
    assert not confirm().get_state_set().contains(Atspi.StateType.CHECKED)
    assert not once().get_state_set().contains(Atspi.StateType.ENABLED)
    find('This website uses unencrypted HTTP.',contains=True)
    # Cancel the inner section only, not the environment editor's footer.
    panel=confirm().get_parent()
    while not any(n.get_role()==Atspi.Role.PUSH_BUTTON and n.get_name()=='Read focused password field' for n in descendants(panel)):
        panel=panel.get_parent()
    cancel=next(n for n in descendants(panel) if n.get_role()==Atspi.Role.PUSH_BUTTON and n.get_name()=='Cancel')
    press(cancel);assert fixture['inspect']()['empty']
    fixture['reset']();click('Fill password');select_target();press(read());confirm()
    assert not confirm().get_state_set().contains(Atspi.StateType.CHECKED)
    confirm().get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
    assert confirm().get_component_iface().grab_focus();linux['owned_window'](app.pid,key=0x20)
    wait(lambda:once().get_state_set().contains(Atspi.StateType.ENABLED),'Native checkbox enables password confirmation',8)
    press(once());find('Password filled in the confirmed field.',contains=True)
    state=fixture['inspect']();assert state['matches'] and state['inputs']==1 and state['changes']==1,state
    fixture['reset']();press(read());confirm();fixture['edit']();confirm().get_action_iface().do_action(0);press(once())
    find('The browser result is unknown.' if fixture.get('team') else 'The confirmation no longer matches.',contains=True);assert fixture['inspect']()['empty']
    if fixture.get('restore'):fixture['restore']()
    fixture['reset']();press(read());confirm()
    assert not confirm().get_state_set().contains(Atspi.StateType.CHECKED)
    confirm().get_action_iface().do_action(0);press(once());find('Password filled in the confirmed field.',contains=True)
    state=fixture['inspect']();assert state['matches'] and state['inputs']==1,state
    for width,height in [(900,560),(1280,800)]:
        prefix='ag15-team-fill' if fixture.get('team') else 'ag15-fill'
        linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/{prefix}-linux-{engine}-{width}.png')
    linux['owned_window'](app.pid,key=0xff1b)
    invalidation='grant-revocation' if fixture.get('team') else 'sealed-edit'
    print('CREDENTIAL_LINUX_NATIVE: PASS '+engine+' actual GTK account controls, unchecked one-shot consent, HTTP warning, keyboard fill, cancel, '+invalidation+' rejection and normal recovery; independent website counts/no submit; 900/1280',flush=True)


def native_failure_evidence(home):
    import re

    def clean(line):
        line=line.replace(str(home),'[fixture-root]').replace(str(Path.home()),'[user-home]')
        line=re.sub(r'(?i)(password|token|secret|authorization|cookie|credential)(\s*[:=]\s*)("[^"]*"|\'[^\']*\'|[^\s,;]+)',r'\1\2[redacted]',line)
        return line[:1000]

    detail=[]
    native_log=home/'native.log'
    if native_log.exists():
        lines=native_log.read_text(encoding='utf-8',errors='replace').splitlines()
        relevant=[line for line in lines[-400:] if any(word in line.lower() for word in
            ('error','failed','exception','hresult','webview','remote-debug','cdp','listener'))]
        if relevant:
            detail.append('--- filtered native.log ---\n'+'\n'.join(clean(line) for line in relevant[-60:]))
        else:
            detail.append(f'native.log: {native_log.stat().st_size} bytes; no filtered failure lines')
    process_log=home/'native-processes.log'
    if process_log.exists():
        detail.append('--- filtered native-processes.log ---\n'+'\n'.join(clean(line) for line in
            process_log.read_text(encoding='utf-8',errors='replace')[-12000:].splitlines()))
    return '\n'.join(detail)


def prepare_native_har_fixture(agent,url,proxy_id,engine,overrides):
    assert proxy_id and url=='http://mcp.forms.invalid','Native HAR uses only the owned non-loopback website route'
    persona=agent.call('personas.list')[0]['id']
    profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='Native HAR UI '+engine,notes='',tags=[],status='ready',
        persona_id=persona,fp_seed=7281,proxy_id=proxy_id,proxy=None,timezone='Etc/UTC',languages=['en'],overrides=overrides,
        start_urls=[url+'/har-product'],allow_no_proxy=False,last_opened_at=None))['id']
    with Mcp(agent) as mcp:
        init=mcp.request('initialize',dict(protocolVersion='2025-03-26',capabilities={},clientInfo=dict(name='fury-native-har-acceptance',version='1')))
        assert init['result']['protocolVersion']=='2025-03-26'
        mcp.send(dict(jsonrpc='2.0',method='notifications/initialized'))
        started=mcp.call('fury_start_profile',dict(profile=profile,background=True))
        listing=mcp.call('fury_list_tabs',dict(profile=profile))
        tab=next(row['id'] for row in listing['tabs'] if row['url'].endswith('/har-product'))
        wait(lambda:mcp.call('fury_read_page',dict(profile=profile,expected_run_id=listing['run_id'],tab_id=tab))['title']=='HAR fixture','Native HAR UI fixture document',30)
        before=len(HAR_POSTS)
        wait(lambda:len(HAR_POSTS)>before,'Native HAR fixture produces independent website POSTs before UI authorization',15)
    assert started['page_tools'] and started['run_id']==listing['run_id']
    return {'profile':profile,'run_id':listing['run_id'],'tab_id':tab,'engine':engine}


def verify_native_har_capture(agent,fixture):
    args={'id':fixture['profile'],'expected_run_id':fixture['run_id'],'tab_id':fixture['tab_id'],'action':'list'}
    state=agent.call('page.har',args)
    grants=[g for g in state['grants'] if g['state']=='pending']
    assert len(grants)==2,grants
    body_fields={'request_headers':False,'response_headers':False,'request_body':True,'response_body':False}
    header_fields={'request_headers':True,'response_headers':False,'request_body':False,'response_body':False}
    body_grant=next((g for g in grants if g['fields']==body_fields),None)
    header_grant=next((g for g in grants if g['fields']==header_fields),None)
    assert body_grant and header_grant,grants
    before=len(HAR_POSTS)
    wait(lambda:len(HAR_POSTS)>before,'Native HAR fixture requests after desktop authorization',15)
    with Mcp(agent) as mcp:
        init=mcp.request('initialize',dict(protocolVersion='2025-03-26',capabilities={},clientInfo=dict(name='fury-native-har-acceptance',version='1')))
        assert init['result']['protocolVersion']=='2025-03-26'
        mcp.send(dict(jsonrpc='2.0',method='notifications/initialized'))
        catalog={tool['name'] for tool in mcp.request('tools/list')['result']['tools']}
        assert HAR_TOOLS<=catalog
        results={}
        for kind,grant in [('body',body_grant),('headers',header_grant)]:
            request={'profile':fixture['profile'],'expected_run_id':fixture['run_id'],'tab_id':fixture['tab_id'],
                'grant_id':grant['grant_id'],'request_id':str(uuid.uuid4())}
            results[kind]=mcp.call('fury_read_har',request)
            assert results[kind]['engine']==fixture['engine'],'Native capture used the requested real browser engine'
            assert mcp.call('fury_read_har',request)==results[kind]
            mcp.call('fury_read_har',{**request,'request_id':str(uuid.uuid4())},error=True)
    entries={kind:[row for row in result['log']['entries'] if '/har-probe?' in row['request']['url']] for kind,result in results.items()}
    assert all(rows for rows in entries.values()),results
    body_entry=entries['body'][0]
    assert body_entry['request']['postData']['text']=='HAR_REQUEST_BODY_SECRET'
    assert not body_entry['request']['headers'] and not body_entry['response']['headers']
    assert 'text' not in body_entry['response']['content']
    header_entry=entries['headers'][0]
    assert any(h['name'].lower()=='x-har-request' for h in header_entry['request']['headers'])
    assert not any(h['name'].lower()=='x-har-response' for h in header_entry['response']['headers'])
    assert 'postData' not in header_entry['request'] and 'text' not in header_entry['response']['content']
    print('MCP_HAR_NATIVE_UI: PASS '+fixture['engine']+'; exact environment/tab selection; fields and duration require fresh confirmation; two UI-created grants consumed once by the unchanged local MCP catalog; unselected data absent',flush=True)


def native(args, agent, home, upload=None, url=None, proxy_id=None,engine='chromium',overrides=None,credential=None):
    har_fixture=prepare_native_har_fixture(agent,url,proxy_id,engine,overrides or {}) if upload is None and url else None
    if os.name != 'nt':
        return native_linux(args, agent, home, upload, har_fixture, credential)
    app = None
    endpoint = 'http://127.0.0.1:9336'
    with (home / 'native.log').open('wb') as log:
        try:
            env, client_configs = assistant_test_environment(agent,home)
            # Keep the Tauri application identifier and its settings/window
            # state inside this fixture too. Without FURY_HOME, Windows uses
            # the user's normal app-config directory and the single-instance
            # plugin can hand this run to an already-open desktop.
            env.update({'FURY_HOME':str(home), 'FURY_AGENT':str(args.agent.resolve()),
                'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9336',
                'WEBVIEW2_USER_DATA_FOLDER':str(home/'webview'),
                'FURY_ASSISTANT_FIXTURES':json.dumps({key:str(path) for key,path in client_configs.items()})})
            if har_fixture:
                env.update({'FURY_HAR_PROFILE':har_fixture['profile'],'FURY_HAR_TAB':har_fixture['tab_id']})
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
            cdp_probe_error=[]
            import urllib.request
            cdp_probe=urllib.request.build_opener(urllib.request.ProxyHandler({}))

            def ready():
                assert app.poll() is None, 'MCP native desktop stays open'
                try:
                    with cdp_probe.open(endpoint + '/json/version', timeout=1):
                        return True
                except OSError as error:
                    cdp_probe_error[:]=[repr(error)]
                    return False

            try:
                wait(ready, 'MCP native WebView', 30)
            except AssertionError:
                query=(f'$p=Get-CimInstance Win32_Process; $p | Where-Object {{$_.ProcessId -eq {app.pid} -or $_.ParentProcessId -eq {app.pid}}} '
                    '| ForEach-Object {$flags=[regex]::Matches($_.CommandLine,"--remote-debugging-port=[^\\s]+|--user-data-dir=[^\\s]+") | ForEach-Object Value; '
                    '"name=$($_.Name) pid=$($_.ProcessId) parent=$($_.ParentProcessId) flags=$($flags -join \' \')"}')
                diagnostic=subprocess.run(['powershell','-NoProfile','-Command',
                    query],
                    capture_output=True,text=True,encoding='utf-8',errors='replace',timeout=10)
                listener=subprocess.run(['powershell','-NoProfile','-Command',
                    'Get-NetTCPConnection -LocalPort 9336 -ErrorAction SilentlyContinue | ForEach-Object { "state=$($_.State) address=$($_.LocalAddress) pid=$($_.OwningProcess)" }'],
                    capture_output=True,text=True,encoding='utf-8',errors='replace',timeout=10)
                detail='probe='+str(cdp_probe_error)+'\nprocesses:\n'+(diagnostic.stdout or diagnostic.stderr)+'\nlistener:\n'+(listener.stdout or listener.stderr)
                (home/'native-processes.log').write_text(detail,encoding='utf-8')
                print('MCP_NATIVE_START_DIAGNOSTIC:',detail[-3000:],flush=True)
                raise
            if upload:
                return native_upload_windows(agent,app,endpoint,home,upload)
            if credential:
                return native_credential_windows(agent,app,endpoint,home,credential)
            script = r'''
import assert from 'node:assert/strict';
import {verifyEntry} from '__NATIVE_ENTRY_MODULE__';
import {homedir} from 'node:os';import {join} from 'node:path';import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,theme,picture]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[],failed=[],fixtures=JSON.parse(process.env.FURY_ASSISTANT_FIXTURES);
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const button=name=>page.getByRole('button',{name,exact:true});
try{
 const entry=await verifyEntry(page);console.log('MCP_NATIVE_LOADED_ENTRY: PASS '+entry);
 await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button(theme==='light'?'浅色':'深色').click();await button('完成').click();
 await button('AI 助手').click();const test=button('检测本地连接');await test.focus();await page.keyboard.press('Enter');await page.getByRole('status').filter({hasText:/连接已验证.*__TOOL_COUNT__ 个工具/}).waitFor({timeout:25000});
 await page.getByRole('heading',{name:'多标签协作',exact:true}).waitFor();
 await page.getByText(/读取页面后，可设置普通文本、下拉选项和勾选状态/).waitFor();
 await page.getByRole('heading',{name:'短时网络诊断',exact:true}).waitFor();
 await page.getByText(/没有活动不代表连接正常/).waitFor();
 await page.getByRole('heading',{name:'短时控制台诊断',exact:true}).waitFor();
 await page.getByText(/控制台输出可能包含网页文字、账号信息或令牌/).waitFor();
 const har=page.getByRole('region',{name:'一次性 HAR 采集',exact:true});await har.scrollIntoViewIfNeeded();
 for(const label of ['请求头','响应头','请求正文','响应正文']){const box=har.getByRole('checkbox',{name:label,exact:true});assert.equal(await box.isChecked(),false,label+' defaults off')}
 await page.getByText(/完整网址（含路径与查询参数）始终会被记录/).waitFor();
 await page.getByText(/每次采集都要重新确认/).waitFor();
 const fs=await import('node:fs');
 const hasFury=key=>key==='codex_cli'?fs.readFileSync(fixtures[key],'utf8').includes('[mcp_servers.fury]'):Boolean(JSON.parse(fs.readFileSync(fixtures[key],'utf8')).mcpServers?.fury);
 const clients=[['Claude Desktop','claude_desktop'],['Cursor','cursor'],['Codex CLI','codex_cli'],['Claude Code','claude_code']];
 const connect=async(label)=>{const row=page.getByRole('group',{name:label,exact:true});await row.getByRole('button',{name:'连接',exact:true}).click();await row.getByText('已配置',{exact:true}).waitFor({timeout:10000});};
 const disconnect=async(label)=>{const row=page.getByRole('group',{name:label,exact:true});await row.getByRole('button',{name:'断开',exact:true}).click();await row.getByText('未配置',{exact:true}).waitFor({timeout:10000});};
 const active=new Set();
 for(const [label,key] of clients){await connect(label);active.add(key);for(const [,other] of clients)assert.equal(hasFury(other),active.has(other),'Only '+label+' configuration changes on connect');}
 await disconnect('Cursor');active.delete('cursor');for(const [,key] of clients)assert.equal(hasFury(key),active.has(key),'Disconnecting Cursor leaves other clients configured');
 for(const [label,key] of clients.filter(([,key])=>key!=='cursor')){await disconnect(label);active.delete(key);for(const [,other] of clients)assert.equal(hasFury(other),active.has(other),'Only '+label+' configuration changes on disconnect');}
 for(const key of ['claude_desktop','cursor','claude_code']){const config=JSON.parse(fs.readFileSync(fixtures[key],'utf8'));assert.ok(config.mcpServers.existing);assert.equal(config.mcpServers.fury,undefined);if(key==='claude_desktop')assert.equal(config.preferences.keep,true)}
 const codexConfig=fs.readFileSync(fixtures.codex_cli,'utf8');assert.match(codexConfig, /\[mcp_servers\.existing\]/);assert.doesNotMatch(codexConfig,/\[mcp_servers\.fury\]/);
 if(process.env.FURY_HAR_PROFILE && theme==='dark' && picture.endsWith('900.png')){
   await page.getByRole('combobox',{name:'运行中的环境',exact:true}).selectOption(process.env.FURY_HAR_PROFILE);
   await page.getByRole('combobox',{name:'网站标签',exact:true}).selectOption(process.env.FURY_HAR_TAB);
   const confirm=har.getByRole('checkbox',{name:'我已核对本次环境、网站标签、所选字段和数据共享说明。',exact:true});
   const authorize=har.getByRole('button',{name:'授权一次采集',exact:true});
   const requestBody=har.getByRole('checkbox',{name:'请求正文',exact:true});
   assert.equal(await authorize.isDisabled(),true,'No field means no HAR authorization');
   await requestBody.check();assert.equal(await confirm.isChecked(),false);assert.equal(await authorize.isDisabled(),true,'Selected fields still require confirmation');
   await confirm.check();assert.equal(await authorize.isDisabled(),false);await authorize.click();
   await page.waitForFunction(()=>document.querySelectorAll('section[aria-label="一次性 HAR 采集"] .uploadReceipt').length>=1);
   for(const label of ['请求头','响应头','请求正文','响应正文'])assert.equal(await har.getByRole('checkbox',{name:label,exact:true}).isChecked(),false,'Each new capture starts with no fields selected');
   assert.equal(await authorize.isDisabled(),true,'A second capture requires fresh field choices');
   const requestHeaders=har.getByRole('checkbox',{name:'请求头',exact:true});await requestHeaders.check();
   assert.equal(await confirm.isChecked(),false,'Changing selected fields invalidates prior confirmation');assert.equal(await authorize.isDisabled(),true);
   await confirm.check();await authorize.click();
   await page.waitForFunction(()=>document.querySelectorAll('section[aria-label="一次性 HAR 采集"] .uploadReceipt').length>=2);
   console.log('MCP_HAR_WINDOWS_UI_GRANTS: PASS fresh field selection and confirmation required for each capture');
 }
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1),false,'No horizontal document overflow');
 await test.scrollIntoViewIfNeeded();await page.screenshot({path:picture});if(picture.includes('1280')){await page.getByRole('heading',{name:'多标签协作',exact:true}).scrollIntoViewIfNeeded();await page.screenshot({path:picture.replace('.png','-tabs.png')});}assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
 console.log('MCP_WINDOWS_NATIVE: PASS actual local handshake/catalog/IPC status; visible version/__TOOL_COUNT__ tools; four independent client connect/disconnect cycles with existing config preserved; HAR one-time fields default off; '+theme+' keyboard/no overflow/no console or network errors');
}finally{await browser.close()}
'''
            script = script.replace('__TOOL_COUNT__', str(TOOL_COUNT)).replace('__NATIVE_ENTRY_MODULE__',(HERE/'cookie-native.mjs').as_uri())
            resize = runpy.run_path(str(HERE / 'verify-proxy-session.py'))['window_size']
            for theme in ['dark', 'light']:
                for width, height in [(900, 560), (1280, 800)]:
                    resize(app.pid, width, height)
                    picture = HERE.parent / f'dist-win/mcp-windows-{theme}-{width}.png'
                    subprocess.run(['node', '--input-type=module', '-', endpoint, theme, str(picture)], input=script, text=True, encoding='utf-8', check=True, timeout=120, env=env)
            if har_fixture:verify_native_har_capture(agent,har_fixture)
            running=[profile['id'] for profile in agent.call('profiles.list') if profile['running']]
            assert running==([har_fixture['profile']] if har_fixture else []),'The native flow owns only its HAR acceptance browser'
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
            if har_fixture:
                with contextlib.suppress(Exception):agent.call('profile.stop',dict(id=har_fixture['profile']))


def native_linux(args, agent, home, upload=None, har_fixture=None,credential=None):
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi, GLib
    Atspi.init()
    Atspi.set_timeout(1500, 1500)
    app = None
    with (home / 'native.log').open('wb') as log:
        try:
            env, client_configs = assistant_test_environment(agent,home)
            env.update({'FURY_AGENT':str(args.agent.resolve()),'GDK_BACKEND':'x11','GTK_IM_MODULE':'gtk-im-context-simple',
                'XMODIFIERS':'@im=none','WEBKIT_DISABLE_DMABUF_RENDERER':'1',
                'FURY_ASSISTANT_FIXTURES':json.dumps({key:str(path) for key,path in client_configs.items()})})
            if har_fixture:
                env.update({'FURY_HAR_PROFILE':har_fixture['profile'],'FURY_HAR_TAB':har_fixture['tab_id']})
            env.pop('WAYLAND_DISPLAY', None)
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log)

            def find(name, roles=None, contains=False, enabled=True):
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
                                if roles and enabled and not states.contains(Atspi.StateType.ENABLED):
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

            def client_button(client_name,action):
                pending=[find(client_name)];seen=0
                while pending and seen<160:
                    node=pending.pop(0);seen+=1
                    if node.get_role() in (Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON) and node.get_name()==action:
                        assert node.get_state_set().contains(Atspi.StateType.ENABLED),f'{client_name} {action} is enabled'
                        node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                        return node
                    pending.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(),160-seen)))
                raise AssertionError(f'No {action} action belongs to {client_name}')

            def select_first_value(name):
                combo=find(name,(Atspi.Role.COMBO_BOX,))
                assert combo.get_component_iface().grab_focus()
                linux['owned_window'](app.pid,key=0xff50)
                linux['owned_window'](app.pid,key=0xff54)
                linux['owned_window'](app.pid,key=0xff0d)

            if upload:
                return native_upload_linux(agent,app,home,upload,find,click)
            if credential:
                return native_credential_linux(app,credential,find,click)

            for theme, label in [('dark', 'Dark'), ('light', 'Light')]:
                click('Settings')
                click(label)
                click('Done')
                click('AI assistants')
                if theme=='dark':
                    for field_label in ['Request headers','Response headers','Request body','Response body']:
                        checkbox=find(field_label,(Atspi.Role.CHECK_BOX,))
                        assert not checkbox.get_state_set().contains(Atspi.StateType.CHECKED),field_label+' defaults off'
                    clients=[('Claude Desktop','claude_desktop'),('Cursor','cursor'),('Codex CLI','codex_cli'),('Claude Code','claude_code')]
                    active=set()
                    def assert_client_state():
                        assert {key for _,key in clients if assistant_fixture_has_fury(client_configs,key)}==active,(active,client_configs)
                    for name,key in clients:
                        assert client_button(name,'Connect').get_action_iface().do_action(0)
                        active.add(key)
                        wait(lambda:assistant_fixture_has_fury(client_configs,key),'Only '+name+' connects',10)
                        assert_client_state()
                    assert client_button('Cursor','Disconnect').get_action_iface().do_action(0)
                    active.remove('cursor')
                    wait(lambda:not assistant_fixture_has_fury(client_configs,'cursor'),'Only Cursor disconnects',10)
                    assert_client_state()
                    for name,key in clients:
                        if key=='cursor':continue
                        assert client_button(name,'Disconnect').get_action_iface().do_action(0)
                        active.remove(key)
                        wait(lambda:not assistant_fixture_has_fury(client_configs,key),'Only '+name+' disconnects',10)
                        assert_client_state()
                    for key in ('claude_desktop','cursor','claude_code'):
                        config=json.loads(client_configs[key].read_text(encoding='utf-8'))
                        assert config['mcpServers']['existing']['command']=='fixture-existing' and 'fury' not in config['mcpServers']
                    codex_text=client_configs['codex_cli'].read_text(encoding='utf-8')
                    assert '[mcp_servers.existing]' in codex_text and '[mcp_servers.fury]' not in codex_text
                    print('MCP_LINUX_CLIENTS: PASS four named native client actions; only selected Fury entry changed; all existing servers retained',flush=True)
                    if har_fixture:
                        select_first_value('Running environment')
                        find('Website tab',(Atspi.Role.COMBO_BOX,))
                        select_first_value('Website tab')
                        find('Website file field',(Atspi.Role.COMBO_BOX,))
                        request_body=find('Request body',(Atspi.Role.CHECK_BOX,))
                        confirm=find('I reviewed the exact environment and website tab, selected fields and sharing notice for this capture.',(Atspi.Role.CHECK_BOX,))
                        authorize=find('Authorize one capture',(Atspi.Role.PUSH_BUTTON,),enabled=False)
                        assert not authorize.get_state_set().contains(Atspi.StateType.ENABLED),'No fields means no HAR authorization'
                        request_body.get_action_iface().do_action(0)
                        assert not confirm.get_state_set().contains(Atspi.StateType.CHECKED)
                        assert not find('Authorize one capture',(Atspi.Role.PUSH_BUTTON,),enabled=False).get_state_set().contains(Atspi.StateType.ENABLED)
                        confirm.get_action_iface().do_action(0)
                        click('Authorize one capture')
                        request_body=find('Request body',(Atspi.Role.CHECK_BOX,))
                        assert not request_body.get_state_set().contains(Atspi.StateType.CHECKED),'Each new capture starts with no fields selected'
                        assert not find('Authorize one capture',(Atspi.Role.PUSH_BUTTON,),enabled=False).get_state_set().contains(Atspi.StateType.ENABLED),'Fresh field choices are required'
                        assert len(agent.call('page.har',{'id':har_fixture['profile'],'expected_run_id':har_fixture['run_id'],'tab_id':har_fixture['tab_id'],'action':'list'})['grants'])==1,'First native HAR authorization'
                        request_headers=find('Request headers',(Atspi.Role.CHECK_BOX,));request_headers.get_action_iface().do_action(0)
                        confirm=find('I reviewed the exact environment and website tab, selected fields and sharing notice for this capture.',(Atspi.Role.CHECK_BOX,))
                        assert not confirm.get_state_set().contains(Atspi.StateType.CHECKED),'Changing fields clears prior confirmation'
                        assert not find('Authorize one capture',(Atspi.Role.PUSH_BUTTON,),enabled=False).get_state_set().contains(Atspi.StateType.ENABLED)
                        confirm.get_action_iface().do_action(0);click('Authorize one capture')
                        request_headers=find('Request headers',(Atspi.Role.CHECK_BOX,))
                        assert not request_headers.get_state_set().contains(Atspi.StateType.CHECKED),'Second capture also resets field choices'
                        assert not find('Authorize one capture',(Atspi.Role.PUSH_BUTTON,),enabled=False).get_state_set().contains(Atspi.StateType.ENABLED),'Second capture requires fresh field choices'
                        assert len(agent.call('page.har',{'id':har_fixture['profile'],'expected_run_id':har_fixture['run_id'],'tab_id':har_fixture['tab_id'],'action':'list'})['grants'])==2,'Second independently confirmed HAR authorization'
                        print('MCP_HAR_LINUX_UI_GRANTS: PASS native environment/tab selection; each field set independently confirmed before authorization',flush=True)
                for width, height in [(900, 560), (1280, 800)]:
                    control = find('Test local connection', (Atspi.Role.PUSH_BUTTON,))
                    assert control.get_component_iface().grab_focus()
                    linux['owned_window'](app.pid, key=0xff0d)
                    find('Connection verified', contains=True)
                    find(str(TOOL_COUNT)+' tools', contains=True)
                    find('Work with several tabs')
                    find('Ordinary text, dropdowns and checkboxes',contains=True)
                    find('Short network diagnostics')
                    find('No activity is not proof of a working connection',contains=True)
                    find('Short console diagnostics')
                    find('Console output can contain page text, account details or tokens',contains=True)
                    find('One-time HAR capture')
                    find('Full URLs, including paths and query values',contains=True)
                    if theme=='light':
                        for field_label in ['Request headers','Response headers','Request body','Response body']:
                            checkbox=find(field_label,(Atspi.Role.CHECK_BOX,))
                            assert not checkbox.get_state_set().contains(Atspi.StateType.CHECKED),field_label+' defaults off'
                    for label in ['Claude Desktop','Cursor','Codex CLI','Claude Code']:
                        find(label)
                    find('Max',contains=True)
                    linux['owned_window'](app.pid, key=0xff09)
                    find('Test local connection', (Atspi.Role.PUSH_BUTTON,)).get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                    linux['capture_window'](app.pid, width, height, HERE.parent / f'dist-win/mcp-linux-{theme}-{width}.png')
                print(f'MCP_LINUX_LAYOUT: PASS {theme} native keyboard/connection/tools; 900/1280',flush=True)
            if har_fixture:verify_native_har_capture(agent,har_fixture)
            running=[profile['id'] for profile in agent.call('profiles.list') if profile['running']]
            assert running==([har_fixture['profile']] if har_fixture else []),'The native flow owns only its HAR acceptance browser'
            print('MCP_LINUX_NATIVE: PASS actual GTK keyboard test action; local handshake/catalog/IPC result/version/current catalog tools; four independent client connect/disconnect cycles; HAR selected fields and confirmations; dark/light 900/1280', flush=True)
        finally:
            if app and app.poll() is None:
                with contextlib.suppress(Exception):
                    linux['owned_window'](app.pid, close=True)
                try:
                    app.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=8)
            if har_fixture:
                with contextlib.suppress(Exception):agent.call('profile.stop',dict(id=har_fixture['profile']))


if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8', errors='replace')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', type=Path, required=True)
    parser.add_argument('--core', type=Path, required=True)
    parser.add_argument('--codex', type=Path)
    parser.add_argument('--desktop', type=Path)
    parser.add_argument('--session-root', type=Path)
    parser.add_argument('--native-only', action='store_true')
    parser.add_argument('--tabs-only', action='store_true')
    parser.add_argument('--credentials-only', action='store_true', help='Actual native-only one-shot credential IPC, target changes, expiry and no-replay')
    parser.add_argument('--credentials-ui-only', action='store_true', help='Native credential account controls only; does not repeat backend acceptance')
    parser.add_argument('--forms-only', action='store_true')
    parser.add_argument('--upload-qualify', action='store_true')
    parser.add_argument('--uploads-only', action='store_true')
    parser.add_argument('--network-only', action='store_true')
    parser.add_argument('--console-only', action='store_true', help='Exercise exact desktop console grants and one-time MCP consumption')
    parser.add_argument('--har-only', action='store_true', help='Exercise selected-field bounded HAR capture and one-time desktop grant consumption')
    parser.add_argument('--page-regression', action='store_true', help='Reuse one Agent and core installation for network, forms, file authorizations and tabs')
    parser.add_argument('--upload-expiry', action='store_true')
    parser.add_argument('--gecko-root', type=Path)
    parser.add_argument('--gecko-archive', type=Path)
    args = parser.parse_args()
    if args.credentials_ui_only:
        if not args.desktop:parser.error('--credentials-ui-only requires --desktop')
        args.credentials_only=True
    if linux and not args.session_root:
        with linux['native_display'](True, manager=True), helpers['fixture_home']('fury-mcp-session-') as name:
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
            if args.tabs_only:command.append('--tabs-only')
            if args.credentials_only:command.append('--credentials-only')
            if args.credentials_ui_only:command.append('--credentials-ui-only')
            if args.forms_only:command.append('--forms-only')
            if args.upload_qualify:command.append('--upload-qualify')
            if args.uploads_only:command.append('--uploads-only')
            if args.network_only:command.append('--network-only')
            if args.console_only:command.append('--console-only')
            if args.har_only:command.append('--har-only')
            if args.page_regression:command.append('--page-regression')
            if args.upload_expiry:command.append('--upload-expiry')
            if args.gecko_root:command.extend(['--gecko-root',str(args.gecko_root.resolve())])
            if args.gecko_archive:command.extend(['--gecko-archive',str(args.gecko_archive.resolve())])
            process = subprocess.Popen(command, env=env, start_new_session=True)
            try:
                assert process.wait(timeout=600 if args.credentials_only else 360) == 0, 'Isolated Linux MCP acceptance'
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
