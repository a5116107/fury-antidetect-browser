#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Task scheduler and native product flow on owned browser/two-hop fixtures."""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import time
import urllib.request

health=runpy.run_path(str(Path(__file__).with_name('verify-health.py')))
helpers=health['helpers']

def wait(check,message,timeout=65):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        result=check()
        if result:return result
        time.sleep(.15)
    raise AssertionError(message)

def run(args):
    assert args.agent.is_file() and args.core.is_file(), 'Provide existing agent and installed Chromium executables'
    assert not args.desktop or args.desktop.is_file(), 'Provide an existing native desktop executable'
    assert not args.install_archive or args.install_archive.is_file(), 'Provide an existing core archive'
    app=None;log=None;profiles=[]
    with helpers['fixture_home']('fury-tasks-') as directory,contextlib.ExitStack() as stack:
        home=Path(directory)
        origin=stack.enter_context(helpers['serve'](helpers['Server'](('127.0.0.1',0),health['Origin'])))
        exit=stack.enter_context(helpers['serve'](helpers['proxy']('exit-user','exit-pass',health['Routes'](origin.server_address))))
        exit_name=f'exit.invalid:{exit.server_address[1]}'
        front=stack.enter_context(helpers['serve'](helpers['proxy']('front-user','front-pass',{exit_name:exit.server_address})))
        agent=helpers['Agent'](args.agent.resolve(),args.core.resolve(),home)
        agent.env['FURY_IP_CHECK']='http://check.invalid/ip'
        def tasks():return agent.call('farm.list')['farms']
        def task(id):return next(f for f in tasks() if f['id']==id)
        def create(name,ids,action='health',at=None,dwell=1):
            spec=dict(action=action,once_at_ms=int(time.time()*1000) if at is None else at,close_after=True,name=name,urls=['http://check.invalid/business'] if action=='warm' else [],days=1,sites_per_day=[1,1],hours=[0,24],dwell_seconds=[dwell,dwell],follow_link=False,at_once=2,set_stage=False)
            return agent.call('farm.create',dict(spec=spec,targets=[dict(id=id,name='Task fixture '+str(profiles.index(id)),origin='local',timezone='UTC') for id in ids]))['id']
        def finished(id,count=1):
            value=task(id)
            return value if len(value['history'])>=count and all(r['state']!='running' for r in value['history']) else None
        try:
            if args.install_archive:
                install_env=agent.env.copy();install_env.pop('FURY_CORE',None)
                for _ in range(2):
                    result=subprocess.run([str(args.agent.resolve()),'install-core',str(args.install_archive.resolve())],env=install_env,capture_output=True,timeout=240)
                    assert result.returncode==0,'Actual archive installation succeeds'
                leaf='chrome.exe' if os.name=='nt' else 'chrome'
                cores=list((home/'core.bundle').rglob(leaf))
                previous=list((home/'core.previous').rglob(leaf))
                assert len(cores)==len(previous)==1,'One installed browser and one retained predecessor'
                def digest(path):
                    with path.open('rb') as stream:return hashlib.file_digest(stream,'sha256').hexdigest()
                expected=digest(args.core)
                assert digest(cores[0])==digest(previous[0])==expected,'Actual installed and rollback executables match the existing core'
                release=(home/'core.release').read_bytes()
                bad=home/'wrong-browser';(bad/'Fury').mkdir(parents=True)
                wrong_browser=Path(os.environ['SystemRoot'])/'System32/notepad.exe' if os.name=='nt' else Path('/usr/bin/true')
                shutil.copy2(wrong_browser,bad/'Fury'/leaf)
                result=subprocess.run([str(args.agent.resolve()),'install-core',str(bad)],env=install_env,capture_output=True,timeout=30)
                assert result.returncode!=0 and b'requires Chromium' in result.stderr,'Wrong-version native executable fails before commit'
                assert digest(cores[0])==digest(previous[0])==expected
                assert (home/'core.release').read_bytes()==release
                assert not (home/'core.incoming').exists() and not (home/'core.decode').exists(),'Failed installation scratch is reclaimed'
                shutil.copy2(cores[0],bad/'Fury'/leaf)
                result=subprocess.run([str(args.agent.resolve()),'install-core',str(bad)],env=install_env,capture_output=True,timeout=30)
                assert result.returncode!=0 and b'archive is incomplete' in result.stderr,'Correct version with missing runtime resources is rejected before commit'
                assert digest(cores[0])==digest(previous[0])==expected and (home/'core.release').read_bytes()==release
                assert not (home/'core.incoming').exists(),'Incomplete browser staging is reclaimed'
                agent.env.pop('FURY_CORE',None)
                print('CORE_INSTALL_RUNTIME: PASS (two actual archive installs; installed and retained predecessor hashes; wrong-version native executable and incomplete matching-version browser rejected; original path/release preserved; failed staging and decoder work reclaimed)',flush=True)
            agent.start()
            agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='front-user',password='front-pass',clear_auth=False))
            proxy=agent.call('proxies.upsert',dict(id='',name='Task exit',kind='http',host='exit.invalid',port=exit.server_address[1],username='exit-user',password='exit-pass',checker_url='http://check.invalid/ip'))['id']
            persona=next(p for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            for n in range(2):
                profiles.append(agent.call('profiles.upsert',dict(id='',project_id=None,name=f'Task fixture {n}',notes='',tags=[],status='',persona_id=persona['id'],fp_seed=n+17,proxy_id=proxy,timezone='Etc/UTC',languages=['en-US','en'],overrides={},start_urls=['http://check.invalid/business'],allow_no_proxy=False,last_opened_at=None))['id'])
            if not args.ui_only:
                scheduled=create('Future health',profiles,at=int(time.time()*1000)+60000)
                agent.call('farm.pause',dict(id=scheduled,paused=True));time.sleep(1.2)
                assert not task(scheduled)['history']
                agent.call('farm.cancel',dict(id=scheduled));agent.call('farm.delete',dict(id=scheduled))
                batch=create('Batch health',profiles)
                value=wait(lambda:finished(batch,2),'Health batch finishes')
                assert all(r['state']=='done' for r in value['history']),value
                assert not agent.call('status')['running']
                assert set(front.targets)=={exit_name}
                assert len(agent.call('profile.health.history',dict(id=profiles[0])))==1
                print('TASK_RUNTIME_BATCH: PASS (persisted scheduled/pause/cancel; two actual browsers complete; health history; pinned two-hop route; browsers and leases released)',flush=True)
                cancelled=create('Cancel warm',[profiles[0]],'warm',dwell=60)
                wait(lambda:any(r['phase']=='execute' for r in task(cancelled)['history']),'Warm starts')
                agent.call('farm.cancel',dict(id=cancelled))
                value=wait(lambda:finished(cancelled),'Cancellation confirms browser cleanup')
                assert value['history'][-1]['state']=='cancelled',value
                assert not agent.call('status')['running']
                print('TASK_RUNTIME_CANCEL: PASS (cancel stops only task-owned warm action and closes browser before terminal result)',flush=True)
                manual=agent.call('profile.launch',dict(id=profiles[0],cdp=True,background=True))
                before=health['pages'](manual['ws_endpoint'])
                queued=create('Occupied environment',[profiles[0]])
                time.sleep(1.4);assert not task(queued)['history']
                assert health['pages'](manual['ws_endpoint'])==before
                agent.call('profile.stop',dict(id=profiles[0]))
                assert wait(lambda:finished(queued),'Queued task proceeds after user environment closes')['history'][-1]['state']=='done'
                print('TASK_RUNTIME_OCCUPIED: PASS (no takeover or business-tab change; queue proceeds only after release)',flush=True)
                interrupted=create('Interrupted warm',[profiles[0]],'warm',dwell=60)
                wait(lambda:any(r['phase']=='execute' for r in task(interrupted)['history']),'Interrupted action starts')
                portfile=home/'profiles'/profiles[0]/'DevToolsActivePort'
                port,path=portfile.read_text().splitlines()[:2];ws=f'ws://127.0.0.1:{port}{path}'
                agent.process.terminate();agent.process.wait(timeout=8);agent.log.close();agent.log=None
                health['close_browser'](ws)
                agent.start();value=task(interrupted)
                assert value['paused'] and value['review_required'] and value['history'][-1]['state']=='interrupted'
                run=value['history'][-1]['id'];time.sleep(1.2);assert len(task(interrupted)['history'])==1
                agent.call('farm.retry',dict(id=interrupted,run_ids=[run],ack=False),error=True,code='task.review')
                agent.call('farm.retry',dict(id=interrupted,run_ids=[run],ack=True))
                wait(lambda:len(task(interrupted)['history'])==2,'Explicit retry gets a new run')
                agent.call('farm.cancel',dict(id=interrupted))
                value=wait(lambda:finished(interrupted,2),'Retried task cleanup')
                assert value['history'][0]['id']!=value['history'][1]['id']
                print('TASK_RUNTIME_RECOVERY: PASS (restart pauses, no replay; explicit ack and selected retry produce new run; interruption history preserved)',flush=True)
                # A deterministic launch failure uses an unreachable saved exit;
                # task retry must not include the successful environment.
                rows=agent.call('profiles.list');row=next(p for p in rows if p['id']==profiles[1])
                invalid={k:row.get(k) for k in ('id','project_id','name','notes','tags','status','persona_id','fp_seed','timezone','languages','overrides','start_urls','allow_no_proxy','last_opened_at')}
                bad_proxy=agent.call('proxies.upsert',dict(id='',name='Unavailable task exit',kind='http',host='unavailable.invalid',port=1,username='',password='',checker_url='http://check.invalid/ip'))['id']
                invalid['proxy_id']=bad_proxy
                agent.call('profiles.upsert',invalid)
                partial=create('Partial and retry',profiles,'warm')
                value=wait(lambda:finished(partial,2),'Partial batch ends')
                assert sorted(r['state'] for r in value['history'])==['done','failed'],value
                failed=next(r for r in value['history'] if r['state']=='failed')
                invalid['proxy_id']=proxy;agent.call('profiles.upsert',invalid)
                agent.call('farm.retry',dict(id=partial,run_ids=[failed['id']],ack=True))
                value=wait(lambda:finished(partial,3),'Selected failed retry succeeds')
                assert value['history'][-1]['state']=='done'
                assert sum(r['profile_id']==profiles[0] for r in value['history'])==1
                print('TASK_RUNTIME_PARTIAL: PASS (one success/one launch failure; only failed selection retries; completed environment never reruns)',flush=True)
            if args.desktop:
                before=helpers['desktop_config_digest']();port=health['free_port']()
                env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'WEBVIEW2_USER_DATA_FOLDER':str(home/'webview'),'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':f'--remote-debugging-port={port}'}
                log=(home/'desktop.log').open('wb');app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
                opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
                def ready():
                    assert app.poll() is None,'Native task UI remains running'
                    try:
                        with opener.open(f'http://127.0.0.1:{port}/json/version',timeout=1):return True
                    except OSError:return False
                wait(ready,'Native task UI readiness',25)
                subprocess.run(['node',str(Path(__file__).with_suffix('.mjs')),f'http://127.0.0.1:{port}'],timeout=180,check=True)
                subprocess.run(['pwsh','-NoProfile','-Command',f'(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW,timeout=8)
                app.wait(timeout=12);assert helpers['desktop_config_digest']()==before
            if args.install_archive:
                agent.call('profile.launch',dict(id=profiles[0],cdp=True,background=True))
                agent.call('profile.cookies.import',dict(id=profiles[0],cookies=[dict(
                    name='linux-install-retained',value='OWNED_BROWSER_STATE',domain='check.invalid',
                    path='/',expires=int(time.time())+3600)]))
                agent.call('profile.stop',dict(id=profiles[0]))
                marker=home/'profiles'/profiles[0]/'install-data-marker.txt'
                marker.write_bytes(b'PRE_UPDATE_PROFILE_DATA')
                saved_profile=next(row for row in agent.call('profiles.list') if row['id']==profiles[0])
                agent.stop()
                result=subprocess.run([str(args.agent.resolve()),'install-core',str(args.install_archive.resolve())],env=install_env,capture_output=True,timeout=240)
                assert result.returncode==0,'Reinstall after real browser use succeeds'
                assert marker.read_bytes()==b'PRE_UPDATE_PROFILE_DATA'
                agent.start()
                restored_profile=next(row for row in agent.call('profiles.list') if row['id']==profiles[0])
                for field in ('name','persona_id','fp_seed','timezone','languages','overrides','proxy_id'):
                    assert restored_profile[field]==saved_profile[field],f'Update preserves saved {field}'
                for _ in range(2):
                    agent.call('profile.launch',dict(id=profiles[0],cdp=True,background=True))
                    cookies=agent.call('profile.cookies.export',dict(id=profiles[0]))['cookies']
                    assert any(cookie['name']=='linux-install-retained' and cookie['value']=='OWNED_BROWSER_STATE' for cookie in cookies),'The actual reopened browser decrypts its retained cookie'
                    agent.call('profile.stop',dict(id=profiles[0]))
                assert marker.read_bytes()==b'PRE_UPDATE_PROFILE_DATA'
                print('CORE_UPDATE_DATA_RUNTIME: PASS (default installed-core discovery with no path override; real cookie import; reinstall after use; saved profile/route/marker preserved; twice reopened browser decrypts its cookie)',flush=True)
                agent.stop();agent.env['FURY_CORE']=str(previous[0]);agent.start()
                agent.call('profile.launch',dict(id=profiles[0],cdp=True,background=True))
                cookies=agent.call('profile.cookies.export',dict(id=profiles[0]))['cookies']
                assert any(cookie['name']=='linux-install-retained' and cookie['value']=='OWNED_BROWSER_STATE' for cookie in cookies),'The retained predecessor decrypts the original cookie'
                agent.call('profile.health.run',dict(id=profiles[0]))
                def rollback_health():
                    report=agent.call('profile.health.status',dict(id=profiles[0])).get('report')
                    return report if report and report['state']!='running' else None
                report=wait(rollback_health,'The retained previous browser runs real health')
                assert report['state']=='complete' and next(c for c in report['checks'] if c['key']=='exit')['verdict']=='pass'
                agent.call('profile.stop',dict(id=profiles[0]))
                assert not agent.call('status')['running']
                assert marker.read_bytes()==b'PRE_UPDATE_PROFILE_DATA'
                print('CORE_ROLLBACK_RUNTIME: PASS (retained predecessor actually launches the same saved profile, decrypts its cookie, completes real two-hop health, preserves profile data and releases its browser)',flush=True)
        finally:
            if app and app.poll() is None:app.terminate();app.wait(timeout=8)
            if agent.process and agent.process.poll() is None:
                for f in tasks():
                    if any(r['state']=='running' for r in f['history']):
                        with contextlib.suppress(Exception):agent.call('farm.cancel',dict(id=f['id']))
                for p in profiles:
                    with contextlib.suppress(Exception):agent.call('profile.stop',dict(id=p))
            agent.stop()
            if log:log.close()
    assert not home.exists(),'Task fixture scratch was reclaimed'
    print('TASK_FIXTURE_CLEANUP: PASS',flush=True)

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--agent',type=Path,required=True);p.add_argument('--core',type=Path,required=True);p.add_argument('--desktop',type=Path);p.add_argument('--ui-only',action='store_true');p.add_argument('--install-archive',type=Path)
    run(p.parse_args())
