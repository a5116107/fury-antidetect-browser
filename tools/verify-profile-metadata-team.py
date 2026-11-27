#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Disposable PostgreSQL + actual server; no existing team/database is used."""
import argparse
import base64
import concurrent.futures
import contextlib
import json
import os
from pathlib import Path
import runpy
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request

sys.stdout.reconfigure(encoding='utf-8',errors='replace')
sys.stderr.reconfigure(encoding='utf-8',errors='replace')
NAME='fury-profile-workspace-test-db'

def cmd(*args):
    result=subprocess.run(args,capture_output=True,text=True,encoding='utf-8',errors='replace',timeout=60)
    assert result.returncode==0, f'Fixture dependency command failed: {args[0]}'
    return result.stdout.strip()

def free_port():
    with socket.socket() as s:s.bind(('127.0.0.1',0));return s.getsockname()[1]

def run(args):
    helper=runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    cid=None;server=None
    assert cmd('docker','context','inspect','--format','{{.Endpoints.docker.Host}}').startswith('npipe:'),'Use only the local Docker Desktop daemon'
    assert not cmd('docker','ps','-aq','--filter',f'name=^/{NAME}$'),'An existing fixture is preserved for ownership review'
    with helper['fixture_home']('fury-profile-team-') as temp:
        home=Path(temp);db_port=free_port();http_port=free_port();base=f'http://127.0.0.1:{http_port}'
        def api(method,path,token=None,body=None,expected=200):
            request=urllib.request.Request(base+path,data=None if body is None else json.dumps(body).encode(),method=method,
                headers={'Content-Type':'application/json',**({'Authorization':'Bearer '+token} if token else {})})
            try:
                with urllib.request.urlopen(request,timeout=15) as response:status=response.status;raw=response.read()
            except urllib.error.HTTPError as error:status=error.code;raw=error.read()
            assert status in (expected if isinstance(expected,tuple) else (expected,)),f'{method} {path.split("/")[1:3]} expected {expected}, received {status}'
            try:value=json.loads(raw) if raw else {}
            except json.JSONDecodeError:
                assert status>=400,'Successful fixture replies use JSON'
                value={}
            return (status,value) if isinstance(expected,tuple) else value
        try:
            cid=cmd('docker','run','--rm','-d','--name',NAME,'--label','fury.task=profile-workspace','--tmpfs','/var/lib/postgresql/data:rw,size=256m',
                '-p',f'127.0.0.1:{db_port}:5432','-e','POSTGRES_HOST_AUTH_METHOD=trust','-e','POSTGRES_DB=fury_fixture','postgres:16-alpine')
            metadata=json.loads(cmd('docker','inspect','--format','{{json .Mounts}}',cid))
            assert not any(m['Type']=='volume' for m in metadata),'No persistent volume may be allocated'
            end=time.monotonic()+25
            while time.monotonic()<end:
                result=subprocess.run(['docker','exec',cid,'pg_isready','-h','127.0.0.1','-U','postgres'],capture_output=True)
                if result.returncode==0:break
                time.sleep(.3)
            else:raise AssertionError('Fixture PostgreSQL readiness')
            env={**os.environ,'DATABASE_URL':f'postgres://postgres@127.0.0.1:{db_port}/fury_fixture','BIND':f'127.0.0.1:{http_port}',
                'FURY_OPEN_SIGNUP':'1','FURY_BUNDLE_DIR':str(home/'bundles')}
            with (home/'server.log').open('wb') as log:
                server=subprocess.Popen([str(args.server.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
                end=time.monotonic()+30
                while time.monotonic()<end:
                    assert server.poll() is None,'Fixture server startup'
                    try:api('GET','/healthz');break
                    except (OSError,AssertionError):time.sleep(.2)
                else:raise AssertionError('Fixture server readiness')
                b64=base64.b64encode(bytes(range(32))).decode();password='fixture-password-strong-enough'
                def signup(email):return api('POST','/v1/auth/signup',body=dict(email=email,password=password,org_name='Fixture',public_key=b64,wrapped_private_key=b64,kdf_salt=b64,wrapped_ork=b64))
                owner=signup('owner@example.test');stranger=signup('stranger@example.test');token=owner['token']
                invitation=api('POST','/v1/org/invitations',token,dict(email='member@example.test',role='member'))
                member=api('POST','/v1/auth/enroll',body=dict(code=invitation['code'],password=password,public_key=b64,wrapped_private_key=b64,kdf_salt=b64))
                project=api('POST','/v1/projects',token,dict(name='Fixture project'))['id']
                proxy=api('POST','/v1/proxies',token,dict(name='Fixture proxy',kind='http',host='HOST',port=8080,credentials_enc='01'*60,wrapped_dek='02'*60))['id']
                # Built-ins are the shared catalogue, not the org-capture API.
                persona='win11-rtx4060-1920x1080'
                profile=api('POST',f'/v1/projects/{project}/profiles',token,dict(name='Fixture profile',persona_id=persona,fp_seed='0123456789abcdef',timezone='Etc/UTC',languages=['en'],proxy_id=proxy))['id']
                path=f'/v1/profiles/{profile}/metadata';expected=dict(status='',tags=[],notes='')
                body=dict(expected=expected,changes=dict(status='ready'))
                api('PATCH',path,body=body,expected=401)
                api('PATCH',path,stranger['token'],body,404)
                api('PATCH',path,member['token'],body,404)
                api('POST',f'/v1/projects/{project}/grants',token,dict(user_id=member['user_id'],permissions=['view'],expires_at=None))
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
                with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:results=list(pool.map(edit,['working','paused']))
                assert sum(v is not None for v in results)==1
                after=api('GET',f'/v1/projects/{project}/profiles',token)[0]
                assert {k:v for k,v in before.items() if k!='status'}=={k:v for k,v in after.items() if k!='status'}
                api('PATCH',path,token,dict(expected=dict(status=after['status'],tags=[],notes=''),changes=current))
                api('POST',f'/v1/projects/{project}/grants',token,dict(user_id=member['user_id'],permissions=['view','edit_profile'],expires_at=None))
                result=api('PATCH',path,member['token'],dict(expected=current,changes=dict(notes='Member allowed note')))
                assert result['current']['notes']=='Member allowed note'
                api('DELETE',f'/v1/profiles/{profile}',token)
                api('PATCH',path,token,dict(expected=result['current'],changes=dict(status='new')),404)
                print('PROFILE_METADATA_TEAM: PASS (actual PostgreSQL/server: owner+member allow, unauthenticated/foreign/no-grant/read-only deny, conflict/replay, identity-field reject, limits, concurrent one-winner, undo, deleted guard, identity preserved)')
        except Exception:
            if (home/'server.log').exists():
                Path('dist-win/profile-workspace-team-server.log').write_bytes((home/'server.log').read_bytes())
            raise
        finally:
            if server and server.poll() is None:server.terminate();server.wait(timeout=10)
            if cid:
                assert cmd('docker','inspect','--format','{{index .Config.Labels "fury.task"}}',cid)=='profile-workspace'
                cmd('docker','stop','-t','3',cid)
                end=time.monotonic()+8
                while cmd('docker','ps','-aq','--filter',f'name=^/{NAME}$'):
                    assert time.monotonic()<end,'Docker auto-removal must complete'
                    time.sleep(.2)
                print('PASS fixture server exited; task-owned PostgreSQL container removed; no persistent test volumes')

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--server',type=Path,required=True);run(p.parse_args())
