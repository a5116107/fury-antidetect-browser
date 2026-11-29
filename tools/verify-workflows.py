#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual browser and durable scheduler acceptance for local visual workflows."""
import argparse
import contextlib
import http.server
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import threading
import time
import urllib.request
import urllib.parse
import uuid

HERE=Path(__file__).resolve().parent
helpers=runpy.run_path(str(HERE/'verify-front-proxy.py'))
wait=runpy.run_path(str(HERE/'verify-backup.py'))['wait']
health=runpy.run_path(str(HERE/'verify-health.py'))
linux=runpy.run_path(str(HERE/'verify-linux.py')) if os.name!='nt' else None

def step(kind,**fields):return dict(id=str(uuid.uuid4()),label='Fixture '+kind,kind=kind,**fields)
def input_(name,kind):return dict(name=name,label=name,kind=kind,required=True,default=None)

def native_linux(args,agent,home,url):
    import gi
    gi.require_version('Atspi','2.0')
    from gi.repository import Atspi,GLib
    Atspi.init();Atspi.set_timeout(1500,1500)
    app=None
    with (home/'native-workflows.log').open('wb') as log:
      try:
        env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'GDK_BACKEND':'x11','GTK_IM_MODULE':'gtk-im-context-simple','XMODIFIERS':'@im=none','WEBKIT_DISABLE_DMABUF_RENDERER':'1'}
        env.pop('WAYLAND_DISPLAY',None)
        app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log)
        def nodes():
            desktop=Atspi.get_desktop(0)
            queue=[desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
            def walk(queue):
                result=[]
                while queue and len(result)<2500:
                    node=queue.pop(0);result.append(node)
                    queue.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(),2500-len(result))))
                return result
            result=walk([n for n in queue if n.get_process_id()==app.pid])
            dialogs=[n for n in result if n.get_role()==Atspi.Role.DIALOG and n.get_state_set().contains(Atspi.StateType.SHOWING)]
            return walk([dialogs[-1]]) if dialogs else result
        def find(name,roles=None,contains=False):
            observed=[]
            def locate():
                nonlocal observed
                assert app.poll() is None,'Linux workflow desktop remains open'
                try:
                    observed=[]
                    for node in nodes():
                        title=node.get_name();role=node.get_role();states=node.get_state_set()
                        if not title and (text:=node.get_text_iface()):title=Atspi.Text.get_text(text,0,-1)
                        if title:observed.append((title,node.get_role_name()))
                        if (title==name or title.startswith(name+' ') or contains and name in title) and (not roles or role in roles):
                            if roles and not states.contains(Atspi.StateType.ENABLED):continue
                            if not states.contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                            if node.get_state_set().contains(Atspi.StateType.SHOWING):return node
                except GLib.GError as error:
                    if error.domain!='atspi_error':raise
            try:return wait(locate,'Linux native workflow control '+name,25)
            except AssertionError:
                print('LINUX_WORKFLOW_CONTROLS',observed[-50:],flush=True);raise
        def click(name,roles=(Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON),contains=False):
            assert find(name,roles,contains).get_action_iface().do_action(0)
        def fill(name,value):linux['type_input'](app.pid,find(name,(Atspi.Role.ENTRY,Atspi.Role.PASSWORD_TEXT)),value)
        def task(prefix):return next((f for f in agent.call('farm.list')['farms'] if f['spec']['name'].startswith(prefix)),None)
        def trace(prefix):
            current=task(prefix)
            if not current or not current['history']:return None
            return agent.call('workflows.trace',dict(task_id=current['id'],run_id=current['history'][-1]['id']))['trace']
        click('Tasks');click('Workflows')
        if args.ui_only:find('Create your first workflow')
        click('Read a page title');fill('Workflow name','Linux native workflow');fill('Description','Native workflow acceptance')
        click('Read text',contains=True);fill('Variable name','pageTitle')
        click('Move step up');click('Undo');click('Check workflow');find('Workflow is ready to publish or try.')
        click('Save draft');find('Draft saved');click('Publish version');find('Version 1 published')
        click('Try in one environment');fill('Page address',url+'/linux-native')
        click('Workflow environment',(Atspi.Role.CHECK_BOX,));click('Allow this task to launch',(Atspi.Role.CHECK_BOX,));click('Save task')
        wait(lambda:(v if v and v['state']=='paused' else None) if (v:=trace('Trial')) else None,'Linux native trial pauses',45)
        click('Step')
        wait(lambda:(v if v and v['state']=='paused' and len(v['steps'])==1 else None) if (v:=trace('Trial')) else None,'Linux Step dispatches one actual action',15)
        click('Continue')
        wait(lambda:(v if v and v['state']=='complete' else None) if (v:=trace('Trial')) else None,'Linux native trial completes',40)
        find('Ready');click('Close');click('Workflows');click('Create workflow task')
        fill('Page address',url+'/linux-scheduled');click('Workflow environment',(Atspi.Role.CHECK_BOX,));click('Allow this task to launch',(Atspi.Role.CHECK_BOX,));click('Save task')
        wait(lambda:(v if v and v['state']=='complete' else None) if (v:=trace('Workflow')) else None,'Linux published task actually finishes',45)
        doc=next(f for f in agent.call('workflows.list')['items'] if f['name']=='Linux native workflow')
        assert doc['versions'][0]['graph']['outputs']==['pageTitle']
        assert trace('Workflow')['outputs']['pageTitle']['value']=='Ready'
        click('Workflows');click('Linux native workflow')
        fill('Description','Unsaved native description');linux['owned_window'](app.pid,key=0xff1b);find('Keep your workflow changes?');click('Keep editing')
        assert find('Description',(Atspi.Role.ENTRY,)).get_state_set().contains(Atspi.StateType.FOCUSED)
        linux['owned_window'](app.pid,key=0xff1b);click('Discard changes')
        samples={}
        for theme,label in [('dark','Dark'),('light','Light')]:
            click('Settings');click(label);click('Done')
            for width,height in [(900,560),(1280,800)]:
                picture=linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/workflows-linux-library-{theme}-{width}.png')
                samples[theme]=tuple(picture.get_pixels()[:3])
                click('Linux native workflow');find('Edit workflow')
                linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/workflows-linux-editor-{theme}-{width}.png')
                linux['owned_window'](app.pid,key=0xff1b)
                find('Linux native workflow',(Atspi.Role.PUSH_BUTTON,))
        assert samples['dark']!=samples['light']
        print('WORKFLOW_LINUX_NATIVE: PASS (actual GTK/WebKit template/edit/rename/reorder/undo/save/publish; Step/Continue and real scheduled browser; independent graph/output readback; unsaved focus/keyboard; nonblank dark/light 900/1280)',flush=True)
      except BaseException:
        if app and app.poll() is None:
            with contextlib.suppress(Exception):linux['capture_window'](app.pid,1280,800,HERE.parent/'dist-win/workflows-linux-native-failure.png')
        raise
      finally:
        if app and app.poll() is None:
            with contextlib.suppress(Exception):linux['owned_window'](app.pid,close=True)
            try:app.wait(timeout=12)
            except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=5)

@contextlib.contextmanager
def fixture_origin():
    visits=[]
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self,*_):pass
        def do_GET(self):
            visits.append(self.path)
            body=b'''<!doctype html><html><head><title>Workflow fixture</title></head><body>
            <h1>Ready</h1><form><input id="name" value="Initial text"><input id="password" type="password">
            <button type="submit">Submit fixture</button></form><script>
            document.querySelector('form').onsubmit=e=>{e.preventDefault();document.querySelector('h1').textContent='Saved '+document.querySelector('#name').value;
            fetch('/result?name='+encodeURIComponent(document.querySelector('#name').value)+'&secret='+encodeURIComponent(document.querySelector('#password').value));};
            </script></body></html>'''
            self.send_response(200);self.send_header('Content-Type','text/html');self.send_header('Content-Length',str(len(body)));self.end_headers()
            with contextlib.suppress(ConnectionError):self.wfile.write(body)
    server=http.server.ThreadingHTTPServer(('127.0.0.1',0),Handler)
    thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
    try:yield f'http://127.0.0.1:{server.server_port}',visits
    finally:server.shutdown();server.server_close();thread.join(timeout=3)

def run(args):
 with helpers['fixture_home']('fury-workflows-') as name,fixture_origin() as (url,visits):
    root=Path(name);home=root/'source';home.mkdir();agent=helpers['Agent'](args.agent.resolve(),args.core.resolve(),home)
    orphan_ws=None;profile=None;profiles=[]
    def call(action,params=None):return agent.call('workflows.'+action,params or {})
    def task(task_id):return next(f for f in agent.call('farm.list')['farms'] if f['id']==task_id)
    def run_record(task_id):
        history=task(task_id)['history'];return history[-1] if history else None
    def finished(task_id):
        record=run_record(task_id);return record if record and record['state']!='running' else None
    def trace(task_id):
        record=run_record(task_id)
        if not record:return None
        return call('trace',dict(task_id=task_id,run_id=record['id']))['trace']
    def paused(task_id):
        value=trace(task_id);return value if value and value['state']=='paused' else None
    def create(flow,version,bindings,debug=False,revision=None,at=None,request_id=None,targets=None):
        targets=targets or [profile]
        spec=dict(request_id=request_id or str(uuid.uuid4()),action='workflow',workflow=dict(id=flow,version=version,bindings=bindings,debug=debug,draft_revision=revision),
            once_at_ms=at or int(time.time()*1000),close_after=True,name='Workflow fixture',urls=[],days=1,sites_per_day=[1,1],hours=[0,24],dwell_seconds=[1,1],follow_link=False,at_once=min(len(targets),2),set_stage=False)
        params=dict(spec=spec,targets=[dict(id=target,name='Workflow environment',origin='local',timezone='Etc/UTC') for target in targets])
        return agent.call('farm.create',params)['id'],params
    try:
        agent.start()
        persona=next(p for p in agent.call('personas.list') if p['os'].startswith('Windows '))
        profile_spec=dict(id='',project_id=None,name='Workflow environment',notes='',tags=[],status='',persona_id=persona['id'],fp_seed=75,
            proxy_id=None,timezone='Etc/UTC',languages=['en'],overrides={},start_urls=[],allow_no_proxy=True,last_opened_at=None)
        profile=agent.call('profiles.upsert',profile_spec)['id'];profiles.append(profile)
        if not args.ui_only:
            secret='FIXTURE_WORKFLOW_SECRET_7319'
            secret_id=call('secrets.save',dict(id='',name='Fixture password',value=secret))['id']
            assert secret not in json.dumps(call('secrets.list'))
            graph=dict(inputs=[input_('url','text'),input_('text','text'),input_('password','secret'),input_('yes','boolean'),input_('urls','list')],outputs=['title'],steps=[
                step('navigate',url='{{url}}'),step('type',selector='#name',text='{{text}}',clear=True,submit=False,timeout_ms=2000),
                step('type',selector='#password',text='{{password}}',clear=True,submit=False,timeout_ms=2000),step('click',selector='button',timeout_ms=2000),
                step('read',selector='h1',variable='title',sensitive=False,timeout_ms=2000),
                step('branch',variable='yes',equals=True,yes=[step('assert',variable='title',equals='Saved example'),step('repeat',count=2,steps=[step('wait',milliseconds=10)])],no=[step('assert',variable='title',equals='UNSELECTED_BRANCH')]),
                step('for_each',variable='urls',item='item',steps=[step('navigate',url='{{item}}')]),step('screenshot')])
            saved=call('save',dict(id='',revision=0,name='Browser interaction',notes='',graph=graph));flow=saved['id']
            assert call('validate',dict(graph=graph))['valid']
            assert call('publish',dict(id=flow,revision=1))['version']==1
            bindings=dict(url=url+'/form',text='example',password=dict(secret_id=secret_id),yes=True,urls=[url+'/first',url+'/second'])
            task_id,request=create(flow,1,bindings,at=int(time.time()*1000)+4000)
            assert url not in (home/'farms.json').read_text() and '{{url}}' not in (home/'farms.json').read_text(),'The scheduler stores only a reference to the encrypted workflow snapshot'
            changed=dict(graph);changed['steps']=[step('navigate',url='file:///MUST_NOT_OPEN')]
            assert not call('validate',dict(graph=changed))['valid']
            call('save',dict(id=flow,revision=2,name='Changed draft',notes='',graph=changed))
            call('version.delete',dict(id=flow,revision=3,version=1))
            assert agent.call('farm.create',request)['id']==task_id,'An accepted request stays idempotent after its source version was removed'
            done=wait(lambda:finished(task_id),'Real workflow reaches a terminal result',60)
            assert done['state']=='done',done
            actual=trace(task_id)
            assert actual['state']=='complete' and actual['version']==1
            assert actual['outputs']['title']['value']=='Saved example'
            assert actual['variables']['password']==dict(sensitive=True)
            assert secret not in json.dumps(actual) and secret not in json.dumps(task(task_id))
            result=next(urllib.parse.parse_qs(urllib.parse.urlsplit(path).query) for path in visits if path.startswith('/result?'))
            assert result==dict(name=['example'],secret=[secret]),'The browser actually replaced the input and typed the resolved credential'
            assert any(path.startswith('/first') for path in visits) and any(path.startswith('/second') for path in visits)
            assert sum(row['kind']=='wait' for row in actual['steps'])==2
            image_row=next(row for row in actual['steps'] if row['image'])
            image=call('image',dict(task_id=task_id,run_id=actual['run_id'],sequence=image_row['sequence']))
            assert image['mime']=='image/jpeg' and len(image['data'])>1000
            assert not agent.call('status')['running']
            print('WORKFLOW_BROWSER: PASS (real navigation, clear/type/credential/submit, text output, chosen branch, repeat/list iterations, encrypted screenshot, pinned version and durable idempotency)',flush=True)

            batch_graph=dict(inputs=[input_('url','text')],outputs=['title'],steps=[step('navigate',url='{{url}}'),step('read',selector='h1',variable='title',sensitive=False,timeout_ms=2000)])
            batch_flow=call('save',dict(id='',revision=0,name='Batch browser workflow',notes='',graph=batch_graph))['id'];call('publish',dict(id=batch_flow,revision=1))
            second=agent.call('profiles.upsert',{**profile_spec,'name':'Batch second environment','fp_seed':76})['id'];profiles.append(second)
            batch,_=create(batch_flow,1,dict(url=url+'/batch'),at=int(time.time()*1000)+2000,targets=[profile,second])
            def batch_done():
                records=task(batch)['history']
                return records if len(records)==2 and all(r['state']!='running' for r in records) else None
            records=wait(batch_done,'Both scheduled environments complete their real workflow',60)
            assert all(r['state']=='done' for r in records) and {r['profile_id'] for r in records}=={profile,second}
            for record in records:
                assert call('trace',dict(task_id=batch,run_id=record['id']))['trace']['outputs']['title']['value']=='Ready'
            assert not agent.call('status')['running']
            print('WORKFLOW_BATCH: PASS (due-time scheduling dispatches two real isolated browsers; each returns its own trace/output; both owned browsers released)',flush=True)

            debug_graph=dict(inputs=[],outputs=[],steps=[step('wait',milliseconds=50),step('wait',milliseconds=30000)])
            debug=call('save',dict(id='',revision=0,name='Single-step trial',notes='',graph=debug_graph))['id']
            debug_task,_=create(debug,0,{},debug=True,revision=1)
            first=wait(lambda:paused(debug_task),'Trial pauses before its first step',30);assert not first['steps']
            call('control',dict(task_id=debug_task,run_id=first['run_id'],action='step'))
            second=wait(lambda:(v if v and len(v['steps'])==1 else None) if (v:=paused(debug_task)) else None,'One step then pause',10)
            assert second['steps'][0]['state']=='done'
            call('control',dict(task_id=debug_task,run_id=first['run_id'],action='resume'))
            wait(lambda:(v if v and len(v['steps'])==2 and v['state']=='running' else None) if (v:=trace(debug_task)) else None,'Continue begins the next actual step',5)
            start=time.monotonic();agent.call('farm.cancel',dict(id=debug_task))
            assert wait(lambda:finished(debug_task),'Cancel interrupts owned browser',10)['state']=='cancelled'
            assert time.monotonic()-start<5 and trace(debug_task)['state']=='cancelled'
            assert not agent.call('status')['running']
            print('WORKFLOW_DEBUG: PASS (single environment, paused checkpoint, one action per Step, Continue, prompt cancellation and actual browser release)',flush=True)

            failure_graph=dict(inputs=[input_('url','text')],outputs=[],steps=[step('navigate',url='{{url}}'),step('assert',variable='url',equals='https://wrong.invalid/')])
            failure=call('save',dict(id='',revision=0,name='Failed assertion',notes='',graph=failure_graph))['id'];call('publish',dict(id=failure,revision=1))
            failed_task,_=create(failure,1,dict(url=url+'/failure'))
            assert wait(lambda:finished(failed_task),'Assertion failure',30)['code']=='wf.assert'
            assert trace(failed_task)['steps'][-1]['state']=='failed'
            interrupted,_=create(debug,0,{},debug=True,revision=1)
            before=wait(lambda:paused(interrupted),'Trial before restart',30)
            port,path=(home/'profiles'/profile/'DevToolsActivePort').read_text().splitlines()[:2]
            orphan_ws=f'ws://127.0.0.1:{port}{path}'
            agent.process.kill();agent.process.wait(timeout=8);agent.log.close();agent.log=None
            health['close_browser'](orphan_ws);orphan_ws=None
            agent.start()
            assert task(interrupted)['review_required']
            recovered=trace(interrupted);assert recovered['state']=='interrupted' and recovered['code']=='wf.interrupted'
            assert not recovered['steps'],'A checkpoint was not silently replayed'
            call('clear',dict(task_id=task_id,run_id=actual['run_id']))
            assert call('trace',dict(task_id=task_id,run_id=actual['run_id']))['trace'] is None
            print('WORKFLOW_RECOVERY: PASS (failed node/code retained; restart marks review/interruption; no replay; explicit detailed-record clearing preserves task summary)',flush=True)
            backup=runpy.run_path(str(HERE/'verify-backup.py'))['job']
            snapshot=backup(agent,dict(operation='create',directory=str(root/'backups')))
            assert snapshot['state']=='complete',snapshot
            restored=root/'restored-workflows'
            result=backup(agent,dict(operation='restore',path=snapshot['result']['path'],target=str(restored)))
            assert result['state']=='complete',result
            copy=helpers['Agent'](args.agent.resolve(),args.core.resolve(),restored)
            try:
                copy.start()
                assert any(f['id']==flow for f in copy.call('workflows.list')['items'])
                assert all(f['paused'] for f in copy.call('farm.list')['farms'])
                saved=copy.call('workflows.trace',dict(task_id=failed_task,run_id=task(failed_task)['history'][-1]['id']))
                assert saved['trace']['code']=='wf.assert' and saved['definition']==failure_graph
                assert any(s['id']==secret_id for s in copy.call('workflows.secrets.list')['items'])
                print('WORKFLOW_BACKUP: PASS (real encrypted full backup restores library, credentials, pinned task definitions and detailed failures; schedules paused)',flush=True)
            finally:copy.stop()
        if args.desktop and os.name!='nt':native_linux(args,agent,home,url)
        if args.desktop and os.name=='nt':
            app=None;log=(home/'native-workflows.log').open('wb')
            try:
                env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9336','WEBVIEW2_USER_DATA_FOLDER':str(home/'webview')}
                app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0))
                def ready():
                    assert app.poll() is None,'Actual workflow desktop stays open'
                    try:
                        with urllib.request.urlopen('http://127.0.0.1:9336/json/version',timeout=1):return True
                    except OSError:return False
                wait(ready,'Native workflow WebView loads',30)
                resize=runpy.run_path(str(HERE/'verify-proxy-session.py'))['window_size']
                for mode,width,height in [('flow',1280,800),('minimum-dark',900,560),('wide-dark',1280,800),('minimum-light',900,560),('wide-light',1280,800)]:
                    resize(app.pid,width,height)
                    subprocess.run(['node',str(HERE/'verify-workflows.mjs'),'http://127.0.0.1:9336',mode,url],check=True,timeout=200)
                final=next(f for f in call('list')['items'] if f['name']=='原生流程验收')
                assert len(final['versions'])==1 and final['draft']['inputs'][0]['name']=='url'
                browser_task=next(f for f in agent.call('farm.list')['farms'] if f['spec']['name']=='流程 · 原生流程验收')
                assert browser_task['history'][-1]['state']=='done'
                print('WORKFLOW_NATIVE_READBACK: PASS (actual UI saved/published graph; real browser task completed; independent IPC readback)',flush=True)
            finally:
                if app and app.poll() is None:
                    subprocess.run(['pwsh','-NoProfile','-Command',f'(Get-Process -Id {app.pid} -ErrorAction SilentlyContinue).CloseMainWindow() | Out-Null'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0),timeout=8)
                    try:app.wait(timeout=12)
                    except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=8)
                log.close()
    finally:
        if orphan_ws:health['close_browser'](orphan_ws)
        for profile in profiles:
            with contextlib.suppress(Exception):
                if profile in agent.call('status')['running']:
                    port,path=(home/'profiles'/profile/'DevToolsActivePort').read_text().splitlines()[:2]
                    health['close_browser'](f'ws://127.0.0.1:{port}{path}')
            with contextlib.suppress(Exception):agent.call('profile.stop',dict(id=profile))
        agent.stop()
 print('WORKFLOW_FIXTURE_CLEANUP: PASS (owned fixture home removed)',flush=True)

if __name__=='__main__':
    sys.stdout.reconfigure(encoding='utf-8',errors='replace')
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--agent',type=Path,required=True);parser.add_argument('--core',type=Path,required=True);parser.add_argument('--desktop',type=Path);parser.add_argument('--ui-only',action='store_true')
    parser.add_argument('--virtual-display',action='store_true');parser.add_argument('--session-root',type=Path)
    args=parser.parse_args()
    if linux and not args.session_root:
      with linux['native_display'](args.virtual_display),helpers['fixture_home']('fury-workflow-session-') as name:
        realm=Path(name);env=dict(os.environ)
        for key in ('DBUS_SESSION_BUS_ADDRESS','FURY_HOME','FURY_SOCKET','GNOME_KEYRING_CONTROL','SSH_AUTH_SOCK'):env.pop(key,None)
        for key,folder in dict(HOME='user',XDG_DATA_HOME='data',XDG_CONFIG_HOME='config',XDG_CACHE_HOME='cache',XDG_RUNTIME_DIR='runtime',TMPDIR='tmp').items():
            path=realm/folder;path.mkdir(mode=0o700);env[key]=str(path)
        command=['dbus-run-session','--',sys.executable,str(Path(__file__).resolve()),'--agent',str(args.agent.resolve()),'--core',str(args.core.resolve()),'--session-root',str(realm)]
        if args.desktop:command.extend(['--desktop',str(args.desktop.resolve())])
        if args.ui_only:command.append('--ui-only')
        process=subprocess.Popen(command,env=env,start_new_session=True)
        try:assert process.wait(timeout=360)==0,'Independent Linux workflow native session'
        finally:
            if process.poll() is None:
                import signal
                os.killpg(process.pid,signal.SIGTERM);process.wait(timeout=8)
            linux['stop_fixture_processes'](realm)
    elif linux:
      with runpy.run_path(str(HERE/'verify-backup.py'))['secret_service'](args.session_root):run(args)
    else:run(args)
