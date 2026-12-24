#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Disposable PostgreSQL + actual server; no existing team/database is used."""
import argparse
import base64
import concurrent.futures
import contextlib
import hashlib
import ipaddress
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
import urllib.error
import urllib.request
import uuid

sys.stdout.reconfigure(encoding='utf-8',errors='replace')
sys.stderr.reconfigure(encoding='utf-8',errors='replace')
NAME='fury-profile-workspace-test-db'

def cmd(*args):
    # Reuse this host's Docker Desktop from WSL; do not install a second daemon
    # or silently use a remote context. The local endpoint is verified in run.
    if args[0]=='docker' and os.name!='nt' and os.environ.get('WSL_DISTRO_NAME') and shutil.which('docker.exe'):
        args=('docker.exe',*args[1:])
    result=subprocess.run(args,capture_output=True,text=True,encoding='utf-8',errors='replace',timeout=60)
    assert result.returncode==0, f'Fixture dependency command failed: {args[0]}'
    return result.stdout.strip()

def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1',0))
        return s.getsockname()[1]

@contextlib.contextmanager
def native_client(args, home, front, helpers, extra_env=None):
    """Each client has its own agent, vault, pipe and WebView data; cores are reused."""
    home.mkdir()
    with contextlib.ExitStack() as resources:
        if getattr(args,'gecko_root',None):
            resources.enter_context(helpers['fixture_core'](home,args.gecko_root))
        agent=helpers['Agent'](args.agent.resolve(),args.core.resolve(),home)
        app=None
        log=None
        completed=False
        try:
            agent.start()
            agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='front-user',password='front-pass',clear_auth=False))
            port=free_port()
            env={**agent.env,**(extra_env or {}),'FURY_AGENT':str(args.agent.resolve()),
                'WEBVIEW2_USER_DATA_FOLDER':str(home/'webview'),'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':f'--remote-debugging-port={port}'}
            log=(home/'desktop.log').open('wb')
            app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
            agent.desktop_pid=app.pid
            opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
            end=time.monotonic()+25
            while True:
                assert app.poll() is None,'Native team desktop remains running'
                try:
                    with opener.open(f'http://127.0.0.1:{port}/json/version',timeout=1):
                        break
                except OSError:
                    assert time.monotonic()<end,'Native team WebView readiness'
                    time.sleep(.2)
            yield f'http://127.0.0.1:{port}', agent
            assert (home/'desktop'/'settings.json').exists(),'Explicit FURY_HOME owns native settings too'
            completed=True
        except BaseException:
            if log:
                log.flush()
            for name in ('desktop.log','runtime.log'):
                source=home/name
                if source.exists():
                    Path('dist-win',f'team-handoff-{home.name}-{name}').write_bytes(source.read_bytes())
            raise
        finally:
            if app and app.poll() is None:
                subprocess.run([shutil.which('pwsh') or 'powershell','-NoProfile','-Command',f'(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW,timeout=8)
                try:
                    app.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=5)
            agent.stop()
            if log:
                log.close()
            if app and os.name=='nt':
                helpers['wait_windows_webview_exit'](home/'webview',app.pid)
            if completed:
                assert (home/'desktop'/'.window-state.json').exists(),'Window-state output stays in explicit home'

def native_health(args, root, base):
    """Real team transport, optionally including a second isolated native client."""
    helpers=runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    health=runpy.run_path(str(Path(__file__).with_name('verify-health.py')))
    sources=runpy.run_path(str(Path(__file__).with_name('verify-proxy-source.py')))
    before=helpers['desktop_config_digest']()
    native_index=None
    if getattr(args,'build_ui',False):
        build=runpy.run_path(str(Path(__file__).with_name('verify-group-tree.py')))['build_embedded_ui']
        native_index=Path('dist-win/gecko-endpoint-index.html').resolve() if getattr(args,'gecko_team_native',False) else root/'embedded-index.html'
        native_index.write_text(build(args.desktop,False),encoding='utf-8')
    try:
        with contextlib.ExitStack() as stack:
            origin=stack.enter_context(helpers['serve'](helpers['Server'](('127.0.0.1',0),health['Origin'])))
            exit=stack.enter_context(helpers['serve'](helpers['proxy']('exit-user','exit-pass',health['Routes'](origin.server_address),hide_unauthenticated=args.proxy_source)))
            exit_name=f'exit.invalid:{exit.server_address[1]}'
            lines=[f'http://exit-user:exit-pass@{exit_name}']
            if args.proxy_source:
                lines=[f'{exit_name}:exit-user:exit-pass',f'{exit_name}:other-user:other-pass']
            supplier=stack.enter_context(helpers['serve'](sources['supplier'](lines)))
            routes={exit_name:exit.server_address,'global.rrp.bestgo.work:8089':supplier.server_address}
            if args.handoff:
                routes['check.invalid:80']=origin.server_address
            front=stack.enter_context(helpers['serve'](helpers['proxy']('front-user','front-pass',routes)))
            owner,agent=stack.enter_context(native_client(args,root/'native',front,helpers))
            clients=[agent]
            extra=[]
            if args.handoff or args.proxy_source:
                member,member_agent=stack.enter_context(native_client(args,root/'member',front,helpers))
                extra=[member]
                clients.append(member_agent)
            mode='--team-identity' if args.identity_only else '--team-handoff' if args.handoff else '--team-tasks' if args.tasks else '--team'
            command=['node',str(Path(__file__).with_name('verify-proxy-team.mjs')),owner,base,*extra] if args.proxy_source else ['node',str(Path(__file__).with_name('verify-health.mjs')),owner,mode,base,*extra]
            if args.cookie_pending_native:
                command.append('--cookie-pending-only')
            if getattr(args,'gecko_team_native',False):
                command.append('--gecko-team')
                if args.gecko_extension_xpi:
                    command.append('--gecko-extensions-only')
            native_timeout=900 if getattr(args,'gecko_team_native',False) else 480 if args.handoff else 180
            subprocess.run(command,check=True,timeout=native_timeout,env={**os.environ,'FURY_NATIVE_OWNER_PID':str(agent.desktop_pid),
                **({'FURY_GECKO_NATIVE_HOME':str(agent.home)} if getattr(args,'gecko_team_native',False) else {}),
                **({'FURY_GECKO_EXTENSION_XPI':str(args.gecko_extension_xpi.resolve())} if args.gecko_extension_xpi else {}),
                **({'FURY_WORKSPACE_INDEX':str(native_index)} if native_index else {})})
            assert supplier.calls==(['text','text','text'] if args.proxy_source else ['text']),'Only explicitly requested extractions'
            assert set(front.targets)=={exit_name,'global.rrp.bestgo.work:8089'} | ({'check.invalid:80'} if args.handoff else set())
            assert 'check.invalid:80' in exit.targets,'Browser health uses the same pinned exit'
            for client in clients:
                assert not client.call('proxies.list'),'Team credentials never write a local inventory'
    finally:
        assert helpers['desktop_config_digest']()==before,'Native fixture changed real desktop configuration'
    if args.proxy_source:
        print('PROXY_TEAM_TRANSPORT: PASS (two native clients, real sealing/import/check/retry/rights; isolated vaults/configs and original desktop preferences preserved)')
    else:
        print('HEALTH_TEAM_TRANSPORT: PASS (native sealing/import, binding/lock/launch, two-hop browser health and encrypted bundle; isolated vaults/configs and original desktop preferences preserved)')

def verify_proxy_receipts(api, owner, stranger, member, project):
    token=owner['token']
    assert api('GET','/v1/me',token)['cookie_pending']==1
    body=dict(name='Receipt proxy',kind='http',host='HOST',port=8080,
        credentials_enc='01'*60,wrapped_dek='02'*60,import_request_id=str(uuid.uuid4()))
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        results=list(pool.map(lambda _:api('POST','/v1/proxies',token,body),range(8)))
    ids={row['id'] for row in results}
    assert len(ids)==1 and sum(row.get('replayed',False) for row in results)==7
    proxy=ids.pop()
    credentials=api('GET',f'/v1/proxies/{proxy}/credentials',token)
    retry=api('POST','/v1/proxies',token,{**body,'credentials_enc':'03'*60,'wrapped_dek':'04'*60})
    assert retry==dict(id=proxy,replayed=True)
    assert api('GET',f'/v1/proxies/{proxy}/credentials',token)==credentials,'Retry must retain the original sealed data'
    api('POST','/v1/proxies',token,{**body,'host':'changed.invalid'},409)
    api('POST','/v1/proxies',token,{**body,'import_request_id':'malformed'},422)
    # A valid receipt never grants rights, crosses tenants or resurrects a row.
    api('POST','/v1/proxies',member['token'],body,403)
    other=api('POST','/v1/proxies',stranger['token'],body)
    assert other['id']!=proxy
    api('POST','/v1/projects/'+project+'/grants',token,dict(user_id=member['user_id'],permissions=['view','edit_proxy'],expires_at=None))
    member_proxy=api('POST','/v1/proxies',member['token'],body)
    assert member_proxy['id'] not in (proxy,other['id'])
    api('POST','/v1/projects/'+project+'/grants',token,dict(user_id=member['user_id'],permissions=['view'],expires_at=None))
    api('POST','/v1/proxies',member['token'],body,403)
    api('DELETE',f'/v1/proxies/{proxy}',token)
    api('POST','/v1/proxies',token,body,409)
    legacy={k:v for k,v in body.items() if k!='import_request_id'}
    assert api('POST','/v1/proxies',token,legacy)['id']!=api('POST','/v1/proxies',token,legacy)['id']
    print('PROXY_TEAM_RECEIPTS: PASS (8-way one-winner/replay, original ciphertext retained, payload conflict, malformed ID, tenant/member isolation, revoked rights, deleted guard and ordinary creates)')



def verify_pending_cookie_access(api, owner, stranger, member, proxy, sql, core_version=None):
    """Opaque Cookie selection: current grants, CAS, claim fencing and recovery."""
    token=owner['token']
    project=api('POST','/v1/projects',token,dict(name='Pending Cookie authority'))['id']
    identity=dict(name='Pending Cookie environment',persona_id='win11-rtx4060-1920x1080',
        fp_seed='0123456789abcdef',timezone='Etc/UTC',languages=['en'],proxy_id=proxy)
    if core_version:
        identity['overrides']=dict(core_version=core_version)
    profile=api('POST',f'/v1/projects/{project}/profiles',token,identity)['id']
    path=f'/v1/profiles/{profile}/pending-cookies'
    rights=['view','launch','export_cookies','manage_site_data']
    def permissions(names):
        api('POST',f'/v1/projects/{project}/grants',token,dict(user_id=member['user_id'],permissions=names,expires_at=None))
    def get(actor=token):return api('GET',path,actor)
    def stage(ctx,**changes):
        return dict(action='stage',previous_version=(ctx['pending'] or {}).get('version'),expected_revision=ctx['identity_revision'],
            binding=ctx['binding'],key_generation=ctx['key_generation'],version=str(uuid.uuid4()),count=2,
            wrapped_dek=base64.b64encode(b'k'*72).decode(),summary=base64.b64encode(b'm'*128).decode(),
            payload=base64.b64encode(b'p'*128).decode(),**changes)
    def lock(actor=token,force=False):
        return api('POST',f'/v1/profiles/{profile}/lock',actor,dict(machine_id=str(uuid.uuid4()),machine_name='Pending Cookie fixture',force=force))['lock_token']
    def unlock(lease,actor=token):api('POST',f'/v1/profiles/{profile}/unlock',actor,dict(lock_token=lease))
    def claim(ctx,lease):
        return dict(action='claim',version=ctx['pending']['version'],lock_token=lease,binding=ctx['binding'],key_generation=ctx['key_generation'])
    def cancel(ctx):
        before=get()['pending']
        assert before['version']==ctx['pending']['version']
        result=api('POST',path,token,dict(action='cancel',version=ctx['pending']['version']))
        assert result['pending']['reason']==before['reason'],'Clearing retains the latest recovery cause, including a claimant receipt newer than this window'
        return result

    api('GET',path,expected=401)
    api('GET',path,stranger['token'],expected=404)
    api('GET',path,member['token'],expected=404)
    for subset in (['view','launch','export_cookies'],['view','launch','manage_site_data'],['view','export_cookies','manage_site_data']):
        permissions(subset)
        api('GET',path,member['token'],expected=403)
    permissions(rights)
    ctx=get(member['token'])
    assert ctx['profile_id']==profile and ctx['open'] is False and ctx['pending'] is None
    assert ctx['chromium'] is (core_version is None)
    submission=stage(ctx)
    api('POST',path,member['token'],{**submission,'cookies':['must-never-reach-server']},422)
    api('POST',path,member['token'],{**submission,'count':10001},400)
    api('POST',path,member['token'],{**submission,'wrapped_dek':'malformed'},400)
    api('POST',path,member['token'],{**submission,'expected_revision':ctx['identity_revision']+1},409)
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        saved=list(pool.map(lambda _:api('POST',path,member['token'],submission),range(8)))
    assert {row['pending']['version'] for row in saved}=={submission['version']}
    assert all('payload' not in row['pending'] for row in saved)
    assert saved[0]['pending']['state']=='queued'
    peer=api('POST',f'/v1/projects/{project}/profiles',token,{**identity,'name':'Version collision peer'})['id']
    peer_path=f'/v1/profiles/{peer}/pending-cookies'
    peer_ctx=api('GET',peer_path,token)
    api('POST',peer_path,token,{**stage(peer_ctx),'version':submission['version']},409)
    assert api('GET',peer_path,token)['pending'] is None,'Cross-profile version reuse never corrupts key-rotation addressing'
    assert sql(f"SELECT count(*) FROM profile_locks WHERE profile_id='{profile}';")=='0','Offline save never creates a launch lease'
    api('POST',path,stranger['token'],submission,404)
    api('POST',path,member['token'],{**submission,'count':1},409)
    api('POST',path,token,dict(action='cancel',version=str(uuid.uuid4())),409)
    api('POST',path,token,stage(get()),409)
    held=lock(member['token'])
    active=get()
    api('POST',path,token,claim(active,held),409)
    api('POST',path,member['token'],{**claim(active,held),'lock_token':'different-lease'},409)
    api('POST',path,member['token'],{**claim(active,held),'binding':'0'*64},409)
    taken=api('POST',path,member['token'],claim(active,held))
    assert taken['pending']['state']=='applying' and taken['pending']['payload']==submission['payload']
    assert 'payload' not in get()['pending']
    api('POST',path,member['token'],claim(active,held),409)
    check=dict(action='check',version=submission['version'],lock_token=held)
    checked=api('POST',path,member['token'],check)
    assert checked['pending']['state']=='applying'
    assert not checked['pending']['summary'] and not checked['pending']['wrapped_dek'],'Per-batch authority never retransfers the encrypted selection'
    api('POST',path,token,dict(action='cancel',version=submission['version']),409)
    replacement=lock(token,True)
    recovered=api('POST',path,member['token'],check)
    assert recovered['pending']['state']=='needs_review' and recovered['pending']['reason']=='ck.outcomeUnknown'
    assert sql(f"SELECT payload IS NULL FROM profile_cookie_pending WHERE profile_id='{profile}';")=='t'
    api('POST',path,member['token'],dict(action='finish',version=submission['version'],lock_token=held,state='applied',summary=submission['summary']),409)
    unlock(replacement)
    cancel(get())

    # Annotation changes after saving retain the queue. Actual fingerprint
    # changes invalidate it, even when a stale client still holds its preview.
    initial=get()
    submission=stage(initial)
    api('POST',path,member['token'],submission)
    api('PATCH',f'/v1/profiles/{profile}',token,{**identity,'name':'Renamed only'})
    assert get()['pending']['state']=='queued'
    api('PATCH',f'/v1/profiles/{profile}',token,{**identity,'name':'Renamed only','timezone':'Europe/Berlin'})
    invalid=get()
    assert invalid['pending']['state']=='needs_review' and invalid['pending']['reason']=='cp.invalidated'
    cancel(invalid)
    api('POST',path,member['token'],stage(initial),409)
    ctx=get()
    submission=stage(ctx)
    api('POST',path,member['token'],submission)
    permissions(['view','launch','export_cookies'])
    api('GET',path,member['token'],expected=403)
    denied=get()
    assert denied['pending']['state']=='needs_review' and denied['pending']['reason']=='ck.accessChanged'
    permissions(rights)
    cancel(denied)

    # A launcher may not continue a selection whose submitter lost rights.
    submission=stage(get())
    api('POST',path,member['token'],submission)
    held=lock()
    api('POST',path,token,claim(get(),held))
    permissions(['view','launch'])
    denied=api('POST',path,token,dict(action='check',version=submission['version'],lock_token=held))
    assert denied['pending']['state']=='needs_review' and denied['pending']['reason']=='ck.accessChanged'
    api('POST',path,token,dict(action='finish',version=submission['version'],lock_token=held,state='applied',summary=submission['summary']),409)
    recorded=api('POST',path,token,dict(action='finish',version=submission['version'],lock_token=held,state='needs_review',summary=submission['summary']))
    assert recorded['pending']['state']=='needs_review' and recorded['pending']['reason'] is None,'The same live claimant can retain a masked partial receipt without restoring write authority'
    unlock(held)
    permissions(rights)
    cancel(denied)

    submission=stage(get())
    api('POST',path,token,submission)
    held=lock()
    api('POST',path,token,claim(get(),held))
    sql(f"UPDATE profile_locks SET expires_at=clock_timestamp()-interval '1 second' WHERE profile_id='{profile}';")
    expired=get()
    assert expired['pending']['state']=='needs_review'
    api('POST',f'/v1/profiles/{profile}/lock/heartbeat',token,dict(lock_token=held),409)
    cancel(expired)

    # Successful finish erases the payload, persists only encrypted scope and
    # does not turn a replayed original stage into a new import.
    submission=stage(get())
    api('POST',path,token,submission)
    held=lock()
    api('POST',path,token,claim(get(),held))
    done=api('POST',path,token,dict(action='finish',version=submission['version'],lock_token=held,state='applied',summary=submission['summary']))
    assert done['pending']['state']=='applied' and 'payload' not in done['pending']
    unlock(held)
    assert api('POST',path,token,submission)['pending']['state']=='applied'
    assert sql(f"SELECT payload IS NULL FROM profile_cookie_pending WHERE profile_id='{profile}';")=='t'
    assert sql("SELECT relrowsecurity AND relforcerowsecurity FROM pg_class WHERE relname='profile_cookie_pending';")=='t'
    assert sql("BEGIN; DROP TABLE profile_cookie_pending; ROLLBACK; SELECT count(*) FROM profile_cookie_pending;")=='1'

    # Rotation must enumerate/re-wrap queued selections and encrypted receipts;
    # an old administrator client must not silently retire their wrapping key.
    submission=stage(get())
    api('POST',path,token,submission)
    material=api('GET','/v1/org/rotation',token)
    rotation=dict(generation=material['generation'],members=[dict(user_id=m['user_id'],wrapped_ork=base64.b64encode(b'n'*104).decode()) for m in material['members']],
        proxies=[dict(id=p['id'],wrapped_dek='03'*72) for p in material['proxies'] if p.get('wrapped_dek')],
        cookie_keys=[dict(profile_id=p['id'],wrapped_cookie_key='04'*72) for p in material['profiles']],bundles=[],credentials=[],shares=[],pending_cookies=[])
    api('POST','/v1/org/rotation',token,rotation,400)
    assert get()['key_generation']==material['generation'],'Missing queue key rolls the whole rotation back'
    rotation['pending_cookies']=[dict(id=p['id'],wrapped_dek=base64.b64encode(b'q'*72).decode()) for p in material['pending_cookies']]
    api('POST','/v1/org/rotation',token,rotation)
    rotated=get()
    assert rotated['pending']['state']=='queued' and rotated['pending']['key_generation']==rotated['key_generation']==material['generation']+1
    cancel(rotated)

    # Revoke a separately authenticated request while it is actually waiting
    # on the identity lock, not merely before its HTTP authentication runs.
    extra=api('POST','/v1/auth/login',body=dict(email='member@example.test',password='fixture-password-strong-enough'))['token']
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        # Hold until the observed revoke commits; a two-second sleep can expire
        # while Docker exec is still starting on a busy Windows host.
        barrier=pool.submit(sql,f"BEGIN; SELECT profile_identity_lock('{profile}'); SELECT pg_sleep(30) /* fury_cookie_pending_barrier */; COMMIT;")
        deadline=time.monotonic()+3
        while sql("SELECT EXISTS(SELECT 1 FROM pg_locks l JOIN pg_stat_activity a ON a.pid=l.pid WHERE l.locktype='advisory' AND l.granted AND a.query LIKE '%fury_cookie_pending_barrier%');")!='t':
            assert time.monotonic()<deadline,'Identity-lock barrier readiness'
            time.sleep(.05)
        waiting=pool.submit(lambda:api('GET',path,extra,expected=401))
        while sql("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE locktype='advisory' AND NOT granted);")!='t':
            assert time.monotonic()<deadline,'Request must actually wait on the shared identity lock'
            time.sleep(.05)
        digest=hashlib.sha256(extra.encode()).hexdigest()
        try:
            sql(f"DELETE FROM sessions WHERE token_hash=decode('{digest}','hex');")
        finally:
            assert sql("SELECT pg_cancel_backend(pid) FROM pg_stat_activity WHERE query LIKE '%fury_cookie_pending_barrier%' AND pid<>pg_backend_pid();")=='t'
            try:
                barrier.result(timeout=5)
            except AssertionError:
                pass  # ON_ERROR_STOP exits this deliberately cancelled owner.
            else:
                raise AssertionError('The barrier must still be held until the revoke is committed')
        waiting.result(timeout=5)
    assert sql(f"SET ROLE fury_fixture; SELECT set_config('app.user_id','{stranger['user_id']}',false); SELECT count(*) FROM profile_cookie_pending;").splitlines()[-1]=='0','Foreign DB identity sees no opaque record either'
    # Grant expiry must use wall time after a real lock wait, not the timestamp
    # at which this transaction began. Cover both sources of effective rights.
    for source in ['project','direct']:
        permissions(rights if source=='project' else [])
        if source=='direct':
            api('POST',f'/v1/profiles/{profile}/shares',token,dict(user_id=member['user_id'],permissions=rights,
                wrapped_key=base64.b64encode(bytes(range(32))).decode(),wrapped_proxy_key=None,expires_at=None))
        marker='fury_pending_expiring_'+source
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            barrier=pool.submit(sql,f"BEGIN; SELECT profile_identity_lock('{profile}'); SELECT pg_sleep(2) /* {marker} */; COMMIT;")
            deadline=time.monotonic()+3
            while sql(f"SELECT EXISTS(SELECT 1 FROM pg_locks l JOIN pg_stat_activity a ON a.pid=l.pid WHERE l.locktype='advisory' AND l.granted AND a.query LIKE '%{marker}%');")!='t':
                assert time.monotonic()<deadline
                time.sleep(.03)
            waiting=pool.submit(lambda:api('GET',path,member['token'],expected=(200,404)))
            while sql("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE locktype='advisory' AND NOT granted);")!='t':
                assert time.monotonic()<deadline
                time.sleep(.03)
            if source=='project':
                sql(f"UPDATE project_grants SET expires_at=clock_timestamp()+interval '200 milliseconds' WHERE project_id='{project}' AND user_id='{member['user_id']}';")
            else:
                sql(f"UPDATE profile_grants SET expires_at=clock_timestamp()+interval '200 milliseconds' WHERE profile_id='{profile}' AND user_id='{member['user_id']}';")
            status,_=waiting.result(timeout=5)
            barrier.result(timeout=5)
            assert status==404,f'Expired {source} grant after lock wait expected 404, received {status}'
        if source=='direct':
            api('DELETE',f'/v1/profiles/{profile}/shares/{member["user_id"]}',token)
    permissions(rights)
    api('DELETE',f'/v1/profiles/{profile}',token)
    api('GET',path,token,expected=404)
    api('DELETE',f'/v1/profiles/{profile}/purge',token)
    assert sql(f"SELECT count(*) FROM profile_cookie_pending WHERE profile_id='{profile}';")=='0','Permanent purge cascades only its own encrypted scope/receipt'
    assert any(row['id']==peer for row in api('GET',f'/v1/projects/{project}/profiles',token)),'The other environment survives queue purge'
    print(f'COOKIE_PENDING_TEAM_AUTHORITY_{"GECKO" if core_version else "CHROMIUM"}: PASS (real PG/RLS; current 4-right/tenant guards; 8-way stage CAS; zero offline launch lease; actor/exact-token/expired/replaced fences; bounded batch checks; submitter/session revoke and project/direct grant expiry after real lock waits; identity invalidation; interrupted no-replay; retained cancel receipt; atomic key rotation; purge and rollback)',flush=True)


def verify_cookie_access(api, owner, stranger, member, home, base, args):
    """Current rights + exact lease, optionally exercised by two real Agents."""
    helper=runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    token=owner['token']
    project=api('POST','/v1/projects',token,dict(name='Cookie authority fixture'))['id']
    proxy=api('POST','/v1/proxies',token,dict(name='Cookie proxy metadata',kind='http',host='HOST',port=8080,
        credentials_enc='01'*60,wrapped_dek='02'*60))['id']
    profile=api('POST',f'/v1/projects/{project}/profiles',token,dict(name='Cookie team environment',
        persona_id='win11-rtx4060-1920x1080',fp_seed='0123456789abcdef',timezone='Etc/UTC',languages=['en'],proxy_id=proxy))['id']
    access=f'/v1/profiles/{profile}/data-access'
    grant_path=f'/v1/projects/{project}/grants'
    def permissions(names):
        api('POST',grant_path,token,dict(user_id=member['user_id'],permissions=names,expires_at=None))
    def lock(actor,force=False):
        return api('POST',f'/v1/profiles/{profile}/lock',actor,dict(machine_id=str(uuid.uuid4()),machine_name='Cookie fixture',force=force))
    def unlock(actor,lease):
        api('POST',f'/v1/profiles/{profile}/unlock',actor,dict(lock_token=lease))
    base_rights=['view','launch','export_cookies']
    full_rights=[*base_rights,'manage_site_data']
    payload=dict(action='cookies_export',lock_token='fixture-not-a-valid-lease')
    api('POST',access,body=payload,expected=401)
    api('POST',access,stranger['token'],payload,404)
    api('POST',access,member['token'],payload,404)
    permissions(base_rights)
    held=lock(member['token'])
    payload['lock_token']=held['lock_token']
    permissions(['view','launch','read_site_activity'])
    assert api('POST',access,member['token'],{**payload,'action':'cookies_metadata'})['action']=='cookies_metadata'
    assert api('POST',access,member['token'],{**payload,'action':'site_activity'})['action']=='site_activity'
    api('POST',access,member['token'],payload,403)
    permissions(base_rights)
    assert api('POST',access,member['token'],payload)==dict(profile_id=profile,action='cookies_export')
    api('POST',access,member['token'],{**payload,'action':'site_activity'},403) # Cookie export does not grant activity
    api('POST',access,token,{**payload,'action':'site_activity'},409)
    api('POST',access,member['token'],{**payload,'action':'cookies_import'},403)
    api('POST',access,token,payload,409) # a different actor cannot borrow the lease
    api('POST',access,member['token'],{**payload,'lock_token':'wrong-lease'},409)
    api('POST',access,member['token'],{**payload,'action':'arbitrary_debugger'},422)
    api('POST',access,member['token'],{**payload,'cookies':'forbidden extra field'},422)
    permissions(full_rights)
    assert api('POST',access,member['token'],{**payload,'action':'cookies_import'})['profile_id']==profile
    permissions(['view','launch'])
    api('POST',access,member['token'],payload,403)
    assert api('POST',access,member['token'],{**payload,'action':'focus'})['action']=='focus'
    permissions(['view'])
    api('POST',access,member['token'],{**payload,'action':'focus'},403)
    permissions(full_rights)
    replacement=lock(token,True)
    api('POST',access,member['token'],payload,409)
    unlock(token,replacement['lock_token'])
    print('COOKIE_TEAM_ACCESS: PASS (real owner/member/foreign/no-grant; fresh import right; revoke; actor/token/force-lock fence; strict DTO)',flush=True)
    if not args.cookie_lifecycle:
        return
    # Keep Blob backing-store paths below Windows' legacy component limits.
    realm=home/'ca'
    realm.mkdir()
    active=[]
    agents=[]
    with contextlib.ExitStack() as stack:
        origin=stack.enter_context(helper['serve'](helper['origin']('203.0.113.42')))
        exit_proxy=stack.enter_context(helper['serve'](helper['proxy']('exit-user','exit-secret',{'check.invalid:80':origin.server_address})))
        exit_address='127.0.0.1:'+str(exit_proxy.server_address[1])
        front=stack.enter_context(helper['serve'](helper['proxy']('fixture-user','fixture-secret',{exit_address:exit_proxy.server_address})))
        api('PATCH',f'/v1/proxies/{proxy}',token,dict(name='Cookie proxy metadata',kind='http',host='127.0.0.1',port=exit_proxy.server_address[1]))
        try:
            for name in ['member','owner']:
                local=realm/name[0]
                local.mkdir()
                agent=helper['Agent'](args.agent.resolve(),args.core.resolve(),local)
                agents.append(agent)
                agent.start()
                agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],
                    username='fixture-user',password='fixture-secret'))
            member_agent,owner_agent=agents
            inline=dict(id=profile,project_id=None,name='Cookie team environment',notes='',tags=[],status='',
                persona_id='win11-rtx4060-1920x1080',fp_seed=int('0123456789abcdef',16),
                proxy_id=proxy,proxy=dict(id=proxy,name='Cookie fixture exit',kind='http',host='127.0.0.1',port=exit_proxy.server_address[1],
                    username='exit-user',password='exit-secret',last_country=None,last_ip=None,last_timezone=None,last_location=None,rotate_url=None,checker_url=None),
                timezone='Etc/UTC',languages=['en'],overrides={},start_urls=[],allow_no_proxy=False,last_opened_at=None)
            # Exercise the original team launch boundary before the broader
            # Cookie lifecycle; never infer process hardening from a lock reply.
            permissions(['view','launch'])
            held=lock(member['token'])
            request=dict(id=profile,profile=inline,server=dict(url=base,token=member['token']),
                lock_token=held['lock_token'],profile_key='01'*32,key_generation=held['spec'].get('key_generation'),
                headless=False,background=True,cdp=True)
            try:
                member_agent.call('profile.launch',{**request,'restrictions':dict(deny_cdp=False,lock_devtools=False,lock_data_export=False,wipe_on_exit=False,autofill_only=False)},error=True,code='err.cdpDenied')
                assert not (member_agent.home/'profiles'/profile).exists(),'Denied diagnostics never creates browser data'
                for missing in ('server','lock_token','profile_key','profile'):
                    member_agent.call('profile.launch',{key:value for key,value in request.items() if key!=missing},error=True,code='ck.accessChanged')
                member_agent.call('profile.launch',{**request,'profile':{**inline,'id':str(uuid.uuid4())}},error=True,code='ck.accessChanged')
                authority=dict(action='launch',lock_token=held['lock_token'])
                limited=api('POST',access,member['token'],authority)['launch_restrictions']
                assert all(limited.values()),'Current operator grant returns all restrictions'
                api('POST',access,token,authority,409)
                api('POST',access,stranger['token'],authority,404)
                api('POST',access,member['token'],{**authority,'lock_token':'wrong-lease'},409)
                permissions(['view'])
                member_agent.call('profile.launch',{**request,'cdp':False},error=True,code='ck.accessChanged')
                assert not (member_agent.home/'profiles'/profile).exists(),'Revoked launch never creates browser data'
                permissions(['view','launch'])
                retained=member_agent.home/'profiles'/profile/'retained-fixture'
                retained.parent.mkdir(parents=True)
                retained.write_bytes(b'UNCHANGED')
                before_routes=len(exit_proxy.targets)
                origin.check_delay=2
                try:
                    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                        changing=pool.submit(member_agent.call,'profile.launch',{**request,'cdp':False},error=True,code='ck.accessChanged')
                        deadline=time.monotonic()+10
                        while len(exit_proxy.targets)==before_routes:
                            assert not changing.done() and time.monotonic()<deadline,'Launch reaches its actual exit check before revocation'
                            time.sleep(.02)
                        permissions(['view'])
                        changing.result(timeout=15)
                finally:
                    origin.check_delay=0
                assert profile not in member_agent.call('status')['running'],'Revocation during launch prevents the browser process'
                assert retained.read_bytes()==b'UNCHANGED','A rejected in-flight launch preserves cached recovery data'
                permissions(['view','launch'])
                opened=member_agent.call('profile.launch',{**request,'cdp':False,'profile':{**inline,'start_urls':['http://check.invalid/browse']}})
                active.append((member_agent,member['token'],held['lock_token']))
                assert not any(key in opened for key in ('ws_endpoint','debug_port','bidi_endpoint','ws'))
                if os.name=='nt':
                    command=cmd(shutil.which('pwsh') or 'powershell','-NoProfile','-Command',f'(Get-CimInstance Win32_Process -Filter "ProcessId = {int(opened["pid"])}").CommandLine')
                else:
                    command=Path(f'/proc/{int(opened["pid"])}/cmdline').read_bytes().replace(b'\0',b' ').decode()
                assert '--fury-lock-devtools' in command and '--fury-lock-data-export' in command,'Actual restricted Chromium process has both hardening switches'
                assert '--remote-debugging-' not in command,'No debugging listener is requested for an operator'
                assert not (member_agent.home/'profiles'/profile/'DevToolsActivePort').exists()
                closed=member_agent.call('profile.stop',dict(id=profile))
                assert closed['forced'] is False and closed['uploaded_version']>=1,'Restricted browser closes normally and preserves encrypted handoff'
                active.clear()
            finally:
                if profile not in member_agent.call('status')['running']:
                    with contextlib.suppress(AssertionError):
                        unlock(member['token'],held['lock_token'])
            permissions(full_rights)
            held=lock(member['token'])
            request={**request,'lock_token':held['lock_token'],'cdp':True,'headless':True}
            try:
                allowed=api('POST',access,member['token'],dict(action='launch',lock_token=held['lock_token']))['launch_restrictions']
                assert not any(allowed[name] for name in ('deny_cdp','lock_devtools','lock_data_export'))
                replacement=lock(token,True)
                try:
                    member_agent.call('profile.launch',request,error=True,code='ck.accessChanged')
                finally:
                    unlock(token,replacement['lock_token'])
            finally:
                with contextlib.suppress(AssertionError):
                    unlock(member['token'],held['lock_token'])
            assert all(not agent.call('profiles.list') for agent in agents),'Team launch never writes local inventory'
            print('TEAM_LAUNCH_RESTRICTIONS: PASS (actual PG/current grant+actor+lease; spoofed flags ignored; denied debug/incomplete context/revoked/stolen lease; revoke during real exit lookup; cached data retained; real Chromium hardening switches; no listener; normal close and encrypted push)',flush=True)
            if getattr(args,'launch_restrictions_only',False):
                return
            def launch(agent,actor,cdp=True):
                held=lock(actor)
                try:
                    opened=agent.call('profile.launch',dict(id=profile,profile=inline,server=dict(url=base,token=actor),
                        lock_token=held['lock_token'],profile_key='01'*32,key_generation=held['spec'].get('key_generation'),
                        has_pending_cookies=held.get('has_pending_cookies',False),cdp=cdp,headless=True))
                except BaseException:
                    unlock(actor,held['lock_token'])
                    raise
                active.append((agent,actor,held['lock_token']))
                return opened
            member_opened=launch(member_agent,member['token'])
            transport=runpy.run_path(str(Path(__file__).with_name('verify-local-api.py')))
            compatibility_port=transport['free_port']()
            member_agent.call('localApi.settings.save',dict(compatibility_enabled=True,compatibility_port=compatibility_port))
            local_token=member_agent.call('localApi.tokens.create',dict(name='Team cache boundary',scopes=['sites:clear']))['token']
            runpy.run_path(str(Path(__file__).with_name('verify-backup.py')))['wait'](lambda:member_agent.call('localApi.settings.get')['compatibility_listener']['state']=='listening','Team cache local listener',8)
            cache_input=dict(profile_id=profile,origin='http://check.invalid',type='local_storage',action='preview')
            status,_,denied=transport['api'](compatibility_port,local_token,'POST','/api/v2/browser-profile/delete-cache',cache_input)
            assert status==200 and denied['data']['state']=='blocked'
            assert denied['data']['results'][0]['status']==404 and denied['data']['results'][0]['code']=='api.resourceNotFound'
            assert profile in member_agent.call('status')['running'],'A local cache Token never stops or takes control of a team run'
            print('COMPATIBILITY_CACHE_TEAM_BOUNDARY: PASS (actual PG/team lease and running browser; local sites:clear Token rejected per item without exposing or controlling team data)',flush=True)
            cookie=dict(name='ew_team',value='fixture-team-value',domain='check.invalid',path='/',
                expires=int(time.time())+3600,httpOnly=True,secure=False,sameSite='Lax')
            member_agent.call('profile.cookies.export',dict(id=profile),error=True,code='ck.accessChanged')
            member_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=token)),error=True,code='ck.accessChanged')
            assert member_agent.call('profile.cookies.import',dict(id=profile,cookies=[cookie],server=dict(url=base,token=member['token'])))['imported']==1
            def manage(operation, error=False, code=None):
                return member_agent.call('profile.cookies.manage',dict(id=profile,request_id=str(uuid.uuid4()),operation=operation,
                    server=dict(url=base,token=member['token'])),error=error,code=code)
            permissions(['view','launch','read_site_activity'])
            def activity(request,actor=member['token'],error=False,code=None):
                return member_agent.call('profile.sites',dict(id=profile,server=dict(url=base,token=actor),request=request),error=error,code=code)
            snapshot=activity(dict(action='read',request_id=str(uuid.uuid4()),days=None))
            assert snapshot['current_tabs']>=1 and snapshot['tabs_state']=='observed'
            activity(dict(action='page',snapshot=snapshot['snapshot'],kind='tabs'),actor=token,error=True,code='ck.accessChanged')
            permissions(base_rights) # ExportCookies alone must not disclose history
            activity(dict(action='page',snapshot=snapshot['snapshot'],kind='tabs'),error=True,code='ck.accessChanged')
            permissions(['view','launch','read_site_activity'])
            assert activity(dict(action='page',snapshot=snapshot['snapshot'],kind='tabs'))['total']>=1
            activity(dict(action='close',snapshot=snapshot['snapshot']))
            print('ACTIVITY_TEAM_MANAGED: PASS (actual narrow read right without Cookie export; live tabs; wrong actor and revoked activity right reject retained snapshot; current lease rechecked)',flush=True)
            import_input=dict(text='Cookie: imported_team=TEAM_IMPORT_SECRET',target='http://check.invalid/')
            import_plan=dict(action='import_preview',input=import_input)
            manage(import_plan,error=True,code='ck.accessChanged')
            permissions(full_rights)
            prepared=manage(import_plan)
            assert prepared['ready']==[1] and 'TEAM_IMPORT_SECRET' not in json.dumps(prepared)
            parsed=api('POST','/v1/cookies/parse',token,dict(text='Cookie: parser_a=PARSE_SECRET',target='http://check.invalid/'))
            assert parsed['cookies'][0]['session'] is True and 'expires' not in parsed['cookies'][0]
            api('POST','/v1/cookies/parse',None,dict(text='x=y',target='http://check.invalid/'),401)
            permissions(['view','launch','export_cookies'])
            manage(dict(action='import_apply',input=import_input,token=prepared['token'],selected=[1]),error=True,code='ck.accessChanged')
            permissions(full_rights)
            imported=manage(dict(action='import_apply',input=import_input,token=prepared['token'],selected=[1]))
            assert imported['applied']==1
            export_scope=dict(kind='all')
            export_plan=manage(dict(action='export_preview',scope=export_scope,format='json'))
            assert 'TEAM_IMPORT_SECRET' not in json.dumps(export_plan)
            export_command=dict(action='export_read',scope=export_scope,format='json',token=export_plan['token'],ack=True)
            assert any(c['name']=='imported_team' for c in json.loads(manage(export_command)['text']))
            member_agent.call('profile.cookies.import',dict(id=profile,cookies=[dict(name='cleanup_only',value='CLEANUP_TEAM_SECRET',domain='cleanup.invalid',path='/')],server=dict(url=base,token=member['token'])))
            site_input=dict(origin='http://cleanup.invalid/',cookies=True,local_storage=False,shared_cookies=False,partitioned_cookies=False)
            permissions(['view','launch','export_cookies'])
            manage(dict(action='site_plan',input=site_input),error=True,code='ck.accessChanged')
            permissions(['view','launch','manage_site_data'])
            site_plan=manage(dict(action='site_plan',input=site_input))
            assert site_plan['cookies']==1 and 'CLEANUP_TEAM_SECRET' not in json.dumps(site_plan)
            site_apply=dict(action='site_apply',input=site_input,token=site_plan['token'],ack=True)
            permissions(['view','launch','export_cookies'])
            manage(site_apply,error=True,code='ck.accessChanged')
            permissions(['view','launch','manage_site_data'])
            cleared=manage(site_apply)
            assert cleared['state']=='applied' and cleared['results'][0]['remaining']==0
            offline=runpy.run_path(str(Path(__file__).with_name('verify-site-data.py')))
            import http.server
            site_server=stack.enter_context(helper['serve'](http.server.ThreadingHTTPServer(('127.0.0.1',0),offline['Origin'])))
            with contextlib.closing(offline['WS'](member_opened['ws_endpoint'])) as client:
                url=f"http://a.site.localhost:{site_server.server_address[1]}/"
                target,session=offline['page'](client,url)
                offline['seed_offline'](client,session,'TEAM_OFFLINE_SECRET')
                data_input=dict(origin=url,cookies=False,local_storage=False,indexed_db=True,cache_storage=True)
                data_plan=manage(dict(action='site_plan',input=data_input))
                assert data_plan['indexed_db']==1 and data_plan['cache_storage']==1 and 'SECRET' not in json.dumps(data_plan)
                command=dict(action='site_apply',input=data_input,token=data_plan['token'],ack=True)
                permissions(['view','launch','export_cookies'])
                manage(command,error=True,code='ck.accessChanged')
                assert offline['read_offline'](client,session)==dict(db='TEAM_OFFLINE_SECRET',cache='TEAM_OFFLINE_SECRET')
                permissions(['view','launch','manage_site_data'])
                assert manage(command)['state']=='applied'
                assert offline['read_offline'](client,session)==dict(db=None,cache=None)
                assert target in {t['targetId'] for t in client.call('Target.getTargets',{})['targetInfos']}
                client.call('Target.closeTarget',dict(targetId=target))
            print('SITE_OFFLINE_STORAGE_TEAM: PASS (real PG/current lease; manage-only signed content preview; revoked plan performs no writes; restored permission clears real IndexedDB/CacheStorage; independent readback and original page retained)',flush=True)
            manage(dict(action='get',id='unknown',revision='unknown',reveal=True),error=True,code='ck.accessChanged')
            permissions(full_rights)
            assert not any(c['name']=='cleanup_only' for c in member_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=member['token'])))['cookies'])
            print('SITE_CLEANUP_TEAM: PASS (real PG/current lease; export-only denied; manage-only masked preview and exact delete without secret export; revoked plan denied; independent browser data readback)',flush=True)
            permissions(['view','launch','read_site_activity'])
            manage(export_command,error=True,code='ck.accessChanged')
            manage(dict(action='export_preview',scope=export_scope,format='json'),error=True,code='ck.accessChanged')
            print('COOKIE_EXPORT_TEAM: PASS (actual managed JSON readback under current lease; masked preview; export-right revocation blocks preview and existing-token reads)',flush=True)
            print('COOKIE_IMPORT_TEAM: PASS (actual parser auth; current narrow rights deny import preview/apply; explicit import rights read back one session Cookie; no value in preview)',flush=True)
            metadata=manage(dict(action='list'))
            assert metadata['records'] and all('value' not in row['cookie'] for row in metadata['records'])
            observed=next(row for row in metadata['records'] if row['cookie']['name']=='ew_team')
            manage(dict(action='get',id=observed['id'],revision=observed['revision'],reveal=True),error=True,code='ck.accessChanged')
            manage(dict(action='delete',targets=[dict(id=observed['id'],revision=observed['revision'])]),error=True,code='ck.accessChanged')
            permissions(full_rights)
            edited=manage(dict(action='update',id=observed['id'],revision=observed['revision'],cookie={**cookie,'value':'fixture-team-edited'}))
            assert edited['state']=='applied'
            assert manage(dict(action='update',id=edited['record']['id'],revision=edited['record']['revision'],cookie=cookie))['state']=='applied'
            print('COOKIE_TEAM_MANAGER: PASS (metadata-only right reads no values; reveal/delete denied; explicit write right edits and reads back actual cookie)',flush=True)
            permissions(base_rights)
            member_agent.call('profile.cookies.import',dict(id=profile,cookies=[{**cookie,'value':'must-not-apply'}],server=dict(url=base,token=member['token'])),
                              error=True,code='ck.accessChanged')
            rows=member_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=member['token'])))['cookies']
            assert any(c['name']=='ew_team' and c['value']=='fixture-team-value' for c in rows)
            permissions(['view','launch'])
            member_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=member['token'])),error=True,code='ck.accessChanged')
            focus_args=dict(id=profile,server=dict(url=base,token=member['token']))
            assert member_agent.call('profile.focus',focus_args)['state']=='headless','Focus needs Launch, not Cookie export or full CDP'
            member_agent.call('profile.focus',dict(id=profile),error=True,code='focus.denied')
            member_agent.call('profile.focus',{**focus_args,'server':dict(url=base,token=token)},error=True,code='focus.denied')
            permissions(['view'])
            member_agent.call('profile.focus',focus_args,error=True,code='focus.denied')
            permissions(['view','launch'])
            assert profile in member_agent.call('status')['running'],'Revocation stops the data action, not the user browser'
            permissions(full_rights)
            member_agent.call('profile.stop',dict(id=profile))
            active.clear()
            launch(owner_agent,token)
            rows=owner_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=token)))['cookies']
            assert any(c['name']=='ew_team' and c['value']=='fixture-team-value' for c in rows),'Normal team push/pull preserves the actual cookie'
            owner_agent.call('profile.stop',dict(id=profile))
            active.clear()
            launch(member_agent,member['token'])
            replacement=lock(token,True)
            member_agent.call('profile.focus',dict(id=profile,server=dict(url=base,token=member['token'])),error=True,code='focus.denied')
            member_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=member['token'])),error=True,code='ck.accessChanged')
            # Old lock cannot upload, but normal close still retains local data.
            member_agent.call('profile.stop',dict(id=profile),error=True)
            active.clear()
            unlock(token,replacement['lock_token'])
            assert all(not agent.call('profiles.list') for agent in agents),'Team records never enter local inventory'
            print('COOKIE_TEAM_MANAGED: PASS (two actual Agents; fresh rights gate real writes/reads; revoke; normal encrypted handoff; force-lock loss; no local inventory)',flush=True)
            def pending(agent,actor,operation,key='01'*32,code=None,request=None):
                generation=api('GET',f'/v1/profiles/{profile}/pending-cookies',token)['key_generation']
                return agent.call('profile.cookies.pending',dict(id=profile,server=dict(url=base,token=actor),profile_key=key,
                    key_generation=generation,request_id=request or str(uuid.uuid4()),operation=operation),error=code is not None,code=code)
            def inspect(agent=owner_agent,actor=token,key='01'*32):
                return pending(agent,actor,dict(action='inspect'),key=key)['pending']
            def prepare():
                input=dict(text=json.dumps([dict(name='next_team',value='TEAM_PENDING_SECRET_OLD',domain='check.invalid',path='/',expires=int(time.time())+3600),
                    dict(name='next_team',value='TEAM_PENDING_SECRET_SELECTED',domain='check.invalid',path='/',expires=int(time.time())+3600),
                    dict(name='not_selected',value='TEAM_PENDING_SECRET_UNSELECTED',domain='other.invalid',path='/',expires=int(time.time())+3600)]),target='')
                preview=pending(member_agent,member['token'],dict(action='preview',input=input))
                assert preview['ready']==[2,3] and 'TEAM_PENDING_SECRET' not in json.dumps(preview)
                return dict(action='stage',input=input,token=preview['token'],selected=[2],ack=True)
            def clear(record=None):
                record=record or inspect()
                return pending(owner_agent,token,dict(action='cancel',version=record['version']))['pending']
            permissions(full_rights)
            assert inspect() is None
            before_targets=list(front.targets)
            command=prepare()
            request=str(uuid.uuid4())
            queued=pending(member_agent,member['token'],command,request=request)['pending']
            pending(member_agent,member['token'],command,request=request,code='ck.alreadyHandled')
            assert queued['total']==1 and queued['rows'][0]['index']==2
            assert list(front.targets)==before_targets and not any(agent.call('status')['running'] for agent in agents),'Offline stage does not probe a proxy or start a browser'
            assert inspect()['version']==queued['version'] and inspect()['rows'][0]['cookie']['name']=='next_team','Second client decrypts the masked scope'
            unreadable=inspect(key='02'*32)
            assert unreadable['outcome']['reason']=='cp.unreadable' and not unreadable['rows']
            assert all('TEAM_PENDING_SECRET' not in json.dumps(row) for row in (queued,inspect(),unreadable))
            for agent in agents:
                with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as db:
                    assert db.execute("SELECT count(*) FROM agent_settings WHERE key LIKE 'cookie_pending:%'").fetchone()[0]==0,'Team queue is not a same-ID local vault record'
            clear(queued)
            command=prepare()
            queued=pending(member_agent,member['token'],command)['pending']
            pending(owner_agent,token,dict(action='cancel',version=unreadable['version']),code='cp.changed')
            member_agent.stop()
            member_agent.start()
            assert inspect(member_agent,member['token'])['version']==queued['version'],'Server queue survives submitting Agent restart'
            opened=launch(owner_agent,token,cdp=False)
            assert 'ws_endpoint' not in opened and 'debug_port' not in opened,'Internal pending channel stays private'
            completed=inspect()
            assert completed['state']=='applied' and completed['outcome']['applied']==1
            assert completed['outcome']['results']==[dict(index=2,state='applied')]
            rows=owner_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=token)))['cookies']
            assert next(c['value'] for c in rows if c['name']=='next_team')=='TEAM_PENDING_SECRET_SELECTED'
            assert not any(c['name']=='not_selected' for c in rows)
            assert next(c['value'] for c in rows if c['name']=='ew_team')=='fixture-team-value','Unrelated existing Cookie survives'
            changed=dict(name='next_team',value='TEAM_PENDING_SECRET_LATER_EDIT',domain='check.invalid',path='/',expires=int(time.time())+3600)
            owner_agent.call('profile.cookies.import',dict(id=profile,server=dict(url=base,token=token),cookies=[changed]))
            owner_agent.call('profile.stop',dict(id=profile))
            active.clear()
            launch(member_agent,member['token'])
            rows=member_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=member['token'])))['cookies']
            assert next(c['value'] for c in rows if c['name']=='next_team')=='TEAM_PENDING_SECRET_LATER_EDIT','Applied queue never replays over later work; encrypted bundle reaches independent client'
            member_agent.call('profile.stop',dict(id=profile))
            active.clear()
            command=prepare()
            permissions(base_rights)
            pending(member_agent,member['token'],command,code='ck.accessChanged')
            permissions(full_rights)
            queued=pending(member_agent,member['token'],command)['pending']
            permissions(base_rights)
            held=lock(token)
            owner_agent.call('profile.launch',dict(id=profile,profile=inline,server=dict(url=base,token=token),lock_token=held['lock_token'],
                profile_key='01'*32,key_generation=held['spec']['key_generation'],has_pending_cookies=held['has_pending_cookies'],headless=True),error=True,code='cp.needsReview')
            unlock(token,held['lock_token'])
            assert not owner_agent.call('status')['running'] and inspect()['state']=='needs_review'
            permissions(full_rights)
            clear()
            # A claimed payload with no confirmed writer is not an instruction
            # to import it again after a later launch lease takes over.
            command=prepare()
            queued=pending(member_agent,member['token'],command)['pending']
            held=lock(token)
            ctx=api('GET',f'/v1/profiles/{profile}/pending-cookies',token)
            claimed=api('POST',f'/v1/profiles/{profile}/pending-cookies',token,dict(action='claim',version=queued['version'],
                lock_token=held['lock_token'],binding=ctx['binding'],key_generation=ctx['key_generation']))
            assert 'payload' in claimed['pending']
            unlock(token,held['lock_token'])
            assert inspect()['state']=='needs_review'
            clear()
            launch(owner_agent,token)
            rows=owner_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=token)))['cookies']
            assert next(c['value'] for c in rows if c['name']=='next_team')=='TEAM_PENDING_SECRET_LATER_EDIT'
            owner_agent.call('profile.stop',dict(id=profile))
            active.clear()
            bulk=dict(text=json.dumps([dict(name='pending_partial_'+str(n),value='TEAM_PENDING_PARTIAL_SECRET',domain=f'b{n}.invalid',path='/',expires=int(time.time())+3600) for n in range(500)]),target='')
            plan=pending(member_agent,member['token'],dict(action='preview',input=bulk))
            partial=pending(member_agent,member['token'],dict(action='stage',input=bulk,token=plan['token'],selected=plan['ready'],ack=True))['pending']
            held=lock(token)
            def partial_start():
                try:
                    owner_agent.call('profile.launch',dict(id=profile,profile=inline,server=dict(url=base,token=token),lock_token=held['lock_token'],
                        profile_key='01'*32,key_generation=held['spec']['key_generation'],has_pending_cookies=True,headless=True),error=True,code='cp.needsReview')
                finally:
                    unlock(token,held['lock_token'])
            with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                applying=pool.submit(partial_start)
                deadline=time.monotonic()+30
                while profile not in owner_agent.call('status')['running']:
                    assert not applying.done(),'Bulk startup must reach its actual browser'
                    assert time.monotonic()<deadline
                    time.sleep(.05)
                endpoint=(owner_agent.home/'profiles'/profile/'DevToolsActivePort').read_text().splitlines()
                ws_type=runpy.run_path(str(Path(__file__).resolve().parents[1]/'core/verify/cdp.py'))['WS']
                with contextlib.closing(ws_type(f'ws://127.0.0.1:{endpoint[0]}{endpoint[1]}')) as browser:
                    while not any(c['name'].startswith('pending_partial_') for c in browser.call('Storage.getCookies',{})['cookies']):
                        assert not applying.done(),'Observe a real first batch before revocation'
                        assert time.monotonic()<deadline
                        time.sleep(.01)
                    permissions(base_rights)
                applying.result(timeout=30)
            result=inspect()
            outcome=result['outcome']
            assert result['version']==partial['version'] and result['state']=='needs_review'
            assert 0<outcome['applied']<500 and outcome['not_run']>0 and outcome['applied']+outcome['failed']+outcome['not_run']==500
            assert 'TEAM_PENDING_PARTIAL_SECRET' not in json.dumps(result)
            permissions(full_rights)
            clear()
            launch(owner_agent,token)
            rows=owner_agent.call('profile.cookies.export',dict(id=profile,server=dict(url=base,token=token)))['cookies']
            assert sum(c['name'].startswith('pending_partial_') for c in rows)==outcome['applied'],'Persisted partial counts match independent browser data after normal encrypted handoff'
            owner_agent.call('profile.stop',dict(id=profile))
            active.clear()
            assert all(not agent.call('profiles.list') for agent in agents)
            print('COOKIE_PENDING_TEAM_RUNTIME: PASS (two real Agents/Chromium; zero offline proxy/browser calls; current rights; selected-row encryption; wrong key masking; shared version/cancel; submitting Agent restart; normal-start claim/write/readback; private protocol; no repeat; actual encrypted bundle handoff; peer preservation; revoke during actual batches with retained matching partial counts; interrupted no-replay)',flush=True)
            if getattr(args,'gecko_root',None):
                runpy.run_path(str(Path(__file__).with_name('verify-gecko-team.py')))['verify'](api,owner,member,home,base,args)
        except BaseException:
            for agent in agents:
                if agent.log:
                    agent.log.flush()
                source=agent.home/'runtime.log'
                if source.exists():
                    Path('dist-win',f'cookie-team-{agent.home.name}-runtime.log').write_bytes(source.read_bytes())
            raise
        finally:
            for agent,actor,lease in active:
                with contextlib.suppress(Exception):
                    agent.call('profile.stop',dict(id=profile))
                with contextlib.suppress(Exception):
                    unlock(actor,lease)
            for agent in agents:
                # A failed deny assertion may have opened a browser before
                # the expected-success branch registers its active lease.
                with contextlib.suppress(Exception):
                    for running in agent.call('status')['running']:
                        with contextlib.suppress(Exception):
                            agent.call('profile.stop',dict(id=running))
                agent.stop()


def verify_groups(api,owner,stranger,member):
    token=owner['token']
    actor=member['token']
    project=api('POST','/v1/projects',token,dict(name='Business groups fixture'))['id']
    other=api('POST','/v1/projects',token,dict(name='Other group scope'))['id']
    path=f'/v1/projects/{project}/groups'
    proxy=api('POST','/v1/proxies',token,dict(name='Group metadata proxy',kind='http',host='HOST',port=8080,credentials_enc='01'*60,wrapped_dek='02'*60))['id']
    def profile(project,name):
        return api('POST',f'/v1/projects/{project}/profiles',token,dict(name=name,persona_id='win11-rtx4060-1920x1080',fp_seed='0123456789abcdef',timezone='Etc/UTC',languages=['en'],proxy_id=proxy))['id']
    one,two,foreign=profile(project,'One'),profile(project,'Two'),profile(other,'Foreign')
    def grant(perms):
        api('POST',f'/v1/projects/{project}/grants',token,dict(user_id=member['user_id'],permissions=perms,expires_at=None))
    def change(change,who=token,expected=200,revision=None):
        current=api('GET',path,token)
        return api('POST',path,who,dict(expected_revision=current['revision'] if revision is None else revision,change=change),expected)
    api('GET',path,expected=401)
    api('GET',path,stranger['token'],expected=404)
    api('GET',path,actor,expected=404)
    grant(['view'])
    assert len(api('GET',path,actor)['members'])==2
    change(dict(action='create',name='Denied'),actor,403)
    grant(['view','manage_groups'])
    created=change(dict(action='create',name='  US   运营 '),actor)
    group=created['groups'][0]['id']
    assert created['groups'][0]['name']=='US 运营'
    assert api('GET',path,actor)==created
    change(dict(action='create',name='us 运营'),expected=409)
    change(dict(action='create',name='stale'),revision=created['revision']-1,expected=409)
    change(dict(action='assign',profile_ids=[one],group_id=group),actor,403)
    grant(['view','manage_groups','edit_profile'])
    before=api('GET',path,token)
    change(dict(action='assign',profile_ids=[one,foreign],group_id=group),actor,404)
    assert api('GET',path,token)==before,'Mixed invalid batches are atomic'
    assigned=change(dict(action='assign',profile_ids=[one,two],group_id=group),actor)
    assert assigned['groups'][0]['profile_count']==2 and all(m['group_id']==group for m in assigned['members'])
    renamed=change(dict(action='rename',id=group,name='Daily'),actor)
    assert renamed['members']==assigned['members'],'Rename preserves ranks'
    grant(['view','manage_groups'])
    identities=api('GET',f'/v1/projects/{project}/profiles',token)
    ordered=change(dict(action='reorder_profiles',profile_ids=[two],group_id=group,previous_id=None,next_id=one),actor)
    assert [m['profile_id'] for m in ordered['members']]==[two,one]
    assert identities==api('GET',f'/v1/projects/{project}/profiles',token),'Reordering never edits browser identity'
    latest=api('GET',path,token)
    stale=change(dict(action='reorder_profiles',profile_ids=[one],group_id=group,previous_id=None,next_id=two),actor,409,renamed['revision'])
    assert stale['current_revision']==latest['revision']
    change(dict(action='reorder_profiles',profile_ids=[one],group_id=group,previous_id=two,next_id=two),actor,400)
    extra=change(dict(action='create',name='Order anchor'),actor)
    anchor=next(g['id'] for g in extra['groups'] if g['name']=='Order anchor')
    ordered=change(dict(action='reorder_group',id=anchor,previous_id=None,next_id=group),actor)
    assert ordered['groups'][0]['id']==anchor
    assert api('GET',path,actor)==ordered,'Independent caller reads the shared rank sequence'
    change(dict(action='assign',profile_ids=[one],group_id=anchor),actor,403)
    revision=ordered['revision']
    def competing_edit(name):
        return change(dict(action='create',name=name),expected=(200,409),revision=revision)
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        results=list(pool.map(competing_edit,['Concurrent one','Concurrent two']))
    assert sorted(status for status,_ in results)==[200,409],'Exactly one revision winner'
    # A direct profile edit grant adds to the project grant, as it does for
    # normal profile editing. Grouping must not silently drop that permission.
    grant(['view','manage_groups'])
    api('POST',f'/v1/profiles/{one}/shares',token,dict(user_id=member['user_id'],permissions=['view','edit_profile'],wrapped_key=base64.b64encode(bytes(range(32))).decode(),wrapped_proxy_key=None,expires_at=None))
    direct=change(dict(action='create',name='Direct edit target'),actor)
    target=next(g['id'] for g in direct['groups'] if g['name']=='Direct edit target')
    change(dict(action='assign',profile_ids=[one],group_id=target),actor)
    before=api('GET',path,token)
    change(dict(action='assign',profile_ids=[one,two],group_id=None),actor,403)
    assert api('GET',path,token)==before,'A later denied member rolls back all assignments'
    # Deleting only the business group never requires deleting its profiles.
    removed=change(dict(action='delete',id=group),actor)
    assert any(m['profile_id']==two and m['group_id'] is None for m in removed['members'])
    api('DELETE',f'/v1/profiles/{one}/shares/{member["user_id"]}',token)
    change(dict(action='assign',profile_ids=[one],group_id=None),actor,403)
    api('POST','/v1/profiles/move',token,dict(ids=[two],project_id=other))
    assert all(m['profile_id']!=two for m in api('GET',path,token)['members'])
    api('POST','/v1/profiles/move',token,dict(ids=[two],project_id=project))
    assert next(m for m in api('GET',path,token)['members'] if m['profile_id']==two)['group_id'] is None
    api('DELETE',f'/v1/profiles/{one}',token)
    snapshot=api('GET',path,token)
    assert all(m['profile_id']!=one for m in snapshot['members'])
    assert next(g for g in snapshot['groups'] if g['id']==target)['profile_count']==0
    grant(['view'])
    change(dict(action='delete',id=target),actor,403)
    change(dict(action='delete',id=target),stranger['token'],404)
    assert api('GET',path,token)==snapshot,'Denied edits never advance revisions'
    assert len(api('GET',f'/v1/projects/{project}/profiles',token))==1,'Groups preserve existing profiles'
    api('POST',path,token,dict(expected_revision=snapshot['revision'],change=dict(action='create',name='Invalid',permissions=['all'])),422)
    print('GROUPS_TEAM_SERVICE: PASS (real PG/API; scoped CRUD; exact counts; two-client CAS; project/direct edit rights; atomic denied batches; revoke; move/trash; profiles retained)',flush=True)
    print('GROUP_ORDER_TEAM: PASS (actual non-superuser RLS/API; group and profile neighbour ordering; rank-only right never changes membership/identity; current revision on conflict; independent readback)',flush=True)

    grant(['view','manage_groups'])
    ids=[]
    for index in range(5):
        created=change(dict(action='create',name='Tree '+str(index),parent_id=ids[-1] if ids else None),actor)
        ids.append(next(g['id'] for g in created['groups'] if g['name']=='Tree '+str(index)))
    assert api('GET',path,actor)==created
    before_profiles=api('GET',f'/v1/projects/{project}/profiles',token)
    before=api('GET',path,token)
    change(dict(action='move_group',id=ids[0],parent_id=ids[4]),actor,400)
    change(dict(action='create',name='Too deep',parent_id=ids[4]),actor,400)
    outside=api('POST',f'/v1/projects/{other}/groups',token,dict(expected_revision=api('GET',f'/v1/projects/{other}/groups',token)['revision'],change=dict(action='create',name='Other parent')))
    foreign_group=outside['groups'][0]['id']
    change(dict(action='move_group',id=ids[1],parent_id=foreign_group),actor,400)
    assert api('GET',path,token)==before
    child_sibling=change(dict(action='create',name='Tree sibling',parent_id=ids[0]),actor)
    sibling=next(g['id'] for g in child_sibling['groups'] if g['name']=='Tree sibling')
    change(dict(action='reorder_group',id=sibling,previous_id=None,next_id=ids[1]),actor)
    change(dict(action='reorder_group',id=sibling,previous_id=None,next_id=ids[0]),actor,409)
    moved=change(dict(action='move_group',id=ids[3],parent_id=None),actor)
    assert next(g for g in moved['groups'] if g['id']==ids[3])['parent_id'] is None
    assert next(g for g in moved['groups'] if g['id']==ids[4])['parent_id']==ids[3]
    legacy=change(dict(action='rename',id=ids[4],name='Old-client rename'),actor)
    assert next(g for g in legacy['groups'] if g['id']==ids[4])['parent_id']==ids[3]
    stale=legacy['revision']
    change(dict(action='rename',id=ids[0],name='Changed by other client'))
    change(dict(action='move_group',id=ids[3],parent_id=ids[0]),actor,409,stale)
    grant(['view'])
    locked=api('GET',path,token)
    change(dict(action='move_group',id=ids[3],parent_id=ids[0]),actor,403)
    change(dict(action='move_group',id=ids[3],parent_id=ids[0]),stranger['token'],404)
    assert api('GET',path,token)==locked
    grant(['view','manage_groups'])
    promoted=change(dict(action='delete',id=ids[3]),actor)
    assert next(g for g in promoted['groups'] if g['id']==ids[4])['parent_id'] is None
    assert api('GET',f'/v1/projects/{project}/profiles',token)==before_profiles,'Tree changes never write profile identity/data/rights'
    print('GROUP_TREE_TEAM: PASS actual PostgreSQL and owner/member clients; five-level hierarchy; cross-project/cycle/depth rejected atomically; same-level order; old-client rename; stale edit and revoked access; parent deletion promotes intact subtree; profile data unchanged',flush=True)



def run(args):
    helper=runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    cid=None
    server=None
    daemon=cmd('docker','context','inspect','--format','{{.Endpoints.docker.Host}}')
    windows_daemon=daemon.startswith('npipe:')
    assert windows_daemon or (os.name!='nt' and daemon=='unix:///var/run/docker.sock'),'Use only the existing local Docker daemon'
    db_host='127.0.0.1'
    if os.name!='nt' and windows_daemon:
        assert os.environ.get('WSL_DISTRO_NAME'),'Windows daemon belongs to this WSL host'
        route=cmd('ip','route','show','default').split()
        assert len(route)>=3 and route[0:2]==['default','via'],'Known WSL host route'
        db_host=route[2]
        assert ipaddress.ip_address(db_host).is_private,'Bind fixture PostgreSQL only on the host/WSL private interface'
    consumer = None
    if os.name != 'nt' and Path('/.dockerenv').is_file():
        consumer = json.loads(cmd('docker', 'inspect', socket.gethostname()))[0]
        assert consumer['Config']['Hostname'] == socket.gethostname()
        assert consumer['Config'].get('Labels', {}).get('fury.task') == 'linux-verify', 'Only the owned native verification consumer may share this fixture network'
        assert consumer['State']['Running'] and consumer['HostConfig']['NetworkMode'] != 'host', 'No host-network database fixture'
    assert not cmd('docker','ps','-aq','--filter',f'name=^/{NAME}$'),'An existing fixture is preserved for ownership review'
    with helper['fixture_home']('fury-profile-team-') as temp:
        home=Path(temp)
        db_port=free_port()
        http_port=free_port()
        base=f'http://127.0.0.1:{http_port}'
        def api(method,path,token=None,body=None,expected=200):
            request=urllib.request.Request(base+path,data=None if body is None else json.dumps(body).encode(),method=method,
                headers={'Content-Type':'application/json',**({'Authorization':'Bearer '+token} if token else {})})
            try:
                with urllib.request.urlopen(request,timeout=15) as response:
                    status=response.status
                    raw=response.read()
            except urllib.error.HTTPError as error:
                status=error.code
                raw=error.read()
            assert status in (expected if isinstance(expected,tuple) else (expected,)),f'{method} {path.split("/")[1:3]} expected {expected}, received {status}'
            try:
                value=json.loads(raw) if raw else {}
            except json.JSONDecodeError:
                assert status>=400,'Successful fixture replies use JSON'
                value={}
            return (status,value) if isinstance(expected,tuple) else value
        try:
            network = ['--network', 'container:' + consumer['Id']] if consumer else ['-p', f'{db_host}:{db_port if db_host=="127.0.0.1" else ""}:5432']
            if consumer:
                db_port = 5432
            cid=cmd('docker','run','--rm','-d','--name',NAME,'--label','fury.task=profile-workspace','--tmpfs','/var/lib/postgresql/data:rw,size=256m',
                *network,'-e','POSTGRES_HOST_AUTH_METHOD=trust','-e','POSTGRES_DB=fury_fixture','postgres:16-alpine',
                *(['postgres', '-c', 'listen_addresses=127.0.0.1'] if consumer else []))
            if db_host!='127.0.0.1' and not consumer:
                ports=json.loads(cmd('docker','inspect','--format','{{json .NetworkSettings.Ports}}',cid))['5432/tcp']
                assert len(ports)==1 and ports[0]['HostIp']==db_host,'No wildcard/public port binding'
                db_port=int(ports[0]['HostPort'])
            if consumer:
                assert cmd('docker', 'inspect', '--format', '{{.HostConfig.NetworkMode}}', cid) == 'container:' + consumer['Id']
                assert cmd('docker', 'inspect', '--format', '{{json .HostConfig.PortBindings}}', cid) in ('null', '{}'), 'Private consumer database publishes no host ports'
            metadata=json.loads(cmd('docker','inspect','--format','{{json .Mounts}}',cid))
            assert not any(m['Type']=='volume' for m in metadata),'No persistent volume may be allocated'
            end=time.monotonic()+25
            while time.monotonic()<end:
                try:
                    cmd('docker','exec',cid,'pg_isready','-h','127.0.0.1','-U','postgres')
                    break
                except AssertionError:
                    time.sleep(.3)
            else:
                raise AssertionError('Fixture PostgreSQL readiness')
            if consumer:
                assert cmd('docker','exec',cid,'psql','-X','-qAt','-U','postgres','-c','SHOW listen_addresses;') == '127.0.0.1', 'Owned shared-network database stays loopback-only'
            cmd('docker','exec',cid,'psql','-X','-q','-v','ON_ERROR_STOP=1','-U','postgres','-c',
                'CREATE ROLE fury_fixture LOGIN NOSUPERUSER NOBYPASSRLS; ALTER DATABASE fury_fixture OWNER TO fury_fixture;')
            assert cmd('docker','exec',cid,'psql','-X','-qAt','-U','postgres','-c',
                       "SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname='fury_fixture';")=='f','Actual service owner never bypasses RLS'
            env={**os.environ,'DATABASE_URL':f'postgres://fury_fixture@{db_host}:{db_port}/fury_fixture','BIND':f'127.0.0.1:{http_port}',
                'FURY_OPEN_SIGNUP':'1','FURY_BUNDLE_DIR':str(home/'bundles')}
            with (home/'server.log').open('wb') as log:
                server=subprocess.Popen([str(args.server.resolve())],env=env,stdout=log,stderr=log,creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0))
                end=time.monotonic()+30
                while time.monotonic()<end:
                    assert server.poll() is None,'Fixture server startup'
                    try:
                        api('GET','/healthz')
                        break
                    except (OSError,AssertionError):
                        time.sleep(.2)
                else:
                    raise AssertionError('Fixture server readiness')
                def sql(statement):
                    return cmd('docker','exec',cid,'psql','-X','-qAt','-v','ON_ERROR_STOP=1','-U','postgres','-d','fury_fixture','-c',statement)
                if getattr(args, 'cookie_pending_gtk', False):
                    verify=runpy.run_path(str(Path(__file__).with_name('verify-team-pending-gtk.py')))['run']
                    verify(args, home, base, api, sql, helper)
                    return
                b64=base64.b64encode(bytes(range(32))).decode()
                password='fixture-password-strong-enough'
                def signup(email):return api('POST','/v1/auth/signup',body=dict(email=email,password=password,org_name='Fixture',public_key=b64,wrapped_private_key=b64,kdf_salt=b64,wrapped_ork=b64))
                owner=signup('owner@example.test')
                stranger=signup('stranger@example.test')
                token=owner['token']
                invitation=api('POST','/v1/org/invitations',token,dict(email='member@example.test',role='member'))
                member=api('POST','/v1/auth/enroll',body=dict(code=invitation['code'],password=password,public_key=b64,wrapped_private_key=b64,kdf_salt=b64))
                if getattr(args,'gecko_team_only',False):
                    runpy.run_path(str(Path(__file__).with_name('verify-gecko-team.py')))['verify'](api,owner,member,home,base,args)
                    return
                project=api('POST','/v1/projects',token,dict(name='Fixture project'))['id']
                proxy=api('POST','/v1/proxies',token,dict(name='Fixture proxy',kind='http',host='HOST',port=8080,credentials_enc='01'*60,wrapped_dek='02'*60))['id']
                # Built-ins are the shared catalogue, not the org-capture API.
                persona='win11-rtx4060-1920x1080'
                profile=api('POST',f'/v1/projects/{project}/profiles',token,dict(name='Fixture profile',persona_id=persona,fp_seed='0123456789abcdef',timezone='Etc/UTC',languages=['en'],proxy_id=proxy))['id']
                if getattr(args,'launch_restrictions_only',False):
                    verify_cookie_access(api,owner,stranger,member,home,base,args)
                    if args.desktop:
                        native_health(args,home,base)
                    return
                if args.identity_only:
                    runpy.run_path(str(Path(__file__).with_name('verify-identity-team.py')))['verify'](api,owner,member,stranger,proxy,sql,home,args=args,base=base)
                    if args.desktop:
                        native_health(args,home,base)
                    return
                verify_pending_cookie_access(api,owner,stranger,member,proxy,sql)
                if args.gecko_root:
                    version=json.loads((args.gecko_root/'manifest.json').read_text(encoding='utf-8'))['version']
                    verify_pending_cookie_access(api,owner,stranger,member,proxy,sql,version)
                if args.pending_only:
                    return
                # Preserve the old team verifier's stranger/owner controls in
                # this disposable, credential-redacted server fixture.
                outsider=stranger['token']
                assert all(row['id']!=project for row in api('GET','/v1/projects',outsider))
                code,rows=api('GET',f'/v1/projects/{project}/profiles',outsider,expected=(200,403,404))
                if code==200:
                    assert not rows
                assert api('GET',f'/v1/projects/{project}/profiles',token)[0]['id']==profile
                original_profile=api('GET',f'/v1/projects/{project}/profiles',token)
                for unsafe_url in ['--remote-debugging-port=9222','-profile','/prefetch:1','https://example.test/\n--proxy-server=OTHER']:
                    status,rejection=api('POST',f'/v1/projects/{project}/profiles',token,dict(name='Rejected startup text',persona_id=persona,fp_seed='0123456789abcdef',timezone='Etc/UTC',languages=['en'],proxy_id=proxy,start_urls=[unsafe_url]),expected=(400,))
                    assert status==400 and rejection.get('message')=='pd.startUrlsInvalid'
                    status,rejection=api('PATCH',f'/v1/profiles/{profile}',token,dict(name='Must not replace original',timezone='Etc/UTC',languages=['en'],proxy_id=proxy,start_urls=[unsafe_url]),expected=(400,))
                    assert status==400 and rejection.get('message')=='pd.startUrlsInvalid'
                    assert api('GET',f'/v1/projects/{project}/profiles',token)==original_profile,'Team failures retain all original fields'
                print('STARTUP_TEAM_SERVER: PASS (actual PG/auth/RLS; create and edit reject options/control characters before writes; original data unchanged)',flush=True)
                edit=dict(name='Owner control',timezone='Etc/UTC',languages=['en'],proxy_id=proxy)
                api('PATCH',f'/v1/profiles/{profile}',outsider,edit,expected=(403,404))
                api('PATCH',f'/v1/profiles/{profile}',token,edit)
                api('DELETE',f'/v1/profiles/{profile}',outsider,expected=(403,404))
                api('GET',f'/v1/profiles/{profile}/credentials',outsider,expected=(403,404))
                api('GET',f'/v1/profiles/{profile}/credentials',token)
                assert not api('GET','/v1/proxies',outsider)
                access=f'/v1/profiles/{profile}/health-access'
                api('GET',access,expected=401)
                api('GET',access,stranger['token'],expected=404)
                api('GET',access,member['token'],expected=404)
                assert api('GET',access,token)==dict(view=True,diagnose=True)
                path=f'/v1/profiles/{profile}/metadata'
                expected=dict(status='',tags=[],notes='')
                body=dict(expected=expected,changes=dict(status='ready'))
                api('PATCH',path,body=body,expected=401)
                api('PATCH',path,stranger['token'],body,404)
                api('PATCH',path,member['token'],body,404)
                api('POST',f'/v1/projects/{project}/grants',token,dict(user_id=member['user_id'],permissions=['view'],expires_at=None))
                assert api('GET',access,member['token'])==dict(view=True,diagnose=False)
                api('POST',f'/v1/projects/{project}/grants',token,dict(user_id=member['user_id'],permissions=['view','launch','export_cookies'],expires_at=None))
                assert api('GET',access,member['token'])==dict(view=True,diagnose=True)
                api('POST',f'/v1/projects/{project}/grants',token,dict(user_id=member['user_id'],permissions=['view'],expires_at=None))
                assert api('GET',access,member['token'])==dict(view=True,diagnose=False), 'Sensitive health access is revoked immediately'
                api('PATCH',path,member['token'],body,403)
                assert api('PATCH',path,token,body)['current']['status']=='ready'
                api('PATCH',path,token,body,409)
                api('PATCH',path,token,dict(expected=dict(status='ready',tags=[],notes=''),changes=dict(status='new',proxy_id=proxy)),422)
                api('PATCH',path,token,dict(expected=dict(status='ready',tags=[],notes=''),changes=dict(notes='x'*8193)),400)
                before=api('GET',f'/v1/projects/{project}/profiles',token)[0]
                current=dict(status='ready',tags=[],notes='')
                def edit(value):
                    status,result=api('PATCH',path,token,dict(expected=current,changes=dict(status=value)),expected=(200,409))
                    return result['current']['status'] if status==200 else None
                with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                    results=list(pool.map(edit,['working','paused']))
                assert sum(v is not None for v in results)==1
                after=api('GET',f'/v1/projects/{project}/profiles',token)[0]
                assert {k:v for k,v in before.items() if k!='status'}=={k:v for k,v in after.items() if k!='status'}
                api('PATCH',path,token,dict(expected=dict(status=after['status'],tags=[],notes=''),changes=current))
                api('POST',f'/v1/projects/{project}/grants',token,dict(user_id=member['user_id'],permissions=['view','edit_profile'],expires_at=None))
                result=api('PATCH',path,member['token'],dict(expected=current,changes=dict(notes='Member allowed note')))
                assert result['current']['notes']=='Member allowed note'
                fingerprint=dict(name='Owner control',notes='Member allowed note',tags=[],timezone='Etc/UTC',languages=['en'],proxy_id=proxy,start_urls=[],status='working',overrides=dict(core_version='157.0.8103.39'))
                api('PATCH',f'/v1/profiles/{profile}',member['token'],fingerprint,403)
                api('PATCH',f'/v1/profiles/{profile}',token,fingerprint)
                assert api('GET',f'/v1/projects/{project}/profiles',token)[0]['overrides']['core_version']=='157.0.8103.39'
                fingerprint['overrides']={}
                api('PATCH',f'/v1/profiles/{profile}',token,fingerprint)
                print('CORE_TEAM_PERMISSION: PASS (actual server: edit_profile alone denies changing engine; owner allowed; full pin persists; restore control)')

                policy=dict(block_images=True,block_video=True,allowed_origins=['https://example.test:8443'])
                fingerprint['overrides']={'resource_policy':policy}
                api('PATCH',f'/v1/profiles/{profile}',member['token'],fingerprint,403)
                api('PATCH',f'/v1/profiles/{profile}',token,fingerprint)
                fingerprint['overrides']={}
                api('PATCH',f'/v1/profiles/{profile}',member['token'],fingerprint)
                rows=api('GET',f'/v1/projects/{project}/profiles',token)
                assert next(row for row in rows if row['id']==profile)['overrides']['resource_policy']==policy
                fingerprint['overrides']={'resource_policy':None}
                api('PATCH',f'/v1/profiles/{profile}',member['token'],fingerprint)
                rows=api('GET',f'/v1/projects/{project}/profiles',token)
                assert next(row for row in rows if row['id']==profile)['overrides']['resource_policy']==policy
                for invalid in ([],dict(block_video='false'),dict(allowed_origins=['https://example.test/']),dict(extra=True)):
                    fingerprint['overrides']={'resource_policy':invalid}
                    api('PATCH',f'/v1/profiles/{profile}',token,fingerprint,422)
                    rows=api('GET',f'/v1/projects/{project}/profiles',token)
                    assert next(row for row in rows if row['id']==profile)['overrides']['resource_policy']==policy
                fingerprint['overrides']={'resource_policy':{}}
                api('PATCH',f'/v1/profiles/{profile}',member['token'],fingerprint,403)
                lease=api('POST',f'/v1/profiles/{profile}/lock',token,dict(machine_id=str(uuid.uuid4()),machine_name='Resource fixture'))['lock_token']
                # Prove edit shares launch's transaction lock, not only that
                # it observes an already-committed lease without serializing.
                with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                    barrier=pool.submit(sql,f"BEGIN; SELECT profile_identity_lock('{profile}'); SELECT pg_sleep(30) /* fury_resource_edit_barrier */; COMMIT;")
                    try:
                        deadline=time.monotonic()+5
                        while sql("SELECT EXISTS(SELECT 1 FROM pg_locks l JOIN pg_stat_activity a ON a.pid=l.pid WHERE l.locktype='advisory' AND l.granted AND a.query LIKE '%fury_resource_edit_barrier%');")!='t':
                            assert time.monotonic()<deadline,'Resource edit barrier readiness'
                            time.sleep(.05)
                        waiting=pool.submit(api,'PATCH',f'/v1/profiles/{profile}',token,fingerprint,409)
                        deadline=time.monotonic()+5
                        while sql("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE locktype='advisory' AND NOT granted);")!='t':
                            assert time.monotonic()<deadline and not waiting.done(),'Resource edit must wait on launch/identity lock'
                            time.sleep(.05)
                    finally:
                        assert sql("SELECT pg_cancel_backend(pid) FROM pg_stat_activity WHERE query LIKE '%fury_resource_edit_barrier%' AND pid<>pg_backend_pid();")=='t'
                        try:
                            barrier.result(timeout=5)
                        except AssertionError:
                            pass  # Deliberately cancelled owner rolls back.
                        else:
                            raise AssertionError('Resource barrier expired before the real lock wait')
                    waiting.result(timeout=5)
                retained={**fingerprint,'overrides':{}}
                api('PATCH',f'/v1/profiles/{profile}',member['token'],retained)
                rows=api('GET',f'/v1/projects/{project}/profiles',token)
                assert next(row for row in rows if row['id']==profile)['overrides']['resource_policy']==policy
                api('POST',f'/v1/profiles/{profile}/unlock',token,dict(lock_token=lease))
                api('PATCH',f'/v1/profiles/{profile}',token,fingerprint)
                rows=api('GET',f'/v1/projects/{project}/profiles',token)
                assert next(row for row in rows if row['id']==profile)['overrides']['resource_policy']==dict(block_images=False,block_video=False,allowed_origins=[])
                print('RESOURCE_POLICY_TEAM: PASS (actual server/PG: strict policy write/read-back; old-client edit preserves even while active; explicit object disables; fingerprint permission enforced; invalid input leaves old policy; real identity-lock wait then active owner edit409)')

                api('DELETE',f'/v1/profiles/{profile}',token)
                api('GET',access,token,expected=404)
                api('PATCH',path,token,dict(expected=result['current'],changes=dict(status='new')),404)
                print('PROFILE_METADATA_TEAM: PASS (actual PostgreSQL/server: owner+member allow, unauthenticated/foreign/no-grant/read-only deny, conflict/replay, identity-field reject, limits, concurrent one-winner, undo, deleted guard, identity preserved)')
                print('HEALTH_TEAM_ACCESS: PASS (fresh owner/member rights, cross-org/no-grant/unauthenticated deny, export permission revocation, deleted guard)')
                print('TEAM_LEGACY_BOUNDARIES: PASS (project/profile lists, rename/delete, credential and proxy isolation paired with owner controls; real bundle/lock controls run with --desktop)')
                verify_proxy_receipts(api,owner,stranger,member,project)
                verify_groups(api,owner,stranger,member)
                verify_cookie_access(api,owner,stranger,member,home,base,args)
                if args.desktop:
                    native_health(args,home,base)
        finally:
            if server and server.poll() is None:
                server.terminate()
                server.wait(timeout=10)
            if cid:
                assert cmd('docker','inspect','--format','{{index .Config.Labels "fury.task"}}',cid)=='profile-workspace'
                cmd('docker','stop','-t','3',cid)
                end=time.monotonic()+8
                while cmd('docker','ps','-aq','--filter',f'name=^/{NAME}$'):
                    assert time.monotonic()<end,'Docker auto-removal must complete'
                    time.sleep(.2)
                print('PASS fixture server exited; task-owned PostgreSQL container removed; no persistent test volumes')

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--server',type=Path,required=True)
    p.add_argument('--identity-only',action='store_true',help='Identity HTTP checks; with --agent/--core also qualify real headless team epoch handoff')
    p.add_argument('--pending-only',action='store_true')
    p.add_argument('--cookie-lifecycle',action='store_true')
    p.add_argument('--launch-restrictions-only',action='store_true')
    p.add_argument('--gecko-extension-xpi',type=Path,help='Qualify signed team extension review/install/encrypted handoff/remove')
    p.add_argument('--gecko-team-only',action='store_true',help='Qualify real Firefox team authority and encrypted data handoff')
    p.add_argument('--credential-tabs-only',action='store_true',help='With --gecko-team-only, check both headless engines for credential-only tab metadata and current launch authority')
    p.add_argument('--credential-fill-consumer',type=Path,help='With --gecko-team-only, use the Desktop test executable for real windowless team credential fill acceptance')
    p.add_argument('--gecko-headed',action='store_true',help='Use visible Firefox windows for standalone team qualification')
    p.add_argument('--gecko-team-native',action='store_true',help='Include Firefox creation/permissions/handoff in the two native clients')
    p.add_argument('--cookie-pending-native',action='store_true')
    p.add_argument('--desktop',type=Path)
    p.add_argument('--agent',type=Path)
    p.add_argument('--core',type=Path)
    p.add_argument('--gecko-root',type=Path)
    p.add_argument('--build-ui',action='store_true',help='Build the actual embedded UI and bind native checks to that exact entry')
    modes=p.add_mutually_exclusive_group()
    modes.add_argument('--tasks',action='store_true')
    modes.add_argument('--handoff',action='store_true')
    modes.add_argument('--proxy-source',action='store_true')
    args=p.parse_args()
    if args.identity_only and bool(args.agent) != bool(args.core):
        p.error('--identity-only requires both --agent and --core for runtime checks')
    if args.identity_only and args.gecko_root and not args.agent:
        p.error('--identity-only --gecko-root requires --agent and --core')
    if args.credential_tabs_only and (not args.gecko_team_only or args.gecko_headed):
        p.error('--credential-tabs-only requires --gecko-team-only without foreground/native modes')
    if args.credential_fill_consumer and (not args.gecko_team_only or args.gecko_headed or args.credential_tabs_only):
        p.error('--credential-fill-consumer requires --gecko-team-only without foreground or credential-tabs-only modes')
    if args.credential_fill_consumer:
        args.credential_fill_consumer=args.credential_fill_consumer.resolve()
        if not args.credential_fill_consumer.is_file():
            p.error('--credential-fill-consumer requires an existing Desktop test executable')
    if args.gecko_extension_xpi and not (args.gecko_team_only or args.gecko_team_native):
        p.error('--gecko-extension-xpi requires --gecko-team-only or --gecko-team-native')
    if args.gecko_headed and not args.gecko_team_only:
        p.error('--gecko-headed requires --gecko-team-only')
    if args.gecko_team_only and not (args.agent and args.core and args.gecko_root):
        p.error('--gecko-team-only requires --agent, --core and --gecko-root')
    if args.gecko_team_only and any((args.desktop,args.handoff,args.tasks,args.proxy_source,args.identity_only,args.pending_only,args.cookie_lifecycle,args.launch_restrictions_only,args.cookie_pending_native,args.build_ui)):
        p.error('--gecko-team-only is an independent data qualification mode')
    if args.gecko_team_native and (not (args.handoff and args.gecko_root) or args.gecko_team_only):
        p.error('--gecko-team-native requires --handoff and --gecko-root, separately from --gecko-team-only')
    if args.gecko_team_native and (args.identity_only or args.pending_only or args.cookie_pending_native):
        p.error('--gecko-team-native requires the complete native handoff, without early-return modes')
    if args.launch_restrictions_only:
        args.cookie_lifecycle=True
    if args.cookie_lifecycle and not (args.agent and args.core):
        p.error('--cookie-lifecycle requires --agent and --core')
    if args.desktop and not (args.agent and args.core):
        p.error('--desktop requires --agent and --core')
    if args.build_ui and not args.desktop:
        p.error('--build-ui requires --desktop')
    if (args.tasks or args.handoff or args.proxy_source) and not args.desktop:
        p.error('Native modes require --desktop')
    if args.cookie_pending_native and not args.handoff:
        p.error('--cookie-pending-native requires --handoff and its two actual clients')
    needs_private_bus=args.credential_fill_consumer or (args.identity_only and args.agent)
    if needs_private_bus and os.name != 'nt' and os.environ.get('FURY_TEAM_PRIVATE_BUS') != '1':
        linux=runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))
        with linux['helpers']['fixture_home']('fury-team-autofill-dbus-') as directory:
            home=Path(directory)
            env=dict(os.environ,FURY_TEAM_PRIVATE_BUS='1')
            for name,value in dict(HOME='user',XDG_DATA_HOME='data',XDG_CONFIG_HOME='config',
                    XDG_CACHE_HOME='cache',XDG_RUNTIME_DIR='runtime',TMPDIR='tmp').items():
                path=home/value
                path.mkdir(mode=0o700)
                env[name]=str(path)
            process=subprocess.Popen(['dbus-run-session','--',sys.executable,str(Path(__file__).resolve()),*sys.argv[1:]],
                env=env,start_new_session=True)
            try:
                return_code=process.wait(timeout=1200)
            finally:
                if process.poll() is None:
                    import signal
                    os.killpg(process.pid,signal.SIGTERM)
                    try:process.wait(timeout=8)
                    except subprocess.TimeoutExpired:
                        os.killpg(process.pid,signal.SIGKILL)
                        process.wait(timeout=5)
                linux['stop_fixture_processes'](home)
        assert not home.exists(),'The private Linux bus, keyring and credential verification scratch are reclaimed'
        print('TEAM_CREDENTIAL_PRIVATE_BUS_CLEANUP: PASS (owned D-Bus/keyring/child processes and temporary home reclaimed)',flush=True)
        raise SystemExit(return_code)
    run(args)
