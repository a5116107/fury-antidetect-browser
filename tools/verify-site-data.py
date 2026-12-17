#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Precise managed site data, only disposable browser origins and profiles."""
import argparse
import base64
import contextlib
import concurrent.futures
import http.server
import json
import os
import re
from pathlib import Path
import runpy
import sqlite3
import subprocess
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
        if self.path=='/http-cache-status':
            body=json.dumps(self.server.http_hits).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Cache-Control','no-store');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body);return
        if self.path=='/http-cache-fixture':
            name=self.headers.get('Host','')
            self.server.http_hits[name]=self.server.http_hits.get(name,0)+1
            body=b'HTTP_CACHE_FIXTURE'
            self.send_response(200);self.send_header('Content-Type','text/plain');self.send_header('Cache-Control','public, max-age=3600');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
            return
        if self.path in ['/cache-opaque-a','/cache-opaque-b']:
            body=self.path.encode('ascii');self.send_response(200);self.send_header('Content-Type','text/plain');self.send_header('Cache-Control','no-store');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body);return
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


SEED_OFFLINE="""async(value)=>{
 const db=await new Promise((ok,no)=>{const r=indexedDB.open('offline_fixture',1);r.onupgradeneeded=()=>{const s=r.result.createObjectStore('items',{autoIncrement:true});s.createIndex('by_value','label')};r.onerror=()=>no(r.error);r.onsuccess=()=>ok(r.result)});
 try{await new Promise((ok,no)=>{const t=db.transaction('items','readwrite');const complex={label:value,binary:new Uint8Array([1,2,3]),blob:new Blob([value]),file:new File([value],'fixture.bin',{type:'application/octet-stream',lastModified:12345}),view:new DataView(new Uint8Array([7,8,9]).buffer),map:new Map([['secret',value]]),set:new Set([value]),date:new Date(12345),large:12345678901234567890n};complex.self=complex;t.objectStore('items').put(complex,'entry');t.oncomplete=ok;t.onerror=no})}finally{db.close()}
 await (await caches.open('offline_fixture')).put('/offline',new Response(value,{headers:{'X-Fixture':'fixed'}}));return true;
}"""
READ_OFFLINE="""async()=>{
 const names=await indexedDB.databases();let value=null;
 if(names.some(d=>d.name==='offline_fixture')){const db=await new Promise((ok,no)=>{const r=indexedDB.open('offline_fixture');r.onupgradeneeded=()=>{r.transaction.abort();no('missing')};r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)});try{value=await new Promise((ok,no)=>{const r=db.transaction('items').objectStore('items').get('entry');r.onsuccess=()=>ok(r.result?.label??null);r.onerror=()=>no(r.error)})}finally{db.close()}}
 const response=await caches.match('/offline',{cacheName:'offline_fixture'});return {db:value,cache:response?await response.text():null};
}"""


def seed_offline(client,session,value):
    seeded=evaluate(client,session,f"(async()=>{{try{{await ({SEED_OFFLINE})({json.dumps(value)});return {{ok:true}}}}catch(e){{return {{ok:false,error:e.name,secure:isSecureContext,cache:typeof caches,database:typeof indexedDB}}}}}})()")
    assert seeded==dict(ok=True),f'Offline fixture capabilities: {seeded}'


def read_offline(client,session):
    return evaluate(client,session,f'({READ_OFFLINE})()')


class Gecko:
    def __init__(self,endpoint):self.wire=WS(endpoint);self.wire.call('session.new',dict(capabilities={}))
    def call(self,method,params=None):
        return self.wire.call(method,params or {})
    def close(self):
        try:self.wire.call('session.end',{})
        finally:self.wire.close()
    def evaluate(self,context,expression,isolated=False):
        target=dict(context=context)
        if isolated:target['sandbox']='fury-site-data'
        result=self.call('script.evaluate',dict(expression=f'(async()=>JSON.stringify(await ({expression})))()',target=target,awaitPromise=True,resultOwnership='none'))
        assert result['type']=='success','Actual Gecko fixture script'
        return json.loads(result['result']['value'])
    def page(self,url,user='default'):
        context=self.call('browsingContext.create',dict(type='tab',userContext=user))['context']
        self.call('browsingContext.navigate',dict(context=context,url=url,wait='complete'))
        return context


def qualify_gecko(opened,port,profile):
    with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:qualify_gecko_context(client,port,profile)


def qualify_gecko_context(client,port,profile):
    url=f'http://a.site.localhost:{port}/'
    context=client.page(url)
    assert client.evaluate(context,f'({SEED_OFFLINE})("GECKO_FIXTURE_SECRET")')
    script=(HERE.parent/'agent/src/cookies/manage/indexed-db.js').read_text(encoding='utf-8')
    first=client.evaluate(context,f'({script})()',True)
    assert first.get('ok'),first.get('code')
    assert first==client.evaluate(context,f'({script})()',True),'Gecko isolated structured content is stable'
    assert client.evaluate(context,"({origin:location.origin,user:typeof indexedDB.databases,cache:typeof caches,top:self===top})",True)==dict(origin=url.rstrip('/'),user='function',cache='object',top=True)
    qualify_gecko_cache_metadata(client,context,url.rstrip('/'),profile)
    tree=client.call('browsingContext.getTree',dict(root=context))['contexts'][0]
    print('GECKO_STORAGE_TREE',sorted(tree),'user',tree.get('userContext'),flush=True)
    assert client.evaluate(context,"(async()=>{localStorage.setItem('gecko','VALUE');return localStorage.length})()",True)==1
    cleared=client.evaluate(context,"(async()=>{localStorage.clear();for(const d of await indexedDB.databases())await new Promise((ok,no)=>{const r=indexedDB.deleteDatabase(d.name);r.onsuccess=ok;r.onerror=no;r.onblocked=()=>no('blocked')});for(const n of await caches.keys())await caches.delete(n);return {local:localStorage.length,db:(await indexedDB.databases()).length,cache:(await caches.keys()).length}})()",True)
    assert cleared==dict(local=0,db=0,cache=0)
    assert client.evaluate(context,f'({READ_OFFLINE})()')==dict(db=None,cache=None)
    print('GECKO_STORAGE_QUALIFICATION: PASS (actual159 sandbox first-party LocalStorage/IndexedDB/CacheStorage, stable complex content, exact deletion and independent page readback)',flush=True)


def qualify_gecko_cache_metadata(client,context,origin,profile):
    """Qualification only: native identities are not yet a product cache reader."""
    name='metadata_fixture'
    path=profile/'storage/default'/origin.replace('://','+++').replace(':','+')/'cache/caches.sqlite'
    assert path.is_file(),'Actual native cache database already exists'
    def metadata():
        with contextlib.closing(sqlite3.connect(path.as_uri()+'?mode=ro',uri=True)) as db:
            db.execute('PRAGMA query_only=ON');db.execute('PRAGMA trusted_schema=OFF');db.execute('BEGIN')
            # Deleted cache entries can await collection. Only storage's active
            # name-to-cache mapping belongs to the currently visible cache.
            try:
                rows=db.execute('SELECT s.cache_id,e.id,e.response_body_id,e.response_type,e.request_url_no_query FROM storage s LEFT JOIN entries e ON e.cache_id=s.cache_id WHERE s.namespace=0 AND s.key=? ORDER BY e.id',(name.encode('utf-16-le'),)).fetchall()
            except sqlite3.OperationalError as error:
                files={p.name:dict(size=p.stat().st_size,inode=p.stat().st_ino) for p in path.parent.glob('caches.sqlite*') if p.is_file()}
                locks=Path('/proc/locks')
                held=[line for line in locks.read_text().splitlines() if any(':'+str(v['inode'])+' ' in line for v in files.values())] if locks.exists() else []
                print('GECKO_CACHE_SQLITE_FAILURE',json.dumps(dict(code=getattr(error,'sqlite_errorcode',None),name=getattr(error,'sqlite_errorname',None),files=files,locks=held)),flush=True)
                raise
            assert len(rows)<=8
            return rows
    def run(expression,isolated=False):return client.evaluate(context,expression,isolated)
    body="(async()=>{const c=await caches.open('metadata_fixture');await c.put('/metadata-body',new Response('SAME_BODY'));return await(await caches.match('/metadata-body',{cacheName:'metadata_fixture'})).text()})()"
    revisions=[]
    for _ in range(16):
        assert run(body)=='SAME_BODY'
        rows=metadata();assert len(rows)==1 and rows[0][2] is not None
        revisions.append(rows[0][2])
    assert len(set(revisions))==16,'Repeated body puts allocate fresh native body identities'
    before=metadata()
    assert run("(async()=>{await caches.delete('metadata_fixture');await caches.open('metadata_fixture');return await caches.has('metadata_fixture')})()")
    after=metadata()
    assert len(after)==1 and before[0][0]!=after[0][0] and after[0][1] is None,(before,after)
    print('GECKO_CACHE_IDENTITIES: PASS (16 same-body replacements change native body IDs; same-name recreation changes active cache ID; deferred old physical entries excluded)',flush=True)
    values=run("(async()=>{const c=await caches.open('metadata_fixture');for(const value of ['en','zh'])await c.put(new Request('/variant',{headers:{'Accept-Language':value}}),new Response(value,{headers:{Vary:'Accept-Language'}}));return await Promise.all(['en','zh'].map(async value=>await(await caches.match(new Request('/variant',{headers:{'Accept-Language':value}}),{cacheName:'metadata_fixture'})).text()))})()",True)
    assert values==['en','zh']
    # Opaque bodies are invisible to JS; native identities must still
    # distinguish the different actual cross-origin response content.
    opaque_ids=[]
    for suffix in ['a','b']:
        foreign=origin.replace('a.site.localhost','b.other.localhost')+'/cache-opaque-'+suffix
        value=run("(async()=>{const c=await caches.open('metadata_fixture');await c.put('/opaque',await fetch("+json.dumps(foreign)+",{mode:'no-cors',cache:'no-store'}));const r=await caches.match('/opaque',{cacheName:'metadata_fixture'});return {type:r.type,body:await r.text()}})()")
        assert value==dict(type='opaque',body='')
        opaque=[r for r in metadata() if r[4] is not None and r[4].endswith('/opaque')];assert len(opaque)==1
        opaque_ids.append(opaque[0][2])
    assert None not in opaque_ids and opaque_ids[0]!=opaque_ids[1]
    assert run("(async()=>{await caches.delete('metadata_fixture');const before=await caches.keys();const r=await caches.match('/metadata-body',{cacheName:'metadata_fixture'});return {before,after:await caches.keys(),missing:r===undefined}})()",True)==dict(before=['offline_fixture'],after=['offline_fixture'],missing=True)
    print('GECKO_CACHE_READONLY_QUALIFICATION: PASS (Vary variants read through match; different real opaque bodies have different native IDs; missing cacheName match creates nothing; product remains gated)',flush=True)


def gecko_evaluate(opened,url,expression,child=False):
    with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:
        tree=client.call('browsingContext.getTree',{})['contexts']
        if child:tree=[c for root in tree for c in root.get('children',[])]
        context=next(c['context'] for c in tree if c['url']==url and c['userContext']=='default')
        return client.evaluate(context,expression)


def managed_gecko(agent,profile,opened,port,other_port):
    urls=[f'http://a.site.localhost:{port}/',f'http://b.other.localhost:{port}/embed',f'http://c.peer.localhost:{port}/',f'http://a.site.localhost:{other_port}/']
    def read(url,expression,child=False):return gecko_evaluate(opened,url,expression,child)
    def seed(url,value,child=False):
        assert read(url,f'({SEED_OFFLINE})({json.dumps(value)})',child)
        assert read(url,f'localStorage.setItem("fixture",{json.dumps(value)}),true',child)
    def manage(body,request=None,**flags):return agent.call('profile.cookies.manage',dict(id=profile,request_id=request or str(uuid.uuid4()),operation=body),**flags)
    def plan(input):return manage(dict(action='site_plan',input=input))
    def apply(input,preview,**flags):return manage(dict(action='site_apply',input=input,token=preview['token'],ack=True),**flags)
    def context_ids():
        with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:
            return {client.evaluate(c['context'],'JSON.stringify([location.href,performance.timeOrigin])') for c in client.call('browsingContext.getTree',{})['contexts'] if c['userContext']=='default'}
    for n,url in enumerate(urls):seed(url,f'GECKO_SECRET_{n}')
    partition=urls[0]+'partition';seed(partition,'GECKO_PARTITION_SECRET',True)
    with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:
        user=client.call('browser.createUserContext',{})['userContext']
        context=client.page(urls[0],user)
        assert client.evaluate(context,f'({SEED_OFFLINE})("GECKO_CONTAINER_SECRET")')
        assert client.evaluate(context,'localStorage.setItem("fixture","GECKO_CONTAINER_SECRET"),true')
    input=dict(origin=urls[0],cookies=False,local_storage=True,indexed_db=True,cache_storage=False)
    original_pages=context_ids()
    preview=plan(input);assert preview['can_apply'] and preview['local_storage']==1 and preview['indexed_db']==1,preview
    assert 'SECRET' not in json.dumps(preview)
    for mutation in ["v.file=new File([v.label],'changed.bin',{type:v.file.type,lastModified:v.file.lastModified})",'v.view.setUint8(0,6)']:
        preview=plan(input)
        assert read(urls[0],"(async()=>{const db=await new Promise((ok,no)=>{const r=indexedDB.open('offline_fixture');r.onsuccess=()=>ok(r.result);r.onerror=no});try{await new Promise((ok,no)=>{const tx=db.transaction('items','readwrite'),s=tx.objectStore('items'),r=s.get('entry');r.onsuccess=()=>{const v=r.result;"+mutation+";s.put(v,'entry')};tx.oncomplete=ok;tx.onerror=no})}finally{db.close()}return true})()")
        apply(input,preview,error=True,code='sc.changed')
        assert read(urls[0],'localStorage.getItem("fixture")')=='GECKO_SECRET_0'
    preview=plan(input)
    seed(urls[0],'GECKO_SECRET_X')
    apply(input,preview,error=True,code='sc.changed')
    assert read(urls[0],f'({READ_OFFLINE})()')==dict(db='GECKO_SECRET_X',cache='GECKO_SECRET_X')
    preview=plan(input);result=apply(input,preview);assert result['state']=='applied',result
    assert read(urls[0],'localStorage.length')==0
    assert read(urls[0],f'({READ_OFFLINE})()')==dict(db=None,cache='GECKO_SECRET_X')
    for n,url in enumerate(urls[1:],1):
        assert read(url,'localStorage.getItem("fixture")')==f'GECKO_SECRET_{n}'
        assert read(url,f'({READ_OFFLINE})()')==dict(db=f'GECKO_SECRET_{n}',cache=f'GECKO_SECRET_{n}')
    assert read(partition,'localStorage.getItem("fixture")',True)=='GECKO_PARTITION_SECRET'
    assert read(partition,f'({READ_OFFLINE})()',True)==dict(db='GECKO_PARTITION_SECRET',cache='GECKO_PARTITION_SECRET')
    with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:
        context=client.page(urls[0],user)
        assert client.evaluate(context,'localStorage.getItem("fixture")')=='GECKO_CONTAINER_SECRET'
        assert client.evaluate(context,f'({READ_OFFLINE})()')==dict(db='GECKO_CONTAINER_SECRET',cache='GECKO_CONTAINER_SECRET')
        assert client.evaluate(context,"document.cookie='scope=container; Path=/',document.cookie.includes('scope=container')")
    assert read(urls[0],"document.cookie='scope=default; Path=/',document.cookie.includes('scope=default')")
    assert read(urls[1],"document.cookie='scope=peer; Path=/',document.cookie.includes('scope=peer')")
    cookie_input=dict(origin=urls[0],cookies=True,local_storage=False)
    old=plan(cookie_input)
    assert old['cookies']==1 and old['partitioned']==old['shared']==0 and old['can_apply']
    assert read(urls[0],"document.cookie='scope=changed; Path=/',true")
    apply(cookie_input,old,error=True,code='sc.changed')
    assert read(urls[0],"document.cookie.includes('scope=changed')")
    reviewed=plan(cookie_input)
    apply({**cookie_input,'shared_cookies':True},reviewed,error=True,code='sc.changed')
    manage(dict(action='site_apply',input=cookie_input,token=reviewed['token'],ack=False),error=True,code='sc.confirmRequired')
    assert read(urls[0],"document.cookie.includes('scope=changed')")
    result=apply(cookie_input,reviewed)
    assert result['state']=='applied' and result['results'][0]['cleared']==1 and result['results'][0]['remaining']==0
    assert not read(urls[0],"document.cookie.includes('scope=')")
    assert read(urls[1],"document.cookie.includes('scope=peer')")
    with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:
        context=client.page(urls[0],user)
        assert client.evaluate(context,"document.cookie.includes('scope=container')")
        client.call('browser.removeUserContext',dict(userContext=user))
    print('GECKO_SITE_COOKIE_SCOPE: PASS (default host clear, changed data/scope and missing consent rejected, same-host container and peer retained)',flush=True)
    # Test broader consent separately from exact-host cleanup. Use only dummy
    # markers and independently compare metadata for the untouched partition.
    with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:
        for site in ['https://site.invalid','https://other.invalid']:
            client.call('storage.setCookie',dict(cookie=dict(name='site_chip',value=dict(type='string',value='fixture'),domain='third.invalid',path='/',secure=True),partition=dict(type='storageKey',userContext='default',sourceOrigin=site)))
        client.call('storage.setCookie',dict(cookie=dict(name='site_shared',value=dict(type='string',value='fixture'),domain='.site.invalid',path='/'),partition=dict(type='storageKey',userContext='default')))
    def markers():
        return {row['id']:row for row in manage(dict(action='list',query='site_'))['records'] if row['cookie']['name'] in ('site_shared','site_chip')}
    before=markers()
    assert len(before)==3 and all('value' not in row['cookie'] for row in before.values())
    keep={key:row for key,row in before.items() if row['cookie'].get('partitionKey',{}).get('topLevelSite')=='https://other.invalid'}
    assert len(keep)==1
    exact=dict(origin='https://shop.site.invalid',cookies=True,local_storage=False)
    assert plan(exact)['cookies']==0
    shared={**exact,'shared_cookies':True}
    preview=plan(shared)
    assert (preview['cookies'],preview['shared'],preview['partitioned'])==(1,1,0)
    assert apply(shared,preview)['state']=='applied'
    assert markers()=={k:r for k,r in before.items() if r['cookie']['name']=='site_chip'}
    partitioned={**exact,'partitioned_cookies':True}
    preview=plan(partitioned)
    assert (preview['cookies'],preview['shared'],preview['partitioned'])==(1,0,1)
    assert apply(partitioned,preview)['state']=='applied'
    assert markers()==keep
    print('GECKO_SITE_COOKIE_EXTENDED: PASS (separate parent-domain and partition consent, other top-level site retained)',flush=True)
    unsupported={**input,'local_storage':False,'indexed_db':False,'cache_storage':True}
    blocked=plan(unsupported);assert not blocked['can_apply'] and blocked['cache_storage_code']=='sc.geckoCache'
    assert plan({**input,'cookies':True})['cookies']==0
    assert original_pages==context_ids() and len(context_ids())>=len(urls),'All original default pages remain; only the fixture container was explicitly removed'
    seed(urls[0],'GECKO_NAVIGATION_SECRET')
    preview=plan(input)
    with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:
        context=next(c['context'] for c in client.call('browsingContext.getTree',{})['contexts'] if c['url']==urls[0] and c['userContext']=='default')
        client.call('browsingContext.navigate',dict(context=context,url=urls[0]+'changed',wait='complete'))
    apply(input,preview,error=True,code='sc.changed')
    assert read(urls[0]+'changed','localStorage.getItem("fixture")')=='GECKO_NAVIGATION_SECRET'
    # Re-identify the changed page in the current session, never replay its old id.
    with contextlib.closing(Gecko(opened['ws_endpoint'])) as client:
        context=next(c['context'] for c in client.call('browsingContext.getTree',{})['contexts'] if c['url']==urls[0]+'changed')
        client.call('browsingContext.navigate',dict(context=context,url=urls[0],wait='complete'))
    assert read(urls[0],"(async()=>{const db=await new Promise((ok,no)=>{const r=indexedDB.open('auto_fixture',1);r.onupgradeneeded=()=>r.result.createObjectStore('items',{autoIncrement:true});r.onsuccess=()=>ok(r.result);r.onerror=no});try{await new Promise((ok,no)=>{const t=db.transaction('items','readwrite'),s=t.objectStore('items');s.put('GENERATOR_PRIVATE',42);s.delete(42);t.oncomplete=ok;t.onerror=no})}finally{db.close()}return true})()")
    auto=plan(input)
    assert auto['can_apply'], 'Native key-generator metadata makes the actual auto-increment database preview executable'
    assert 'GENERATOR_PRIVATE' not in json.dumps(auto)
    local_before=read(urls[0],'localStorage.getItem("fixture")')
    generated=read(urls[0],"(async()=>{const db=await new Promise((ok,no)=>{const r=indexedDB.open('auto_fixture');r.onsuccess=()=>ok(r.result);r.onerror=no});try{return await new Promise((ok,no)=>{const t=db.transaction('items','readwrite'),s=t.objectStore('items'),r=s.add('GENERATOR_PRIVATE');r.onsuccess=()=>s.delete(r.result);t.oncomplete=()=>ok(r.result);t.onerror=no})}finally{db.close()}})()")
    assert generated==43, 'Actual native generator advanced while visible records stayed empty'
    apply(input,auto,error=True,code='sc.changed')
    assert read(urls[0],'localStorage.getItem("fixture")')==local_before, 'Generator-only changes reject the whole old plan before any writes'
    only_idb={**input,'local_storage':False}
    current=plan(only_idb);assert current['can_apply']
    assert apply(only_idb,current)['state']=='applied'
    assert read(urls[0],'indexedDB.databases().then(d=>d.length)')==0
    assert read(urls[0],'localStorage.getItem("fixture")')==local_before
    assert read(urls[0],f'({READ_OFFLINE})()')==dict(db=None,cache='GECKO_NAVIGATION_SECRET')
    # Restore the original independent fixture for oversized/busy/reopen checks.
    assert read(urls[0],f'({SEED_OFFLINE})("GECKO_NAVIGATION_SECRET")')
    print('GECKO_IDB_GENERATOR: PASS (native read-only metadata; real empty-store generator-only change rejects old plan before writes; fresh signed plan deletes database and preserves LocalStorage/cache)',flush=True)
    assert read(urls[0],"(async()=>{const db=await new Promise((ok,no)=>{const r=indexedDB.open('offline_fixture');r.onsuccess=()=>ok(r.result);r.onerror=no});try{await new Promise((ok,no)=>{const t=db.transaction('items','readwrite');t.objectStore('items').put(new Uint8Array(11*1024*1024),'oversized');t.oncomplete=ok;t.onerror=no})}finally{db.close()}return true})()")
    large=plan(input);assert not large['can_apply'] and large['indexed_db_code']=='ck.tooLarge',large
    assert read(urls[0],"(async()=>{await new Promise((ok,no)=>{const r=indexedDB.deleteDatabase('offline_fixture');r.onsuccess=ok;r.onerror=no;r.onblocked=()=>no('leaked large read')});return true})()")
    empty=plan(input);assert empty['can_apply'] and empty['indexed_db']==0
    assert read(urls[0],'indexedDB.databases().then(d=>d.length)')==0,'Read-only empty preview creates no database'
    assert read(urls[0],"(async()=>{window.fixtureBusyDB=await new Promise((ok,no)=>{const r=indexedDB.open('busy_fixture',1);r.onsuccess=()=>ok(r.result);r.onerror=no});window.fixtureUpgrade=indexedDB.open('busy_fixture',2);window.fixtureUpgrade.onsuccess=()=>window.fixtureUpgrade.result.close();return true})()")
    busy_input={**input,'local_storage':False}
    busy=plan(busy_input);assert not busy['can_apply'] and busy['indexed_db_code']=='sc.busy',busy
    request=str(uuid.uuid4())
    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
        pending=pool.submit(manage,dict(action='site_plan',input=busy_input),request=request,error=True,code='ck.cancelled')
        end=time.monotonic()+3;cancelled=False
        while time.monotonic()<end and not pending.done():
            progress=agent.call('profile.cookies.status',dict(id=profile,request_id=request))
            if progress.get('operation',{}).get('stage')=='exchanging' and progress['operation']['can_cancel']:
                cancelled=agent.call('profile.cookies.cancel',dict(id=profile,request_id=request))['operation']['cancel_requested'];break
            time.sleep(.02)
        assert cancelled,'Long Gecko preview cancellation is acknowledged'
        pending.result(timeout=15)
    assert read(urls[0],'(window.fixtureBusyDB.close(),delete window.fixtureBusyDB,true)')
    assert read(urls[0],"(async()=>{await new Promise((ok,no)=>{const r=indexedDB.deleteDatabase('busy_fixture');r.onsuccess=ok;r.onerror=no;r.onblocked=()=>no('leaked busy read')});return true})()")
    final=plan(input);assert apply(input,final)['state']=='applied'
    print('GECKO_STORAGE_RUNTIME: PASS (actual159 signed content plan/apply; same-size mutation rejection; exact LocalStorage/IndexedDB readback; B/C/other-port/third-party partition/other user container retained; original pages untouched; unsupported cache remains untouched)',flush=True)
    print('GECKO_STORAGE_GUARDS: PASS (same-size File metadata and DataView mutations invalidate old plans; navigation and generator-only changes invalidate signed plans; large structured data refused without writes; empty reads create nothing; busy upgrade/cancellation handled; all preview database handles released)',flush=True)
    return input,plan(input)


def cache_extension(agent,profile):
    files={'manifest.json':json.dumps(dict(manifest_version=3,name='Fury exact cache qualification',version='1.0',permissions=['browsingData'],background=dict(service_worker='worker.js'))),
           'worker.js':"globalThis.fixtureClearCache=async(origin)=>{try{await chrome.browsingData.removeCache({origins:[origin],firstPartyOnly:true});return {ok:true}}catch(e){return {ok:false,error:String(e.message)}}};"}
    return agent.call('extensions.install',dict(profile_id=profile,files=[dict(path=name,b64=base64.b64encode(value.encode()).decode()) for name,value in files.items()]))


def qualify_http_cache(opened,port,server,other,extension,agent=None,profile=None,expected=True,home=None):
    with contextlib.closing(WS(opened['ws_endpoint'])) as client:
        urls=[f'http://{host}:{port}/' for host in ['a.site.localhost','b.other.localhost','c.peer.localhost','sibling.site.localhost']]+[f'http://a.site.localhost:{other.server_address[1]}/']
        Origin.embedded=urls[0]+'partition'
        pages=[page(client,url+('embed' if n==1 else '')) for n,url in enumerate(urls)]
        def partition(prior=None):
            end=time.monotonic()+10
            while True:
                targets=client.call('Target.getTargets',{})['targetInfos']
                found=next((t['targetId'] for t in targets if t['type']=='iframe' and t['url']==Origin.embedded and t['targetId']!=prior),None)
                if found:break
                assert time.monotonic()<end,'Real partitioned cache frame exists';time.sleep(.05)
            session=client.call('Target.attachToTarget',dict(targetId=found,flatten=True))['sessionId']
            tree=client.call('Page.getFrameTree',{},session)['frameTree']['frame']
            key=client.call('Storage.getStorageKeyForFrame',dict(frameId=tree['id']),session)['storageKey']
            assert key!=urls[0],'Cache probe is actually in a third-party partition'
            client.call('Network.enable',{},session);client.call('Network.setCacheDisabled',dict(cacheDisabled=False),session)
            return found,session
        third,third_session=partition()
        for _,session in pages:client.call('Network.setCacheDisabled',dict(cacheDisabled=False),session)
        fetch="fetch('/http-cache-fixture').then(r=>r.text())"
        for _,session in pages:assert evaluate(client,session,fetch)=='HTTP_CACHE_FIXTURE'
        assert evaluate(client,third_session,fetch)=='HTTP_CACHE_FIXTURE'
        before={**server.http_hits,**other.http_hits}
        for _,session in pages:assert evaluate(client,session,fetch)=='HTTP_CACHE_FIXTURE'
        assert evaluate(client,third_session,fetch)=='HTTP_CACHE_FIXTURE'
        assert {**server.http_hits,**other.http_hits}==before,'Control second request hits actual HTTP cache on all origins'
        if agent is None:
            targets=client.call('Target.getTargets',{})['targetInfos']
            worker=next((t['targetId'] for t in targets if t['type']=='service_worker' and t['url']==f"chrome-extension://{extension['id']}/worker.js"),None)
            assert worker,'Actual loaded cache qualification extension worker'
            session=client.call('Target.attachToTarget',dict(targetId=worker,flatten=True))['sessionId']
            result=evaluate(client,session,f'fixtureClearCache({json.dumps(urls[0])})')
            assert result==dict(ok=True),f'First-party-only origin-filtered removeCache capability: {result}'
        else:
            def manage(operation,request=None,**kw):return agent.call('profile.cookies.manage',dict(id=profile,request_id=request or str(uuid.uuid4()),operation=operation),**kw)
            capability=manage(dict(action='site_capabilities'))
            assert capability==dict(http_cache=expected,http_cache_code=None if expected else 'sc.httpUnsupported'),capability
            roots=list((home/'support/site-http-cache').glob('*'));assert len(roots)==1
            helper_root=roots[0];original_worker=(helper_root/'worker.js').read_bytes();manifest=json.loads((helper_root/'manifest.json').read_bytes())
            public=base64.b64decode(manifest['key']);digest=IDENTITY['hashlib'].sha256(public).hexdigest()[:32]
            helper_id=''.join(chr(ord('a')+int(n,16)) for n in digest)
            assert manifest['permissions']==['browsingData'] and not any(k in manifest for k in ['host_permissions','content_scripts','externally_connectable','web_accessible_resources'])
            for targets in [client.call('Target.getTargets')['targetInfos']]:
                assert not any(t.get('attached') for t in targets if t['type']=='service_worker' and t['url']==f'chrome-extension://{helper_id}/worker.js'),'Agent helper worker sessions are detached before returning a capability'
            input=dict(origin=urls[0].rstrip('/'),cookies=False,local_storage=False,indexed_db=False,cache_storage=False,http_cache=True)
            plan=manage(dict(action='site_plan',input=input));assert plan['http_cache']==expected and plan['can_apply']==expected
            assert 'http_cache_bytes' not in plan and 'http_cache_count' not in plan
            transport=runpy.run_path(str(HERE/'verify-local-api.py'));api_port=transport['free_port']()
            agent.call('localApi.settings.save',dict(compatibility_enabled=True,compatibility_port=api_port))
            api_token=agent.call('localApi.tokens.create',dict(name='HTTP cache compatibility qualifier',scopes=['sites:clear']))['token']
            IDENTITY['WAIT'](lambda:agent.call('localApi.settings.get')['compatibility_listener']['state']=='listening','Actual HTTP cache compatibility listener',8)
            adapter_input=dict(profile_id=profile,origin=input['origin'],type='http_cache')
            def adapter(body,key=None):
                status,_,reply=transport['api'](api_port,api_token,'POST','/api/v2/browser-profile/delete-cache',body,**({'Idempotency-Key':key} if key else {}))
                assert status==200,reply.get('error_code')
                return reply['data']
            adapter_plan=adapter({**adapter_input,'action':'preview'})['results'][0]['data']
            assert adapter_plan['can_apply']==expected and adapter_plan['http_cache']==expected
            if not expected:
                manage(dict(action='site_apply',input=input,token=plan['token'],ack=True),error=True,code='sc.httpUnsupported')
                denied=adapter({**adapter_input,'action':'confirm','ack':True,'plans':[dict(profile_id=profile,request_id=str(uuid.uuid4()),token=adapter_plan['token'])]},'http-cache-unsupported')
                assert denied['state']=='failed' and denied['results'][0]['code']=='sc.httpUnsupported'
            else:
                manage(dict(action='site_apply',input=input,token=plan['token'],ack=False),error=True,code='sc.confirmRequired')
                (helper_root/'worker.js').write_bytes(b'UNTRUSTED_HELPER')
                try:
                    unknown=manage(dict(action='site_capabilities'));assert unknown==dict(http_cache=False,http_cache_code='sc.helperDamaged')
                    manage(dict(action='site_apply',input=input,token=plan['token'],ack=True),error=True,code='sc.changed')
                    assert (helper_root/'worker.js').read_bytes()==b'UNTRUSTED_HELPER','The product never silently repairs tampering'
                finally:(helper_root/'worker.js').write_bytes(original_worker)
                apply=dict(action='site_apply',input=input,token=plan['token'],ack=True);request=str(uuid.uuid4())
                adapter_apply={**adapter_input,'action':'confirm','ack':True,'plans':[dict(profile_id=profile,request_id=request,token=adapter_plan['token'])]}
                receipt=adapter(adapter_apply,'http-cache-qualified-confirm')
                assert receipt['state']=='applied'
                result=receipt['results'][0]['data']
                assert result['state']=='applied' and result['results']==[dict(kind='http_cache',state='submitted',before=None,remaining=None)],result
                assert adapter(adapter_apply,'http-cache-qualified-confirm')==receipt
                manage(apply,request=request,error=True,code='ck.alreadyHandled')
            # No worker attachment is kept while waiting for actual idle eviction.
            helper_url=f'chrome-extension://{helper_id}/worker.js';end=time.monotonic()+65
            while any(t['url']==helper_url for t in client.call('Target.getTargets')['targetInfos']):
                assert time.monotonic()<end,'Trusted extension worker becomes idle with all Agent sessions detached';time.sleep(.25)
            assert manage(dict(action='site_capabilities'))==capability,'A genuine sleeping worker is restarted in its exact scope'
            print('SITE_HTTP_CACHE_TRUSTED_HELPER: PASS (source-owned identity/files/least permission; actual signed plan and irreversible confirmation; '+('verified kernel dispatch returns no invented count' if expected else 'old kernel rejected without any cache deletion')+'; actual idle worker eviction and exact-scope wake; no new tab or business-page navigation)',flush=True)
            print('COMPATIBILITY_HTTP_CACHE: PASS (actual typed loopback preview/confirm; unchanged native capability and signed domain; '+('submitted receipt/replay, exact-origin eviction checked below' if expected else 'unsupported core rejects all cache writes')+')',flush=True)
        # Fresh tabs avoid mistaking a live renderer response cache for disk-cache isolation.
        fresh=[page(client,url+('embed' if n==1 else '')) for n,url in enumerate(urls)]
        for _,session in fresh:client.call('Network.setCacheDisabled',dict(cacheDisabled=False),session)
        for _,session in fresh:assert evaluate(client,session,fetch)=='HTTP_CACHE_FIXTURE'
        _,fresh_third=partition(third)
        assert evaluate(client,fresh_third,fetch)=='HTTP_CACHE_FIXTURE'
        after={**server.http_hits,**other.http_hits}
        counts={key:after.get(key,0)-value for key,value in before.items()}
        print('SITE_HTTP_CACHE_REAL_DELTAS',counts,flush=True)
        assert counts=={urlsplit(url).netloc:(1 if n==0 and expected else 0) for n,url in enumerate(urls)},f'Actual origin-cache eviction request deltas (target must refetch once only with verified support; third-party partition must keep hitting): {counts}'
        alive={t['targetId'] for t in client.call('Target.getTargets',{})['targetInfos']}
        assert all(target in alive for target,_ in pages)
        print('SITE_HTTP_CACHE_QUALIFICATION: PASS (actual ID-bound MV3 extension; '+('first-party-only exact-origin removeCache; fresh renderers; A refetched once' if expected else 'unsupported core zero cache writes; fresh renderers all retain hits')+', third-party OOPIF/B/C/sibling/other-port retain HTTP cache hits; all original pages retained; no public message entry)',flush=True)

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
        seed_offline(client,session,'QUALIFICATION_SECRET')
        frame=client.call('Page.getFrameTree',{},session)['frameTree']['frame']['id']
        key=client.call('Storage.getStorageKeyForFrame',dict(frameId=frame),session)['storageKey']
        methods=[('DOMStorage.getDOMStorageItems',dict(storageId=dict(storageKey=key,isLocalStorage=True))),('IndexedDB.requestDatabaseNames',dict(storageKey=key)),('CacheStorage.requestCacheNames',dict(storageKey=key))]
        for method,params in methods:
            for label,connection in [('browser',None),('target',session)]:
                try:result=client.call(method,params,connection);print('SITE_PROTOCOL',method,label,'OK',list(result),flush=True)
                except RuntimeError:print('SITE_PROTOCOL',method,label,'UNSUPPORTED',flush=True)
        print('SITE_KEY',key==url,flush=True)
        world=client.call('Page.createIsolatedWorld',dict(frameId=frame,worldName='fury-site-data',grantUniveralAccess=False),session)['executionContextId']
        script=(HERE.parent/'agent/src/cookies/manage/indexed-db.js').read_text(encoding='utf-8')
        first=client.call('Runtime.evaluate',dict(expression=f'({script})()',contextId=world,returnByValue=True,awaitPromise=True),session)['result']['value']
        assert first.get('ok'),first.get('code')
        second=client.call('Runtime.evaluate',dict(expression=f'({script})()',contextId=world,returnByValue=True,awaitPromise=True),session)['result']['value']
        assert first==second,'Actual IndexedDB content serializer is deterministic'
        race="""(()=>{const real=indexedDB.databases.bind(indexedDB);let first=true;indexedDB.databases=async()=>{const rows=await real();if(first){first=false;await new Promise((ok,no)=>{const r=indexedDB.deleteDatabase('offline_fixture');r.onsuccess=ok;r.onerror=no})}return rows};return true})()"""
        client.call('Runtime.evaluate',dict(expression=race,contextId=world,returnByValue=True),session)
        missing=client.call('Runtime.evaluate',dict(expression=f'({script})()',contextId=world,returnByValue=True,awaitPromise=True),session)['result']['value']
        assert missing==dict(ok=False,code='sc.changed'),'Delete-between-list-and-open is rejected, never recreated'
        assert evaluate(client,session,"(async()=>!(await indexedDB.databases()).some(d=>d.name==='offline_fixture'))()")
        print('SITE_INDEXEDDB_QUALIFICATION: PASS (actual isolated readonly transaction; schema, cycles, binary, blob, map, set, date, bigint and stable content)',flush=True)
        for cache in client.call('CacheStorage.requestCacheNames',dict(storageKey=key),session)['caches']:
            data=client.call('CacheStorage.requestEntries',dict(cacheId=cache['cacheId'],skipCount=0,pageSize=100),session)
            print('SITE_CACHE_SHAPE',sorted(cache),sorted(data),sorted(data['cacheDataEntries'][0]),flush=True)
            entry=data['cacheDataEntries'][0]
            body=client.call('CacheStorage.requestCachedResponse',dict(cacheId=cache['cacheId'],requestURL=entry['requestURL'],requestHeaders=entry['requestHeaders']),session)
            print('SITE_CACHE_BODY',sorted(body['response']),flush=True)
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
        for n,(_,s) in enumerate(pages):seed_offline(client,s,f'FIRST_PARTY_SECRET_{n}')
        seed_offline(client,iframe_session,'THIRD_PARTY_SECRET')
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
        offline=dict(origin=urls[0],cookies=False,local_storage=False,indexed_db=True,cache_storage=True)
        assert evaluate(client,pages[0][1],"window.fixtureOriginalIDB=Object.getOwnPropertyDescriptor(window,'indexedDB');Object.defineProperty(window,'indexedDB',{configurable:true,value:{databases:async()=>[],open(){throw new Error('page override')}}});true")
        preview=plan(offline)
        assert evaluate(client,pages[0][1],"Object.defineProperty(window,'indexedDB',window.fixtureOriginalIDB);delete window.fixtureOriginalIDB;true")
        assert preview['can_apply'] and preview['indexed_db']==1 and preview['cache_storage']==1,preview
        assert 'SECRET' not in json.dumps(preview)
        seed_offline(client,pages[0][1],'FIRST_PARTY_SECRET_X')
        apply(offline,preview,error=True,code='sc.changed')
        assert read_offline(client,pages[0][1])==dict(db='FIRST_PARTY_SECRET_X',cache='FIRST_PARTY_SECRET_X')
        # Cache-only same-size body mutation also invalidates a fresh combined plan.
        preview=plan(offline)
        assert evaluate(client,pages[0][1],"(async()=>{await (await caches.open('offline_fixture')).put('/offline',new Response('FIRST_PARTY_SECRET_Y',{headers:{'X-Fixture':'fixed'}}));return true})()")
        apply(offline,preview,error=True,code='sc.changed')
        preview=plan(offline);result=apply(offline,preview)
        assert result['state']=='applied' and {r['kind'] for r in result['results']}=={'indexed_db','cache_storage'},result
        assert read_offline(client,pages[0][1])==dict(db=None,cache=None)
        for n in [1,2,3]:assert read_offline(client,pages[n][1])==dict(db=f'FIRST_PARTY_SECRET_{n}',cache=f'FIRST_PARTY_SECRET_{n}')
        assert read_offline(client,iframe_session)==dict(db='THIRD_PARTY_SECRET',cache='THIRD_PARTY_SECRET')
        # Selecting just one type never clears another type, local data or cookies.
        seed_offline(client,pages[0][1],'TYPE_SELECTION_SECRET')
        offline['cache_storage']=False;preview=plan(offline);assert apply(offline,preview)['state']=='applied'
        assert read_offline(client,pages[0][1])==dict(db=None,cache='TYPE_SELECTION_SECRET')
        offline.update(indexed_db=False,cache_storage=True);preview=plan(offline);assert apply(offline,preview)['state']=='applied'
        assert read_offline(client,pages[0][1])==dict(db=None,cache=None)
        assert evaluate(client,pages[1][1],"localStorage.getItem('retained')")=='LOCAL_SECRET_1'
        offline.update(indexed_db=True,cache_storage=True)
        empty=plan(offline);assert empty['indexed_db']==0 and empty['cache_storage']==0 and empty['can_apply']
        assert evaluate(client,pages[0][1],"(async()=>({databases:(await indexedDB.databases()).length,caches:(await caches.keys()).length}))()") ==dict(databases=0,caches=0),'Empty preview creates no database or cache'
        seed_offline(client,pages[0][1],'BOUNDED_FIXTURE')
        assert evaluate(client,pages[0][1],"""(async()=>{const r=indexedDB.open('offline_fixture');const db=await new Promise((ok,no)=>{r.onsuccess=()=>ok(r.result);r.onerror=no});try{await new Promise((ok,no)=>{const t=db.transaction('items','readwrite');t.objectStore('items').put(new Uint8Array(11*1024*1024),'too-large');t.oncomplete=ok;t.onerror=no})}finally{db.close()}return true})()""")
        large=plan(offline);assert not large['can_apply'] and large['indexed_db_code']=='ck.tooLarge',large
        assert read_offline(client,pages[0][1])==dict(db='BOUNDED_FIXTURE',cache='BOUNDED_FIXTURE')
        assert evaluate(client,pages[0][1],"(async()=>{await new Promise((ok,no)=>{const r=indexedDB.deleteDatabase('offline_fixture');r.onsuccess=ok;r.onerror=no;r.onblocked=()=>no('read handle leaked')});return true})()")
        # An upgrade waiting on a deliberately open page connection stays a busy read.
        assert evaluate(client,pages[0][1],"""(async()=>{window.fixtureBusyDB=await new Promise((ok,no)=>{const r=indexedDB.open('busy_fixture',1);r.onsuccess=()=>ok(r.result);r.onerror=no});window.fixtureUpgrade=indexedDB.open('busy_fixture',2);window.fixtureUpgrade.onsuccess=()=>window.fixtureUpgrade.result.close();return true})()""")
        busy_input=dict(origin=urls[0],cookies=False,local_storage=False,indexed_db=True,cache_storage=False)
        busy=plan(busy_input);assert not busy['can_apply'] and busy['indexed_db_code']=='sc.busy',busy
        request=str(uuid.uuid4())
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            pending=pool.submit(operation,dict(action='site_plan',input=busy_input),error=True,code='ck.cancelled',request=request)
            end=time.monotonic()+3;cancelled=False
            while time.monotonic()<end and not pending.done():
                progress=agent.call('profile.cookies.status',dict(id=profile,request_id=request))
                if progress.get('operation',{}).get('stage')=='exchanging' and progress['operation']['can_cancel']:
                    cancelled=agent.call('profile.cookies.cancel',dict(id=profile,request_id=request))['operation']['cancel_requested'];break
                time.sleep(.02)
            assert cancelled,'Long storage preview acknowledges cancellation through existing operation controls'
            pending.result(timeout=15)
        assert evaluate(client,pages[0][1],"window.fixtureBusyDB.close();delete window.fixtureBusyDB;true")
        assert evaluate(client,pages[0][1],"(async()=>{await new Promise((ok,no)=>{const r=indexedDB.deleteDatabase('busy_fixture');r.onsuccess=ok;r.onerror=no;r.onblocked=()=>no('blocked preview leaked a handle')});return true})()")
        # Exercise cache pagination; all records are in one visible cache group.
        assert evaluate(client,pages[0][1],"(async()=>{const c=await caches.open('offline_fixture');for(let i=0;i<105;i++)await c.put('/paged-'+i,new Response('PAGED_SECRET_'+i));return true})()")
        offline.update(indexed_db=False,cache_storage=True);preview=plan(offline);assert preview['cache_storage']==1 and preview['can_apply'];assert apply(offline,preview)['state']=='applied'
        assert evaluate(client,pages[0][1],"(async()=>{await (await caches.open('too_large_fixture')).put('/big',new Response(new Uint8Array(11*1024*1024)));return true})()")
        large=plan(offline);assert not large['can_apply'] and large['cache_storage_code']=='ck.tooLarge',large
        assert evaluate(client,pages[0][1],"caches.delete('too_large_fixture')")
        print('SITE_OFFLINE_STORAGE_RUNTIME: PASS (real content revisions, complex structured data, same-count/same-size mutations, exact first-party IndexedDB and CacheStorage deletion, independent readback; B/C/other-port/OOPIF original content retained; per-type isolation)',flush=True)
        print('SITE_STORAGE_GUARDS: PASS (page override ignored; empty preview creates nothing; oversized database/cache blocks all writes; busy upgrade rejected; active preview cancellation acknowledged and no plan returned; original connection retained then closed; no leaked preview handle; paginated 106-response cache cleared)',flush=True)
        current={p['targetId'] for p in client.call('Target.getTargets',{})['targetInfos']}
        assert all(target in current for target,_ in pages),'All existing pages stay open'
        missing=dict(origin=f'http://missing.localhost:{port}/',cookies=True,local_storage=True)
        preview=plan(missing);assert not preview['can_apply'] and preview['local_code']=='sc.pageRequired'
        for target,_ in pages:client.call('Target.closeTarget',dict(targetId=target))
        print('SITE_DATA_RUNTIME: PASS (real A/B/C and same-host different-port storage; third-party storage partition retained; default and explicitly shared/CHIPS cookie scopes; actual first-party readback; changed-plan/replay fences; all pages retained; masked counts)',flush=True)

def compatibility_cache_api(agent,home,profile,opened,source,inspect,actors,gecko):
    """Actual compatibility listener, same signed plans and exact native writes."""
    transport=runpy.run_path(str(HERE/'verify-local-api.py'))
    api_port=transport['free_port']()
    path='/api/v2/browser-profile/delete-cache'
    a,b,metadata,writer,legacy=actors
    agent.call('localApi.settings.save',dict(compatibility_enabled=True,compatibility_port=api_port))
    IDENTITY['WAIT'](lambda:agent.call('localApi.settings.get')['compatibility_listener']['state']=='listening','Actual typed cache compatibility listener',8)
    def call(actor,body,status=200,key=None):
        headers={'Idempotency-Key':key} if key else {}
        code,_,reply=transport['api'](api_port,actor['token'] if isinstance(actor,dict) else actor,'POST',path,body,**headers)
        assert code==status,f'Typed cache compatibility expected {status}, got {code}: {reply.get("error_code","operation response")}'
        return reply.get('data',reply)
    body=dict(profile_id=profile,origin=source,type=['local_storage','indexed_db'],action='preview')
    for actor in (metadata,writer,legacy):call(actor,body,403)
    for value in ('image_file','cookies','all',['local_storage','unknown']):call(a,{**body,'type':value},400)
    call(a,{key:value for key,value in body.items() if key!='type'},400)
    call(a,{**body,'start_if_closed':True},400)
    call(a,{**body,'origin':source+'/private/path'},400)
    def seed(value):
        assert inspect(0,f'({SEED_OFFLINE})({json.dumps(value)})')
        assert inspect(0,f'localStorage.setItem("http-api",{json.dumps(value)}),true')
    def read():return inspect(0,f'({READ_OFFLINE})()')
    def preview(actor=a,**changes):return call(actor,{**body,**changes},key='cache-preview-current')['results'][0]['data']
    def confirm(preview,**changes):
        return {**body,'action':'confirm','ack':True,'plans':[dict(profile_id=profile,request_id=str(uuid.uuid4()),token=preview['token'])],**changes}
    before_peer=inspect(1,f'({READ_OFFLINE})()')
    before_peer_local=inspect(1,'JSON.stringify(Object.entries(localStorage))')
    def cookies():return agent.call('profile.cookies.manage',dict(id=profile,request_id=str(uuid.uuid4()),operation=dict(action='list')))['records']
    before_cookies=cookies()
    seed('COMPAT_CACHE_ORIGINAL')
    first=preview();assert first['can_apply'] and first['indexed_db']==1 and first['local_storage']==1
    assert read()==dict(db='COMPAT_CACHE_ORIGINAL',cache='COMPAT_CACHE_ORIGINAL'),'Preview/cancel preserves owned browser data'
    seed('COMPAT_CACHE_MUTATION')
    changed=call(a,confirm(first),key='cache-stale-plan')
    assert changed['state']=='failed' and changed['results'][0]['code']=='sc.changed'
    assert read()==dict(db='COMPAT_CACHE_MUTATION',cache='COMPAT_CACHE_MUTATION')
    fresh=preview();assert fresh['token']!=first['token'],'A supplied preview key never returns stale cached plans'
    denied=call(b,confirm(fresh),key='cache-other-owner')
    assert denied['state']=='failed' and denied['results'][0]['code']=='sc.changed'
    widened=call(a,confirm(fresh,type=['local_storage','indexed_db','cache_storage']),key='cache-type-changed')
    assert widened['state']=='failed' and read()['db']=='COMPAT_CACHE_MUTATION'
    rejected=agent.call('localApi.tokens.create',dict(name='Revoked compatibility cleaner',scopes=['sites:clear']))
    revoked_plan=preview(rejected)
    agent.call('localApi.tokens.revoke',dict(id=rejected['id']))
    call(rejected,confirm(revoked_plan),401,key='cache-revoked-plan')
    assert read()['db']=='COMPAT_CACHE_MUTATION'
    closed=agent.call('profiles.get',dict(id=profile));closed.update(id='',name='Closed cache batch fixture',start_urls=[],last_opened_at=None)
    closed_id=agent.call('profiles.upsert',closed)['id']
    batch=call(a,{**body,'profile_id':[profile,closed_id]})
    assert batch['state']=='partial' and batch['results'][0]['state']=='ready'
    assert batch['results'][1]['code']=='api.startRequired' and not (home/'profiles'/closed_id).exists()
    assert closed_id not in agent.call('status')['running']
    fresh=batch['results'][0]['data']
    applied=confirm(fresh,profile_id=[profile,closed_id])
    applied['plans'].append(dict(profile_id=closed_id,request_id=str(uuid.uuid4()),token=fresh['token']))
    call(a,applied,400)
    # A later invalid native token rejects the entire batch before the first write.
    malformed={**applied,'plans':[dict(plan) for plan in applied['plans']]};malformed['plans'][1]['token']={}
    call(a,malformed,400,key='cache-malformed-later-item')
    assert read()['db']=='COMPAT_CACHE_MUTATION'
    receipt=call(a,applied,key='cache-partial-confirm')
    assert receipt['state']=='partial' and receipt['results'][0]['state']=='applied'
    assert receipt['results'][1]['code']=='api.startRequired'
    assert read()==dict(db=None,cache='COMPAT_CACHE_MUTATION') and inspect(0,'localStorage.length')==0
    assert inspect(1,f'({READ_OFFLINE})()')==before_peer and inspect(1,'JSON.stringify(Object.entries(localStorage))')==before_peer_local
    assert profile in agent.call('status')['running'] and closed_id not in agent.call('status')['running']
    seed('COMPAT_CACHE_AFTER')
    assert call(a,applied,key='cache-partial-confirm')==receipt and read()['db']=='COMPAT_CACHE_AFTER'
    same_operation=call(a,applied,key='cache-operation-new-http-key')
    assert same_operation['state']=='needs_review' and same_operation['results'][0]['code']=='ck.alreadyHandled'
    assert read()['db']=='COMPAT_CACHE_AFTER'
    # Type isolation: just LocalStorage leaves both offline stores intact.
    only=preview(type='local_storage')
    assert call(a,confirm(only,type='local_storage'),key='cache-local-only')['state']=='applied'
    assert read()==dict(db='COMPAT_CACHE_AFTER',cache='COMPAT_CACHE_AFTER') and inspect(0,'localStorage.length')==0
    assert cookies()==before_cookies,'The typed adapter never clears or rewrites Cookies'
    cache=preview(type='cache_storage')
    if gecko:
        assert not cache['can_apply'] and cache['cache_storage_code']=='sc.geckoCache'
        assert call(a,confirm(cache,type='cache_storage'),key='cache-gecko-guard')['state']=='failed'
        assert read()['cache']=='COMPAT_CACHE_AFTER'
    else:
        assert cache['can_apply']
        assert call(a,confirm(cache,type='cache_storage'),key='cache-offline-only')['state']=='applied'
        assert read()==dict(db='COMPAT_CACHE_AFTER',cache=None)
    network=preview(type='http_cache')
    if gecko or os.name=='nt':
        assert not network['can_apply'] and network['http_cache_code']
        guarded=call(a,confirm(network,type='http_cache'),key='cache-network-unsupported')
        assert guarded['state']=='failed' and read()['db']=='COMPAT_CACHE_AFTER'
    # Normal close/reopen also verifies persisted receipts without using a stale endpoint.
    agent.call('profile.stop',dict(id=profile));agent.stop();agent.start()
    IDENTITY['WAIT'](lambda:agent.call('localApi.settings.get')['compatibility_listener']['state']=='listening','Compatibility receipts after Agent restart',8)
    assert call(a,applied,key='cache-partial-confirm')==receipt
    again=agent.call('profile.launch',dict(id=profile,cdp=True,headless=True))
    if gecko:
        with contextlib.closing(Gecko(again['ws_endpoint'])) as client:client.page(source+'/')
        restored=gecko_evaluate(again,source+'/',f'({READ_OFFLINE})()')
    else:
        with contextlib.closing(WS(again['ws_endpoint'])) as client:
            target,session=page(client,source+'/')
            restored=evaluate(client,session,f'({READ_OFFLINE})()')
    assert restored==dict(db='COMPAT_CACHE_AFTER',cache='COMPAT_CACHE_AFTER' if gecko else None)
    opened.clear();opened.update(again)
    print('COMPATIBILITY_CACHE_RUNTIME: PASS (actual '+('Gecko159' if gecko else 'Chromium')+' typed listener; preview/cancel; content/type/Token fences; no implicit startup; exact types and other-origin retention; whole-batch parse; precise partial results; native operation replay fence; Agent restart and persisted HTTP replay preserve newer data)',flush=True)


def managed_api(agent,home,profile,opened,port,gecko):
    """The real HTTP surface against the same owned browser and domain state."""
    transport=runpy.run_path(str(HERE/'verify-local-api.py'))
    api_port=transport['free_port']()
    scopes=['cookies:read','cookies:export','cookies:write','sites:read','sites:clear','profile-groups:read','profile-groups:write','profiles:focus','profiles:write','profiles:start']
    def issue(name,rights):return agent.call('localApi.tokens.create',dict(name=name,scopes=rights))
    a,b=issue('Workspace A',scopes),issue('Workspace B',scopes)
    metadata,writer=issue('Metadata only',['cookies:read']),issue('Write only',['cookies:write'])
    legacy=agent.call('localApi.legacyToken.rotate')['token']
    def call(actor,method,path,body=None,status=200,key=None):
        headers={'Idempotency-Key':key} if key else {}
        code,_,result=transport['api'](api_port,actor['token'] if isinstance(actor,dict) else actor,method,path,body,**headers)
        assert code==status,f'{method} {path.split("?")[0]} expected {status}, got {code}: {result.get("code","operation response")}'
        return result.get('data',result)
    base=f'/profiles/{profile}'
    source=f'http://api-a.site.localhost:{port}'
    urls=[source+'/?workspace_private=HTTP_API_PRIVATE_URL',f'http://api-b.other.localhost:{port}/']
    client=None;targets=[]
    agent.call('localApi.settings.save',dict(enabled=True,port=api_port))
    try:
        IDENTITY['WAIT'](lambda:agent.call('localApi.settings.get')['listener']['state']=='listening','Actual workspace loopback listener',8)
        if gecko:
            with contextlib.closing(Gecko(opened['ws_endpoint'])) as wire:
                targets=[wire.page(url) for url in urls]
            def inspect(n,expression):return gecko_evaluate(opened,urls[n],expression)
        else:
            client=WS(opened['ws_endpoint']);pages=[page(client,url) for url in urls];targets=[p[0] for p in pages]
            def inspect(n,expression):return evaluate(client,pages[n][1],expression)
        for n in range(2):
            assert inspect(n,f'({SEED_OFFLINE})("HTTP_API_STORAGE_{n}")')
            assert inspect(n,f'localStorage.setItem("http-api","HTTP_API_STORAGE_{n}"),true')
        for path in [base+'/cookies', '/profile-groups']:
            call(legacy,'GET',path,status=403)
        current_profile=agent.call('profiles.get',dict(id=profile));project=current_profile.get('project_id')
        group_path='/profile-groups'+('?project_id='+project if project else '')
        def group(change,key,status=200):
            revision=call(a,'GET',group_path)['revision']
            body=dict(project_id=project,edit=dict(expected_revision=revision,change=change))
            result=call(a,'POST','/profile-groups',body,status=status,key=key)
            if status==200:assert call(a,'POST','/profile-groups',body,key=key)==result
            return result
        first=group(dict(action='create',name='API runtime A'),'group-a')['groups'][0]['id']
        second=group(dict(action='create',name='API runtime B'),'group-b')['groups'][0]['id']
        group(dict(action='assign',profile_ids=[profile],group_id=first),'group-assign')
        group(dict(action='rename',id=first,name='API runtime renamed'),'group-rename')
        group(dict(action='reorder_profiles',profile_ids=[profile],group_id=first,previous_id=None,next_id=None),'group-reorder-profiles')
        group(dict(action='reorder_group',id=second,previous_id=None,next_id=first),'group-reorder')
        assert [g['id'] for g in call(a,'GET',group_path)['groups']]==[second,first]
        assert agent.call('profileGroups.list',dict(project_id=project))==call(a,'GET',group_path),'HTTP and native IPC share one actual group inventory'
        group(dict(action='delete',id=first),'group-delete-a');group(dict(action='delete',id=second),'group-delete-b')
        assert agent.call('profiles.get',dict(id=profile))['fp_seed']==current_profile['fp_seed']
        print('WORKSPACE_API_GROUPS: PASS (actual loopback/native SQLite same inventory; create/rename/assign/delete; stable neighbor reorders; exact replay; original environment identity/data retained)',flush=True)
        call(metadata,'POST',base+'/cookies',dict(operation=dict(action='delete',targets=[])),status=403,key='metadata-must-not-write')
        call(a,'POST',base+'/cookies',dict(operation=dict(action='list'),server=dict(token='not-a-server-session')),status=400)
        cookie=dict(name='http_api_cookie',value='HTTP_API_COOKIE_SECRET',domain=urlsplit(source).hostname,path='/',httpOnly=True,secure=False,sameSite='Lax')
        body=dict(operation=dict(action='create',cookie=cookie))
        created=call(writer,'POST',base+'/cookies',body,key='cookie-create')
        assert created['state']=='applied' and 'HTTP_API_COOKIE_SECRET' not in json.dumps(created)
        assert call(writer,'POST',base+'/cookies',body,key='cookie-create')==created
        call(writer,'POST',base+'/cookies',dict(operation=dict(action='create',cookie={**cookie,'value':'changed'})),status=409,key='cookie-create')
        call(writer,'GET',base+'/cookies',status=403)
        listing=call(metadata,'GET',base+'/cookies?query=http_api_cookie')
        assert listing['records'] and 'HTTP_API_COOKIE_SECRET' not in json.dumps(listing)
        row=listing['records'][0]
        call(metadata,'GET',base+'/cookies?reveal=true',status=403)
        actual=call(a,'POST',base+'/cookies',dict(operation=dict(action='get',id=row['id'],revision=row['revision'],reveal=True)))['record']['cookie']
        assert actual['value']=='HTTP_API_COOKIE_SECRET'
        agent.call('profile.cookies.import',dict(id=profile,cookies=[{**cookie,'name':'http_api_peer_cookie','domain':urlsplit(urls[1]).hostname}]))
        first_page=call(a,'GET',base+'/cookies?limit=1');assert first_page['next_cursor']
        call(b,'GET',base+'/cookies?limit=1&cursor='+first_page['next_cursor'],status=409)
        following=call(a,'GET',base+'/cookies?limit=1&cursor='+first_page['next_cursor'])
        assert following['records'][0]['id']!=first_page['records'][0]['id']
        preview=call(a,'POST',base+'/cookies',dict(operation=dict(action='export_preview',scope=dict(kind='all'),format='json')))
        assert 'HTTP_API_COOKIE_SECRET' not in json.dumps(preview)
        export=dict(operation=dict(action='export_read',scope=dict(kind='all'),format='json',token=preview['token'],ack=True))
        call(b,'POST',base+'/cookies',export,status=409)
        assert preview['formats']['json']['allowed']
        result=call(a,'POST',base+'/cookies',export,key='read-only-export-no-durable-body')
        assert any(c['name']==cookie['name'] and c['value']==cookie['value'] for c in json.loads(result['text']))
        assert result['complete']
        draft=dict(text=json.dumps([{**cookie,'name':'http_api_imported','value':'HTTP_API_IMPORT_SECRET'}]),target='')
        preview=call(a,'POST',base+'/cookies',dict(operation=dict(action='import_preview',input=draft)))
        assert 'HTTP_API_IMPORT_SECRET' not in json.dumps(preview)
        assert preview['ready']==[1]
        imported=dict(operation=dict(action='import_apply',input=draft,token=preview['token'],selected=[1]))
        call(b,'POST',base+'/cookies',imported,status=409,key='wrong-import-owner')
        assert call(a,'POST',base+'/cookies',imported,key='import-once')['state']=='applied'
        rows=call(a,'GET',base+'/cookies?query=http_api_imported&reveal=true')['records'];assert rows[0]['cookie']['value']=='HTTP_API_IMPORT_SECRET'
        current=call(a,'GET',base+'/cookies?query=http_api_cookie')['records'][0]
        edited={**actual,'value':'HTTP_API_EDIT_SECRET'}
        changed=call(writer,'POST',base+'/cookies',dict(operation=dict(action='update',id=current['id'],revision=current['revision'],cookie=edited)),key='edit-cookie')
        assert changed['state']=='applied' and 'HTTP_API_EDIT_SECRET' not in json.dumps(changed)
        assert call(a,'GET',base+'/cookies?query=http_api_cookie&reveal=true')['records'][0]['cookie']['value']=='HTTP_API_EDIT_SECRET'
        current=call(a,'GET',base+'/cookies?query=http_api_imported')['records'][0]
        assert call(writer,'POST',base+'/cookies',dict(operation=dict(action='delete',targets=[dict(id=current['id'],revision=current['revision'])])),key='delete-cookie')['state']=='applied'
        assert not call(metadata,'GET',base+'/cookies?query=http_api_imported')['records']
        request=str(uuid.uuid4())
        summary=call(a,'POST',base+'/sites',dict(action='read',request_id=request))
        snap=summary['snapshot']
        call(b,'POST',base+'/sites',dict(action='page',snapshot=snap,kind='tabs'),status=409)
        tabs=call(a,'POST',base+'/sites',dict(action='page',snapshot=snap,kind='tabs'))
        assert 'HTTP_API_PRIVATE_URL' not in json.dumps(tabs)
        tabs=call(a,'POST',base+'/sites',dict(action='page',snapshot=snap,kind='tabs',full_url=True),key='read-only-sites-no-durable-body')
        assert 'HTTP_API_PRIVATE_URL' in json.dumps(tabs)
        call(a,'POST',base+'/sites',dict(action='close',snapshot=snap))
        call(a,'POST',base+'/sites',dict(action='page',snapshot=snap,kind='tabs'),status=409)
        clear=dict(origin=source,cookies=True,local_storage=True,indexed_db=True,cache_storage=not gecko)
        planning=dict(operation=dict(action='site_plan',input=clear))
        for limited in (metadata,writer):
            call(limited,'POST',base+'/site-cleanups',planning,status=403)
        plan=call(a,'POST',base+'/site-cleanups',planning)
        assert plan['cookies']==1 and 'HTTP_API_COOKIE_SECRET' not in json.dumps(plan)
        assert plan['can_apply'] and 'HTTP_API_STORAGE' not in json.dumps(plan)
        apply=dict(operation=dict(action='site_apply',input=clear,token=plan['token'],ack=True))
        call(b,'POST',base+'/site-cleanups',apply,status=409,key='other-owner-must-not-clear')
        native=agent.call('profile.cookies.manage',dict(id=profile,request_id=str(uuid.uuid4()),operation=dict(action='site_plan',input=clear)))
        call(a,'POST',base+'/site-cleanups',dict(operation=dict(action='site_apply',input=clear,token=native['token'],ack=True)),status=409,key='desktop-plan-must-not-transfer')
        assert inspect(0,'localStorage.getItem("http-api")')=='HTTP_API_STORAGE_0'
        result=call(a,'POST',base+'/site-cleanups',apply,key='clear-once')
        assert result['state']=='applied' and call(a,'POST',base+'/site-cleanups',apply,key='clear-once')==result
        assert not call(metadata,'GET',base+'/cookies?query=http_api_cookie')['records']
        assert len(call(metadata,'GET',base+'/cookies?query=http_api_peer_cookie')['records'])==1
        assert inspect(0,'localStorage.length')==0
        assert inspect(0,f'({READ_OFFLINE})()')==dict(db=None,cache='HTTP_API_STORAGE_0' if gecko else None)
        assert inspect(1,'localStorage.getItem("http-api")')=='HTTP_API_STORAGE_1'
        assert inspect(1,f'({READ_OFFLINE})()')==dict(db='HTTP_API_STORAGE_1',cache='HTTP_API_STORAGE_1')
        for actor in [a,b]:
            assert not call(actor,'GET',base+'/cookies/operation?request_id='+str(uuid.uuid4()))['active']
        busy_script="(async()=>{window.fixtureBusyDB=await new Promise((ok,no)=>{const r=indexedDB.open('http_api_busy',1);r.onsuccess=()=>ok(r.result);r.onerror=no});window.fixtureUpgrade=indexedDB.open('http_api_busy',2);window.fixtureUpgrade.onsuccess=()=>window.fixtureUpgrade.result.close();return true})()"
        assert inspect(0,busy_script)
        busy_input={**clear,'cookies':False,'local_storage':False,'cache_storage':False}
        request=str(uuid.uuid4())
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future=pool.submit(call,a,'POST',base+'/site-cleanups',dict(operation=dict(action='site_plan',input=busy_input),request_id=request),409)
            def ready():
                progress=call(a,'GET',base+'/cookies/operation?request_id='+request)
                return progress.get('operation',{}).get('stage')=='exchanging' and progress['operation']['can_cancel']
            IDENTITY['WAIT'](ready,'Actual HTTP cleanup preview can be cancelled',3)
            assert not call(b,'POST',base+'/cookies/operation',dict(request_id=request))['active']
            assert not agent.call('profile.cookies.cancel',dict(id=profile,request_id=request))['active']
            assert call(a,'POST',base+'/cookies/operation',dict(request_id=request))['operation']['cancel_requested']
            future.result(timeout=12)
        revoked=issue('In-flight revoke',['sites:clear']);request=str(uuid.uuid4())
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future=pool.submit(call,revoked,'POST',base+'/site-cleanups',dict(operation=dict(action='site_plan',input=busy_input),request_id=request),401)
            IDENTITY['WAIT'](lambda:call(revoked,'GET',base+'/cookies/operation?request_id='+request).get('operation',{}).get('stage')=='exchanging','Actual read reaches the revocation checkpoint',3)
            agent.call('localApi.tokens.revoke',dict(id=revoked['id']))
            future.result(timeout=12)
        assert inspect(0,'(window.fixtureBusyDB.close(),delete window.fixtureBusyDB,true)')
        assert inspect(0,"(async()=>{await new Promise((ok,no)=>{const r=indexedDB.deleteDatabase('http_api_busy');r.onsuccess=ok;r.onerror=no;r.onblocked=()=>no('preview handle leaked')});return true})()")
        compatibility_cache_api(agent,home,profile,opened,source,inspect,(a,b,metadata,writer,legacy),gecko)
        focus=call(a,'POST',base+'/focus',{},key='focus-current')
        assert focus['state']=='headless' and focus['running'] and not {'native_target','ws_endpoint','debug_port'}&focus.keys()
        call(a,'POST',base+'/focus',dict(expected_run_id='wrong-run'),status=409,key='stale-focus')
        assert profile in agent.call('status')['running']
        closed=agent.call('profiles.get',dict(id=profile));closed.update(id='',name='Closed API fixture',start_urls=[],last_opened_at=None)
        closed_id=agent.call('profiles.upsert',closed)['id'];closed_base=f'/profiles/{closed_id}'
        call(metadata,'GET',closed_base+'/cookies',status=409)
        assert not (home/'profiles'/closed_id).exists(),'GET must not start a closed environment or create browser data'
        temporary=dict(operation=dict(action='list'),start_if_closed=True)
        call(metadata,'POST',closed_base+'/cookies',temporary,status=403)
        assert closed_id not in agent.call('status')['running']
        assert call(a,'POST',closed_base+'/cookies',temporary)['records']==[]
        assert closed_id not in agent.call('status')['running'] and profile in agent.call('status')['running'],'Explicit temporary read closes only its owned browser'
        call(a,'GET',closed_base+'/cookies',status=409)
        expired=issue('Expired fixture',['cookies:read'])
        with contextlib.closing(sqlite3.connect(home/'fury.db')) as database:
            database.execute('UPDATE api_tokens SET expires_at=1 WHERE id=?',(expired['id'],));database.commit()
        call(expired,'GET',base+'/cookies',status=401)
        print('WORKSPACE_API_RUNTIME: PASS (real '+('Gecko159' if gecko else 'Chromium158')+' HTTP Cookie metadata/value/export/import capability boundaries; token and desktop plan isolation; signed exact site clear; independent browser peer readback; activity snapshots/full URL consent; focus run fence; no extra browser or raw endpoint)',flush=True)
        print('WORKSPACE_API_AUTHORITY: PASS (legacy no new scopes; narrow metadata/write/export controls; normal HTTP idempotency; real busy preview owner-only progress/cancel; in-flight revocation and expiry deny; GET never starts closed profiles; explicit temporary read requires start authority and closes only its own browser; preview handles released)',flush=True)
    finally:
        if client:
            for target in targets:
                with contextlib.suppress(Exception):client.call('Target.closeTarget',dict(targetId=target))
            client.close()
        elif targets:
            with contextlib.closing(Gecko(opened['ws_endpoint'])) as wire:
                current=wire.call('browsingContext.getTree',{})['contexts']
                for context in current:
                    if context['url'] in urls and context['userContext']=='default':wire.call('browsingContext.close',dict(context=context['context']))
        agent.call('localApi.settings.save',dict(enabled=False,port=api_port))


def native_linux(args,agent,home,profile,client,target,peer,stack):
    import gi
    gi.require_version('Atspi','2.0')
    from gi.repository import Atspi,GLib
    helpers=runpy.run_path(str(HERE/'verify-focus.py'))
    nodes,button,desktop=helpers['native_linux_client'](args,agent,home,stack)
    def control(label,role=None):
        def locate():
            assert desktop.poll() is None,'Actual Linux site manager remains open'
            try:return next((n for n in nodes() if (n.get_name()==label or (role==Atspi.Role.CHECK_BOX and (n.get_name() or '').startswith(label))) and (role is None or n.get_role()==role)),None)
            except GLib.GError as error:
                if error.domain!='atspi_error':raise
                return None
        return IDENTITY['WAIT'](locate,'Linux site data control '+label,20)
    def action(label,role=None):
        node=control(label,role)
        if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert node.get_action_iface().do_action(0)
    def site_button(label):
        node=control(label,Atspi.Role.PUSH_BUTTON)
        if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        return node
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
    gecko=os.environ.get('FURY_SITE_DATA_ENGINE')=='gecko'
    session=target if gecko else client.call('Target.attachToTarget',dict(targetId=target,flatten=True))['sessionId']
    other=peer if gecko else client.call('Target.attachToTarget',dict(targetId=peer,flatten=True))['sessionId']
    def inspect(session,expression):
        return gecko_evaluate({'ws_endpoint':os.environ['FURY_SITE_DATA_WS']},session,expression) if gecko else evaluate(client,session,expression)
    def offline(session):return inspect(session,f'({READ_OFFLINE})()')
    assert inspect(session,"localStorage.setItem('native-cleanup','NATIVE_SECRET'),true")
    assert inspect(other,"localStorage.setItem('native-keep','PEER_SECRET'),true")
    assert inspect(session,f'({SEED_OFFLINE})("NATIVE_OFFLINE_SECRET")')
    assert inspect(other,f'({SEED_OFFLINE})("PEER_OFFLINE_SECRET")')
    origin=os.environ['FURY_SITE_DATA_ORIGIN']
    agent.call('profile.cookies.import',dict(id=profile,cookies=[dict(name='native_clear',value='NATIVE_COOKIE_SECRET',domain=urlsplit(origin).hostname,path='/')]))
    source=agent.call('profiles.get',dict(id=profile))
    action(source['name'],Atspi.Role.CHECK_BOX)
    button('Websites & data').get_action_iface().do_action(0)
    action('Clear site data',Atspi.Role.PAGE_TAB)
    entry=control('Website origin',Atspi.Role.ENTRY)
    runpy.run_path(str(HERE/'verify-linux.py'))['type_input'](desktop.pid,entry,origin)
    text(origin)
    assert not control('LocalStorage',Atspi.Role.CHECK_BOX).get_state_set().contains(Atspi.StateType.CHECKED)
    action('LocalStorage',Atspi.Role.CHECK_BOX)
    action('IndexedDB databases',Atspi.Role.CHECK_BOX)
    if not gecko:action('Offline caches (CacheStorage)',Atspi.Role.CHECK_BOX)
    else:
        state=control('Cookies',Atspi.Role.CHECK_BOX).get_state_set()
        assert state.contains(Atspi.StateType.SENSITIVE) and not state.contains(Atspi.StateType.CHECKED)
        action('Cookies',Atspi.Role.CHECK_BOX)
        assert not control('Offline caches (CacheStorage)',Atspi.Role.CHECK_BOX).get_state_set().contains(Atspi.StateType.SENSITIVE)
    IDENTITY['WAIT'](lambda:site_button('Preview cleanup').get_state_set().contains(Atspi.StateType.SENSITIVE),'Native preview is enabled',10)
    assert site_button('Preview cleanup').get_action_iface().do_action(0)
    consent='I confirm this scope and irreversible deletion, keeping all pages open.'
    control(consent,Atspi.Role.CHECK_BOX)
    assert not site_button('Clear confirmed data').get_state_set().contains(Atspi.StateType.SENSITIVE)
    capture=runpy.run_path(str(HERE/'verify-linux.py'))['capture_window']
    capture(desktop.pid,1280,800,HERE.parent/'dist-win/site-data-linux-preview.png')
    assert inspect(session,"localStorage.setItem('native-cleanup','CHANGED_SECRET'),true")
    action(consent,Atspi.Role.CHECK_BOX)
    site_button('Clear confirmed data').get_action_iface().do_action(0)
    text('The actor, environment, pages or site data changed. Review a fresh plan before clearing.')
    assert inspect(session,"localStorage.getItem('native-cleanup')")=='CHANGED_SECRET'
    site_button('Check current data').get_action_iface().do_action(0)
    control(consent,Atspi.Role.CHECK_BOX)
    action(consent,Atspi.Role.CHECK_BOX)
    site_button('Clear confirmed data').get_action_iface().do_action(0)
    site_button('Check current data')
    assert inspect(session,'localStorage.length')==0
    assert offline(session)==dict(db=None,cache='NATIVE_OFFLINE_SECRET' if gecko else None)
    assert offline(other)==dict(db='PEER_OFFLINE_SECRET',cache='PEER_OFFLINE_SECRET')
    assert inspect(other,"localStorage.getItem('native-keep')")=='PEER_SECRET'
    assert not any(c['name']=='native_clear' for c in agent.call('profile.cookies.export',dict(id=profile))['cookies'])
    if gecko:
        assert inspect(session,'location.href')==target and inspect(other,'location.href')==peer
    else:
        targets={t['targetId'] for t in client.call('Target.getTargets',{})['targetInfos']}
        assert target in targets and peer in targets
    capture(desktop.pid,1280,800,HERE.parent/'dist-win/site-data-linux-result.png')
    site_button('Check current data').get_action_iface().do_action(0)
    control(consent,Atspi.Role.CHECK_BOX)
    assert not site_button('Clear confirmed data').get_state_set().contains(Atspi.StateType.SENSITIVE)
    assert inspect(session,'localStorage.length')==0
    print('SITE_CLEANUP_LINUX_NATIVE: PASS (actual GTK/WebKit controls; explicit origin and irreversible confirmation; changed-plan rejection before writes; '+('Cookie/LocalStorage/IndexedDB clear; CacheStorage disabled and retained' if gecko else 'Cookie/LocalStorage/IndexedDB/CacheStorage clear')+'; independent browser readback; peer storage and both original pages retained; recheck is read-only)',flush=True)
    if getattr(args,'http_cache_helper',False):
        expected=getattr(args,'expect_http_cache',False)
        option=control('HTTP network cache',Atspi.Role.CHECK_BOX)
        IDENTITY['WAIT'](lambda:option.get_state_set().contains(Atspi.StateType.SENSITIVE)==expected,'Native HTTP-cache capability checkbox matches actual core',15)
        assert not option.get_state_set().contains(Atspi.StateType.CHECKED),'Network cache never selected by default'
        if expected:
            for attached in (session,other):client.call('Network.setCacheDisabled',dict(cacheDisabled=False),attached)
            for label in ['Cookies','LocalStorage','IndexedDB databases','Offline caches (CacheStorage)']:
                if control(label,Atspi.Role.CHECK_BOX).get_state_set().contains(Atspi.StateType.CHECKED):action(label,Atspi.Role.CHECK_BOX)
            action('HTTP network cache',Atspi.Role.CHECK_BOX)
            def warm():
                assert inspect(session,"fetch('/http-cache-fixture').then(r=>r.text())")=='HTTP_CACHE_FIXTURE'
                assert inspect(other,"fetch('/http-cache-fixture').then(r=>r.text())")=='HTTP_CACHE_FIXTURE'
            def stats():return inspect(session,"fetch('/http-cache-status').then(r=>r.json())")
            warm();before=stats();warm();assert stats()==before,'Actual GTK cache controls start with real cache hits'
            site_button('Preview cleanup').get_action_iface().do_action(0)
            text('Network cache has no exact per-site count or readback.')
            action(consent,Atspi.Role.CHECK_BOX);site_button('Clear confirmed data').get_action_iface().do_action(0)
            text('Selected cleanup requests completed');text('Cleanup request completed')
            warm();after=stats();host=urlsplit(origin).netloc;assert after[host]==before[host]+1
            assert all(after[key]==value for key,value in before.items() if key!=host),'Other cached origins retained after actual GTK confirmation'
            site_button('Check current data').get_action_iface().do_action(0);text('Network cache has no exact per-site count or readback.');assert stats()==after
        else:text('This browser build has not exposed verified first-party HTTP cache cleanup.')
        for width,height in [(1280,800),(900,560)]:
            capture(desktop.pid,width,height,HERE.parent/f'dist-win/site-http-cache-linux-native-{width}.png')
            control('HTTP network cache',Atspi.Role.CHECK_BOX).get_component_iface().scroll_to(Atspi.ScrollType.TOP_EDGE)
            capture(desktop.pid,width,height,HERE.parent/f'dist-win/site-http-cache-linux-native-{width}.png')
        print('SITE_HTTP_CACHE_LINUX_NATIVE: PASS (actual GTK/WebKit exact HTTP option; '+('explicit preview/consent; real target refetch with peers retained; request-only result; no invented counts; recheck read-only' if expected else 'old-core disabled with explanation and other storage usable')+'; original pages retained)',flush=True)
    if getattr(args,'workspace_api',False):
        site_button('Close').get_action_iface().do_action(0)
        button('Settings').get_action_iface().do_action(0)
        action('Local API',Atspi.Role.PAGE_TAB)
        labels=['Read cookie metadata (no values)','Read and export cookie values','Import, edit and delete cookies','Read visited sites and tabs','Clear explicitly confirmed site data','Read environment groups and order','Manage environment groups and order','Switch to running environments']
        for label in labels:
            state=control(label,Atspi.Role.CHECK_BOX).get_state_set()
            assert state.contains(Atspi.StateType.SENSITIVE) and not state.contains(Atspi.StateType.CHECKED),'New Linux API grants start off and remain selectable'
        action(labels[0],Atspi.Role.CHECK_BOX)
        runpy.run_path(str(HERE/'verify-linux.py'))['type_input'](desktop.pid,control('Token name',Atspi.Role.ENTRY),'Linux native workspace token')
        capture(desktop.pid,900,560,HERE.parent/'dist-win/workspace-api-linux-permissions.png')
        action('Create token',Atspi.Role.PUSH_BUTTON)
        def persisted():return next((token for token in agent.call('localApi.tokens.list') if token['name']=='Linux native workspace token'),None)
        token=IDENTITY['WAIT'](persisted,'Native Linux selected API grants persist in the actual vault',10)
        assert set(token['scopes'])=={'status:read','profiles:read','proxies:read','cookies:read'}
        print('WORKSPACE_API_LINUX_NATIVE: PASS (actual GTK/WebKit grouped permissions; eight new grants default off/selectable; normal field input and Token creation; independent actual SQLite/vault scope readback; no secret printed)',flush=True)


def run(args, *, embedded_index=None):
    before=HELPERS['desktop_config_digest']() if os.name=='nt' else None
    gecko=bool(getattr(args,'gecko_root',None) or getattr(args,'gecko_archive',None))
    # Gecko encodes partition keys into disk paths; keep this fixture prefix
    # short so Windows legacy path limits do not turn teardown into a failure.
    with HELPERS['fixture_home']('fury-') as directory, contextlib.ExitStack() as stack:
        home=Path(directory)
        index=home/"index.html"
        if embedded_index is not None:index.write_text(embedded_index,encoding="utf-8")
        server=stack.enter_context(HELPERS['serve'](http.server.ThreadingHTTPServer(('127.0.0.1',0),Origin)))
        server.http_hits={}
        other=stack.enter_context(HELPERS['serve'](http.server.ThreadingHTTPServer(('127.0.0.1',0),Origin)))
        other.http_hits={}
        port=server.server_address[1]
        front=stack.enter_context(HELPERS['serve'](HELPERS['proxy']('fixture','fixture-secret',{})))
        agent=HELPERS['Agent'](args.agent.resolve(),args.core.resolve(),home)
        link=None
        try:
            agent.start()
            agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='fixture',password='fixture-secret'))
            persona=next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            overrides={}
            if getattr(args,'gecko_root',None):
                root=args.gecko_root.resolve();manifest=json.loads((root/'manifest.json').read_text(encoding='utf-8'))
                assert manifest['version']=='camoufox-159.0-beta.43'
                binary=(root/manifest['executable']).resolve();assert binary.is_relative_to(root)
                assert IDENTITY['hashlib'].sha256(binary.read_bytes()).hexdigest()==manifest['executable_sha256']
                link=home/'core-versions'/manifest['version'];link.parent.mkdir()
                if os.name=='nt':subprocess.run(['cmd','/d','/c','mklink','/J',str(link),str(root)],check=True,capture_output=True,creationflags=subprocess.CREATE_NO_WINDOW)
                else:link.symlink_to(root,target_is_directory=True)
                overrides={'core_version':manifest['version']}
            elif getattr(args,'gecko_archive',None):
                agent.call('core.installVersion',dict(version='camoufox-159.0-beta.43',path=str(args.gecko_archive.resolve())))
                def installed():
                    state=agent.call('core.downloadStatus');assert state['stage']!='error',state.get('error')
                    return state['stage']=='complete'
                IDENTITY['WAIT'](installed,'Reuse verified local Gecko archive in isolated home',180)
                overrides={'core_version':'camoufox-159.0-beta.43'}
            starts=[]
            if gecko and not args.qualify_only:
                starts=[f'http://a.site.localhost:{port}/',f'http://b.other.localhost:{port}/embed',f'http://c.peer.localhost:{port}/',f'http://a.site.localhost:{other.server_address[1]}/'];Origin.embedded=starts[0]+'partition'
            profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='Site data fixture',notes='',tags=[],status='',persona_id=persona,fp_seed=7654321,proxy_id=None,allow_no_proxy=True,timezone='Etc/UTC',languages=['en-US','en'],start_urls=starts,overrides=overrides,last_opened_at=None))['id']
            extension=cache_extension(agent,profile) if getattr(args,'http_cache_qualify',False) else None
            if getattr(args,'http_cache_helper',False):
                agent.call('profile.cookies.manage',dict(id=profile,request_id=str(uuid.uuid4()),operation=dict(action='site_capabilities')),error=True,code='api.startRequired')
                assert profile not in agent.call('status')['running'],'Capability discovery must not open a closed environment'
            opened=agent.call('profile.launch',dict(id=profile,cdp=True,headless=True))
            if gecko:
                if args.qualify_only:qualify_gecko(opened,port,home/'profiles'/profile)
                else:
                    data_input,preview=managed_gecko(agent,profile,opened,port,other.server_address[1])
                    agent.call('profile.stop',dict(id=profile))
                    opened=agent.call('profile.launch',dict(id=profile,cdp=True,headless=True))
                    agent.call('profile.cookies.manage',dict(id=profile,request_id=str(uuid.uuid4()),operation=dict(action='site_apply',input=data_input,token=preview['token'],ack=True)),error=True,code='sc.changed')
                    reopened=gecko_evaluate(opened,starts[0],'({keys:Object.keys(localStorage),oldFixture:localStorage.getItem("fixture")==="GECKO_NAVIGATION_SECRET",partitioned:localStorage.getItem("partitioned")!==null})')
                    assert reopened['keys']==[],f'LocalStorage stays cleared after restart: {reopened}'
                    assert gecko_evaluate(opened,starts[0],f'({READ_OFFLINE})()')==dict(db=None,cache='GECKO_NAVIGATION_SECRET')
                    for n,url in enumerate(starts[1:],1):
                        assert gecko_evaluate(opened,url,'localStorage.getItem("fixture")')==f'GECKO_SECRET_{n}'
                        assert gecko_evaluate(opened,url,f'({READ_OFFLINE})()')==dict(db=f'GECKO_SECRET_{n}',cache=f'GECKO_SECRET_{n}')
                    assert gecko_evaluate(opened,starts[0]+'partition',f'({READ_OFFLINE})()',True)==dict(db='GECKO_PARTITION_SECRET',cache='GECKO_PARTITION_SECRET')
                    print('GECKO_STORAGE_REOPEN: PASS (normal managed stop/relaunch; old signed plan rejected; target deletion persists; B/C/other-port and third-party database/cache values retained across browser restart)',flush=True)
            elif getattr(args,'http_cache_qualify',False):qualify_http_cache(opened,port,server,other,extension)
            elif getattr(args,'http_cache_helper',False):qualify_http_cache(opened,port,server,other,None,agent,profile,getattr(args,'expect_http_cache',False),home)
            elif args.qualify_only:qualify(opened,port)
            else:managed(agent,profile,opened,port,other.server_address[1])
            if getattr(args,'workspace_api',False):managed_api(agent,home,profile,opened,port,gecko)
            if args.desktop:
                with contextlib.ExitStack() as native_stack:
                    client=None
                    if gecko:target=f'http://a.site.localhost:{port}/';peer=f'http://b.other.localhost:{port}/embed'
                    else:
                        client=native_stack.enter_context(contextlib.closing(WS(opened['ws_endpoint'])))
                        target,original_session=page(client,f'http://a.site.localhost:{port}/');peer,original_peer_session=page(client,f'http://b.other.localhost:{port}/')
                        if getattr(args,'http_cache_helper',False):
                            for attached in (original_session,original_peer_session):client.call('Network.setCacheDisabled',dict(cacheDisabled=False),attached)
                    previous={k:os.environ.get(k) for k in ['FURY_SITE_DATA_WS','FURY_SITE_DATA_ORIGIN','FURY_SITE_DATA_PEER','FURY_SITE_DATA_ENGINE','FURY_SITE_HTTP_EXPECTED','FURY_SITE_HTTP_FIXTURE','FURY_WORKSPACE_INDEX']}
                    os.environ.update(FURY_SITE_DATA_WS=opened['ws_endpoint'],FURY_SITE_DATA_ORIGIN=f'http://a.site.localhost:{port}',FURY_SITE_DATA_PEER=f'http://b.other.localhost:{port}',FURY_SITE_DATA_ENGINE='gecko' if gecko else 'chromium',FURY_SITE_HTTP_EXPECTED='1' if getattr(args,'expect_http_cache',False) else '0',FURY_SITE_HTTP_FIXTURE='1' if getattr(args,'http_cache_helper',False) else '0')
                    try:
                        if embedded_index is not None:os.environ["FURY_WORKSPACE_INDEX"]=str(index)
                        if os.name=='nt':IDENTITY['native'](args,agent,home,profile,'verify-site-data-panel.mjs',[(900,560)] if args.compact_only else None)
                        else:
                            native_linux(args,agent,home,profile,client,target,peer,native_stack)
                    finally:
                        for k,value in previous.items():
                            if value is None:os.environ.pop(k,None)
                            else:os.environ[k]=value
                        if client:client.call('Target.closeTarget',dict(targetId=target));client.call('Target.closeTarget',dict(targetId=peer))
            agent.call('profile.stop',dict(id=profile))
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for id in agent.call('status')['running']:agent.call('profile.stop',dict(id=id))
            agent.stop()
            if getattr(args,'workspace_api',False) and (home/'fury.db').exists():
                with contextlib.closing(sqlite3.connect(home/'fury.db')) as database:
                    rows=database.execute('SELECT request_key,response_body FROM api_idempotency').fetchall()
                    persisted=json.dumps(rows)
                    assert not any(key=='cache-preview-current' for key,_ in rows),'Compatibility preview keys never enter durable replay storage'
                    assert not any(secret in persisted for secret in ['HTTP_API_COOKIE_SECRET','HTTP_API_IMPORT_SECRET','HTTP_API_EDIT_SECRET','HTTP_API_PRIVATE_URL','read-only-export-no-durable-body','read-only-sites-no-durable-body'])
                    assert database.execute('PRAGMA integrity_check').fetchone()[0]=='ok'
                print('WORKSPACE_API_PRIVACY: PASS (actual persisted replay table excludes Cookie values, import source and full browsing URLs; read-only results were never saved; SQLite integrity ok)',flush=True)
            if link is not None:
                assert link.resolve()==args.gecko_root.resolve()
                if os.name=='nt':os.rmdir(link)
                else:link.unlink()
            if (home/'runtime.log').exists():(HERE.parent/'dist-win/site-data-agent.log').write_bytes((home/'runtime.log').read_bytes())
    if before is not None:assert HELPERS['desktop_config_digest']()==before
    print('SITE_DATA_CLEANUP: PASS (owned browsers/Agent/origins/profile scratch reclaimed; user data/settings retained)',flush=True)

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--agent',type=Path,required=True);p.add_argument('--core',type=Path,required=True);p.add_argument('--gecko-root',type=Path);p.add_argument('--gecko-archive',type=Path);p.add_argument('--qualify-only',action='store_true');p.add_argument('--http-cache-qualify',action='store_true');p.add_argument('--http-cache-helper',action='store_true');p.add_argument('--expect-http-cache',action='store_true');p.add_argument('--workspace-api',action='store_true');p.add_argument('--desktop',type=Path);p.add_argument('--compact-only',action='store_true')
    p.add_argument('--build-ui',action='store_true',help='Embed a fresh Windows UI before native site-data verification')
    args=p.parse_args()
    if args.build_ui and (os.name!='nt' or not args.desktop or args.desktop.name!='fury-desktop.exe'):
        p.error('--build-ui requires Windows --desktop .../fury-desktop.exe; use verify-focus.py --site-data --build-ui on Linux')
    embedded_index=None
    if args.build_ui:
        embedded_index=runpy.run_path(str(HERE/'verify-group-tree.py'))['build_embedded_ui'](args.desktop,False)
    run(args,embedded_index=embedded_index)
