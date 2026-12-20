#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Native local-API acceptance using an isolated home; never uses real proxies.

python tools/verify-local-api.py --agent target/release/fury-agent.exe \
    --desktop target/release/fury-desktop.exe
"""
import argparse
import contextlib
import concurrent.futures
import http.client
import hashlib
import json
import os
import re
from pathlib import Path
import runpy
import shutil
import socket
import sqlite3
import subprocess
import sys
import time
import urllib.request
import uuid

helpers = runpy.run_path(str(Path(__file__).with_name("verify-front-proxy.py")))


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def api(port, token, method, path, body=None, **headers):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    try:
        payload = None if body is None else body if isinstance(body,bytes) else json.dumps(body)
        connection.request(method, path if path.startswith("/api/") or path == "/status" else "/v1" + path, body=payload, headers={
            "Authorization": "Bearer " + token, "Content-Type": "application/json", **headers,
        })
        response = connection.getresponse()
        result = json.loads(response.read())
        return response.status, dict((key.lower(), value) for key, value in response.getheaders()), result
    finally:
        connection.close()


def credential_ownership(agent):
    """The native login writer/deleter must bind both saved identifiers."""
    persona = agent.call('personas.list')[0]['id']
    profiles = [agent.call('profiles.upsert', dict(id='', project_id=None,
        name='Owned login ' + name, notes='', tags=[], status='', persona_id=persona,
        fp_seed=1, proxy_id=None, allow_no_proxy=True, timezone='Etc/UTC',
        languages=['en-US'], start_urls=[], overrides={}, last_opened_at=None))['id']
        for name in ('source', 'peer')]
    source, peer = profiles
    credential = dict(id='', profile_id=source, label='Owned original', site='https://fixture.invalid',
        username='owned-user', password='OWNED_SYNTHETIC_PASSWORD', totp='JBSWY3DPEHPK3PXP', notes='retained')
    credential['id'] = agent.call('credentials.upsert', credential)['id']
    key = credential['id']
    def raw():
        with contextlib.closing(sqlite3.connect(agent.home / 'fury.db')) as database:
            return database.execute('SELECT * FROM credentials WHERE id=?', (key,)).fetchone()
    before = raw()
    rejected = agent.call('credentials.upsert', {**credential, 'profile_id':peer,
        'label':'Wrong target', 'password':'OWNED_CHANGED_FIXTURE'}, error=True)
    assert rejected == 'api.credentialConflict' and raw() == before, 'Wrong-profile save changes no field or ciphertext'
    for target in (peer, 'missing', '', ' '):
        agent.call('credentials.delete', dict(profile_id=target, id=key), error=True)
        assert raw() == before, 'Wrong-profile deletion must not change any stored field'
    agent.call('credentials.delete', dict(id=key), error=True)
    assert raw() == before, 'The retired unscoped delete request cannot remove a login'
    for target in (peer, 'missing'):
        assert agent.call('credentials.get', dict(profile_id=target, id=key)) is None
    agent.call('credentials.upsert', {**credential, 'label':'Owned current'})
    saved = agent.call('credentials.get', dict(profile_id=source, id=key))
    assert saved['label'] == 'Owned current' and saved['password'] == credential['password']
    assert saved['totp'].startswith('otpauth://') and saved['notes'] == credential['notes']
    peer_credential = agent.call('credentials.upsert', {**credential, 'id':'', 'profile_id':peer})['id']
    peer_before = agent.call('credentials.get', dict(profile_id=peer, id=peer_credential))
    agent.call('credentials.delete', dict(profile_id=source, id=key))
    assert raw() is None
    agent.call('credentials.delete', dict(profile_id=source, id=key), error=True)
    assert agent.call('credentials.get', dict(profile_id=peer, id=peer_credential)) == peer_before
    print('CREDENTIAL_PROFILE_BINDING: PASS (actual Agent/SQLite; cross-profile update/delete and missing scope rejected; every field/ciphertext retained; same-owner edit/delete, missing repeat and peer retention)', flush=True)


def backend(agent, port):
    agent.call("localApi.settings.save", {"enabled": True, "port": port})
    token = agent.call("localApi.tokens.create", {
        "name": "Backend verifier", "scopes": ["proxies:read", "proxies:write", "proxies:credentials:read"],
    })["token"]
    deadline = time.monotonic() + 5
    while True:
        try:
            if api(port, token, "GET", "/proxies")[0] == 200:
                break
        except OSError:
            pass
        assert time.monotonic() < deadline, "Loopback listener readiness"
        time.sleep(.1)
    proxy = {"name": "API fixture", "kind": "http", "host": "proxy.example", "port": 8080,
             "username": "fixture-user", "password": "fixture-password"}
    code, _, created = api(port, token, "POST", "/proxies", proxy, **{"Idempotency-Key": "create-one"})
    assert code == 201
    pid = created["data"]["id"]
    assert api(port, token, "POST", "/proxies", proxy, **{"Idempotency-Key": "create-one"})[2] == created
    assert api(port, token, "POST", "/proxies", {**proxy, "name": "conflict"}, **{"Idempotency-Key": "create-one"})[0] == 409
    code, headers, _ = api(port, token, "GET", "/proxies/" + pid)
    assert code == 200 and "etag" in headers
    etag = headers["etag"]
    assert api(port, token, "PATCH", "/proxies/" + pid, {"name": "new"})[0] == 428
    code, headers, _ = api(port, token, "PATCH", "/proxies/" + pid,
                           {"password": "replacement-fixture-password"}, **{"If-Match": etag})
    assert code == 200 and headers["etag"] != etag, "Credential-only changes invalidate old snapshots"
    assert api(port, token, "PATCH", "/proxies/" + pid, {"name": "stale"}, **{"If-Match": etag})[0] == 409
    old_epoch = headers["etag"]
    agent.stop()
    agent.start()
    deadline = time.monotonic() + 5
    while True:
        try:
            response = api(port, token, "GET", "/proxies/" + pid)
            if response[0] == 200:
                break
        except OSError:
            pass
        assert time.monotonic() < deadline, "Restart listener readiness"
        time.sleep(.1)
    assert response[1]["etag"] != old_epoch, "Restart changes validator epoch"
    assert api(port, token, "PATCH", "/proxies/" + pid, {"name": "stale epoch"}, **{"If-Match": old_epoch})[0] == 409
    assert api(port, token, "POST", "/proxies", proxy, **{"Idempotency-Key": "create-one"})[2] == created, "Idempotency survives restart"
    current = response[1]["etag"]
    assert api(port, token, "DELETE", "/proxies/" + pid, **{"If-Match": current})[0] == 200
    assert api(port, token, "GET", "/proxies/" + pid)[0] == 404
    agent.call("localApi.settings.save", {"enabled": False, "port": port})
    print("LOCAL_API_BACKEND: PASS (CRUD, redaction, 428/409, credential-only conflicts, restart epoch, durable replay, delete)")


def compatibility_backend(agent, port, args, exit_config):
    agent.call('localApi.settings.save',dict(compatibility_enabled=True,compatibility_port=port))
    deadline=time.monotonic()+8
    while agent.call('localApi.settings.get')['compatibility_listener']['state']!='listening':
        assert time.monotonic()<deadline,'Actual compatibility listener readiness'
        time.sleep(.05)
    scopes=['status:read','profiles:read','profiles:write','credentials:write','proxies:write','profiles:start','profiles:stop','profiles:automation','profile-groups:read','profile-groups:write']
    credential=agent.call('localApi.tokens.create',dict(name='Compatibility verifier',scopes=scopes))
    token=credential['token']
    assert credential['last_used_at'] is None,'New token has no invented HTTP use'
    call=lambda method,path,body=None,**headers:api(port,token,method,path,body,**headers)
    native_port=free_port()
    agent.call('localApi.settings.save',dict(enabled=True,port=native_port))
    deadline=time.monotonic()+8
    while agent.call('localApi.settings.get')['listener']['state']!='listening':
        assert time.monotonic()<deadline,'Native version endpoint readiness'
        time.sleep(.05)
    version=lambda id:api(native_port,token,'GET','/profiles/'+id)[1]['etag']
    created_requests=[]
    for path in ['/status','/api/v1/status']:
        assert call('GET',path)[2]['code']==0
    assert call('GET','/identity')[0]==404,'Native routes are not exposed on the compatibility port'
    assert call('GET','/api/v1/status',Origin='https://fixture.invalid')[0]==403
    assert call('GET','/api/v1/status',Host='fixture.invalid')[0]==403
    assert api(port,'0'*64,'GET','/status')[0]==401
    initial=call('GET','/api/v1/group/list')[2]['data']
    payload=dict(group_name='API research',expected_revision=initial['revision'])
    created=call('POST','/api/v1/group/create',payload,**{'Idempotency-Key':'compat-create'})
    assert created[0]==200 and created[2]['code']==0
    group=created[2]['data']['group_id']
    assert call('POST','/api/v1/group/create',payload,**{'Idempotency-Key':'compat-create'})[2]==created[2]
    assert call('POST','/api/v1/group/create',{**payload,'group_name':'conflict'},**{'Idempotency-Key':'compat-create'})[0]==409
    assert agent.call('profileGroups.list')['groups'][0]['id']==group,'Actual group domain readback'
    engines=[('CHROMIUM',{})]
    binding=None
    if args.gecko_root:
        binding=helpers['fixture_core'](agent.home,args.gecko_root)
        manifest=binding.__enter__()
        engines.append(('FIREFOX',dict(core_version=manifest['version'])))
    if getattr(args,'gecko_archive',None):
        assert args.gecko_archive.is_file(),'Provide the existing verified Gecko archive'
        agent.call('core.installVersion',dict(version='camoufox-159.0-beta.43',path=str(args.gecko_archive.resolve())))
        deadline=time.monotonic()+180
        while True:
            status=agent.call('core.downloadStatus')
            assert not status.get('error'),status.get('error')
            if status['stage']=='complete':break
            assert time.monotonic()<deadline,'Verified local Gecko archive installed in task home'
            time.sleep(.1)
        engines.append(('FIREFOX',dict(core_version='camoufox-159.0-beta.43')))
    try:
        for engine,overrides in engines:
            create_input=dict(name='Compatibility '+engine,engine=engine.lower(),group_id=group,domain_name='account.example',
                username='ACCOUNT_USER_FIXTURE',password='ACCOUNT_SECRET_FIXTURE',email='mail@example.invalid',
                email_password='EMAIL_SECRET_FIXTURE',fakey='JBSWY3DPEHPK3PXP',user_proxy_config=exit_config)
            create_key={'Idempotency-Key':'real-create-'+engine}
            first_create=call('POST','/api/v1/user/create',create_input,**create_key)
            assert first_create[0]==200,'Real compatibility creation must publish the native profile and account bundle'
            id=first_create[2]['data']['id']
            created_requests.append((create_input,create_key,first_create[2]))
            spec=agent.call('profiles.get',dict(id=id))
            assert spec['fp_seed']!=0 and not spec['allow_no_proxy'] and spec['proxy']['host']=='exit.invalid'
            assert not spec['persona_id'].startswith('android-'),'Automatic desktop creation never silently selects a mobile persona'
            assert spec['overrides'].get('core_version')==overrides.get('core_version')
            assert call('POST','/api/v1/user/create',create_input,**create_key)[2]==first_create[2]
            accounts=agent.call('credentials.list',dict(profile_id=id))
            assert len(accounts)==2 and any(c['label']=='Account' and c['password']=='ACCOUNT_SECRET_FIXTURE' for c in accounts)
            with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as db:
                assert all(v.startswith('fury:v1:') for row in db.execute('SELECT password,totp FROM credentials WHERE profile_id=?',(id,)) for v in row if v)
            rows=call('GET',f'/api/v1/user/list?group_id={group}&page_size=1')[2]['data']
            assert rows['list'][0]['group_id']==group and rows['list'][0]['created_time']>0
            assert not any(row['user_id']==id for row in call('GET','/api/v1/user/list?group_id=0')[2]['data']['list'])
            for invalid in [dict(user_ids=[]),dict(user_ids=[id,id]),dict(user_ids=[id],force=True),dict(user_ids=[id],server={'url':'ignored.invalid'})]:
                assert call('POST','/api/v1/user/delete',invalid,**{'Idempotency-Key':'invalid-'+engine})[0]==400
                assert agent.call('profiles.get',dict(id=id)) is not None
            duplicate=b'{"user_ids":["'+id.encode()+b'"],"user_\\u0069ds":["'+id.encode()+b'"]}'
            duplicate_status=call('POST','/api/v1/user/delete',duplicate,**{'Idempotency-Key':'duplicate-json-'+engine})[0]
            assert duplicate_status==400,f'Escaped duplicate JSON keys must not silently choose the last target list (HTTP {duplicate_status})'
            assert agent.call('profiles.get',dict(id=id)) is not None
            active=f'/api/v1/browser/active?user_id={id}'
            security_original=agent.call('profiles.get',dict(id=id))
            security_dir=agent.home/'profiles'/id
            unsafe_startups=['--remote-debugging-port=9222','-profile','/prefetch:1','\\\\fixture\\share','http://check.invalid/\n--no-proxy-server']
            for invalid_start in unsafe_startups:
                invalid_profile={**security_original,'start_urls':['http://check.invalid/keep',invalid_start]}
                agent.call('profiles.upsert',invalid_profile,error=True,code='pd.startUrlsInvalid')
                agent.call('profiles.createMany',dict(template={**invalid_profile,'id':''},count=2),error=True,code='pd.startUrlsInvalid')
                rejected=api(native_port,token,'PATCH','/profiles/'+id,dict(start_urls=[invalid_start]),**{'If-Match':version(id),'Idempotency-Key':'unsafe-startup-'+engine+str(unsafe_startups.index(invalid_start))})
                assert rejected[0]==400 and rejected[2]['code']=='pd.startUrlsInvalid', 'HTTP save uses the same explicit startup boundary'
                assert agent.call('profiles.get',dict(id=id))==security_original,'Failed saves preserve every original field'
            with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as security_db:
                security_db.execute('UPDATE profiles SET start_urls=? WHERE id=?',(json.dumps(['--remote-debugging-port=9222']),id));security_db.commit()
            try:
                agent.call('profile.launch',dict(id=id,cdp=False,headless=True),error=True,code='pd.startUrlsInvalid')
                agent.call('profiles.clone',dict(id=id,count=2),error=True,code='pd.startUrlsInvalid')
                assert id not in agent.call('status')['running'] and not security_dir.exists(),'Legacy/imported invalid URLs fail before any browser data directory or process'
            finally:
                with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as security_db:
                    security_db.execute('UPDATE profiles SET start_urls=? WHERE id=?',(json.dumps(security_original['start_urls']),id));security_db.commit()
            print('STARTUP_BOUNDARY_'+engine+': PASS (ordinary and HTTP saves reject browser options/control characters without changing data; legacy SQLite launch rejects before browser creation; normal launch remains in original matrix)',flush=True)
            start=f'/api/v1/browser/start?user_id={id}'
            stop=f'/api/v1/browser/stop?user_id={id}'
            cookie_path=f'/api/v1/browser/cookies?user_id={id}'
            export_grant=agent.call('localApi.tokens.create',dict(name='Exact Cookie read '+engine,scopes=['cookies:export']))
            export_token=export_grant['token']
            cookie_read=lambda suffix='':api(port,export_token,'GET',cookie_path+suffix,**{'Idempotency-Key':'read-is-not-a-durable-cookie-receipt-'+engine})
            assert cookie_read()[0]==409,'Cookie read never starts a closed environment'
            assert id not in agent.call('status')['running']
            assert call('GET',cookie_path)[0]==403,'Profile/API authority is not Cookie export authority'
            for invalid in ['&urls=', '&urls=file%3A%2F%2F%2Ftmp%2Fcookie', '&urls=https%3A%2F%2Fuser%3Asecret%40example.test', '&start_if_closed=true', '&urls=https%3A%2F%2Fexample.test%0A']:
                assert cookie_read(invalid)[0]==400,'Malformed URL input fails before browser access'
            assert call('GET',active)[2]['data']['status']=='Inactive'
            assert call('GET',start)[0]==400,'GET start requires an explicit idempotency key'
            assert call('GET',start+'&launch_args=[]',**{'Idempotency-Key':'bad-args-'+engine})[0]==400
            if not args.core:continue
            first=call('GET',start,**{'Idempotency-Key':'start-'+engine})
            assert first[0]==200 and first[2]['code']==0,'Actual compatibility browser launch'
            running=first[2]['data']
            before_edit=agent.call('profiles.get',dict(id=id))
            edit_input=dict(user_id=id,name='Edited compatibility '+engine,username='Changed account user')
            edit_headers={'Idempotency-Key':'actual-update-'+engine,'If-Match':version(id)}
            assert call('POST','/api/v1/user/update',edit_input,**{'Idempotency-Key':'missing-version-'+engine})[0]==428
            edited=call('POST','/api/v1/user/update',edit_input,**edit_headers)
            assert edited[0]==200 and edited[2]['code']==0
            after_edit=agent.call('profiles.get',dict(id=id))
            assert after_edit['name']==edit_input['name'] and after_edit['fp_seed']==before_edit['fp_seed']
            assert after_edit['overrides']==before_edit['overrides'] and after_edit['persona_id']==before_edit['persona_id']
            assert call('GET',active)[2]['data']['run_id']==running['run_id']
            accounts=agent.call('credentials.list',dict(profile_id=id))
            assert any(c['username']=='Changed account user' and c['password']=='ACCOUNT_SECRET_FIXTURE' and c['totp'].startswith('otpauth://') for c in accounts)
            assert call('POST','/api/v1/user/update',dict(user_id=id,name='Stale rename'),**{'Idempotency-Key':'stale-update-'+engine,'If-Match':edit_headers['If-Match']})[0]==409
            blocked_proxy=dict(user_id=id,name='Must not be saved',password='MUST_NOT_COMMIT',user_proxy_config=dict(proxy_host='not-contacted.example',proxy_port=8888))
            with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as db:
                proxy_count=db.execute('SELECT count(*) FROM proxies').fetchone()[0]
            assert call('POST','/api/v1/user/update',blocked_proxy,**{'Idempotency-Key':'running-proxy-'+engine,'If-Match':version(id)})[0]==409
            assert agent.call('profiles.get',dict(id=id))==after_edit
            with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as db:
                assert db.execute('SELECT count(*) FROM proxies').fetchone()[0]==proxy_count
            later={**after_edit,'name':'Later native edit '+engine}
            agent.call('profiles.upsert',later)
            assert call('POST','/api/v1/user/update',edit_input,**edit_headers)[2]==edited[2]
            assert agent.call('profiles.get',dict(id=id))['name']==later['name'],'Old update receipt never overwrites a later native edit'
            print('COMPATIBILITY_WRITE_'+engine+': PASS (actual HTTP creation and authenticated inline proxy through existing front hop; native account/email and encrypted columns; original core/fingerprint; real running rename; omitted secrets retained; 428/stale version; proxy change refused without orphan; old receipt preserves later native edit)',flush=True)
            assert call('GET',start,**{'Idempotency-Key':'start-'+engine})[2]==first[2],'Same request replays the same running browser'
            assert call('GET',start,**{'Idempotency-Key':'second-start-'+engine})[2]['data']['run_id']==running['run_id']
            assert call('GET',active)[2]['data']['pid']==running['pid']
            reader=agent.call('localApi.tokens.create',dict(name='Metadata only',scopes=['profiles:read']))['token']
            assert 'ws' not in api(port,reader,'GET',active)[2]['data'],'Reader does not gain browser control'
            no_debug=agent.call('localApi.tokens.create',dict(name='No browser control',scopes=['profiles:start']))['token']
            for _ in range(2):assert 'ws' not in api(port,no_debug,'GET',start+'&cdp=0',**{'Idempotency-Key':'no-control-'+engine})[2]['data'],'cdp=0 and its replay never leak an existing control endpoint'
            if engine=='CHROMIUM':assert running['ws']['puppeteer'].startswith('ws://') and 'playwright' not in running['ws']
            else:assert running['engine']=='firefox' and running['automation_protocol']=='webdriver-bidi' and running['ws']=={} and running['bidi_endpoint'].startswith('ws://')
            wire_class=runpy.run_path(str(Path(__file__).with_name('verify-identity.py')))['WS']
            wire=wire_class(running['ws']['puppeteer'] if engine=='CHROMIUM' else running['bidi_endpoint'])
            try:
                if engine=='CHROMIUM':assert wire.call('Browser.getVersion').get('product')
                else:
                    wire.call('session.new',dict(capabilities={}))
                    assert wire.call('browsingContext.getTree',{})['contexts']
            finally:
                try:
                    if engine=='FIREFOX':wire.call('session.end',{})
                finally:wire.close()
            def fixture_cookie(name,domain,path='/',secure=True):return dict(name='compat_url_'+name,value='COMPAT_COOKIE_BODY_SECRET_'+name,domain=domain,path=path,httpOnly=True,secure=secure,sameSite='Lax')
            fixture_cookies=[fixture_cookie('default_x','.x.com'),fixture_cookie('default_twitter','twitter.com'),fixture_cookie('root','.example.test',secure=False),fixture_cookie('host','shop.example.test','/cart',False),fixture_cookie('secure','shop.example.test','/cart'),fixture_cookie('path_peer','shop.example.test','/cartoon'),fixture_cookie('host_peer','peer.example.test')]
            if engine=='CHROMIUM':fixture_cookies.append({**fixture_cookie('partition','shop.example.test','/cart'),'partitionKey':dict(topLevelSite='https://other.test',hasCrossSiteAncestor=True)})
            imported=agent.call('profile.cookies.import',dict(id=id,cookies=fixture_cookies))
            assert imported['imported']==len(fixture_cookies),imported
            if engine=='FIREFOX':
                # The current native bridge knows the full Gecko partition.
                # Keep a same-name/domain/path FPI peer to detect flattening.
                fpi={**fixture_cookie('host','shop.example.test','/cart',False),
                    'value':'COMPAT_COOKIE_BODY_SECRET_FPI',
                    'partition':dict(type='gecko',storeId='firefox-default',firstPartyDomain='first.invalid')}
                agent.call('profile.cookies.manage',dict(id=id,request_id=str(uuid.uuid4()),
                    operation=dict(action='create',cookie=fpi,reveal=False)))
                qualified=agent.call('profile.cookies.manage',dict(id=id,request_id=str(uuid.uuid4()),
                    operation=dict(action='list',reveal=False,limit=100)))
                assert qualified['complete'] and qualified['engine']=='gecko','Native Firefox provenance must be complete before a successful URL export'
            metadata_token=agent.call('localApi.tokens.create',dict(name='Metadata not values '+engine,scopes=['cookies:read']))['token']
            assert api(port,metadata_token,'GET',cookie_path)[0]==403
            before_cookie_profile=agent.call('profiles.get',dict(id=id))
            default=cookie_read()
            assert default[0]==200,f'Qualified {engine} URL read returned status={default[0]}, code={default[2].get("error_code")}'
            assert len(default[2]['data']['cookies'])==2 and {c['name'] for c in default[2]['data']['cookies']}=={'compat_url_default_x','compat_url_default_twitter'},'Default URL scope does not export the whole jar'
            selected=cookie_read('&'+urllib.parse.urlencode(dict(urls='https://shop.example.test/cart/item,https://shop.example.test/cart/item')))
            expected_names={'compat_url_root','compat_url_host','compat_url_secure'}
            if engine=='CHROMIUM':expected_names.add('compat_url_partition')
            assert selected[0]==200 and len(selected[2]['data']['cookies'])==4 and {c['name'] for c in selected[2]['data']['cookies']}==expected_names,'Host/path/secure scope; duplicate URL inputs do not duplicate rows or flatten partitions'
            if engine=='CHROMIUM':
                assert next(c for c in selected[2]['data']['cookies'] if c['name']=='compat_url_partition')['partitionKey']==dict(topLevelSite='https://other.test',hasCrossSiteAncestor=True),'CHIPS provenance is preserved, not flattened'
            else:
                peers=[c for c in selected[2]['data']['cookies'] if c['name']=='compat_url_host']
                assert len(peers)==2 and {c['partition']['firstPartyDomain'] for c in peers}=={'','first.invalid'},'Same-key default and FPI records remain distinct'
                assert all(c['partition']['type']=='gecko' and c['partition']['storeId']=='firefox-default' for c in peers)
                assert {c['value'] for c in peers}=={fixture_cookie('host','shop.example.test')['value'],fpi['value']},'Both independent partition values survive the URL export'
            insecure=cookie_read('&'+urllib.parse.urlencode(dict(urls='http://shop.example.test/cart')))
            assert insecure[0]==200 and len(insecure[2]['data']['cookies'])==(2 if engine=='CHROMIUM' else 3) and {c['name'] for c in insecure[2]['data']['cookies']}=={'compat_url_root','compat_url_host'}
            long_url=cookie_read('&'+urllib.parse.urlencode(dict(urls='https://shop.example.test/'+('a'*1700))))
            assert long_url[0]==200 and {c['name'] for c in long_url[2]['data']['cookies']}=={'compat_url_root'},'The documented per-URL limit works through the actual HTTP parser'
            prefix=cookie_read('&'+urllib.parse.urlencode(dict(urls='https://shop.example.test/cartoonish')))
            assert prefix[0]==200 and {c['name'] for c in prefix[2]['data']['cookies']}=={'compat_url_root'},'Cookie paths use a segment boundary, not a raw string prefix'
            changed={**fixture_cookies[0],'value':'COMPAT_COOKIE_BODY_SECRET_CHANGED'}
            agent.call('profile.cookies.import',dict(id=id,cookies=[changed]))
            assert next(c for c in cookie_read()[2]['data']['cookies'] if c['name']==changed['name'])['value']==changed['value'],'A GET with the same idempotency header reads current browser data, never persisted secrets'
            assert agent.call('profiles.get',dict(id=id))==before_cookie_profile
            assert call('GET',active)[2]['data']['run_id']==running['run_id'],'Read leaves the original browser running'
            agent.call('localApi.tokens.revoke',dict(id=export_grant['id']))
            assert cookie_read()[0]==401,'Cookie export grant revocation is enforced'
            print('COMPATIBILITY_COOKIES_'+engine+': PASS (actual scoped HTTP; running-only lifecycle; exact default/host/path/Secure URL selection; native CHIPS or same-key FPI provenance and values retained; no profile changes or durable plaintext replay; revoked grant rejected)',flush=True)

            peer=agent.call('profiles.upsert',{**spec,'id':'','name':'Trash peer '+engine,'fp_seed':3242})['id']
            peer_saved=agent.call('profiles.get',dict(id=peer))
            peer_dir=agent.home/'profiles'/peer
            peer_dir.mkdir(parents=True,exist_ok=True)
            marker=peer_dir/'retained-fixture.txt';marker.write_text('BROWSER_DATA_RETAINED',encoding='utf-8')
            delete_input=dict(user_ids=[id,peer,'missing-'+engine])
            delete_headers={'Idempotency-Key':'mixed-delete-'+engine}
            assert api(port,reader,'POST','/api/v1/user/delete',delete_input,**delete_headers)[0]==403,'Read-only token has no deletion authority'
            mixed=call('POST','/api/v1/user/delete',delete_input,**delete_headers)
            assert mixed[0]==200 and mixed[2]['data']['state']=='partial'
            data=mixed[2]['data']
            assert data['deleted']==1 and data['locked']==[id] and data['failed']==['missing-'+engine]
            assert [r['status'] for r in data['results']]==[409,200,404]
            assert call('GET',active)[2]['data']['run_id']==running['run_id'],'Running browser kept on its exact original run'
            assert marker.read_text(encoding='utf-8')=='BROWSER_DATA_RETAINED'
            with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as db:
                assert db.execute('SELECT deleted_at FROM profiles WHERE id=?',(peer,)).fetchone()[0] is not None
                assert db.execute('SELECT deleted_at FROM profiles WHERE id=?',(id,)).fetchone()[0] is None
            assert any(row['id']==peer for row in agent.call('profiles.trash'))
            agent.call('profiles.restore',dict(id=peer))
            assert agent.call('profiles.get',dict(id=peer))==peer_saved
            assert call('POST','/api/v1/user/delete',delete_input,**delete_headers)[2]==mixed[2]
            assert agent.call('profiles.get',dict(id=peer))==peer_saved,'Old receipt never deletes the restored peer'
            assert call('POST','/api/v1/user/delete',dict(user_ids=[id]),**delete_headers)[0]==409,'Changed deletion payload cannot reuse its old key'
            print('COMPATIBILITY_DELETE_'+engine+': PASS (actual running process retained; mixed 409/200/404; independent committed SQLite; original browser-data file retained; native Trash/restore; restored-profile replay protection)',flush=True)
            # A distinct key may read an already-running browser but never creates another process.
            with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
                results=list(pool.map(lambda n:call('GET',start,**{'Idempotency-Key':f'parallel-{engine}-{n}'}),range(3)))
            assert all(r[0] in [200,409] for r in results)
            assert len(agent.call('status')['running'])==1
            assert call('GET',stop,**{'Idempotency-Key':'stop-'+engine})[0]==200
            assert call('GET',active)[2]['data']['status']=='Inactive'
            assert call('GET',start,**{'Idempotency-Key':'start-'+engine})[0]==409,'Old successful start receipt never launches a fresh run'
            before_proxy=agent.call('profiles.get',dict(id=id))
            replace_headers={'Idempotency-Key':'stopped-proxy-edit-'+engine,'If-Match':version(id)}
            replaced=call('POST','/api/v1/user/update',dict(user_id=id,user_proxy_config=exit_config,emailPassword='UPDATED_EMAIL_SECRET_FIXTURE'),**replace_headers)
            assert replaced[0]==200
            after_proxy=agent.call('profiles.get',dict(id=id))
            assert after_proxy['proxy']['id']!=before_proxy['proxy']['id'] and after_proxy['proxy']['host']=='exit.invalid'
            assert after_proxy['fp_seed']==before_proxy['fp_seed'] and after_proxy['overrides']==before_proxy['overrides'] and after_proxy['name']==before_proxy['name']
            assert agent.call('proxies.get',dict(id=before_proxy['proxy']['id'])) is not None,'Replacing this binding does not delete a saved proxy owned by other callers'
            assert any(c['label']=='Email' and c['password']=='UPDATED_EMAIL_SECRET_FIXTURE' and c['username']=='mail@example.invalid' for c in agent.call('credentials.list',dict(profile_id=id)))
            launched=call('GET',start+'&cdp=0',**{'Idempotency-Key':'new-proxy-start-'+engine})
            assert launched[0]==200 and call('GET',active)[2]['data']['status']=='Active','The actual browser can launch through its newly saved proxy binding'
            assert call('GET',stop,**{'Idempotency-Key':'new-proxy-stop-'+engine})[0]==200
            direct=call('POST','/api/v1/user/update',dict(user_id=id,user_proxy_config=dict(proxy_soft='no_proxy')),**{'Idempotency-Key':'explicit-direct-'+engine,'If-Match':version(id)})
            assert direct[0]==200
            direct_profile=agent.call('profiles.get',dict(id=id))
            assert direct_profile['proxy'] is None and direct_profile.get('proxy_pool_id') is None and direct_profile['allow_no_proxy']
            assert direct_profile['fp_seed']==before_proxy['fp_seed']
            print('COMPATIBILITY_PROXY_EDIT_'+engine+': PASS (stopped native binding replacement; old saved proxy retained; omitted fingerprint/name/email preserved; actual launch through new proxy and front hop; explicit no_proxy clears binding without reseeding)',flush=True)
            print('COMPATIBILITY_'+engine+': PASS (actual HTTP start/active/stop, native process owner, same-run replay, parallel starts, separate automation authority, protocol truth, stale-start guard)',flush=True)
    finally:
        for id in agent.call('status')['running']:
            agent.call('profile.stop',dict(id=id))
        if binding:binding.__exit__(None,None,None)
    # Revoke at the actual admission/replay boundary, without a timing race or
    # production hook. This private database belongs only to this verifier.
    for label,change,expected in [('revoked','revoked_at=1',401),('expired','expires_at=1',401),
                                  ('scope-changed',"scopes='[\"profiles:read\"]'",403),
                                  ('extra-scope-changed',"scopes='[\"profiles:start\"]'",403)]:
        lifecycle=label=='extra-scope-changed'
        scopes=['profiles:start','profiles:automation'] if lifecycle else ['profile-groups:write']
        grant=agent.call('localApi.tokens.create',dict(name='Replay boundary '+label,scopes=scopes))
        secret=grant['token']
        if lifecycle:
            method,path,payload,first_status='GET','/api/v1/browser/start?user_id=missing-replay-fixture',None,404
        else:
            snapshot=agent.call('profileGroups.list')
            method,path,payload,first_status='POST','/api/v1/group/create',dict(group_name='Replay '+label,expected_revision=snapshot['revision']),200
        headers={'Idempotency-Key':'authority-'+label}
        original=api(port,secret,method,path,payload,**headers)
        assert original[0]==first_status
        assert api(port,secret,method,path,payload,**headers)[2]==original[2], 'Ordinary same-token replay is preserved'
        before=agent.call('profileGroups.list')
        with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as db:
            durable=db.execute('SELECT response_body FROM api_idempotency WHERE request_key=?',('authority-'+label,)).fetchone()[0]
            db.execute('UPDATE api_tokens SET last_used_at=NULL WHERE id=?',(grant['id'],))
            db.execute(f"CREATE TRIGGER fixture_replay_authority AFTER UPDATE OF last_used_at ON api_tokens WHEN NEW.name='Replay boundary {label}' BEGIN UPDATE api_tokens SET {change} WHERE id=NEW.id; END")
            db.commit()
            try:
                denied=api(port,secret,method,path,payload,**headers)
            finally:
                db.execute('DROP TRIGGER fixture_replay_authority')
                db.commit()
            retained=db.execute('SELECT response_body FROM api_idempotency WHERE request_key=?',('authority-'+label,)).fetchone()[0]
        assert denied[0]==expected and denied[2].get('code')!=0, f'{label}: current authority guards an admitted replay'
        assert retained==durable and agent.call('profileGroups.list')==before, 'Denied replay leaves its original receipt/data intact'
        assert secret not in retained
    print('COMPATIBILITY_REPLAY_AUTHORITY: PASS (actual admission-time revocation/expiry/base and extra scope loss; 401/403, original receipt/data preserved, ordinary replay unchanged)',flush=True)
    compatibility_delete_authority(agent,port,spec)
    # Old clients saving only their original fields preserve compatibility settings.
    agent.call('localApi.settings.save',dict(enabled=False,port=free_port()))
    assert agent.call('localApi.settings.get')['compatibility_enabled'] is True
    agent.stop();agent.start()
    deadline=time.monotonic()+8
    while True:
        try:
            if call('GET','/status')[0]==200:break
        except OSError:pass
        assert time.monotonic()<deadline,'Compatibility settings persist after actual Agent restart'
        time.sleep(.05)
    assert agent.call('localApi.connection.test',dict(token=token,compatibility=True))['connected'] is True
    for payload,key,receipt in created_requests:
        assert call('POST','/api/v1/user/create',payload,**key)[2]==receipt,'Vault-keyed private create receipt survives a real Agent restart'
    assert next(row for row in agent.call('localApi.tokens.list') if row['id']==credential['id'])['last_used_at']>=credential['created_at'],'Actual last use survives Agent restart'
    agent.call('localApi.tokens.revoke',dict(id=credential['id']))
    assert call('GET','/status')[0]==401
    assert agent.call('localApi.connection.test',dict(token=token,compatibility=True))['status']==401
    with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as database:
        receipts=''.join(str(row) for row in database.execute('SELECT response_body FROM api_idempotency'))
        assert 'COMPAT_COOKIE_BODY_SECRET' not in receipts and token not in receipts and '/devtools/browser/' not in receipts and 'ws://127.0.0.1:' not in receipts,'Receipts never persist bearer tokens or browser control endpoints'
    agent.call('localApi.settings.save',dict(compatibility_enabled=False))
    print('COMPATIBILITY_BACKEND: PASS (12 routes, scoped Cookie read, real atomic create/update and groups/pagination, Host/Origin/auth, private durable replay/restart, preserved settings, connect/revoke, secret-free SQLite)',flush=True)


def compatibility_delete_authority(agent,port,spec):
    # Enough independent rows to revoke after a committed first item, not a
    # timing-only mock. No consumer touches the real operator workspace.
    ids=[agent.call('profiles.upsert',{**spec,'id':'','name':f'Revocation fixture {n}','fp_seed':0})['id'] for n in range(60)]
    credential=agent.call('localApi.tokens.create',dict(name='Revocable batch writer',scopes=['profiles:write']))
    token=credential['token']
    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
        pending=pool.submit(api,port,token,'POST','/api/v1/user/delete',dict(user_ids=ids),**{'Idempotency-Key':'revocable-delete'})
        deadline=time.monotonic()+10
        while agent.call('profiles.get',dict(id=ids[0])) is not None:
            assert not pending.done(),'Batch must still own its work when first commit is observed'
            assert time.monotonic()<deadline,'Observe the actual first deletion'
            time.sleep(.002)
        agent.call('localApi.tokens.revoke',dict(id=credential['id']))
        assert pending.result(timeout=30)[0]==401,'Revocation stops the remaining batch, not just its response'
    remaining=[id for id in ids if agent.call('profiles.get',dict(id=id)) is not None]
    assert 0<len(remaining)<len(ids),'Some admitted work committed; unsubmitted items retained'
    assert ids[-1] in remaining
    for input in [dict(user_ids=[]),dict(user_ids=[remaining[0],remaining[0]]),dict(user_ids=[remaining[0]],force=True)]:
        assert api(port,token,'POST','/api/v1/user/delete',input,**{'Idempotency-Key':'invalid-after-revoke'})[0]==401
    print('COMPATIBILITY_DELETE_REVOKE: PASS (actual first soft-delete commit observed; revoke during real HTTP batch; subsequent IDs kept; no blind retry)',flush=True)


def native_linux_api(args,agent,home,stack,port):
    import gi
    gi.require_version('Atspi','2.0')
    from gi.repository import Atspi,GLib
    native=runpy.run_path(str(Path(__file__).with_name('verify-focus.py')))
    args.native_log_name='compatibility-api-linux-desktop.log'
    nodes,_,desktop=native['native_linux_client'](args,agent,home,stack)
    wait=native['wait']
    def control(label,role=None):
        def locate():
            assert desktop.poll() is None,'Actual Linux API settings stay open'
            try:return next((n for n in nodes() if (n.get_name()==label or role in [Atspi.Role.ENTRY,Atspi.Role.COMBO_BOX,Atspi.Role.PASSWORD_TEXT] and (n.get_name() or '').startswith(label+' ')) and (role is None or n.get_role()==role)),None)
            except GLib.Error:return None
        try:return wait(locate,'Native API control '+label,15)
        except AssertionError:
            print('API_ACCESSIBLE_MATCH_ROLES',label,[n.get_role_name() for n in nodes() if label in (n.get_name() or '')],flush=True)
            raise
    def action(label,role=None):
        node=control(label,role)
        if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert node.get_action_iface().do_action(0)
    def text(label):
        def found():
            try:
                for node in nodes():
                    if label in (node.get_name() or ''):return True
                    value=node.get_text_iface()
                    if value and label in Atspi.Text.get_text(value,0,-1):return True
            except GLib.Error:return False
            return False
        return wait(found,'Actual API text '+label,12)
    type_input=runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))['type_input']
    action('Settings',Atspi.Role.PUSH_BUTTON)
    action('Local API',Atspi.Role.PAGE_TAB)
    text('Cookie reads need a separate cookies:export grant')
    checkbox=control('Enable AdsPower compatibility API',Atspi.Role.CHECK_BOX)
    assert not checkbox.get_state_set().contains(Atspi.StateType.CHECKED)
    # Keyboard input travels through the private X11 display, not DOM evaluation.
    field=control('Compatibility port',Atspi.Role.ENTRY)
    type_input(desktop.pid,field,str(port))
    action('Enable AdsPower compatibility API',Atspi.Role.CHECK_BOX)
    action('Save settings',Atspi.Role.PUSH_BUTTON)
    wait(lambda:agent.call('localApi.settings.get')['compatibility_port']==port and agent.call('localApi.settings.get')['compatibility_enabled'],'Actual GTK settings write readback',8)
    text('Listening on 127.0.0.1:'+str(port))
    stored=agent.call('localApi.settings.get')
    assert stored['compatibility_enabled'] and stored['compatibility_port']==port
    token=agent.call('localApi.tokens.create',dict(name='GTK connection test',scopes=['status:read']))['token']
    # The default native listener stays off. Selecting the compatibility option is a real accessible combobox action.
    combo=control('Interface',Atspi.Role.COMBO_BOX)
    native_input=runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))
    combo.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
    assert combo.get_component_iface().grab_focus()
    native_input['owned_window'](desktop.pid,key=0xff54)
    native_input['owned_window'](desktop.pid,key=0xff0d)
    time.sleep(.15)
    entry=control('Token for this test',Atspi.Role.PASSWORD_TEXT)
    entry.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
    time.sleep(.15)
    type_input(desktop.pid,entry,token)
    try:
        wait(lambda:control('Test connection',Atspi.Role.PUSH_BUTTON).get_state_set().contains(Atspi.StateType.SENSITIVE),'Native connection request becomes enabled',8)
    except AssertionError:
        print('GTK_TEST_STATE',dict(password_chars=entry.get_text_iface().get_character_count(),combo_name=combo.get_name(),listener=agent.call('localApi.settings.get')['compatibility_listener']['state']),flush=True)
        runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))['capture_window'](desktop.pid,1280,800,Path(__file__).resolve().parent.parent/'dist-win/compatibility-api-linux-test-disabled.png')
        raise
    action('Test connection',Atspi.Role.PUSH_BUTTON)
    text('Connected')
    assert entry.get_text_iface().get_character_count()==0,'Actual GTK test token clears on success'
    type_input(desktop.pid,entry,'0'*64)
    wait(lambda:control('Test connection',Atspi.Role.PUSH_BUTTON).get_state_set().contains(Atspi.StateType.SENSITIVE),'Native bad-token test is enabled',8)
    action('Test connection',Atspi.Role.PUSH_BUTTON)
    text('Token is expired, revoked or incorrect.')
    assert entry.get_text_iface().get_character_count()==0,'Actual GTK test token clears on failure'
    assert control('Test connection',Atspi.Role.PUSH_BUTTON).get_state_set().contains(Atspi.StateType.SENSITIVE) is False
    assert agent.call('localApi.connection.test',dict(token=token,compatibility=True))['connected']
    runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))['capture_window'](desktop.pid,1280,800,Path(__file__).resolve().parent.parent/'dist-win/compatibility-api-linux-connection.png')
    action('Refresh status',Atspi.Role.PUSH_BUTTON)
    text('Last used:')
    credential_grant=control('Write environment logins (including passwords and authenticator secrets)',Atspi.Role.CHECK_BOX)
    assert not credential_grant.get_state_set().contains(Atspi.StateType.CHECKED),'GTK login write grant starts off'
    for grant in [credential_grant,control('Create, edit and delete profiles',Atspi.Role.CHECK_BOX)]:
        grant.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert grant.get_component_iface().grab_focus()
        native_input['owned_window'](desktop.pid,key=0x20)
        wait(lambda:grant.get_state_set().contains(Atspi.StateType.CHECKED),'Actual GTK keyboard opt-in grant',5)
    name=control('Token name',Atspi.Role.ENTRY)
    name.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
    type_input(desktop.pid,name,'Native login writer')
    action('Create token',Atspi.Role.PUSH_BUTTON)
    def once_secret():
        values=set()
        for node in nodes():
            value=node.get_text_iface()
            for text_value in [node.get_name() or '',Atspi.Text.get_text(value,0,-1) if value else '']:
                if re.fullmatch('[0-9a-f]{64}',text_value.strip()):values.add(text_value.strip())
        return next(iter(values)) if len(values)==1 else None
    write_token=wait(once_secret,'Actual one-time GTK-created token',10)
    action('Copy token',Atspi.Role.PUSH_BUTTON)
    text('Copied')
    action('Hide token',Atspi.Role.PUSH_BUTTON)
    payload=dict(name='GTK compatibility account',username='Native GTK user',password='GTK_ACCOUNT_SECRET_FIXTURE')
    created=api(port,write_token,'POST','/api/v1/user/create',payload,**{'Idempotency-Key':'gtk-private-create'})
    assert created[0]==200 and 'GTK_ACCOUNT_SECRET_FIXTURE' not in json.dumps(created[2])
    account_id=created[2]['data']['id']
    persona=agent.call('personas.list')[0]['id']
    profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='Compatibility trash GTK',notes='Keep original GTK metadata',tags=[],status='',persona_id=persona,fp_seed=4113,timezone=None,languages=None,blocklists=[],start_urls=[],last_opened_at=None,overrides={},allow_no_proxy=True))['id']
    original=agent.call('profiles.get',dict(id=profile))
    writer=agent.call('localApi.tokens.create',dict(name='GTK Trash client',scopes=['profiles:write']))['token']
    receipt=api(port,writer,'POST','/api/v1/user/delete',dict(user_ids=[profile]),**{'Idempotency-Key':'native-gtk-delete'})
    assert receipt[0]==200 and receipt[2]['data']['deleted']==1
    action('Done',Atspi.Role.PUSH_BUTTON)
    action('Trash',Atspi.Role.PUSH_BUTTON)
    text('Compatibility trash GTK')
    def table_button(profile_name,action_name):
        # WebKit exposes table cells through Atspi.Table without TABLE_ROW
        # ancestors. Match the actual named row, never another batch's button.
        for node in nodes():
            if node.get_role()!=Atspi.Role.TABLE:continue
            table=node.get_table_iface()
            if not table:continue
            for row in range(table.get_n_rows()):
                children=[table.get_accessible_at(row,col) for col in range(table.get_n_columns())]
                names=[];buttons=[]
                while children:
                    item=children.pop()
                    if not item:continue
                    names.append(item.get_name())
                    value=item.get_text_iface()
                    if value:names.append(Atspi.Text.get_text(value,0,-1))
                    if item.get_role()==Atspi.Role.PUSH_BUTTON and item.get_name()==action_name:buttons.append(item)
                    children.extend(item.get_child_at_index(i) for i in range(item.get_child_count()))
                if profile_name in names and len(buttons)==1:return buttons[0]
        return None
    restore_button=lambda:table_button('Compatibility trash GTK','Restore')
    try:
        restore=wait(restore_button,'Actual GTK Trash row Restore action',10)
    except AssertionError:
        print('GTK_TRASH_ACCESSIBILITY',[(n.get_role_name(),n.get_name()) for n in nodes()
              if n.get_role() in [Atspi.Role.TABLE,Atspi.Role.TABLE_ROW,Atspi.Role.TABLE_CELL,Atspi.Role.PUSH_BUTTON]][-40:],flush=True)
        raise
    native_input['capture_window'](desktop.pid,1280,800,Path(__file__).resolve().parent.parent/'dist-win/compatibility-delete-linux-trash.png')
    with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
        db.execute("CREATE TRIGGER fixture_restore_failure BEFORE UPDATE OF deleted_at ON profiles WHEN OLD.deleted_at IS NOT NULL AND NEW.deleted_at IS NULL BEGIN SELECT RAISE(ABORT,'RESTORE_FIXTURE_FAILURE'); END")
        db.commit()
    assert restore.get_component_iface().grab_focus()
    native_input['owned_window'](desktop.pid,key=0xff0d)
    text('Restore failed.')
    assert not any('RESTORE_FIXTURE_FAILURE' in (n.get_name() or '') or
                   (n.get_text_iface() and 'RESTORE_FIXTURE_FAILURE' in Atspi.Text.get_text(n.get_text_iface(),0,-1)) for n in nodes()),'Native recovery notice never displays database internals'
    restore=wait(lambda:(node:=restore_button()) and node.get_state_set().contains(Atspi.StateType.SENSITIVE) and node,'GTK failed Restore re-enables the original row',10)
    assert agent.call('profiles.get',dict(id=profile)) is None,'Failed native Restore retains the original trashed record'
    native_input['capture_window'](desktop.pid,1280,800,Path(__file__).resolve().parent.parent/'dist-win/compatibility-delete-linux-restore-error.png')
    with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
        db.execute('DROP TRIGGER fixture_restore_failure');db.commit()
    assert restore.get_component_iface().grab_focus()
    native_input['owned_window'](desktop.pid,key=0xff0d)
    wait(lambda:agent.call('profiles.get',dict(id=profile)) is not None,'Actual GTK Restore commits original profile',10)
    assert agent.call('profiles.get',dict(id=profile))==original
    assert api(port,writer,'POST','/api/v1/user/delete',dict(user_ids=[profile]),**{'Idempotency-Key':'native-gtk-delete'})[2]==receipt[2]
    assert agent.call('profiles.get',dict(id=profile))==original
    print('COMPATIBILITY_DELETE_LINUX_NATIVE: PASS (actual HTTP soft-delete; native GTK Trash row; actual SQLite restore failure retains row and re-enables controls; keyboard retry; independent original profile readback; old receipt does not re-delete)',flush=True)

    action('Profiles',Atspi.Role.PUSH_BUTTON)
    action('Refresh',Atspi.Role.PUSH_BUTTON)
    startup_checked=False
    def open_login():
        nonlocal startup_checked
        edit=wait(lambda:table_button('GTK compatibility account','Edit'),'Native table entry for HTTP-created profile',10)
        edit.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert edit.get_component_iface().grab_focus()
        native_input['owned_window'](desktop.pid,key=0xff0d)
        if not startup_checked:
            original=agent.call('profiles.get',dict(id=account_id))
            startup=control('Open on start',Atspi.Role.ENTRY)
            type_input(desktop.pid,startup,'--remote-debugging-port=9222')
            text('Address 1 contains a browser option')
            action('Save',Atspi.Role.PUSH_BUTTON)
            assert agent.call('profiles.get',dict(id=account_id))==original,'Invalid actual GTK form save does not change the stored profile'
            assert Atspi.Text.get_text(startup.get_text_iface(),0,-1)=='--remote-debugging-port=9222','Invalid GTK save retains the draft'
            type_input(desktop.pid,startup,'http://check.invalid/?literal=--remote-debugging-port')
            text('One address per line')
            startup_checked=True
            action('Cancel',Atspi.Role.PUSH_BUTTON)
            wait(lambda:not any(n.get_role()==Atspi.Role.DIALOG for n in nodes()),'Discarded security-test draft closes normally',10)
            edit=wait(lambda:table_button('GTK compatibility account','Edit'),'Reopen original native profile',10)
            edit.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
            assert edit.get_component_iface().grab_focus()
            native_input['owned_window'](desktop.pid,key=0xff0d)
            assert agent.call('profiles.get',dict(id=account_id))==original
            print('STARTUP_LINUX_NATIVE_FORM: PASS (actual GTK inputs; invalid-item feedback; save rejected without database change; draft retained and corrected; normal cancel/reopen keeps original)',flush=True)
        action('Logins',Atspi.Role.PAGE_TAB)
        text('Account')
    def dialog_control(label,role):
        def find():
            for node in nodes():
                if node.get_role()!=role or not (node.get_name()==label or role==Atspi.Role.ENTRY and (node.get_name() or '').startswith(label+' ')):continue
                ancestor=node
                while ancestor and ancestor.get_role()!=Atspi.Role.DIALOG:ancestor=ancestor.get_parent()
                if ancestor:return node
            return None
        return wait(find,'Native profile dialog control '+label,10)
    def close_profile():
        # Saving/cancelling a credential must restore focus itself; do not move
        # it here or Escape could appear to work with a broken user path.
        native_input['owned_window'](desktop.pid,key=0xff1b)
        wait(lambda:not any(n.get_role()==Atspi.Role.DIALOG for n in nodes()),'Actual GTK profile dialog closes before reopen',10)
    open_login()
    action_edit=dialog_control('Edit',Atspi.Role.PUSH_BUTTON)
    assert action_edit.get_action_iface().do_action(0)
    username=dialog_control('Username',Atspi.Role.ENTRY)
    type_input(desktop.pid,username,'Native GTK saved user')
    native_input['owned_window'](desktop.pid,key=0xff0d)
    wait(lambda:any(c['username']=='Native GTK saved user' for c in agent.call('credentials.list',dict(profile_id=account_id))),'Native GTK credential form really commits',10)
    text('Native GTK saved user')
    close_profile()
    edited=api(port,write_token,'POST','/api/v1/user/update',dict(user_id=account_id,password='GTK_HTTP_SECRET_FIXTURE'),**{'Idempotency-Key':'gtk-private-update','If-Match':created[2]['data']['etag']})
    assert edited[0]==200 and 'GTK_HTTP_SECRET_FIXTURE' not in json.dumps(edited[2])
    open_login()
    native_input['capture_window'](desktop.pid,1280,800,Path(__file__).resolve().parent.parent/'dist-win/compatibility-write-linux-logins.png')
    assert dialog_control('Edit',Atspi.Role.PUSH_BUTTON).get_action_iface().do_action(0)
    password=dialog_control('Password',Atspi.Role.ENTRY)
    try:
        wait(lambda:Atspi.Text.get_text(password.get_text_iface(),0,-1)=='GTK_HTTP_SECRET_FIXTURE','Native GTK form reads the actual HTTP-updated encrypted record',8)
    except AssertionError:
        value=Atspi.Text.get_text(password.get_text_iface(),0,-1)
        stored=agent.call('credentials.list',dict(profile_id=account_id))
        print('GTK_PRIVATE_FIELD_DIAGNOSTIC',dict(role=password.get_role_name(),length=len(value),
            shows_old_fixture=value=='GTK_ACCOUNT_SECRET_FIXTURE',contains_expected='GTK_HTTP_SECRET_FIXTURE' in value,
            actual_store_matches=any(c['password']=='GTK_HTTP_SECRET_FIXTURE' for c in stored),
            username_retained=any(c['username']=='Native GTK saved user' for c in stored)),flush=True)
        raise
    accounts=agent.call('credentials.list',dict(profile_id=account_id))
    assert len(accounts)==1 and accounts[0]['username']=='Native GTK saved user' and accounts[0]['password']=='GTK_HTTP_SECRET_FIXTURE'
    close_profile()
    open_login()
    delete=dialog_control('Delete',Atspi.Role.PUSH_BUTTON)
    delete.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
    with contextlib.closing(sqlite3.connect(home/'fury.db')) as database:
        database.execute("CREATE TRIGGER fixture_credential_delete_failure BEFORE DELETE ON credentials BEGIN SELECT RAISE(ABORT,'OWNED_DELETE_FAILURE'); END")
        database.commit()
    try:
        assert delete.get_component_iface().grab_focus()
        native_input['owned_window'](desktop.pid,key=0xff0d)
        text('OWNED_DELETE_FAILURE')
        assert agent.call('credentials.list',dict(profile_id=account_id))==accounts, 'Failed native delete retains the complete original login'
    finally:
        with contextlib.closing(sqlite3.connect(home/'fury.db')) as database:
            database.execute('DROP TRIGGER fixture_credential_delete_failure')
            database.commit()
    delete=dialog_control('Delete',Atspi.Role.PUSH_BUTTON)
    assert delete.get_component_iface().grab_focus()
    native_input['owned_window'](desktop.pid,key=0xff0d)
    wait(lambda:not agent.call('credentials.list',dict(profile_id=account_id)),'Native GTK scoped deletion removes the exact saved login',10)
    print('CREDENTIAL_DELETE_LINUX_NATIVE: PASS (actual Tauri local command carries profile_id; normal keyboard deletion; independent Agent confirms exact saved row removed)',flush=True)
    close_profile()
    print('COMPATIBILITY_WRITE_LINUX_NATIVE: PASS (grant default off and keyboard opt-in; actual UI-created token; HTTP create; ordinary native Logins read/edit; HTTP blind password update; native reopen shows the same persisted record; API response contains no secrets)',flush=True)

    action('Settings',Atspi.Role.PUSH_BUTTON)
    action('Local API',Atspi.Role.PAGE_TAB)
    text('Local identity reset and scoped site/cache cleanup require their own permissions and separate preview/confirmation')
    assert control('Enable AdsPower compatibility API',Atspi.Role.CHECK_BOX).get_state_set().contains(Atspi.StateType.CHECKED)
    action('Enable AdsPower compatibility API',Atspi.Role.CHECK_BOX)
    action('Save settings',Atspi.Role.PUSH_BUTTON)
    wait(lambda:not agent.call('localApi.settings.get')['compatibility_enabled'],'GTK actual disable saved',8)
    capture=native_input['capture_window']
    samples={}
    for theme in ['Dark','Light']:
        action('General',Atspi.Role.PAGE_TAB)
        action(theme,Atspi.Role.TOGGLE_BUTTON)
        action('Local API',Atspi.Role.PAGE_TAB)
        field=control('Compatibility port',Atspi.Role.ENTRY)
        field.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        for width,height in [(900,560),(1280,800)]:
            picture=capture(desktop.pid,width,height,Path(__file__).resolve().parent.parent/f'dist-win/compatibility-api-linux-{theme.lower()}-{width}.png')
            samples[theme]=hashlib.sha256(picture.get_pixels()).hexdigest()
        assert control('Compatibility port',Atspi.Role.ENTRY).get_state_set().contains(Atspi.StateType.SENSITIVE)
    assert samples['Dark']!=samples['Light'],'Themes render distinct actual pixels'

    print('COMPATIBILITY_LINUX_NATIVE: PASS (actual GTK/WebKit settings controls; independent enable/port/save/readback; real keyboard token entry; loopback connection/auth failure; cleared test secrets; reopen/disable; 2themes/2sizes)',flush=True)


def backend_only(args):
    assert not getattr(args,'native_only',False) or args.desktop,'Native-only verification needs an actual desktop executable'
    home=None
    with helpers['fixture_home']('fury-api-') as temporary, contextlib.ExitStack() as stack:
        home=Path(temporary).resolve()
        agent=helpers['Agent'](args.agent.resolve(),args.core.resolve() if args.core else home/'missing-core',home)
        origin=stack.enter_context(helpers['serve'](helpers['origin']('203.0.113.42')))
        agent.env['FURY_IP_CHECK']='http://check.invalid/json'
        exit_proxy=stack.enter_context(helpers['serve'](helpers['proxy']('exit-user','exit-secret',{'check.invalid:80':origin.server_address})))
        exit_port=exit_proxy.server_address[1]
        front=stack.enter_context(helpers['serve'](helpers['proxy']('fixture-user','fixture-secret',{'check.invalid:80':origin.server_address,f'exit.invalid:{exit_port}':exit_proxy.server_address})))
        # Child browsers use only local fixture pages; no global proxy/settings change.
        try:
            agent.start()
            if not getattr(args,'native_only',False):
                credential_ownership(agent)
                backend(agent,free_port())
                agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='fixture-user',password='fixture-secret'))
                compatibility_backend(agent,free_port(),args,dict(proxy_type='http',proxy_host='exit.invalid',proxy_port=exit_port,proxy_user='exit-user',proxy_password='exit-secret'))
            if args.desktop and os.name!='nt':
                with contextlib.ExitStack() as native_stack:
                    native_linux_api(args,agent,home,native_stack,free_port())
        finally:agent.stop()
    assert home and not home.exists(),'Task API fixture reclaimed'
    print('COMPATIBILITY_FIXTURE_CLEANUP: PASS',flush=True)


def run(args):
    assert os.name == "nt", "This acceptance uses native Windows IPC/WebView"
    prefix = "fury-local-api-"
    home = None
    with helpers["fixture_home"](prefix) as temporary:
        home = Path(temporary).resolve()
        for directory in (home / "roaming", home / "local"):
            directory.mkdir()
        agent = helpers["Agent"](args.agent.resolve(), home / "no-core.exe", home)
        agent.env.update(APPDATA=str(home / "roaming"), LOCALAPPDATA=str(home / "local"),
                         HTTP_PROXY="http://127.0.0.1:9", HTTPS_PROXY="http://127.0.0.1:9",
                         NO_PROXY="127.0.0.1,localhost")
        app = None
        log = None
        try:
            agent.start()
            for index in range(3):
                agent.call("proxies.upsert", {"id": "", "name": f"Fixture {index}", "kind": "http",
                    "host": "fixture.example", "port": 8000 + index, "username": "fixture-user",
                    "password": "fixture-password"})
            persona=agent.call('personas.list')[0]['id']
            delete_profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='Compatibility trash UI',notes='Keep UI data',tags=[],status='',persona_id=persona,fp_seed=1133,timezone=None,languages=None,blocklists=[],start_urls=[],last_opened_at=None,overrides={},allow_no_proxy=True))['id']
            delete_original=agent.call('profiles.get',dict(id=delete_profile))
            with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
                db.execute("CREATE TRIGGER fixture_restore_failure BEFORE UPDATE OF deleted_at ON profiles WHEN OLD.deleted_at IS NOT NULL AND NEW.deleted_at IS NULL BEGIN SELECT RAISE(ABORT,'RESTORE_FIXTURE_FAILURE'); END")
                db.commit()
            debug_port, api_port, compatibility_port = free_port(), free_port(), free_port()
            env = {**agent.env, "FURY_AGENT": str(args.agent.resolve()),
                   "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={debug_port}",
                   "WEBVIEW2_USER_DATA_FOLDER": str(home / "webview")}
            log = (home / "desktop.log").open("wb")
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            deadline = time.monotonic() + 30
            while True:
                assert app.poll() is None, "Native WebView exited before readiness"
                try:
                    with opener.open(f"http://127.0.0.1:{debug_port}/json/version", timeout=1):
                        break
                except OSError:
                    assert time.monotonic() < deadline, "Native WebView readiness"
                    time.sleep(.2)
            subprocess.run(["node", str(Path(__file__).with_suffix(".mjs")),
                            f"http://127.0.0.1:{debug_port}", str(api_port), str(compatibility_port), delete_profile,
                            str(home/'fury.db'),sys.executable], check=True, timeout=210)
            account = next(row for row in agent.call('profiles.list') if row['name'] == 'Native compatibility account')
            logins = agent.call('credentials.list', dict(profile_id=account['id']))
            assert len(logins) == 1 and logins[0]['username'] == 'Native saved user', 'Native deletion removes only the selected email login'
            credential_ownership(agent)
            # Native exit requests the idle Agent to stop. Exercise the API
            # while its owning desktop is still open, before that shutdown.
            assert agent.call('profiles.get',dict(id=delete_profile))==delete_original,'Actual packaged Trash restore retains the complete original profile'
            backend(agent, api_port)
            subprocess.run([shutil.which("pwsh") or "powershell", "-NoProfile", "-Command",
                            f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null"],
                           check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           creationflags=subprocess.CREATE_NO_WINDOW, timeout=8)
            app.wait(timeout=10)
            with contextlib.closing(sqlite3.connect(home / "fury.db")) as database:
                assert database.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
                tokens = database.execute("SELECT token_hash FROM api_tokens").fetchall()
                assert all(len(row[0]) == 64 for row in tokens)
            print("LOCAL_API_SQLITE: PASS (integrity=ok; token storage contains hashes)")
        finally:
            if app and app.poll() is None:
                subprocess.run([shutil.which("pwsh") or "powershell", "-NoProfile", "-Command",
                                f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null"],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               creationflags=subprocess.CREATE_NO_WINDOW, timeout=8)
                try:
                    app.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=5)
            agent.stop()
            if log:
                log.close()
            time.sleep(1)
    assert home and not home.exists(), "Task fixture is reclaimed after consumers exit"
    print("LOCAL_API_FIXTURE_CLEANUP: PASS")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument("--core", type=Path)
    parser.add_argument("--gecko-root", type=Path)
    parser.add_argument("--gecko-archive", type=Path)
    parser.add_argument("--backend-only", action="store_true")
    args=parser.parse_args()
    if args.backend_only: backend_only(args)
    else:
        if not args.desktop:parser.error("--desktop is required for native UI verification")
        run(args)
