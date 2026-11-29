#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Manual backup acceptance using real SQLite, OS vaults, Chromium and native UI."""
import argparse
import contextlib
import ctypes
import hashlib
import http.server
import json
import os
from pathlib import Path
import runpy
import sqlite3
import subprocess
import sys
import threading
import time
import urllib.request
import uuid

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / 'verify-front-proxy.py'))
linux = runpy.run_path(str(HERE / 'verify-linux.py')) if os.name != 'nt' else None
WS = runpy.run_path(str(HERE.parent / 'core/verify/cdp.py'))['WS']
close_browser = runpy.run_path(str(HERE / 'verify-health.py'))['close_browser']
PASSWORD = 'fixture manual recovery passphrase'
SECRET = 'FIXTURE_PROXY_SECRET'
COOKIE = 'FIXTURE_PORTABLE_COOKIE'
STORAGE = 'FIXTURE_LOCAL_STORAGE'

def wait(check, label, timeout=120):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = check()
        if value:
            return value
        time.sleep(.1)
    raise AssertionError(label)

def job(agent, operation, request_id=None):
    request = dict(request_id=request_id or str(uuid.uuid4()), password=PASSWORD, **operation)
    agent.call('backup.start', request)
    return wait(lambda: (s if s['state'] not in ('running', 'cancelling') else None)
                if (s := agent.call('backup.status')) else None, 'Backup job reaches a real terminal state')

def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()

def await_agent(client):
    def ready():
        try:return client.call('status')
        except OSError:return False
    return wait(ready,'The actual independent native Agent is listening',30)

@contextlib.contextmanager
def origin(port=0):
    class Page(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_): pass
        def do_GET(self):
            body = b'<html><title>Backup account fixture</title><body>Retained account state</body></html>'
            self.send_response(200)
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Content-Type', 'text/html')
            self.end_headers()
            with contextlib.suppress(ConnectionError): self.wfile.write(body)
    server = http.server.ThreadingHTTPServer(('127.0.0.1', port), Page)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try: yield server.server_address[1]
    finally:
        server.shutdown(); server.server_close(); thread.join(timeout=3)

def cookie_jar(home, profile):
    root = home / 'profiles' / profile
    return next(p for p in (root/'Default/Network/Cookies',root/'Default/Cookies') if p.is_file())

def browser_state(agent, profile, url, write=False):
    started = agent.call('profile.launch',dict(id=profile,cdp=True,headless=True,background=True))
    endpoint = started['ws_endpoint']
    try:
        with urllib.request.urlopen(endpoint.replace('ws://','http://').split('/devtools')[0]+'/json/list',timeout=5) as response:
            pages = json.load(response)
        page = next(p for p in pages if p.get('type') == 'page')
        control = WS(page['webSocketDebuggerUrl'],timeout=15)
        try:
            control.call('Page.navigate',dict(url=url))
            wait(lambda: control.call('Runtime.evaluate',dict(expression='location.href',returnByValue=True)).get('result',{}).get('value') == url, 'Actual restored browser navigation')
            if write:
                control.call('Network.setCookie',dict(name='fury_backup',value=COOKIE,url=url,expires=int(time.time())+86400))
                expression = 'localStorage.setItem("fury_backup", '+json.dumps(STORAGE)+'); true'
                assert control.call('Runtime.evaluate',dict(expression=expression,returnByValue=True))['result']['value']
            cookie = control.call('Network.getCookies',dict(urls=[url]))['cookies']
            assert any(c['name']=='fury_backup' and c['value']==COOKIE for c in cookie), 'Real browser Cookie readback'
            assert control.call('Runtime.evaluate',dict(expression='localStorage.getItem("fury_backup")',returnByValue=True))['result']['value'] == STORAGE
        finally: control.close()
    finally:
        close_browser(endpoint)
        agent.call('profile.stop',dict(id=profile))

def make_source(args, root):
    home = root/'source';home.mkdir(exist_ok=True)
    agent = helpers['Agent'](args.agent,args.core,home)
    try:
        agent.start()
        project = agent.call('projects.create',dict(name='Manual backup fixture',notes='Retained project'))['id']
        proxy = agent.call('proxies.upsert',dict(id='',name='Retained proxy',kind='http',host='exit.invalid',port=3000,
            username='fixture-user',password=SECRET,last_country=None,last_ip=None,last_timezone=None,last_location=None,rotate_url=None,checker_url=None))['id']
        # Match the existing cross-platform identity fixture; the host OS does
        # not restrict which preserved browser persona may be selected.
        persona = next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
        profile = agent.call('profiles.upsert',dict(id='',project_id=project,name='Backup account',notes='Retained note',tags=['kept'],status='ready',persona_id=persona,fp_seed=741,
            proxy_id=None,proxy=None,timezone='Etc/UTC',languages=['en'],overrides={},start_urls=[],allow_no_proxy=True,last_opened_at=None))['id']
        with origin() as port:
            url = f'http://127.0.0.1:{port}/account'
            browser_state(agent,profile,url,write=True)
        jar = cookie_jar(home,profile)
        with contextlib.closing(sqlite3.connect(jar)) as db:
            blob = db.execute("SELECT encrypted_value FROM cookies WHERE name='fury_backup'").fetchone()[0]
            assert blob and blob[:3] != b'f10', 'Source Cookie uses the real OS-bound key, not a pre-seeded portable fixture'
        before = digest(jar)
        source_cipher = None
        with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
            source_cipher = db.execute('SELECT password FROM proxies WHERE id=?',(proxy,)).fetchone()[0]
            assert source_cipher.startswith('fury:v1:') and SECRET not in source_cipher
        agent.call('farm.create',dict(spec=dict(name='Retained scheduled task',action='warm',urls=[url],days=1,sites_per_day=[1,1],once_at_ms=int(time.time()*1000)+86400000),
            targets=[dict(id=profile,origin='local',name='Backup account',timezone='Etc/UTC')]))
        agent.call('localApi.settings.save',dict(enabled=False,port=35000))
        backup = job(agent,dict(operation='create',directory=str(root/'backups'),ui={'fury.theme':'light','fury.language':'zh'}))
        assert backup['state']=='complete', backup
        summary = backup['result']
        assert summary['cookie_profiles']==1 and (summary['profiles'],summary['proxies'])==(1,1)
        assert digest(jar)==before, 'Read-only Cookie conversion never rewrites the source jar'
        raw = Path(summary['path']).read_bytes()
        assert all(value.encode() not in raw for value in [SECRET,COOKIE,STORAGE,PASSWORD])
        assert not list((root/'backups').glob('*.pending'))
        facts = dict(profile=profile,proxy=proxy,project=project,port=port,path=summary['path'],sha256=summary['sha256'],source_cipher=source_cipher,source_cookie=before)
        (root/'fixture.json').write_text(json.dumps(facts),encoding='utf-8')
        # Persisted idempotency is tested through start first, without status.
        request = dict(operation='verify',path=summary['path'],password=PASSWORD,request_id=str(uuid.uuid4()))
        agent.call('backup.start',request)
        assert agent.call('backup.start',request)['id']==request['request_id']
        agent.call('backup.cancel',dict(id=request['request_id']))
        wait(lambda:agent.call('backup.status')['state']=='cancelled','Cancellation finishes')
        request['request_id']=str(uuid.uuid4())
        agent.call('backup.start',request)
        agent.process.kill();agent.process.wait(timeout=8)
        agent.log.close();agent.log=None
        agent.start()
        recovered = agent.call('backup.start',request)
        assert recovered['state']=='interrupted', 'Restart does not replay the first retried request'
        assert digest(summary['path'])==summary['sha256']
        assert len(agent.call('backup.history')['items'])==1
        request['request_id']=str(uuid.uuid4())
        agent.call('backup.start',request)
        shutdown=agent.call('agent.shutdown')
        assert shutdown.get('waiting_for_backup') or shutdown.get('stopping')
        agent.process.wait(timeout=20)
        assert agent.process.returncode==0,'Ordinary shutdown waits for durable completion'
        agent.log.close();agent.log=None;agent.start()
        assert agent.call('backup.status')['state']=='complete','Shutdown preserves the final backup result'
        print('MANUAL_BACKUP_SOURCE: PASS (real OS-encrypted Cookie; read-only rekey; full encrypted archive; original IDs/secrets; cancel; persisted restart/no replay; graceful shutdown; no automatic deletion)',flush=True)
    finally: agent.stop()

def restore_target(args,root):
    facts = json.loads((root/'fixture.json').read_text(encoding='utf-8'))
    target = root/'restored'
    home = root/'target-agent';home.mkdir(exist_ok=True)
    agent = helpers['Agent'](args.agent,args.core,home)
    restored_agent = None
    try:
        agent.start()
        wrong = dict(operation='restore',path=facts['path'],password='wrong fixture password',target=str(target))
        request = dict(wrong,request_id=str(uuid.uuid4()))
        agent.call('backup.start',request)
        failed = wait(lambda:(s if s['state']=='failed' else None) if (s:=agent.call('backup.status')) else None,'Wrong passphrase terminates')
        assert failed['error']=='backup.invalidArchive' and not target.exists()
        good = job(agent,dict(operation='verify',path=facts['path']))
        assert good['state']=='complete' and good['result']['sha256']==facts['sha256']
        result = job(agent,dict(operation='restore',path=facts['path'],target=str(target)))
        assert result['state']=='complete', result
        assert (result['result']['profiles'],result['result']['proxies'],result['result']['cookie_profiles'])==(1,1,1)
        with contextlib.closing(sqlite3.connect(target/'fury.db')) as db:
            assert db.execute('PRAGMA integrity_check').fetchone()[0]=='ok'
            cipher = db.execute('SELECT password FROM proxies WHERE id=?',(facts['proxy'],)).fetchone()[0]
            assert cipher.startswith('fury:v1:') and SECRET not in cipher and cipher!=facts['source_cipher']
            assert not db.execute("SELECT key FROM agent_settings WHERE key IN ('backup_policy','backup_status','backup_history')").fetchall()
            assert not json.loads(db.execute("SELECT value FROM agent_settings WHERE key='local_api_settings'").fetchone()[0])['enabled']
            assert not db.execute('SELECT id FROM api_tokens WHERE revoked_at IS NULL').fetchall()
            assert not db.execute('SELECT id FROM proxy_leases').fetchall()
        farms = json.loads((target/'farms.json').read_text())
        assert farms and all(f['paused'] for f in farms)
        restored_agent = helpers['Agent'](args.agent,args.core,target);restored_agent.start()
        profiles = restored_agent.call('profiles.list')
        assert len(profiles)==1 and profiles[0]['id']==facts['profile'] and profiles[0]['fp_seed']==741 and profiles[0]['notes']=='Retained note'
        assert restored_agent.call('proxies.get',dict(id=facts['proxy']))['password']==SECRET
        assert restored_agent.call('backup.history')==dict(items=[],restored=True)
        assert not restored_agent.call('localApi.settings.get')['enabled']
        with origin(facts['port']) as port:
            browser_state(restored_agent,facts['profile'],f'http://127.0.0.1:{port}/account')
        restored_agent.stop();restored_agent.start()
        assert restored_agent.call('proxies.get',dict(id=facts['proxy']))['password']==SECRET
        assert digest(facts['path'])==facts['sha256']
        assert not list(root.glob('*.pending'))
        vault_scope = 'two independent Secret Services' if os.name != 'nt' else 'real Windows vault; no cross-machine Windows claim'
        print('MANUAL_BACKUP_RESTORE: PASS (ordinary wrong-pass retry; '+vault_scope+'; same profile/proxy IDs, seed, account storage and Cookie readback; API off/tasks paused; restart; archive unchanged)',flush=True)
    finally:
        if restored_agent:restored_agent.stop()
        agent.stop()

@contextlib.contextmanager
def secret_service(root):
    log=(root/'secret-service.log').open('wb')
    process=subprocess.Popen(['gnome-keyring-daemon','--foreground','--unlock','--components=secrets'],stdin=subprocess.PIPE,stdout=log,stderr=log)
    try:
        process.stdin.write(b'fixture-only-unlock-passphrase');process.stdin.close()
        def ready():
            assert process.poll() is None,'Owned Secret Service is alive'
            r=subprocess.run(['gdbus','call','--session','--dest','org.freedesktop.DBus','--object-path','/org/freedesktop/DBus','--method','org.freedesktop.DBus.NameHasOwner','org.freedesktop.secrets'],capture_output=True,timeout=3)
            return r.returncode==0 and r.stdout.strip()==b'(true,)'
        wait(ready,'Owned Secret Service readiness',15)
        yield
    finally:
        if process.poll() is None:process.terminate();process.wait(timeout=8)
        log.close()


def native_windows(args, root):
    import shutil
    import socket
    resize = runpy.run_path(str(HERE/'verify-proxy-session.py'))['window_size']
    facts = json.loads((root/'fixture.json').read_text(encoding='utf-8'))
    home = root/'source';agent = helpers['Agent'](args.agent,args.core,home)
    app = None;log = None;copy_agent = None;copy_pid = None
    endpoint = 'http://127.0.0.1:9336'
    target = root/'backups'/'Native-Restored'
    def ui(mode):
        command=['node',str(HERE/'verify-backup.mjs'),endpoint,mode,str(app.pid),str(root/'backups'),facts['path'],target.name]
        subprocess.run(command,check=True,timeout=240)
    def close_window(pid):
        subprocess.run([shutil.which('pwsh') or 'powershell','-NoProfile','-Command',
            f'(Get-Process -Id {pid} -ErrorAction SilentlyContinue).CloseMainWindow() | Out-Null'],creationflags=subprocess.CREATE_NO_WINDOW,
            stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=8)
    try:
        agent.start()
        with socket.socket() as sock:sock.bind(('127.0.0.1',9336))
        env={**agent.env,'FURY_AGENT':str(args.agent),'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9336','WEBVIEW2_USER_DATA_FOLDER':str(home/'webview')}
        log=(home/'native.log').open('ab')
        app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        def ready():
            assert app.poll() is None,'Owned native desktop remains open'
            try:
                with urllib.request.urlopen(endpoint+'/json/version',timeout=1):return True
            except OSError:return False
        wait(ready,'Native desktop CDP readiness',25)
        resize(app.pid,1280,800);ui('flow')
        child=subprocess.check_output([shutil.which('pwsh') or 'powershell','-NoProfile','-Command',
            f'Get-CimInstance Win32_Process | Where-Object {{$_.ParentProcessId -eq {app.pid} -and $_.Name -eq \'fury-desktop.exe\'}} | Select-Object -ExpandProperty ProcessId'],creationflags=subprocess.CREATE_NO_WINDOW,text=True,timeout=8)
        copy_pid=int(child.strip());assert copy_pid!=app.pid
        copy_agent=helpers['Agent'](args.agent,args.core,target)
        wait(lambda: target.is_dir() and not (target/'.restore-ui.json').exists(),'Independent native copy applies whitelisted preferences',30)
        await_agent(copy_agent)
        assert copy_agent.call('backup.history')==dict(items=[],restored=True)
        assert copy_agent.call('proxies.get',dict(id=facts['proxy']))['password']==SECRET
        assert len(copy_agent.call('profiles.list'))==1 and len(agent.call('profiles.list'))==1
        with origin(facts['port']) as port:browser_state(copy_agent,facts['profile'],f'http://127.0.0.1:{port}/account')
        assert not copy_agent.call('localApi.settings.get')['enabled']
        assert copy_agent.call('farm.list')['farms'][0]['paused']
        for width,height,label in [(1280,800,'wide'),(900,560,'minimum')]:
            resize(app.pid,width,height)
            for theme in ('dark','light'):ui(label+'-'+theme)
        assert not list((root/'backups').glob('*.pending'))
        assert digest(facts['path'])==facts['sha256']
        print('MANUAL_BACKUP_NATIVE_READBACK: PASS (actual second native process; independent home/preferences; real proxy secret, browser Cookie and local storage; source retained; all task scratch owned)',flush=True)
    finally:
        if copy_pid:close_window(copy_pid)
        if copy_agent:
            with contextlib.suppress(Exception):copy_agent.call('agent.shutdown')
        if app and app.poll() is None:
            close_window(app.pid)
            try:app.wait(timeout=12)
            except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=5)
        if log:log.close()
        agent.stop()

def native_linux(args, root):
    import gi
    gi.require_version('Atspi','2.0');gi.require_version('Gdk','3.0')
    from gi.repository import Atspi,Gdk,GdkX11,GLib
    Atspi.init();Atspi.set_timeout(1500,1500)
    facts=json.loads((root/'fixture.json').read_text())
    home=root/'source';agent=helpers['Agent'](args.agent,args.core,home)
    app=None;copy_pid=None;copy_agent=None
    target=root/'backups'/'native-restored-linux'
    log=(root/'linux-backup-desktop.log').open('wb')
    def nodes():
        desktop=Atspi.get_desktop(0)
        queue=[desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
        queue=[n for n in queue if n.get_process_id()==app.pid]
        result=[]
        while queue and len(result)<2000:
            n=queue.pop(0);result.append(n)
            queue.extend(n.get_child_at_index(i) for i in range(min(n.get_child_count(),2000-len(result))))
        return result
    def find(name,roles=None,enabled=False):
        observed=[]
        def locate():
            nonlocal observed
            assert app.poll() is None,'Owned Linux native window remains open'
            try:
                observed=[]
                for n in nodes():
                    title=n.get_name();role=n.get_role();states=n.get_state_set()
                    if title:observed.append((title,n.get_role_name()))
                    if (title==name or roles and role in roles and title.startswith(name+' ')) and (not roles or role in roles):
                        if enabled and not states.contains(Atspi.StateType.ENABLED):continue
                        if not states.contains(Atspi.StateType.SHOWING):n.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                        if n.get_state_set().contains(Atspi.StateType.SHOWING):return n
            except GLib.GError as error:
                if error.domain!='atspi_error':raise
        try:return wait(locate,'Linux native control '+name,25)
        except AssertionError:
            print('LINUX_BACKUP_CONTROLS',observed[-45:],flush=True);raise
    def click(name,roles=(Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON)):
        node=find(name,roles,True);assert node.get_action_iface().do_action(0)
    def fill(name,value):
        node=find(name,(Atspi.Role.ENTRY,Atspi.Role.PASSWORD_TEXT),True)
        # WSLg forwards real desktop keyboard events through its Windows host.
        # Give only this owned window a unique caption before host automation.
        caption='Fury backup fixture '+str(app.pid)
        x=ctypes.CDLL('libX11.so.6')
        x.XOpenDisplay.argtypes=[ctypes.c_char_p];x.XOpenDisplay.restype=ctypes.c_void_p
        x.XStoreName.argtypes=[ctypes.c_void_p,ctypes.c_ulong,ctypes.c_char_p]
        x.XInternAtom.argtypes=[ctypes.c_void_p,ctypes.c_char_p,ctypes.c_int];x.XInternAtom.restype=ctypes.c_ulong
        x.XChangeProperty.argtypes=[ctypes.c_void_p,ctypes.c_ulong,ctypes.c_ulong,ctypes.c_ulong,ctypes.c_int,ctypes.c_int,ctypes.c_char_p,ctypes.c_int]
        x.XFlush.argtypes=[ctypes.c_void_p];x.XCloseDisplay.argtypes=[ctypes.c_void_p]
        display=x.XOpenDisplay(None);assert display
        try:
            main=linux['owned_window'](app.pid)
            assert x.XStoreName(display,main,caption.encode())
            x.XChangeProperty(display,main,x.XInternAtom(display,b'_NET_WM_NAME',0),x.XInternAtom(display,b'UTF8_STRING',0),8,0,caption.encode(),len(caption))
            x.XFlush(display)
        finally:x.XCloseDisplay(display)
        shell=Path('/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe')
        assert shell.is_file(),'This native keyboard acceptance targets the recorded WSLg host'
        escaped=value.replace("'","''")
        import base64
        def host(script):
            command=[str(shell),'-NoProfile','-OutputFormat','Text','-EncodedCommand',base64.b64encode(script.encode('utf-16le')).decode()]
            completed=subprocess.run(command,capture_output=True,timeout=8)
            assert completed.returncode==0,'Owned WSLg native keyboard bridge: '+completed.stderr.decode('utf-8',errors='replace')[-1000:]
        setup="$ErrorActionPreference='Stop';$s=New-Object -ComObject WScript.Shell;"
        host(setup+f"if(!$s.AppActivate('{caption}')){{throw 'Owned WSLg window is not active'}};Start-Sleep -Milliseconds 200")
        assert find(name,(Atspi.Role.ENTRY,Atspi.Role.PASSWORD_TEXT),True).get_component_iface().grab_focus()
        time.sleep(.2)
        host(setup+"$s.SendKeys('^a');Start-Sleep -Milliseconds 100;"+f"$s.SendKeys('{escaped}');Start-Sleep -Milliseconds 200")
        time.sleep(.2)
        # Password accessibility names do not promise a masked character count.
        # The enabled action and actual encrypted job outcome verify the input.
    def completed(name):
        find(name)
        wait(lambda:agent.call('backup.status')['state']=='complete','Native completion is durable')
    try:
        agent.start()
        env={**agent.env,'FURY_AGENT':str(args.agent),'GDK_BACKEND':'x11',
            'GTK_IM_MODULE':'gtk-im-context-simple','XMODIFIERS':'@im=none'}
        env.pop('WAYLAND_DISPLAY',None)
        app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log)
        click('Settings');click('Data',(Atspi.Role.PAGE_TAB,))
        find('Local backup & recovery')
        click('Choose folder…');click('Open')
        fill('Recovery passphrase',PASSWORD);fill('Confirm passphrase',PASSWORD)
        click('Start backup');completed('Backup created and verified')
        click('Verify backup');click('Choose backup…')
        entry=find(Path(facts['path']).name,(Atspi.Role.TABLE_CELL,Atspi.Role.LIST_ITEM))
        action=entry.get_action_iface()
        if action and action.get_n_actions():
            assert action.do_action(0)
        else:
            assert entry.get_component_iface().grab_focus()
        click('Open')
        fill('Recovery passphrase','incorrect fixture password');click('Start verification')
        find('Operation did not complete')
        fill('Recovery passphrase',PASSWORD);click('Start verification');completed('Backup integrity verified')
        click('Restore a copy');fill('Copy name',target.name);fill('Recovery passphrase',PASSWORD)
        click('Create restored copy');click('Create restored copy')
        completed('Independent workspace is ready');click('Open independent copy')
        def opened():
            result=subprocess.run(['pgrep','-P',str(app.pid),'-f','fury-desktop'],capture_output=True,text=True,timeout=3)
            return int(result.stdout.strip()) if result.returncode==0 and result.stdout.strip().isdigit() else None
        copy_pid=wait(opened,'Actual second Linux native process')
        assert Path(f'/proc/{copy_pid}/exe').resolve()==args.desktop.resolve()
        wait(lambda:target.is_dir() and not (target/'.restore-ui.json').exists(),'Native restored preferences applied',30)
        copy_agent=helpers['Agent'](args.agent,args.core,target)
        assert copy_agent.pipe!=agent.pipe
        await_agent(copy_agent)
        assert copy_agent.call('backup.history')==dict(items=[],restored=True)
        assert copy_agent.call('proxies.get',dict(id=facts['proxy']))['password']==SECRET
        assert len(copy_agent.call('profiles.list'))==len(agent.call('profiles.list'))==1
        assert not copy_agent.call('localApi.settings.get')['enabled']
        assert copy_agent.call('farm.list')['farms'][0]['paused']
        with origin(facts['port']) as port:browser_state(copy_agent,facts['profile'],f'http://127.0.0.1:{port}/account')
        window=GdkX11.X11Window.foreign_new_for_display(Gdk.Display.get_default(),linux['owned_window'](app.pid))
        for theme,label in [('dark','Dark'),('light','Light')]:
            click('General',(Atspi.Role.PAGE_TAB,));click(label);click('Data',(Atspi.Role.PAGE_TAB,))
            for width,height in [(1280,800),(900,560)]:
                window.resize(width,height);Gdk.Display.get_default().sync()
                wait(lambda:tuple(window.get_geometry()[2:])==(width,height),'Linux native window geometry',5)
                time.sleep(.2);Gdk.error_trap_push()
                picture=Gdk.pixbuf_get_from_window(window,0,0,width,height)
                Gdk.Display.get_default().sync();error=Gdk.error_trap_pop()
                assert not error and picture
                picture.savev(str(HERE.parent/f'dist-win/backup-full-linux-{theme}-{width}.png'),'png',[],[])
        assert digest(facts['path'])==facts['sha256']
        print('MANUAL_BACKUP_LINUX_NATIVE: PASS (actual GTK/WebKit forms and native chooser; create/verify/wrong-pass/restore; independent native home/socket/preferences; real Cookie/secret/account storage; dark/light 900/1280; original archive retained)',flush=True)
    finally:
        if copy_pid:
            with contextlib.suppress(Exception):linux['owned_window'](copy_pid,close=True)
        if copy_agent:
            with contextlib.suppress(Exception):copy_agent.call('agent.shutdown')
        if app and app.poll() is None:
            with contextlib.suppress(Exception):linux['owned_window'](app.pid,close=True)
            try:app.wait(timeout=12)
            except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=5)
        agent.stop();log.close()

def run(args):
    args.agent=args.agent.resolve();args.core=args.core.resolve()
    assert args.agent.is_file() and args.core.is_file(),'Reuse existing real binaries'
    if args.session:
        with secret_service(args.root):
            if args.session=='source':
                make_source(args,args.root)
                if args.desktop:native_linux(args,args.root)
            else:restore_target(args,args.root)
        return
    with helpers['fixture_home']('fury-manual-backup-') as name:
        root=Path(name)
        if os.name=='nt':
            make_source(args,root)
            if args.desktop:native_windows(args,root)
            restore_target(args,root)
        else:
            for phase in ('source','target'):
                realm=root/phase;realm.mkdir(exist_ok=True)
                env=dict(os.environ)
                for key in ('DBUS_SESSION_BUS_ADDRESS','FURY_HOME','FURY_SOCKET','GNOME_KEYRING_CONTROL','SSH_AUTH_SOCK'):env.pop(key,None)
                for key,folder in dict(HOME='user',XDG_DATA_HOME='data',XDG_CONFIG_HOME='config',XDG_CACHE_HOME='cache',XDG_RUNTIME_DIR='runtime',TMPDIR='tmp').items():
                    path=realm/folder;path.mkdir(mode=0o700);env[key]=str(path)
                command=['dbus-run-session','--',sys.executable,str(Path(__file__).resolve()),'--agent',str(args.agent),'--core',str(args.core),'--session',phase,'--root',str(root)]
                if args.desktop:command.extend(['--desktop',str(args.desktop.resolve())])
                process=subprocess.Popen(command,env=env,start_new_session=True)
                try:assert process.wait(timeout=240)==0,'Independent Secret Service '+phase
                finally:
                    if process.poll() is None:
                        import signal
                        os.killpg(process.pid,signal.SIGTERM);process.wait(timeout=8)
                    linux['stop_fixture_processes'](realm)
        print('MANUAL_BACKUP_CLEANUP: PASS (owned agents, browsers and keyring services exited; no pending directories)',flush=True)
    assert not root.exists()

if __name__=='__main__':
    sys.stdout.reconfigure(encoding='utf-8',errors='replace')
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--agent',type=Path,required=True);p.add_argument('--core',type=Path,required=True)
    p.add_argument('--desktop',type=Path)
    p.add_argument('--session',choices=['source','target']);p.add_argument('--root',type=Path)
    run(p.parse_args())
