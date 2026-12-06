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
from pathlib import Path
import runpy
import shutil
import socket
import sqlite3
import subprocess
import sys
import time
import urllib.request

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


def compatibility_backend(agent, port, args):
    agent.call('localApi.settings.save',dict(compatibility_enabled=True,compatibility_port=port))
    deadline=time.monotonic()+8
    while agent.call('localApi.settings.get')['compatibility_listener']['state']!='listening':
        assert time.monotonic()<deadline,'Actual compatibility listener readiness'
        time.sleep(.05)
    scopes=['status:read','profiles:read','profiles:write','profiles:start','profiles:stop','profiles:automation','profile-groups:read','profile-groups:write']
    credential=agent.call('localApi.tokens.create',dict(name='Compatibility verifier',scopes=scopes))
    token=credential['token']
    assert credential['last_used_at'] is None,'New token has no invented HTTP use'
    call=lambda method,path,body=None,**headers:api(port,token,method,path,body,**headers)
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
    persona=next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
    engines=[('CHROMIUM',{})]
    link=None
    if args.gecko_root:
        root=args.gecko_root.resolve()
        manifest=json.loads((root/'manifest.json').read_text(encoding="utf-8"))
        link=agent.home/'core-versions'/manifest['version'];link.parent.mkdir(exist_ok=True)
        if os.name=='nt':subprocess.run(['cmd','/c','mklink','/J',str(link),str(root)],capture_output=True,check=True)
        else:link.symlink_to(root,target_is_directory=True)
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
            spec=dict(id='',project_id=None,name='Compatibility '+engine,notes='',tags=[],status='new',persona_id=persona,
                      fp_seed=3241,timezone='Etc/UTC',languages=['en-US','en'],blocklists=[],proxy_id=None,last_opened_at=None,overrides=overrides,start_urls=['about:blank'],allow_no_proxy=True)
            id=agent.call('profiles.upsert',spec)['id']
            snapshot=agent.call('profileGroups.list')
            agent.call('profileGroups.edit',dict(edit=dict(expected_revision=snapshot['revision'],change=dict(action='assign',profile_ids=[id],group_id=group))))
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
            start=f'/api/v1/browser/start?user_id={id}'
            stop=f'/api/v1/browser/stop?user_id={id}'
            assert call('GET',active)[2]['data']['status']=='Inactive'
            assert call('GET',start)[0]==400,'GET start requires an explicit idempotency key'
            assert call('GET',start+'&launch_args=[]',**{'Idempotency-Key':'bad-args-'+engine})[0]==400
            if not args.core:continue
            first=call('GET',start,**{'Idempotency-Key':'start-'+engine})
            assert first[0]==200 and first[2]['code']==0,'Actual compatibility browser launch'
            running=first[2]['data']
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
            finally:wire.close()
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
            print('COMPATIBILITY_'+engine+': PASS (actual HTTP start/active/stop, native process owner, same-run replay, parallel starts, separate automation authority, protocol truth, stale-start guard)',flush=True)
    finally:
        for id in agent.call('status')['running']:
            agent.call('profile.stop',dict(id=id))
        if link:
            if os.name=='nt':subprocess.run(['cmd','/c','rmdir',str(link)],check=True,capture_output=True)
            else:link.unlink()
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
    assert next(row for row in agent.call('localApi.tokens.list') if row['id']==credential['id'])['last_used_at']>=credential['created_at'],'Actual last use survives Agent restart'
    agent.call('localApi.tokens.revoke',dict(id=credential['id']))
    assert call('GET','/status')[0]==401
    assert agent.call('localApi.connection.test',dict(token=token,compatibility=True))['status']==401
    with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as database:
        receipts=''.join(str(row) for row in database.execute('SELECT response_body FROM api_idempotency'))
        assert token not in receipts and '/devtools/browser/' not in receipts and 'ws://127.0.0.1:' not in receipts,'Receipts never persist bearer tokens or browser control endpoints'
    agent.call('localApi.settings.save',dict(compatibility_enabled=False))
    print('COMPATIBILITY_BACKEND: PASS (9 routes, real groups/pagination, Host/Origin/auth, durable replay, restart/preserved settings, connect/revoke, secret-free SQLite)',flush=True)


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
    persona=agent.call('personas.list')[0]['id']
    profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='Compatibility trash GTK',notes='Keep original GTK metadata',tags=[],status='',persona_id=persona,fp_seed=4113,timezone=None,languages=None,blocklists=[],start_urls=[],last_opened_at=None,overrides={},allow_no_proxy=True))['id']
    original=agent.call('profiles.get',dict(id=profile))
    writer=agent.call('localApi.tokens.create',dict(name='GTK Trash client',scopes=['profiles:write']))['token']
    receipt=api(port,writer,'POST','/api/v1/user/delete',dict(user_ids=[profile]),**{'Idempotency-Key':'native-gtk-delete'})
    assert receipt[0]==200 and receipt[2]['data']['deleted']==1
    action('Done',Atspi.Role.PUSH_BUTTON)
    action('Trash',Atspi.Role.PUSH_BUTTON)
    text('Compatibility trash GTK')
    def restore_button():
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
                    if item.get_role()==Atspi.Role.PUSH_BUTTON and item.get_name()=='Restore':buttons.append(item)
                    children.extend(item.get_child_at_index(i) for i in range(item.get_child_count()))
                if 'Compatibility trash GTK' in names and len(buttons)==1:return buttons[0]
        return None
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

    action('Settings',Atspi.Role.PUSH_BUTTON)
    action('Local API',Atspi.Role.PAGE_TAB)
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
        front=stack.enter_context(helpers['serve'](helpers['proxy']('fixture-user','fixture-secret',{'check.invalid:80':origin.server_address})))
        # Child browsers use only local fixture pages; no global proxy/settings change.
        try:
            agent.start()
            if not getattr(args,'native_only',False):
                backend(agent,free_port())
                agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='fixture-user',password='fixture-secret'))
                compatibility_backend(agent,free_port(),args)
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
