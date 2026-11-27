#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual local Chromium windows, IPC and optional native synchronizer journey."""
import argparse
import contextlib
import http.server
import json
import os
from pathlib import Path
import runpy
import shutil
import socket
import subprocess
import time
import urllib.request

helper=runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
resize=runpy.run_path(str(Path(__file__).with_name('verify-proxy-session.py')))['window_size']

def origin():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path.startswith('/json'):
                body=b'{"ip":"203.0.113.42","country":"SG","timezone":"Etc/UTC"}'
                kind='application/json'
            else:
                body=b'''<!doctype html><html><head><title>Mirror fixture</title></head><body style="font:18px sans-serif;padding:30px;min-height:1600px">
<h1>Local mirror fixture</h1><button id="click" onclick="count.textContent=Number(count.textContent)+1">Add click</button>
<p id="count">0</p><form onsubmit="event.preventDefault();submits.textContent=Number(submits.textContent)+1">
<label>Account <input id="field" oninput="inputs.textContent=Number(inputs.textContent)+1"></label><button type="submit">Submit</button></form>
<p id="inputs">0</p><p id="submits">0</p><button id="disable" onclick="field.disabled=!field.disabled">Toggle field</button>
<a id="next" href="/next">Next page</a><input class="multiple"><input class="multiple">
</body></html>'''
                kind='text/html'
            self.send_response(200)
            self.send_header('Content-Type',kind)
            self.send_header('Content-Length',str(len(body)))
            self.send_header('Connection','close');self.end_headers()
            with contextlib.suppress(OSError):self.wfile.write(body)
        def log_message(self,*args):pass
    return helper['Server'](('127.0.0.1',0),Handler)

def run(args):
    assert os.name=='nt'
    with helper['fixture_home']('fury-mirror-') as temp,contextlib.ExitStack() as stack:
        home=Path(temp);server=stack.enter_context(helper['serve'](origin()))
        front=stack.enter_context(helper['serve'](helper['proxy']('front-user','front-password',{
            'mirror.invalid:80':server.server_address,'check.invalid:80':server.server_address})))
        agent=helper['Agent'](args.agent.resolve(),args.core.resolve(),home)
        ids=[];app=None
        try:
            agent.start()
            agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],
                username='front-user',password='front-password',clear_auth=False))
            persona=next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            for name in ['Mirror Alpha','Mirror Beta']:
                profile=dict(id='',project_id=None,name=name,notes='',tags=[],status='',persona_id=persona,fp_seed=700+len(ids),
                    proxy_id=None,timezone='Etc/UTC',languages=None,overrides={},start_urls=['http://mirror.invalid/'],allow_no_proxy=True,last_opened_at=None)
                ids.append(agent.call('profiles.upsert',profile)['id'])
            agent.call('mirror.start',dict(profile_ids=ids,typing=False),error=True,code='mir.consent')
            agent.call('mirror.start',dict(profile_ids=[ids[0],ids[0]],typing=False,acknowledge_cdp=True),error=True,code='mir.invalid')
            assert not any(p['running'] for p in agent.call('profiles.list'))
            # Existing non-CDP windows must not be silently restarted.
            agent.call('profile.launch',dict(id=ids[0],cdp=False))
            partial=agent.call('mirror.start',dict(profile_ids=ids,typing=False,acknowledge_cdp=True))
            assert any(r['code']=='mir.openWithoutCdp' for r in partial['refused'])
            assert ids[0] not in partial['joined']
            agent.call('mirror.stop');agent.call('profile.stop',dict(id=ids[0]))
            started=agent.call('mirror.start',dict(profile_ids=ids,typing=False,acknowledge_cdp=True))
            assert set(started['joined'])==set(ids)
            endpoints=[]
            fixture=home/'mirror-fixture.json'
            fixture.write_text(json.dumps({'home':str(home),'ids':ids,'endpoints':endpoints,'url':'http://mirror.invalid/'}),encoding='utf-8')
            result=subprocess.run(['node',str(Path(__file__).with_suffix('.mjs')),'backend',str(fixture)],timeout=140)
            assert result.returncode==0,'Real Chromium synchronizer behavior must pass'
            print('PASS IPC consent/duplicate limits and existing non-CDP refusal without restart',flush=True)
            if args.desktop:
                env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9331',
                    'WEBVIEW2_USER_DATA_FOLDER':str(home/'webview')}
                for mode in ['main','minimum','restart']:
                    log=(home/'desktop.log').open('ab')
                    try:
                        with socket.socket() as s:s.bind(('127.0.0.1',9331))
                        app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
                        deadline=time.monotonic()+25
                        while time.monotonic()<deadline:
                            assert app.poll() is None,'Close the ordinary Fury manager before isolated single-instance verification'
                            try:
                                with urllib.request.urlopen('http://127.0.0.1:9331/json/version',timeout=1):break
                            except OSError:time.sleep(.2)
                        else:raise AssertionError('Native CDP endpoint did not start')
                        resize(app.pid,900 if mode=='minimum' else 1280,560 if mode=='minimum' else 800)
                        result=subprocess.run(['node',str(Path(__file__).with_name('verify-mirror-ui.mjs')),'http://127.0.0.1:9331',mode,str(fixture)],timeout=130)
                        assert result.returncode==0,'Native mirror journey must pass'
                    finally:
                        if app and app.poll() is None:
                            subprocess.run([shutil.which('pwsh') or 'powershell','-NoProfile','-Command',f'(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null'],
                                stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW,timeout=5)
                            try:app.wait(timeout=10)
                            except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=5)
                        app=None;log.close();time.sleep(1)
            status=agent.call('mirror.status')
            agent.call('mirror.stop')
            for profile in ids:agent.call('profile.stop',{'id':profile})
            logs=(home/'runtime.log').read_text(errors='replace')
            for token in ['WINDOW_A_SECRET','WINDOW_B_SECRET','NATIVE_ALPHA_SECRET','NATIVE_BETA_SECRET']:
                assert token not in logs,'Typed text must not enter logs'
            print('MIRROR_RUNTIME: PASS (actual Chromium, local pages only, no user data changed)',flush=True)
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):agent.call('mirror.stop')
                for profile in ids:
                    with contextlib.suppress(Exception):agent.call('profile.stop',{'id':profile})
            agent.stop()

if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--agent',type=Path,required=True);parser.add_argument('--core',type=Path,required=True)
    parser.add_argument('--desktop',type=Path)
    run(parser.parse_args())
