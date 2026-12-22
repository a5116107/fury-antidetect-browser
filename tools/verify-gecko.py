#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real managed Gecko installation, isolation and the existing two-hop route."""
import argparse
import contextlib
import ctypes
import http.server
import json
import os
from pathlib import Path
import runpy
import stat
import subprocess
import sys
import threading
import time
import urllib.parse
import urllib.request
import uuid

HERE=Path(__file__).resolve().parent
helpers=runpy.run_path(str(HERE/'verify-front-proxy.py'))
wait=runpy.run_path(str(HERE/'verify-backup.py'))['wait']
linux=runpy.run_path(str(HERE/'verify-linux.py')) if os.name!='nt' else None
ID='camoufox-159.0-beta.43'

def windows_location_denied():
    if os.name!='nt':return False
    import winreg
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,r'SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location') as key:
            return winreg.QueryValueEx(key,'Value')[0]=='Deny'
    except OSError:return False

def resume_agent(agent):
    # A normally closed native shell may also close its idle sidecar. The raw
    # test client, unlike the desktop's production IPC client, must reconnect.
    try:agent.call('status')
    except (OSError,AssertionError) as error:
        if isinstance(error,AssertionError) and str(error)!='Agent closed the IPC response':raise
        agent.process.wait(timeout=5)
        agent.stop();agent.start()

def native_windows(args,agent,home,mode):
    port=runpy.run_path(str(HERE/'verify-health.py'))['free_port']()
    before=helpers['desktop_config_digest']()
    env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'WEBVIEW2_USER_DATA_FOLDER':str(home/'webview'),
        'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':f'--remote-debugging-port={port}'}
    app=None
    with (home/'desktop.log').open('ab') as log:
      try:
        app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
        def ready():
            assert app.poll() is None,'Actual native desktop stays open'
            try:
                with opener.open(f'http://127.0.0.1:{port}/json/version',timeout=1):return True
            except OSError:return False
        wait(ready,'Native Gecko manager readiness',30)
        subprocess.run(['node',str(Path(__file__).with_suffix('.mjs')),f'http://127.0.0.1:{port}',mode,str(app.pid),str(args.archive.resolve())],check=True,timeout=360)
      except BaseException:
        log.flush()
        (HERE.parent/'dist-win/gecko-windows-native-application.log').write_bytes((home/'desktop.log').read_bytes())
        raise
      finally:
        if app and app.poll() is None:
            subprocess.run(['pwsh','-NoProfile','-Command',f'(Get-Process -Id {app.pid} -ErrorAction SilentlyContinue).CloseMainWindow() | Out-Null'],capture_output=True,creationflags=subprocess.CREATE_NO_WINDOW,timeout=8)
            try:app.wait(timeout=12)
            except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=8)
    assert helpers['desktop_config_digest']()==before,'The original desktop preferences are preserved'
    resume_agent(agent)

def native_linux(args,agent,home,mode):
    import gi
    gi.require_version('Atspi','2.0')
    from gi.repository import Atspi,GLib
    Atspi.init();Atspi.set_timeout(1500,1500);app=None;wm=None
    with (home/'desktop.log').open('ab') as log:
      try:
        env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'GDK_BACKEND':'x11','GTK_IM_MODULE':'gtk-im-context-simple',
            'XMODIFIERS':'@im=none','WEBKIT_DISABLE_DMABUF_RENDERER':'1'}
        env.pop('WAYLAND_DISPLAY',None)
        if args.virtual_display:
            config=home/'twmrc';config.write_text('RandomPlacement\nNoGrabServer\nTitleFont "fixed"\nResizeFont "fixed"\nMenuFont "fixed"\nIconFont "fixed"\nIconManagerFont "fixed"\n',encoding='utf-8')
            wm=subprocess.Popen(['twm','-f',str(config)],env=env,stdout=log,stderr=log)
            time.sleep(.3);assert wm.poll() is None,'Owned X11 window manager starts'
        app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log)
        def nodes():
            root=Atspi.get_desktop(0);queue=[root.get_child_at_index(i) for i in range(root.get_child_count())]
            queue=[n for n in queue if n.get_process_id()==app.pid];result=[]
            while queue and len(result)<2500:
                node=queue.pop(0)
                if node is None:continue
                result.append(node)
                queue.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(),2500-len(result))))
            return result
        def find(name,roles=None,contains=False):
            observed=[]
            def locate():
                nonlocal observed
                assert app.poll() is None,'Linux native desktop stays open'
                observed=[]
                try:
                    for node in nodes():
                        title=node.get_name();role=node.get_role();states=node.get_state_set()
                        if not title and (text:=node.get_text_iface()):title=Atspi.Text.get_text(text,0,-1)
                        if title:observed.append((title,node.get_role_name()))
                        if (title==name or contains and name in title) and (not roles or role in roles):
                            if not states.contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                            if node.get_state_set().contains(Atspi.StateType.SHOWING):return node
                except GLib.GError as error:
                    if error.domain!='atspi_error':raise
            try:return wait(locate,'Linux Gecko native control '+name,30)
            except AssertionError:print('GECKO_LINUX_CONTROLS',observed[-55:],flush=True);raise
        def click(name,roles=(Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON),contains=False):
            assert find(name,roles,contains).get_action_iface().do_action(0)
        def fill(name,value):linux['type_input'](app.pid,find(name,(Atspi.Role.ENTRY,)),value)
        if mode=='resource':
            def row_button(labels):
                parent=find('Target')
                for _ in range(16):
                    if parent.get_role()==Atspi.Role.TABLE_ROW:break
                    parent=parent.get_parent()
                queue=[parent]
                while queue:
                    node=queue.pop(0)
                    if node.get_name() in labels and node.get_role()==Atspi.Role.PUSH_BUTTON:return node
                    queue.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
            def row_click(*labels):
                assert wait(lambda:row_button(labels),'Resource native row control '+str(labels),30).get_action_iface().do_action(0)
            def saved():return next(p for p in agent.call('profiles.list') if p['name']=='Target')
            def advanced():click('Advanced',(Atspi.Role.PAGE_TAB,))
            def edit():row_click('Edit');advanced()
            def select(name,blocked=True):
                assert find(name,(Atspi.Role.COMBO_BOX,)).get_component_iface().grab_focus()
                for key in (0xff50,*([0xff54] if blocked else []),0xff0d,0xff09):linux['owned_window'](app.pid,key=key)
            expected=dict(block_images=True,block_video=True,allowed_origins=['https://example.test:8443'])
            edit();before=saved()['overrides']
            fill('Media exception origins','https://example.test/')
            find('Use up to 100 exact HTTP(S) origins for resource exceptions, including the scheme and optional port, with no path or wildcard.')
            assert not find('Save').get_state_set().contains(Atspi.StateType.ENABLED)
            assert saved()['overrides']==before,'Invalid native form keeps original saved data'
            fill('Media exception origins',expected['allowed_origins'][0])
            select('Image loading');select('Video loading and playback')
            fill('Additional hidden fonts','Fixture resource reset font')
            click('Machine settings',(Atspi.Role.PAGE_TAB,));click('Reset all to the machine');advanced()
            click('Save')
            wait(lambda:saved()['overrides'].get('resource_policy')==expected,'Native GTK media save independently read back')
            for theme,label in [('dark','Dark'),('light','Light')]:
                click('Settings');click(label);click('Done');edit()
                for width,height in [(900,560),(1280,800)]:
                    for name in ('Image loading','Video loading and playback'):
                        node=find(name,(Atspi.Role.COMBO_BOX,))
                        assert node.get_state_set().contains(Atspi.StateType.ENABLED)
                        menu=node.get_child_at_index(0)
                        selection=menu.get_selection_iface()
                        selected=selection.get_selected_child(0) if selection else None
                        assert selected is not None and selected.get_name()=='Block',(name,[(menu.get_child_at_index(i).get_name(),menu.get_child_at_index(i).get_state_set().get_states()) for i in range(menu.get_child_count())])
                    text=find('Media exception origins',(Atspi.Role.ENTRY,))
                    assert Atspi.Text.get_text(text,0,-1)==expected['allowed_origins'][0]
                    assert find('Image loading',(Atspi.Role.COMBO_BOX,)).get_component_iface().grab_focus()
                    linux['owned_window'](app.pid,key=0xff09)
                    wait(lambda:find('Video loading and playback',(Atspi.Role.COMBO_BOX,)).get_state_set().contains(Atspi.StateType.FOCUSED),'Native media keyboard moves to video')
                    linux['owned_window'](app.pid,key=0xff09)
                    wait(lambda:text.get_state_set().contains(Atspi.StateType.FOCUSED),'Native media keyboard moves to origins')
                    text.get_component_iface().scroll_to(Atspi.ScrollType.TOP_EDGE)
                    linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/ag15-media-editor-linux-{theme}-{width}.png')
                click('Cancel')
            target=saved()['id'];row_click('Open','Start and switch','Start & switch')
            wait(lambda:target in agent.call('status')['running'],'Native GTK qualified media environment opens',45)
            wait(lambda:row_button(('Stop','Close')),'Native GTK row reflects the running environment')
            edit()
            for name,role in [('Image loading',Atspi.Role.COMBO_BOX),('Video loading and playback',Atspi.Role.COMBO_BOX),('Media exception origins',Atspi.Role.ENTRY)]:
                wait(lambda:not find(name,(role,)).get_state_set().contains(Atspi.StateType.ENABLED),'Active native media setting read-only: '+name)
            click('Cancel');row_click('Stop','Close')
            wait(lambda:target not in agent.call('status')['running'],'Native GTK media environment stops',45)
            def stopped_ready():
                control=row_button(('Open','Start and switch','Start & switch'))
                return control and control.get_state_set().contains(Atspi.StateType.ENABLED)
            wait(stopped_ready,'Native GTK Stop receipt completes and row is usable',45)
            assert saved()['overrides']['resource_policy']==expected
            edit();select('Image loading',False);select('Video loading and playback',False);fill('Media exception origins','');click('Save')
            wait(lambda:saved()['overrides']['resource_policy']==dict(block_images=False,block_video=False,allowed_origins=[]),'Native GTK explicit off and exception clear persists')
            edit();select('Image loading');select('Video loading and playback');fill('Media exception origins',expected['allowed_origins'][0]);click('Save')
            wait(lambda:saved()['overrides']['resource_policy']==expected,'Native GTK policy restored for actual consumption')
            print('GECKO_RESOURCE_EDITOR_LINUX: PASS (ordinary GTK edit/save/reopen/off/clear/restore; invalid input retains original; machine reset preserves resource settings; running read-only; independent IPC; keyboard; dark/light 900/1280)',flush=True)
        else:
            click('Settings')
            click('Browser engines',(Atspi.Role.PAGE_TAB,));find('Firefox · Camoufox 159.0-beta.43')
            if mode=='install':
                archive_link=Path(os.environ['HOME'])/'official-core.zip';archive_link.symlink_to(args.archive.resolve())
                click('Import archive');find('Choose a browser archive')
                def mouse(node,event='b1c'):
                    rect=node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
                    x=ctypes.CDLL('libX11.so.6');xtest=ctypes.CDLL('libXtst.so.6');pointer=ctypes.c_void_p;ulong=ctypes.c_ulong
                    x.XOpenDisplay.argtypes=[ctypes.c_char_p];x.XOpenDisplay.restype=pointer
                    x.XSync.argtypes=[pointer,ctypes.c_int];x.XCloseDisplay.argtypes=[pointer]
                    xtest.XTestFakeMotionEvent.argtypes=[pointer,ctypes.c_int,ctypes.c_int,ctypes.c_int,ulong]
                    xtest.XTestFakeButtonEvent.argtypes=[pointer,ctypes.c_uint,ctypes.c_int,ulong]
                    display=x.XOpenDisplay(None);assert display
                    try:
                        assert xtest.XTestFakeMotionEvent(display,-1,rect.x+rect.width//2,rect.y+rect.height//2,0)
                        for _ in range(2 if event=='b1d' else 1):
                            assert xtest.XTestFakeButtonEvent(display,1,1,0);assert xtest.XTestFakeButtonEvent(display,1,0,0)
                            x.XSync(display,False);time.sleep(.05)
                    finally:x.XCloseDisplay(display)
                mouse(find('Home',(Atspi.Role.LABEL,)))
                mouse(find('official-core.zip',(Atspi.Role.TABLE_CELL,)),event='b1d')
                click('Install version')
                wait(lambda:agent.call('core.downloadStatus')['stage']=='complete','Linux native archive installation',240)
                find('Installed',(Atspi.Role.PUSH_BUTTON,))
                print('GECKO_LINUX_INSTALL_UI: PASS (native GTK archive chooser; verified installation; ordinary progress/readback)',flush=True)
                archive_link.unlink()
            else:
                for theme,label in [('dark','Dark'),('light','Light')]:
                    click('General',(Atspi.Role.PAGE_TAB,));click(label);click('Browser engines',(Atspi.Role.PAGE_TAB,))
                    for width,height in [(900,560),(1280,800)]:
                        linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/gecko-linux-manager-{theme}-{width}.png')
                        find('Firefox · Camoufox 159.0-beta.43')
                print('GECKO_LINUX_VISUAL: PASS (actual GTK/WebKit engine manager; dark/light 900/1280)',flush=True)
            click('Done')
            if mode!='install':
                click('New profile');fill('Name','Native Firefox environment');fill('Open on start','http://check.invalid/native')
                click('Device',(Atspi.Role.PAGE_TAB,));click('Windows 11',contains=True);click('General',(Atspi.Role.PAGE_TAB,))
                assert find('Browser engine',(Atspi.Role.COMBO_BOX,)).get_component_iface().grab_focus()
                linux['owned_window'](app.pid,key=0xff57)
                linux['owned_window'](app.pid,key=0xff0d)
                click('Proxy',(Atspi.Role.PAGE_TAB,));click('Saved');click('Saved',(Atspi.Role.COMBO_BOX,))
                click('Fixture exit',(Atspi.Role.LIST_ITEM,Atspi.Role.MENU_ITEM),True);click('Create')
                created=wait(lambda:next((p for p in agent.call('profiles.list') if p['name']=='Native Firefox environment'),None),'Linux native profile is really saved')
                def row_button(label):
                    name=find('Native Firefox environment')
                    parent=name
                    for _ in range(16):
                        if parent.get_role()==Atspi.Role.TABLE_ROW:break
                        parent=parent.get_parent()
                    queue=[parent]
                    while queue:
                        node=queue.pop(0)
                        if node.get_name()==label and node.get_role()==Atspi.Role.PUSH_BUTTON:return node
                        queue.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
                for _ in range(2):
                    assert wait(lambda:row_button('Open'),'Native Linux Open control').get_action_iface().do_action(0)
                    wait(lambda:created['id'] in agent.call('status')['running'],'Native Linux Firefox actually starts',45)
                    assert wait(lambda:row_button('Close'),'Native Linux Close control').get_action_iface().do_action(0)
                    wait(lambda:created['id'] not in agent.call('status')['running'],'Native Linux Firefox actually closes',45)
                print('GECKO_LINUX_NATIVE_PROFILE: PASS (ordinary create/select/proxy/save/open/close/reopen controls; actual native Agent state)',flush=True)
      except BaseException:
        log.flush()
        (HERE.parent/'dist-win/gecko-linux-native-application.log').write_bytes((home/'desktop.log').read_bytes())
        if app and app.poll() is None:
            with contextlib.suppress(Exception):linux['capture_window'](app.pid,1280,800,HERE.parent/'dist-win/gecko-linux-native-failure.png')
        raise
      finally:
        if app and app.poll() is None:
            with contextlib.suppress(Exception):linux['owned_window'](app.pid,close=True)
            try:app.wait(timeout=12)
            except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=8)
        if wm and wm.poll() is None:wm.terminate();wm.wait(timeout=5)
    resume_agent(agent)

@contextlib.contextmanager
def origin():
    seen=[]
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self,*_):pass
        def do_GET(self):
            seen.append((self.path,dict(self.headers)))
            if self.path.startswith('/json'):
                body=json.dumps(dict(ip='203.0.113.42',country='US',timezone='America/New_York')).encode();kind='application/json'
            else:
                body=b'''<!doctype html><meta charset="utf-8"><title>Gecko fixture</title><h1>Ready</h1>
                <form><label>Name<input id="name" value="Initial"></label><button>Save fixture</button></form>
                <script>document.querySelector('form').onsubmit=e=>{e.preventDefault();let value=document.querySelector('input').value;
                document.cookie='account='+value+'; Max-Age=86400; Path=/';localStorage.setItem('account',value);
                document.querySelector('h1').textContent='Saved '+value;fetch('/result?name='+encodeURIComponent(value));};
                fetch('/evidence?info='+encodeURIComponent(JSON.stringify({ua:navigator.userAgent,ch:typeof navigator.userAgentData,
                timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,languages:navigator.languages,cores:navigator.hardwareConcurrency,
                stored:localStorage.getItem('account'),cookie:document.cookie})));</script>''';kind='text/html'
            self.send_response(200);self.send_header('Content-Type',kind);self.send_header('Content-Length',str(len(body)));self.end_headers()
            with contextlib.suppress(ConnectionError):self.wfile.write(body)
    server=http.server.ThreadingHTTPServer(('127.0.0.1',0),Handler)
    thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
    try:yield server.server_address,seen
    finally:server.shutdown();server.server_close();thread.join(timeout=3)

def run(args):
  if args.preferences_only:
    return verify_saved_preferences(args)
  with helpers['fixture_home']('fury-gecko-') as name,origin() as (address,seen),contextlib.ExitStack() as stack:
    root=Path(name);home=root/'source';home.mkdir()
    agent=helpers['Agent'](args.agent.resolve(),args.chromium.resolve(),home);profiles=[]
    try:
        agent.start()
        agent.call('agent.shutdown',dict(when_idle=True));agent.call('status');time.sleep(.45)
        assert agent.process.poll() is None and agent.call('status')
        print('AGENT_IDLE_REOPEN: PASS (a returning client cancels an idle shell exit; original Agent remains alive after the former unconditional-exit deadline)',flush=True)
        available=agent.call('core.versions')['available']
        assert any(r['version']==ID and r['sha256'] and not r['recommended'] for r in available)
        if args.desktop:
            (native_windows if os.name=='nt' else native_linux)(args,agent,home,'install')
        else:agent.call('core.installVersion',dict(version=ID,path=str(args.archive.resolve())))
        last_stage=None
        def installed():
            nonlocal last_stage
            result=agent.call('core.downloadStatus')
            assert not result.get('error'),result
            if result['stage']!=last_stage:
                last_stage=result['stage'];print('GECKO_INSTALL_STAGE:',last_stage,flush=True)
            return result if not result['running'] else None
        result=wait(installed,'Official Gecko archive installs through the ordinary kernel lifecycle',360)
        assert result['stage']=='complete'
        assert any(r['version']==ID and r['valid'] for r in agent.call('core.versions')['installed'])
        print('GECKO_INSTALL: PASS (actual official archive, fixed size/hash/version, native extraction, existing progress/manifest/lease lifecycle)',flush=True)
        exit_proxy=helpers['proxy']('fixture-exit','fixture-secret',{'check.invalid:80':address,f'localhost:{address[1]}':address})
        stack.enter_context(helpers['serve'](exit_proxy))
        front=helpers['proxy']('fixture-front','fixture-secret',{'127.0.0.1:'+str(exit_proxy.server_address[1]):exit_proxy.server_address})
        stack.enter_context(helpers['serve'](front))
        agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='fixture-front',password='fixture-secret'))
        proxy=agent.call('proxies.upsert',dict(id='',name='Fixture exit',kind='http',host='127.0.0.1',port=exit_proxy.server_address[1],username='fixture-exit',password='fixture-secret'))['id']
        persona=next(p for p in agent.call('personas.list') if p['os'].startswith('Windows '))
        profile_spec=dict(id='',project_id=None,name='Gecko environment',notes='',tags=[],status='',persona_id=persona['id'],fp_seed=79,
            proxy_id=proxy,timezone='America/New_York',languages=['en-US','en'],overrides=dict(core_version=ID,geolocation=dict(latitude=1.25,longitude=2.5)),start_urls=[],allow_no_proxy=False,last_opened_at=None)
        for index in range(2):profiles.append(agent.call('profiles.upsert',{**profile_spec,'name':f'Gecko environment {index+1}','fp_seed':79+index})['id'])
        def start(profile):
            launched=agent.call('profile.launch',dict(id=profile,cdp=True,headless=not args.graphical))
            assert launched['engine']=='gecko' and launched['automation_protocol']=='webdriver-bidi'
            assert launched['bidi_endpoint']==launched['ws_endpoint'] and 'ws' not in launched
            return launched
        def page(profile,action,**fields):return agent.call('page.'+action,dict(id=profile,**fields))
        start(profiles[0]);page(profiles[0],'navigate',url='http://check.invalid/form')
        content=page(profiles[0],'read');assert content['title']=='Gecko fixture'
        name_field=next(e['n'] for e in content['elements'] if e.get('tag')=='input')
        page(profiles[0],'click',element=name_field)
        # Existing browser API types ordinary keys; the workflow tests below
        # additionally exercise replace/select-all.
        page(profiles[0],'type',text=' Example',submit=True)
        result=wait(lambda:next((urllib.parse.parse_qs(urllib.parse.urlsplit(path).query)['name'][0] for path,_ in seen if path.startswith('/result?')),None),'Real Gecko form submit',15)
        assert result.endswith(' Example')
        cookies=agent.call('profile.cookies.export',dict(id=profiles[0]))
        values=cookies if isinstance(cookies,list) else cookies['cookies']
        assert any(c['name']=='account' and c['value']==result for c in values)
        image=page(profiles[0],'screenshot');assert image['image']['mime']=='image/jpeg' and len(image['image']['data'])>1000
        assert front.targets and exit_proxy.targets and all(t=='check.invalid:80' for t in exit_proxy.targets)
        agent.call('profile.stop',dict(id=profiles[0]));reopened=start(profiles[0]);page(profiles[0],'navigate',url='http://check.invalid/reopened')
        assert any(c['name']=='account' and c['value']==result for c in agent.call('profile.cookies.export',dict(id=profiles[0]))['cookies'])
        evidence=lambda:[json.loads(urllib.parse.parse_qs(urllib.parse.urlsplit(path).query)['info'][0]) for path,_ in seen if path.startswith('/evidence?')]
        facts=wait(lambda:next((e for e in evidence() if e['stored']==result),None),'Web storage survives a real Gecko restart',15)
        assert 'Firefox/159.0' in facts['ua'] and 'Chrome/' not in facts['ua'] and facts['ch']=='undefined'
        assert facts['timezone']=='America/New_York' and facts['languages']==['en-US','en'],{k:facts[k] for k in ('timezone','languages','ua')}
        WS=runpy.run_path(str(HERE.parent/'core/verify/cdp.py'))['WS']
        with contextlib.closing(WS(reopened['bidi_endpoint'])) as channel:
            channel.call('session.new',dict(capabilities={}))
            context=channel.call('browsingContext.getTree')['contexts'][0]['context']
            channel.call('browsingContext.navigate',dict(context=context,url=f'http://localhost:{address[1]}/form',wait='complete'))
            channel.call('permissions.setPermission',dict(descriptor=dict(name='geolocation'),state='granted',origin=f'http://localhost:{address[1]}'))
            answer=channel.call('script.evaluate',dict(expression='''(async()=>JSON.stringify({secure:isSecureContext,permission:(await navigator.permissions.query({name:'geolocation'})).state,coordinates:await new Promise(resolve=>navigator.geolocation.getCurrentPosition(p=>resolve({latitude:p.coords.latitude,longitude:p.coords.longitude}),e=>resolve({error:e.code}),{timeout:5000}))}))()''',target=dict(context=context),awaitPromise=True,resultOwnership='none'))
            coordinates=json.loads(answer['result']['value'])
            if windows_location_denied() and coordinates['coordinates'].get('error')==1:
                print('GECKO_GEOLOCATION: BLOCKED (Windows system location permission is Deny; website permission is granted but native API respects OS denial; coordinates are not marked verified)',flush=True)
            else:
                assert coordinates['secure'] and coordinates['coordinates'].get('latitude')==1.25 and coordinates['coordinates'].get('longitude')==2.5,coordinates
                print('GECKO_GEOLOCATION: PASS (actual secure-context localhost page; granted permission; profile coordinates through native Gecko and original relay)',flush=True)
            channel.call('session.end',{})
        start(profiles[1]);page(profiles[1],'navigate',url='http://check.invalid/isolated')
        assert not any(c['name']=='account' for c in agent.call('profile.cookies.export',dict(id=profiles[1]))['cookies'])
        agent.call('profile.cookies.import',dict(id=profiles[1],cookies=values))
        assert any(c['name']=='account' and c['value']==result for c in agent.call('profile.cookies.export',dict(id=profiles[1]))['cookies'])
        print('GECKO_PERSISTENCE: PASS (actual Cookie and localStorage restart; separate profile storage; explicit native Cookie import/export)',flush=True)
        for profile in profiles:agent.call('profile.stop',dict(id=profile))
        workflow=runpy.run_path(str(HERE/'verify-workflows.py'))
        step=workflow['step'];graph=dict(inputs=[],outputs=['title'],steps=[step('navigate',url='http://check.invalid/workflow'),
            step('type',selector='#name',text='Workflow value',clear=True,submit=False,timeout_ms=2000),step('click',selector='button',timeout_ms=2000),
            step('read',selector='h1',variable='title',sensitive=False,timeout_ms=2000),step('screenshot')])
        flow=agent.call('workflows.save',dict(id='',revision=0,name='Gecko workflow',notes='',graph=graph))['id']
        agent.call('workflows.publish',dict(id=flow,revision=1))
        task_spec=dict(request_id=str(uuid.uuid4()),name='Gecko scheduled workflow',action='workflow',workflow=dict(id=flow,version=1,bindings={},debug=True),
            once_at_ms=int(time.time()*1000),close_after=True,urls=[],days=1,sites_per_day=[1,1],hours=[0,24],dwell_seconds=[1,1],follow_link=False,at_once=1,set_stage=False)
        task=agent.call('farm.create',dict(spec=task_spec,targets=[dict(id=profiles[0],name='Gecko environment',origin='local',timezone='America/New_York')]))['id']
        def record():
            farm=next(f for f in agent.call('farm.list')['farms'] if f['id']==task)
            return farm['history'][-1] if farm['history'] else None
        def trace():
            value=record()
            return agent.call('workflows.trace',dict(task_id=task,run_id=value['id']))['trace'] if value else None
        paused=wait(lambda:(v if v and v['state']=='paused' else None) if (v:=trace()) else None,'Gecko debug pauses before first action',45)
        agent.call('workflows.control',dict(task_id=task,run_id=paused['run_id'],action='step'))
        wait(lambda:(v if v and v['state']=='paused' and len(v['steps'])==1 else None) if (v:=trace()) else None,'Gecko one-step checkpoint',15)
        agent.call('workflows.control',dict(task_id=task,run_id=paused['run_id'],action='resume'))
        final=wait(lambda:(v if v and v['state'] not in ('running','paused') else None) if (v:=trace()) else None,'Real Gecko workflow finishes',45)
        assert final['state']=='complete',final
        assert final['outputs']['title']['value']=='Saved Workflow value'
        assert not agent.call('status')['running']
        print('GECKO_WORKFLOW: PASS (same scheduler/executor; real Step/Continue; native replacement typing/click/read/encrypted screenshot and owned browser release)',flush=True)
        start(profiles[0]);page(profiles[0],'navigate',url='http://check.invalid/business')
        health=agent.call('profile.health.run',dict(id=profiles[0],scope='local'))
        def report():
            rows=agent.call('profile.health.history',dict(id=profiles[0],scope='local'))
            return next((r for r in rows if r['id']==health['id'] and r['state']!='running'),None)
        checked=wait(report,'Gecko health ends and closes only its independent tab',45)
        assert checked['state']=='complete',checked
        assert next(c for c in checked['checks'] if c['key']=='core')['verdict']=='pass'
        assert page(profiles[0],'read')['title']=='Gecko fixture'
        agent.call('profile.stop',dict(id=profiles[0]))
        print('GECKO_HEALTH: PASS (actual Firefox evidence and checker through original route; separate native tab; existing business page preserved)',flush=True)
        assert (home/'profiles'/profiles[0]/'cookies.sqlite').is_file()
        assert not (home/'profiles'/profiles[0]/'Default').exists()
        agent.call('core.removeVersion',dict(version=ID),error=True,code='core.referenced')
        agent.call('profiles.upsert',{**profile_spec,'id':profiles[0],'overrides':{}},error=True,code='core.engineMismatch')
        mirror=agent.call('mirror.start',dict(profile_ids=profiles,acknowledge_cdp=True))
        assert not mirror['joined'] and all(r['code']=='core.syncUnsupported' for r in mirror['refused'])
        assert not agent.call('status')['running'],'Unsupported synchronization does not start another browser'
        manifest=home/'core-versions'/ID/'manifest.json'
        saved=manifest.read_bytes()
        try:
            changed=json.loads(saved);changed['executable_sha256']='0'*64;manifest.write_text(json.dumps(changed),encoding='utf-8')
            agent.call('profile.launch',dict(id=profiles[0]),error=True,code='core.damaged')
            assert not agent.call('status')['running']
        finally:manifest.write_bytes(saved)
        directory=home/'core-versions'/ID;hidden=directory.with_name(ID+'.missing-fixture')
        directory.rename(hidden)
        try:
            agent.call('profile.launch',dict(id=profiles[0]),error=True,code='core.missing')
            assert not agent.call('status')['running']
        finally:hidden.rename(directory)
        agent.call('profiles.delete',dict(id=profiles[1]));agent.call('core.removeVersion',dict(version=ID),error=True,code='core.referenced')
        agent.call('profiles.restore',dict(id=profiles[1]))
        print('GECKO_RECOVERY_GUARDS: PASS (damaged/missing pin blocks launch without fallback or relay/browser leftovers; Trash reference prevents uninstall; unsupported CDP synchronizer does not auto-launch)',flush=True)
        agent.call('profiles.upsert',{**profile_spec,'id':profiles[0],'start_urls':['http://check.invalid/no-debugger']})
        ordinary=agent.call('profile.launch',dict(id=profiles[0],cdp=False,headless=False))
        assert not ordinary.get('ws_endpoint') and not ordinary.get('bidi_endpoint')
        wait(lambda:any(path=='/no-debugger' for path,_ in seen),'Ordinary non-debugger Gecko reaches its real page',20)
        assert profiles[0] in agent.call('status')['running'],'The actual browser stays supervised, not only its launcher'
        agent.call('profile.stop',dict(id=profiles[0]))
        print('GECKO_NORMAL_CLOSE: PASS (ordinary graphical start without debugger; actual page; waiting launcher; supervised normal close)',flush=True)
        chromium=agent.call('profiles.upsert',{**profile_spec,'name':'Preserved Chromium environment','overrides':{}})['id'];profiles.append(chromium)
        native=agent.call('profile.launch',dict(id=chromium,cdp=True,headless=not args.graphical))
        assert native['engine']=='chromium' and native['automation_protocol']=='cdp' and '/devtools/browser/' in native['ws_endpoint']
        page(chromium,'navigate',url='http://check.invalid/chromium');assert page(chromium,'read')['title']=='Gecko fixture'
        assert len(page(chromium,'screenshot')['image']['data'])>1000
        agent.call('profile.stop',dict(id=chromium))
        print('CHROMIUM_ENGINE_REGRESSION: PASS (unchanged default selection and CDP endpoint; real two-hop page/read/screenshot/normal close)',flush=True)
        if args.desktop:
            (native_windows if os.name=='nt' else native_linux)(args,agent,home,'profiles')
            created=next(p for p in agent.call('profiles.list') if p['name']=='Native Firefox environment')
            assert created['overrides']['core_version']==ID
            assert (home/'profiles'/created['id']/'cookies.sqlite').is_file()
            assert (home/'profiles'/created['id']/'.fury-engine').read_text()=='gecko'
            print('GECKO_NATIVE_READBACK: PASS (ordinary UI-created environment pins the genuine Gecko engine; native launch/close/reopen; independent saved-data readback)',flush=True)
        print('GECKO_BROWSER: PASS (real Firefox identity/typed form/screenshot; persistent cookie reopen; two isolated environments; authenticated front→exit route; referenced removal and cross-engine data guard)',flush=True)
    finally:
        with contextlib.suppress(Exception):
            for profile in agent.call('status')['running']:agent.call('profile.stop',dict(id=profile))
        for profile in profiles:
            with contextlib.suppress(Exception):agent.call('profile.stop',dict(id=profile))
        agent.stop()
        if os.name=='nt':
            env={**os.environ,'FURY_TEST_BROWSER_ROOT':str(home/'core-versions'/ID)}
            command=['pwsh','-NoProfile','-Command',"@(Get-CimInstance Win32_Process | Where-Object {$_.Name -eq 'camoufox.exe' -and $_.ExecutablePath -and $_.ExecutablePath.StartsWith($env:FURY_TEST_BROWSER_ROOT+[IO.Path]::DirectorySeparatorChar)}).Count"]
            def browsers_gone():
                result=subprocess.run(command,env=env,capture_output=True,text=True,creationflags=subprocess.CREATE_NO_WINDOW,timeout=8)
                assert result.returncode==0
                return result.stdout.strip()=='0'
            wait(browsers_gone,'All owned Gecko browser processes exit before fixture reclamation',20)
  print('GECKO_CLEANUP: PASS (owned agents, browsers, relay fixtures and temporary workspace reclaimed)',flush=True)


def verify_saved_preferences(args):
    """Exercise saved user/default precedence through the actual managed launch."""
    ws = runpy.run_path(str(HERE.parent / 'core/verify/cdp.py'))['WS']
    with helpers['fixture_home']('fury-gecko-prefs-') as name, origin() as (address, seen), contextlib.ExitStack() as stack:
        home = Path(name) / 'data'
        home.mkdir()
        stack.enter_context(helpers['fixture_core'](home, args.gecko_root))
        exit_proxy = stack.enter_context(helpers['serve'](helpers['proxy'](
            'exit-fixture', 'exit-secret', {'check.invalid:80': address})))
        front = stack.enter_context(helpers['serve'](helpers['proxy'](
            'front-fixture', 'front-secret', {f'127.0.0.1:{exit_proxy.server_address[1]}': exit_proxy.server_address})))
        agent = helpers['Agent'](args.agent.resolve(), args.chromium.resolve(), home)
        profiles = []
        try:
            agent.start()
            agent.call('network.front_proxy.set', dict(enabled=True, kind='http', host='127.0.0.1',
                port=front.server_address[1], username='front-fixture', password='front-secret'))
            proxy = agent.call('proxies.upsert', dict(id='', name='Saved preference fixture', kind='http',
                host='127.0.0.1', port=exit_proxy.server_address[1], username='exit-fixture', password='exit-secret'))['id']
            persona = next(row for row in agent.call('personas.list') if row['os'].startswith('Windows '))
            for number in range(2):
                profiles.append(agent.call('profiles.upsert', dict(id='', project_id=None, name=f'Current preferences {number}',
                    notes='', tags=[], status='', persona_id=persona['id'], fp_seed=79 + number, proxy_id=proxy,
                    timezone='America/New_York', languages=['en-US', 'en'], overrides=dict(core_version=ID),
                    start_urls=[], allow_no_proxy=False, last_opened_at=None))['id'])
            target, peer = profiles
            target_dir = home / 'profiles' / target
            target_dir.mkdir(parents=True, exist_ok=True)
            custom = '// Custom preferences: 中文\nuser_pref("custom.fixture", "retained");\n'
            stale = '\n'.join(f'user_pref({json.dumps(key)}, {json.dumps(value)});' for key, value in {
                'network.proxy.http_port': 9, 'network.proxy.ssl_port': 9, 'network.proxy.type': 1,
                'intl.accept_languages': 'fr-FR', 'browser.startup.page': 0,
                'browser.sessionstore.privacy_level': 2}.items()) + '\n'
            (target_dir / 'prefs.js').write_text(stale, encoding='utf-8')
            (target_dir / 'user.js').write_text(custom, encoding='utf-8')

            @contextlib.contextmanager
            def wire(opened):
                with contextlib.closing(ws(opened['bidi_endpoint'], timeout=12)) as client:
                    client.call('session.new', dict(capabilities={}))
                    try:
                        yield client
                    finally:
                        client.call('session.end')

            def launch(profile):
                return agent.call('profile.launch', dict(id=profile, cdp=True, headless=not args.graphical))

            def inspect(opened, profile, *, write=False, navigate=False):
                url = f'http://check.invalid/saved-preferences/{profile}'
                with wire(opened) as client:
                    contexts = client.call('browsingContext.getTree')['contexts']
                    assert len(contexts) == 1, 'Normal restart retains one exact business tab'
                    page = contexts[0]['context']
                    if navigate:
                        count = len(seen)
                        client.call('browsingContext.navigate', dict(context=page, url=url, wait='none'))
                        wait(lambda: next((headers for path, headers in seen[count:] if path == urllib.parse.urlsplit(url).path), None),
                            'Saved preferences must use the actual current two-hop relay', 8)
                    else:
                        assert contexts[0]['url'] == url, 'The original tab restores without a new navigation'
                    expression = '''(async()=>{const write=WRITE;
const db=await new Promise((ok,no)=>{const r=indexedDB.open('prefs-state',1);r.onupgradeneeded=()=>r.result.createObjectStore('state');r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)});
if(write){localStorage.setItem('auth','PREFS_RETAINED');await new Promise((ok,no)=>{const t=db.transaction('state','readwrite');t.objectStore('state').put('PREFS_RETAINED','auth');t.oncomplete=ok;t.onerror=()=>no(t.error)})}
const stored=await new Promise((ok,no)=>{const r=db.transaction('state').objectStore('state').get('auth');r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)});db.close();
return JSON.stringify([document.title,localStorage.getItem('auth'),stored])})()'''.replace('WRITE', 'true' if write else 'false')
                    def loaded():
                        result = client.call('script.evaluate', dict(expression=expression, target=dict(context=page), awaitPromise=True))
                        return result['type'] == 'success' and json.loads(result['result'].get('value', 'null')) == ['Gecko fixture', 'PREFS_RETAINED', 'PREFS_RETAINED']
                    wait(loaded, 'Business page and original LocalStorage/IndexedDB values read back', 8)
                    fresh = '/saved-pref-request?run=' + str(uuid.uuid4())
                    response = client.call('script.evaluate', dict(expression=f'fetch({json.dumps(fresh)}, {{cache:"no-store"}}).then(r=>r.status)',
                        target=dict(context=page), awaitPromise=True))
                    assert response['type'] == 'success' and response['result']['value'] == 200
                    assert any(path == fresh and headers.get('Accept-Language', '').startswith('en-US') for path, headers in seen), \
                        'Each new relay carries a fresh uncached request with the current language'
                    if write:
                        client.call('storage.setCookie', dict(cookie=dict(name='prefs_auth', value=dict(type='string', value='PREFS_AUTH'),
                            domain='check.invalid', path='/', secure=False, httpOnly=True)))
                    cookies = client.call('storage.getCookies')['cookies']
                    cookie = next(row for row in cookies if row['name'] == 'prefs_auth')
                    assert cookie['value']['value'] == 'PREFS_AUTH' and cookie['httpOnly'] is True
                    assert cookie.get('expiry') is None, 'A restored session Cookie keeps its original lifetime'

            peer_opened = launch(peer)
            inspect(peer_opened, peer, write=True, navigate=True)
            opened = launch(target)
            inspect(opened, target, write=True, navigate=True)
            assert agent.call('profile.stop', dict(id=target))['forced'] is False
            print('GECKO_SAVED_PREFS_DEFAULT: PASS (retained prefs.js cannot override the actual relay, request language or session lifetime)', flush=True)
            # Custom settings added after the previous managed block must remain,
            # while the refreshed managed block stays last and replaces old ports.
            previous = (target_dir / 'user.js').read_text(encoding='utf-8')
            (target_dir / 'user.js').write_text(previous + '// Custom later settings\n' + stale,
                encoding='utf-8', newline='\r\n')
            assert agent.call('profile.stop', dict(id=peer))['forced'] is False
            agent.stop()
            agent.start()
            opened = launch(target)
            inspect(opened, target)
            user = (target_dir / 'user.js').read_text(encoding='utf-8')
            assert user.startswith(custom) and '// Custom later settings\n' + stale in user
            assert user.count('// Fury managed launch preferences: begin\n') == 1
            # Keep the same peer alive throughout the following target cycle.
            peer_opened = launch(peer)
            inspect(peer_opened, peer)
            assert agent.call('profile.stop', dict(id=target))['forced'] is False
            if os.name == 'nt':
                prefs = target_dir / 'user.js'
                retained = prefs.read_bytes()
                prefs.chmod(stat.S_IREAD)
                try:
                    agent.call('profile.launch', dict(id=target, cdp=True, headless=not args.graphical),
                        error=True, code='core.browserOperationFailed')
                    assert target not in agent.call('status')['running'] and prefs.read_bytes() == retained
                    assert not list(target_dir.glob('.fury-prefs-*')), 'A read-only target leaves no preference scratch'
                    inspect(peer_opened, peer)
                finally:
                    prefs.chmod(stat.S_IREAD | stat.S_IWRITE)
                print('GECKO_SAVED_PREFS_FAILURE: PASS (read-only original retained; no spawned target or staging; peer and normal retry remain)', flush=True)
            opened = launch(target)
            inspect(opened, target)
            inspect(peer_opened, peer)
            assert (target_dir / 'user.js').read_text(encoding='utf-8').count('// Fury managed launch preferences: begin\n') == 1
            assert not list(target_dir.glob('.fury-prefs-*')), 'Atomic preference staging is reclaimed'
            assert front.targets and all(value == 'check.invalid:80' for value in exit_proxy.targets)
            print('GECKO_SAVED_PREFS_RESTART: PASS (stale user.js overridden; custom bytes retained; one managed block; fresh Agent/relay; exact tabs/session Cookie/LS/IDB survive two normal reopenings; peer retained)', flush=True)
        finally:
            with contextlib.suppress(Exception):
                for profile in agent.call('status')['running']:
                    agent.call('profile.stop', dict(id=profile))
            if agent.log:
                agent.log.flush()
            log = home / 'runtime.log'
            if log.exists():
                (HERE.parent / 'dist-win/gecko-profile-prefs-runtime.log').write_bytes(log.read_bytes()[-16000:])
            agent.stop()
    assert not Path(name).exists(), 'Own browser data, Agents, relays and core links reclaimed'
    print('GECKO_SAVED_PREFS_CLEANUP: PASS', flush=True)


if __name__=='__main__':
    sys.stdout.reconfigure(encoding='utf-8',errors='replace')
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--agent',type=Path,required=True);p.add_argument('--chromium',type=Path,required=True);p.add_argument('--archive',type=Path);p.add_argument('--graphical',action='store_true')
    p.add_argument('--preferences-only',action='store_true',help='Qualify saved preference precedence using an existing verified Gecko tree')
    p.add_argument('--gecko-root',type=Path)
    p.add_argument('--desktop',type=Path);p.add_argument('--virtual-display',action='store_true');p.add_argument('--session-root',type=Path,help=argparse.SUPPRESS)
    args=p.parse_args()
    if args.preferences_only:
        if not args.gecko_root or args.archive or args.desktop:p.error('--preferences-only requires --gecko-root and no --archive/--desktop')
    elif not args.archive or args.gecko_root:p.error('Ordinary installation verification requires --archive and no --gecko-root')
    if linux and not args.session_root:
      with linux['native_display'](args.virtual_display),helpers['fixture_home']('fury-gecko-session-') as name:
        realm=Path(name);env=dict(os.environ)
        for key in ('DBUS_SESSION_BUS_ADDRESS','FURY_HOME','FURY_SOCKET','GNOME_KEYRING_CONTROL','SSH_AUTH_SOCK'):env.pop(key,None)
        for key,folder in dict(HOME='user',XDG_DATA_HOME='data',XDG_CONFIG_HOME='config',XDG_CACHE_HOME='cache',XDG_RUNTIME_DIR='runtime',TMPDIR='tmp').items():
            path=realm/folder;path.mkdir(mode=0o700);env[key]=str(path)
        command=['dbus-run-session','--',sys.executable,str(Path(__file__).resolve()),'--agent',str(args.agent.resolve()),'--chromium',str(args.chromium.resolve()),'--session-root',str(realm)]
        if args.preferences_only:command.extend(['--preferences-only','--gecko-root',str(args.gecko_root.resolve())])
        else:command.extend(['--archive',str(args.archive.resolve())])
        if args.graphical:command.append('--graphical')
        if args.virtual_display:command.append('--virtual-display')
        if args.desktop:command.extend(['--desktop',str(args.desktop.resolve())])
        process=subprocess.Popen(command,env=env,start_new_session=True)
        try:assert process.wait(timeout=900)==0,'Independent Linux Gecko acceptance'
        finally:
            if process.poll() is None:
                import signal
                os.killpg(process.pid,signal.SIGTERM);process.wait(timeout=8)
            linux['stop_fixture_processes'](realm)
    elif linux:
      with runpy.run_path(str(HERE/'verify-backup.py'))['secret_service'](args.session_root):run(args)
    else:run(args)
