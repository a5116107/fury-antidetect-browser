#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Precise managed site data, only disposable browser origins and profiles."""
import argparse
import contextlib
import http.server
import json
import os
import re
from pathlib import Path
import runpy
import time
import uuid
from urllib.parse import urlsplit

HERE=Path(__file__).resolve().parent
IDENTITY=runpy.run_path(str(HERE/'verify-identity.py'))
HELPERS=IDENTITY['HELPERS']
WS=IDENTITY['WS']

class Origin(http.server.BaseHTTPRequestHandler):
    embedded=''
    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type','text/html')
        self.end_headers()
        if self.path=='/embed':
            self.wfile.write(('''<!doctype html><script>addEventListener('message',e=>{if(e.source===document.getElementById('fixtureFrame').contentWindow)window.fixturePartitionValue=e.data;})</script><iframe id="fixtureFrame" src="'''+self.embedded+'''"></iframe>''').encode())
        elif self.path=='/partition':
            self.wfile.write(b'''<!doctype html><script>let fixtureState='ready';try{localStorage.setItem('partitioned','PARTITION_LOCAL_SECRET')}catch(e){fixtureState=e.name}addEventListener('message',e=>{if(e.data==='read-fixture-partition')e.source.postMessage(localStorage.getItem('partitioned'),e.origin)});parent.postMessage('fixture-partition-'+fixtureState,'*');</script>''')
        else:self.wfile.write(b'<!doctype html><title>Site data fixture</title><p>Local site data</p>')
    def log_message(self,*args):pass

def page(client,url):
    target=client.call('Target.createTarget',dict(url='about:blank'))['targetId']
    session=client.call('Target.attachToTarget',dict(targetId=target,flatten=True))['sessionId']
    client.call('Page.enable',{},session)
    client.call('Network.enable',{},session)
    client.call('Network.setCacheDisabled',dict(cacheDisabled=True),session)
    client.call('Page.navigate',dict(url=url),session)
    end=time.monotonic()+12
    while True:
        v=client.call('Runtime.evaluate',dict(expression=f'document.readyState==="complete" && location.href==={json.dumps(url)}',returnByValue=True),session)
        if v.get('result',{}).get('value') is True:break
        assert time.monotonic()<end,'Fixture navigation'
        time.sleep(.05)
    return target,session

def evaluate(client,session,expression):
    value=client.call('Runtime.evaluate',dict(expression=expression,returnByValue=True,awaitPromise=True),session)
    assert not value.get('exceptionDetails'), 'Fixture script failed'
    return value['result'].get('value')

def qualify(opened,port):
    with contextlib.closing(WS(opened['ws_endpoint'])) as client:
        url=f'http://a.localhost:{port}/'
        target,session=page(client,url)
        value=evaluate(client,session,"""(async()=>{
          localStorage.setItem('site_data_fixture','STORAGE_FIXTURE');
          const db=await new Promise((ok,no)=>{const r=indexedDB.open('site_data_fixture',1);r.onupgradeneeded=()=>r.result.createObjectStore('items');r.onerror=()=>no(r.error);r.onsuccess=()=>ok(r.result)});
          await new Promise((ok,no)=>{const tx=db.transaction('items','readwrite');tx.objectStore('items').put('DB_FIXTURE','key');tx.oncomplete=ok;tx.onerror=no});db.close();
          await (await caches.open('site_data_fixture')).put('/cached',new Response('CACHE_FIXTURE'));
          return {secure:isSecureContext};})()""")
        assert value['secure'] is True
        frame=client.call('Page.getFrameTree',{},session)['frameTree']['frame']['id']
        key=client.call('Storage.getStorageKeyForFrame',dict(frameId=frame),session)['storageKey']
        methods=[('DOMStorage.getDOMStorageItems',dict(storageId=dict(storageKey=key,isLocalStorage=True))),('IndexedDB.requestDatabaseNames',dict(storageKey=key)),('CacheStorage.requestCacheNames',dict(storageKey=key))]
        for method,params in methods:
            for label,connection in [('browser',None),('target',session)]:
                try:result=client.call(method,params,connection);print('SITE_PROTOCOL',method,label,'OK',list(result),flush=True)
                except RuntimeError:print('SITE_PROTOCOL',method,label,'UNSUPPORTED',flush=True)
        print('SITE_KEY',key==url,flush=True)
        inspector=client.call('Target.createTarget',dict(url='about:blank'))['targetId']
        inspection=client.call('Target.attachToTarget',dict(targetId=inspector,flatten=True))['sessionId']
        for method,params in methods:
            try:result=client.call(method,params,inspection);print('SITE_PROTOCOL',method,'owned_blank','OK',list(result),flush=True)
            except RuntimeError:print('SITE_PROTOCOL',method,'owned_blank','UNSUPPORTED',flush=True)
        for label,connection in [('browser',None),('target',session),('owned_blank',inspection)]:
            try:result=client.call('Storage.getUsageAndQuota',dict(origin=url),connection);print('SITE_QUOTA',label,[(v['storageType'],v['usage']) for v in result['usageBreakdown']],flush=True)
            except RuntimeError:print('SITE_QUOTA',label,'UNSUPPORTED',flush=True)
        result=client.call('Storage.clearDataForStorageKey',dict(storageKey=key,storageTypes='local_storage,indexeddb,cache_storage'),inspection)
        assert result=={}
        assert evaluate(client,session,"(async()=>({local:localStorage.length,db:(await indexedDB.databases()).length,cache:(await caches.keys()).length}))()") == dict(local=0,db=0,cache=0)
        print('SITE_QUOTA_AFTER',[(v['storageType'],v['usage']) for v in client.call('Storage.getUsageAndQuota',dict(origin=url),inspection)['usageBreakdown']],flush=True)
        print('SITE_PROTOCOL_QUALIFICATION: PASS (real first-party key; LocalStorage/IndexedDB/CacheStorage clear and independent page readback)',flush=True)
        client.call('Target.closeTarget',dict(targetId=target))
        client.call('Target.closeTarget',dict(targetId=inspector))

def managed(agent,profile,opened,port,other_port):
    def operation(body,error=False,code=None,request=None):
        return agent.call('profile.cookies.manage',dict(id=profile,request_id=request or str(uuid.uuid4()),operation=body),error=error,code=code)
    def plan(input):return operation(dict(action='site_plan',input=input))
    def apply(input,preview,**kwargs):return operation(dict(action='site_apply',input=input,token=preview['token'],ack=True),**kwargs)
    with contextlib.closing(WS(opened['ws_endpoint'])) as client:
        urls=[f'http://a.site.localhost:{port}/',f'http://b.other.localhost:{port}/',f'http://c.peer.localhost:{port}/',f'http://a.site.localhost:{other_port}/']
        Origin.embedded=urls[0]+'partition'
        pages=[page(client,url+('embed' if n==1 else '')) for n,url in enumerate(urls)]
        for n,(_,session) in enumerate(pages):
            assert evaluate(client,session,f"localStorage.setItem('retained', 'LOCAL_SECRET_{n}'); true")
        # The target embedded under another top-level site is a different key.
        end=time.monotonic()+12
        while True:
            targets=client.call('Target.getTargets',{})['targetInfos']
            iframe=next((t['targetId'] for t in targets if t['type']=='iframe' and t['url']==Origin.embedded),None)
            if iframe:break
            assert time.monotonic()<end,'Cross-process third-party target exists';time.sleep(.1)
        iframe_session=client.call('Target.attachToTarget',dict(targetId=iframe,flatten=True))['sessionId']
        client.call('Runtime.runIfWaitingForDebugger',{},iframe_session)
        assert evaluate(client,iframe_session,"localStorage.setItem('partitioned','PARTITION_LOCAL_SECRET');localStorage.getItem('partitioned')")=='PARTITION_LOCAL_SECRET','Actual third-party context storage read/write'
        tree=client.call('Page.getFrameTree',{},iframe_session)['frameTree']['frame']
        key=client.call('Storage.getStorageKeyForFrame',dict(frameId=tree['id']),iframe_session)['storageKey']
        assert key!=urls[0],'Actual third-party storage key remains partitioned'
        cookies=[dict(name='target',value='TARGET_SECRET',domain='a.site.localhost',path='/'),dict(name='shared',value='SHARED_SECRET',domain='.site.localhost',path='/'),dict(name='peer',value='PEER_SECRET',domain='b.other.localhost',path='/')]
        for site,value in [('http://site.localhost','SITE_CHIP_SECRET'),('http://other.localhost','OTHER_CHIP_SECRET')]:
            cookies.append(dict(name='chip',value=value,domain='third.localhost',path='/',secure=True,partitionKey=dict(topLevelSite=site,hasCrossSiteAncestor=True)))
        agent.call('profile.cookies.import',dict(id=profile,cookies=cookies))
        input=dict(origin=urls[0],cookies=True,local_storage=True,shared_cookies=False,partitioned_cookies=False)
        preview=plan(input)
        assert preview['cookies']==1 and preview['local_storage']==1 and preview['open_tabs']==1 and preview['can_apply'],preview
        assert 'SECRET' not in json.dumps(preview)
        evaluate(client,pages[0][1],"localStorage.setItem('retained','CHANGED_LOCAL_SECRET');true")
        apply(input,preview,error=True,code='sc.changed')
        preview=plan(input)
        request=str(uuid.uuid4());result=apply(input,preview,request=request)
        assert result['state']=='applied' and all(r['state']=='cleared' for r in result['results']),result
        apply(input,preview,request=request,error=True,code='ck.alreadyHandled')
        assert evaluate(client,pages[0][1],'localStorage.length')==0
        for n in [1,2,3]:assert evaluate(client,pages[n][1],"localStorage.getItem('retained')")==f'LOCAL_SECRET_{n}'
        assert evaluate(client,iframe_session,"localStorage.getItem('partitioned')")=='PARTITION_LOCAL_SECRET'
        actual=agent.call('profile.cookies.export',dict(id=profile))['cookies']
        assert not any(c['name']=='target' for c in actual)
        assert any(c['value']=='SHARED_SECRET' for c in actual) and any(c['value']=='PEER_SECRET' for c in actual)
        assert all(any(c['value']==v for c in actual) for v in ['SITE_CHIP_SECRET','OTHER_CHIP_SECRET'])
        input.update(local_storage=False,shared_cookies=True,partitioned_cookies=True)
        preview=plan(input);assert preview['cookies']==2 and preview['shared']==1 and preview['partitioned']==1,preview
        assert apply(input,preview)['state']=='applied'
        actual=agent.call('profile.cookies.export',dict(id=profile))['cookies']
        assert not any(c['value'] in ['SHARED_SECRET','SITE_CHIP_SECRET'] for c in actual)
        assert any(c['value']=='OTHER_CHIP_SECRET' for c in actual) and any(c['value']=='PEER_SECRET' for c in actual)
        current={p['targetId'] for p in client.call('Target.getTargets',{})['targetInfos']}
        assert all(target in current for target,_ in pages),'All existing pages stay open'
        missing=dict(origin=f'http://missing.localhost:{port}/',cookies=True,local_storage=True)
        preview=plan(missing);assert not preview['can_apply'] and preview['local_code']=='sc.pageRequired'
        for target,_ in pages:client.call('Target.closeTarget',dict(targetId=target))
        print('SITE_DATA_RUNTIME: PASS (real A/B/C and same-host different-port storage; third-party storage partition retained; default and explicitly shared/CHIPS cookie scopes; actual first-party readback; changed-plan/replay fences; all pages retained; masked counts)',flush=True)

def native_linux(args,agent,home,profile,client,target,peer,stack):
    import gi
    gi.require_version('Atspi','2.0')
    from gi.repository import Atspi,GLib
    helpers=runpy.run_path(str(HERE/'verify-focus.py'))
    nodes,button,desktop=helpers['native_linux_client'](args,agent,home,stack)
    def control(label,role=None):
        def locate():
            assert desktop.poll() is None,'Actual Linux site manager remains open'
            try:return next((n for n in nodes() if n.get_name()==label and (role is None or n.get_role()==role)),None)
            except GLib.GError as error:
                if error.domain!='atspi_error':raise
                return None
        return IDENTITY['WAIT'](locate,'Linux site data control '+label,20)
    def action(label,role=None):
        node=control(label,role)
        if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert node.get_action_iface().do_action(0)
    def text(label):
        observed=set()
        def found():
            try:
                for n in nodes():
                    if n.get_name()==label:return True
                    value=n.get_text_iface()
                    actual=Atspi.Text.get_text(value,0,-1) if value else ''
                    if 'LocalStorage' in actual:observed.add(actual)
                    if re.search(re.escape(label)+r'(?!\d)',actual):return True
            except GLib.GError as error:
                if error.domain!='atspi_error':raise
            return False
        try:IDENTITY['WAIT'](found,'Linux site data text '+label,20)
        except AssertionError as error:
            alerts=[Atspi.Text.get_text(n.get_text_iface(),0,-1) if n.get_text_iface() else n.get_name() for n in nodes() if n.get_role()==Atspi.Role.ALERT]
            runpy.run_path(str(HERE/'verify-linux.py'))['capture_window'](desktop.pid,1280,800,HERE.parent/'dist-win/site-data-linux-native-failed.png')
            raise AssertionError(f'{label}; observed LocalStorage text: {sorted(observed)}; alerts: {alerts}') from error
    session=client.call('Target.attachToTarget',dict(targetId=target,flatten=True))['sessionId']
    other=client.call('Target.attachToTarget',dict(targetId=peer,flatten=True))['sessionId']
    assert evaluate(client,session,"localStorage.setItem('native-cleanup','NATIVE_SECRET');true")
    assert evaluate(client,other,"localStorage.setItem('native-keep','PEER_SECRET');true")
    origin=os.environ['FURY_SITE_DATA_ORIGIN']
    agent.call('profile.cookies.import',dict(id=profile,cookies=[dict(name='native_clear',value='NATIVE_COOKIE_SECRET',domain=urlsplit(origin).hostname,path='/')]))
    source=agent.call('profiles.get',dict(id=profile))
    action(source['name'],Atspi.Role.CHECK_BOX)
    button('Websites & data').get_action_iface().do_action(0)
    action('Clear site data',Atspi.Role.PAGE_TAB)
    entry=control('Website origin',Atspi.Role.ENTRY)
    runpy.run_path(str(HERE/'verify-linux.py'))['type_input'](desktop.pid,entry,origin)
    text(origin)
    IDENTITY['WAIT'](lambda:button('Preview cleanup').get_state_set().contains(Atspi.StateType.SENSITIVE),'Native preview is enabled',10)
    assert button('Preview cleanup').get_action_iface().do_action(0)
    consent='I confirm this scope and irreversible deletion, keeping all pages open.'
    control(consent,Atspi.Role.CHECK_BOX)
    assert not button('Clear confirmed data').get_state_set().contains(Atspi.StateType.SENSITIVE)
    capture=runpy.run_path(str(HERE/'verify-linux.py'))['capture_window']
    capture(desktop.pid,1280,800,HERE.parent/'dist-win/site-data-linux-preview.png')
    assert evaluate(client,session,"localStorage.setItem('native-cleanup','CHANGED_SECRET');true")
    action(consent,Atspi.Role.CHECK_BOX)
    button('Clear confirmed data').get_action_iface().do_action(0)
    text('The actor, environment, pages or site data changed. Review a fresh plan before clearing.')
    assert evaluate(client,session,"localStorage.getItem('native-cleanup')")=='CHANGED_SECRET'
    button('Check current data').get_action_iface().do_action(0)
    control(consent,Atspi.Role.CHECK_BOX)
    action(consent,Atspi.Role.CHECK_BOX)
    button('Clear confirmed data').get_action_iface().do_action(0)
    button('Check current data')
    assert evaluate(client,session,'localStorage.length')==0
    assert evaluate(client,other,"localStorage.getItem('native-keep')")=='PEER_SECRET'
    assert not any(c['name']=='native_clear' for c in agent.call('profile.cookies.export',dict(id=profile))['cookies'])
    targets={t['targetId'] for t in client.call('Target.getTargets',{})['targetInfos']}
    assert target in targets and peer in targets
    capture(desktop.pid,1280,800,HERE.parent/'dist-win/site-data-linux-result.png')
    button('Check current data').get_action_iface().do_action(0)
    control(consent,Atspi.Role.CHECK_BOX)
    assert not button('Clear confirmed data').get_state_set().contains(Atspi.StateType.SENSITIVE)
    assert evaluate(client,session,'localStorage.length')==0
    print('SITE_CLEANUP_LINUX_NATIVE: PASS (actual GTK/WebKit controls; explicit origin and irreversible confirmation; changed-plan rejection before writes; Cookie/LocalStorage independent browser readback; peer storage and both original pages retained; recheck is read-only)',flush=True)


def run(args):
    before=HELPERS['desktop_config_digest']() if os.name=='nt' else None
    with HELPERS['fixture_home']('fury-site-data-') as directory, contextlib.ExitStack() as stack:
        home=Path(directory)
        server=stack.enter_context(HELPERS['serve'](http.server.ThreadingHTTPServer(('127.0.0.1',0),Origin)))
        other=stack.enter_context(HELPERS['serve'](http.server.ThreadingHTTPServer(('127.0.0.1',0),Origin)))
        port=server.server_address[1]
        front=stack.enter_context(HELPERS['serve'](HELPERS['proxy']('fixture','fixture-secret',{})))
        agent=HELPERS['Agent'](args.agent.resolve(),args.core.resolve(),home)
        try:
            agent.start()
            agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='fixture',password='fixture-secret'))
            persona=next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='Site data fixture',notes='',tags=[],status='',persona_id=persona,fp_seed=7654321,proxy_id=None,allow_no_proxy=True,timezone='Etc/UTC',languages=['en-US','en'],start_urls=[],overrides={},last_opened_at=None))['id']
            opened=agent.call('profile.launch',dict(id=profile,cdp=True,headless=True))
            if args.qualify_only:qualify(opened,port)
            else:managed(agent,profile,opened,port,other.server_address[1])
            if args.desktop:
                with contextlib.closing(WS(opened['ws_endpoint'])) as client:
                    target,_=page(client,f'http://a.site.localhost:{port}/');peer,_=page(client,f'http://b.other.localhost:{port}/')
                    previous={k:os.environ.get(k) for k in ['FURY_SITE_DATA_WS','FURY_SITE_DATA_ORIGIN','FURY_SITE_DATA_PEER']}
                    os.environ.update(FURY_SITE_DATA_WS=opened['ws_endpoint'],FURY_SITE_DATA_ORIGIN=f'http://a.site.localhost:{port}',FURY_SITE_DATA_PEER=f'http://b.other.localhost:{port}')
                    try:
                        if os.name=='nt':IDENTITY['native'](args,agent,home,profile,'verify-site-data-panel.mjs',[(900,560)] if args.compact_only else None)
                        else:
                            with contextlib.ExitStack() as native_stack:native_linux(args,agent,home,profile,client,target,peer,native_stack)
                    finally:
                        for k,value in previous.items():
                            if value is None:os.environ.pop(k,None)
                            else:os.environ[k]=value
                        client.call('Target.closeTarget',dict(targetId=target));client.call('Target.closeTarget',dict(targetId=peer))
            agent.call('profile.stop',dict(id=profile))
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for id in agent.call('status')['running']:agent.call('profile.stop',dict(id=id))
            agent.stop()
            if (home/'runtime.log').exists():(HERE.parent/'dist-win/site-data-agent.log').write_bytes((home/'runtime.log').read_bytes())
    if before is not None:assert HELPERS['desktop_config_digest']()==before
    print('SITE_DATA_CLEANUP: PASS (owned browsers/Agent/origins/profile scratch reclaimed; user data/settings retained)',flush=True)

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--agent',type=Path,required=True);p.add_argument('--core',type=Path,required=True);p.add_argument('--qualify-only',action='store_true');p.add_argument('--desktop',type=Path);p.add_argument('--compact-only',action='store_true')
    run(p.parse_args())
