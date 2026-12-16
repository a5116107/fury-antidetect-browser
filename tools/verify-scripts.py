#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual JS/Python interpreter, browser, farm, trust and descendant acceptance."""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import sqlite3
import runpy
import subprocess
import sys
import time
import uuid
import urllib.request

HERE=Path(__file__).resolve().parent
wf=runpy.run_path(str(HERE/'verify-workflows.py'))
helpers=wf['helpers'];wait=wf['wait'];linux=wf['linux']

def process_generation(pid):
    if os.name!='nt':
        try:
            fields=Path(f'/proc/{pid}/stat').read_text().rsplit(') ',1)[1].split()
            return int(fields[19]) if fields[0]!='Z' else None
        except FileNotFoundError:return None
    import ctypes
    from ctypes import wintypes
    kernel=ctypes.WinDLL('kernel32',use_last_error=True)
    kernel.OpenProcess.restype=ctypes.c_void_p
    kernel.GetExitCodeProcess.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_ulong)]
    kernel.GetProcessTimes.argtypes=[ctypes.c_void_p]+[ctypes.POINTER(wintypes.FILETIME)]*4
    kernel.CloseHandle.argtypes=[ctypes.c_void_p]
    handle=kernel.OpenProcess(0x1000,False,pid)
    if not handle:return None
    try:
        code=ctypes.c_ulong()
        assert kernel.GetExitCodeProcess(handle,ctypes.byref(code))
        if code.value!=259:return None
        started,exited,kernel_time,user_time=(wintypes.FILETIME() for _ in range(4))
        assert kernel.GetProcessTimes(handle,ctypes.byref(started),ctypes.byref(exited),ctypes.byref(kernel_time),ctypes.byref(user_time))
        return started.dwHighDateTime<<32|started.dwLowDateTime
    finally:kernel.CloseHandle(handle)

def alive(pid,started=None):
    generation=process_generation(pid)
    return generation is not None and (started is None or generation==started)

def tree_source(language):
    if language=='javascript':
        return '''async function main(context) {
 const child=require('node:child_process').spawn(process.execPath,['-e','setInterval(()=>{},1000)'],{detached:true,stdio:'ignore'});child.unref();
 console.log('TREE '+process.pid+' '+child.pid);
 await new Promise(resolve=>setTimeout(resolve,60000));return {result:'late'};
}'''
    return '''def main(context):
    import subprocess,sys,time,os
    child=subprocess.Popen([sys.executable,'-c','import time;time.sleep(60)'],start_new_session=True,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    print('TREE',os.getpid(),child.pid)
    time.sleep(60)
    return {'result':'late'}
'''

def reap_fixture_interpreters(args,runtime_paths):
    if os.name=='nt' or not args.session_root:return
    namespace=Path(args.session_root).resolve();tmp=Path(os.environ.get('TMPDIR','')).resolve()
    assert namespace.name.startswith('fury-scr-session-') and tmp==namespace/'tmp'
    allowed={str(path.resolve()) for path in runtime_paths}
    def identity(pid):
        if pid==os.getpid():return None
        try:
            path=Path('/proc')/str(pid)
            if path.stat().st_uid!=os.getuid():return None
            fields=(path/'stat').read_text().rsplit(') ',1)[1].split()
            if fields[0]=='Z':return None
            values=dict(item.split(b'=',1) for item in (path/'environ').read_bytes().split(b'\0') if b'=' in item)
            if values.get(b'TMPDIR')!=os.fsencode(tmp):return None
            executable=os.readlink(path/'exe').removesuffix(' (deleted)')
            if executable not in allowed:return None
            return fields[19],hashlib.sha256((path/'cmdline').read_bytes()).hexdigest()
        except (OSError,ValueError,IndexError):return None
    owned={int(p.name):value for p in Path('/proc').iterdir() if p.name.isdigit() and (value:=identity(int(p.name))) is not None}
    for action in (signal.SIGTERM,signal.SIGKILL):
        for pid,value in owned.items():
            if identity(pid)==value:
                with contextlib.suppress(ProcessLookupError):os.kill(pid,action)
        end=time.monotonic()+2
        while time.monotonic()<end and any(identity(pid)==value for pid,value in owned.items()):time.sleep(.05)
    assert not [pid for pid,value in owned.items() if identity(pid)==value],'Private interpreter cleanup'
    if owned:print('SCRIPT_FAILED_FIXTURE_REAP: PASS',len(owned),'exact owned generations reclaimed',flush=True)

def run(args):
 with helpers['fixture_home']('fury-scr-') as name,wf['fixture_origin']() as (url,visits):
    identity=hashlib.sha256(args.agent.read_bytes()).hexdigest()
    print('SCRIPT_AGENT_SHA256',identity,flush=True)
    home=Path(name);agent=helpers['Agent'](args.agent.resolve(),args.core.resolve(),home)
    agent.env['FURY_SECRET_PROBE']='FIXTURE_ENV_MUST_NOT_INHERIT'
    profiles=[];trees=[];orphan_ws=None;runtime_paths={args.agent.resolve()}
    def call(action,params=None,**kw):return agent.call('workflows.'+action,params or {},**kw)
    def doc(id):return next(d for d in call('list')['items'] if d['id']==id)
    def task(id):return next(t for t in agent.call('farm.list')['farms'] if t['id']==id)
    def record(id):return task(id)['history'][-1] if task(id)['history'] else None
    def trace(id):
        row=record(id)
        return call('trace',dict(task_id=id,run_id=row['id']))['trace'] if row else None
    def complete(id,timeout=60):
        row=wait(lambda:(v if v and v['state']!='running' else None) if (v:=record(id)) else None,'Script terminal farm record',timeout)
        return row,trace(id)
    def create(id,bindings=None,at=None,error=False,code=None,origin='local'):
        assert hashlib.sha256(args.agent.read_bytes()).hexdigest()==identity,'Agent executable changed during acceptance; synchronize the sidecar before building the desktop'
        version=doc(id)['versions'][-1]['number']
        spec=dict(request_id=str(uuid.uuid4()),action='workflow',workflow=dict(id=id,version=version,bindings=bindings or {},debug=False),once_at_ms=at or int(time.time()*1000),
            close_after=True,name='Script acceptance',urls=[],days=1,sites_per_day=[1,1],hours=[0,24],dwell_seconds=[1,1],follow_link=False,at_once=1,set_stage=False)
        result=agent.call('farm.create',dict(spec=spec,targets=[dict(id=profiles[0],name='Script environment',origin=origin,timezone='Etc/UTC')]),error=error,code=code)
        return result if error else result['id']
    def trust(id):
        d=doc(id);params=dict(id=id,revision=d['revision'],version=0)
        inspected=call('script.inspect',params)
        runtime_paths.add(Path(inspected['runtime']['path']))
        bad={**inspected,'runtime':{**inspected['runtime'],'sha256':'0'*64}}
        call('script.trust',{**params,**bad,'confirmed':True},error=True,code='script.untrusted')
        call('script.trust',{**params,**inspected,'confirmed':True})
        return inspected
    def save(language,source,inputs=None,secret=False,timeout=60000):
        graph=dict(inputs=inputs or [],outputs=['result'],steps=[],script=dict(language=language,source=source,entrypoint='main',timeout_ms=timeout,use_credentials=secret))
        id=call('save',dict(id='',revision=0,name=language+' acceptance',notes='',graph=graph))['id']
        call('publish',dict(id=id,revision=1));create(id,error=True,code='script.untrusted');trust(id)
        return id
    def verify_triggers():
        nonlocal orphan_ws
        profile=dict(id='',project_id=None,name='Trigger second environment',notes='',tags=[],status='',persona_id=persona['id'],fp_seed=76,proxy_id=None,timezone='Etc/UTC',languages=['en'],overrides={},start_urls=[],allow_no_proxy=True,last_opened_at=None)
        profiles.append(agent.call('profiles.upsert',profile)['id'])
        def create_trigger(id,pid,trigger):
            d=doc(id);spec=dict(request_id=str(uuid.uuid4()),action='workflow',workflow=dict(id=id,version=d['versions'][-1]['number'],bindings={},debug=False),once_at_ms=None,trigger=trigger,
                close_after=trigger['kind']!='on_open',name='Trigger '+d['name'],urls=[],days=1,sites_per_day=[1,1],hours=[0,24],dwell_seconds=[1,1],follow_link=False,at_once=1,set_stage=False)
            return agent.call('farm.create',dict(spec=spec,targets=[dict(id=pid,name='Trigger environment',origin='local',timezone='Etc/UTC')]))['id']
        docs=[];tasks=[];start=int(time.time()*1000)+2000
        for index,language in enumerate(['javascript','python']):
            source="async function main(c){await c.browser.navigate({url:"+json.dumps(url+'/trigger-'+language)+"});return {result:await c.browser.read({selector:'h1'})};}" if language=='javascript' else "def main(c):\n    c['browser'].navigate({'url':"+json.dumps(url+'/trigger-'+language)+"})\n    return {'result':c['browser'].read({'selector':'h1'})}\n"
            id=save(language,source);d=doc(id);title='Trigger '+('JavaScript' if index==0 else 'Python');call('save',dict(id=id,revision=d['revision'],name=title,notes='',graph=d['draft']));docs.append(id)
            tasks.append(create_trigger(id,profiles[index],dict(kind='interval',every_minutes=1,runs=2,start_at_ms=start)))
        for tid in tasks:
            def both_done():
                rows=task(tid)['history']
                if any(r['state'] not in ('running','done') for r in rows):
                    print('SCRIPT_TRIGGER_SLOT_DIAGNOSTIC',[(r['state'],r['code'],r['phase'],r['planned_ms'],r['started_ms']) for r in rows],flush=True)
                    raise AssertionError('An actual trigger slot did not complete')
                return len(rows)==2 and all(r['state']=='done' for r in rows)
            try:wait(both_done,'Actual two interval browser runs',100)
            except BaseException:
                print('SCRIPT_TRIGGER_TASK_DIAGNOSTIC',[(r['state'],r['code'],r['phase'],r['planned_ms'],r['started_ms']) for r in task(tid)['history']],flush=True);raise
        for tid in tasks:
            t=task(tid);assert len(t['history'])==2 and t['history'][1]['planned_ms']-t['history'][0]['planned_ms']==60000
            for row in t['history']:assert call('trace',dict(task_id=tid,run_id=row['id']))['trace']['outputs']['result']['value']=='Ready'
        assert not agent.call('status')['running']
        print('SCRIPT_TRIGGER_INTERVAL: PASS actual JS/Python two fixed 1-minute slots each; immutable snapshots; real browser outputs; no overlap; browsers reclaimed',flush=True)
        for id in docs:
            tid=create_trigger(id,profiles[0],dict(kind='on_open',runs=2))
            first=agent.call('profile.launch',dict(id=profiles[0],cdp=False,background=True))
            assert not set(first)&{'debug_port','ws','ws_endpoint','bidi_endpoint'},'Internal open-trigger connection never leaks in an unrequested response'
            row,result=complete(tid);assert row['state']=='done' and result['outputs']['result']['value']=='Ready'
            assert task(tid)['tracks'][profiles[0]]['sessions'][0]['opened_generation']==first['run_id'] and alive(first['pid'])
            agent.call('profile.launch',dict(id=profiles[0],cdp=False),error=True);assert len(task(tid)['history'])==1
            agent.call('farm.pause',dict(id=tid,paused=True));agent.call('profile.stop',dict(id=profiles[0]));paused=agent.call('profile.launch',dict(id=profiles[0],cdp=False,background=True));time.sleep(1.2);assert len(task(tid)['history'])==1 and alive(paused['pid'])
            agent.call('profile.stop',dict(id=profiles[0]));agent.call('farm.pause',dict(id=tid,paused=False));second=agent.call('profile.launch',dict(id=profiles[0],cdp=False,background=True));row,result=complete(tid)
            assert row['state']=='done' and len(task(tid)['history'])==2 and alive(second['pid']);agent.call('profile.stop',dict(id=profiles[0]))
            print('SCRIPT_TRIGGER_OPEN: PASS',doc(id)['draft']['script']['language'],'same launch generation/PID, no endpoint disclosure, repeated launch rejected, pause/no replay, completion keeps user browser open',flush=True)
        watcher=create_trigger(docs[0],profiles[0],dict(kind='on_open',runs=1));row,_=complete(create(docs[0]));assert row['state']=='done' and not task(watcher)['history'];agent.call('farm.cancel',dict(id=watcher))
        print('SCRIPT_TRIGGER_SELF_START: PASS existing task internal launch does not emit an open event',flush=True)
        for language in ['javascript','python']:
            source="async function main(){console.log('Started');await new Promise(r=>setTimeout(r,20000));return {result:1}}" if language=='javascript' else "def main(c):\n    import time\n    print('Started')\n    time.sleep(20)\n    return {'result':1}\n"
            for ending in ['cancel','timeout']:
                # Leave startup time within the budget so this checks a running source timeout.
                id=save(language,source,timeout=5000 if ending=='timeout' else 60000);tid=create_trigger(id,profiles[0],dict(kind='on_open',runs=1));opened=agent.call('profile.launch',dict(id=profiles[0],cdp=False,background=True))
                def borrowed_started():
                    row=record(tid);value=trace(tid)
                    if value and value.get('script') and 'Started' in value['script']['logs']:return True
                    if row and row['state']!='running':
                        raise AssertionError(('Borrowed browser script ended before source started',language,ending,
                                              row['state'],row.get('code'),row.get('started_ms'),row.get('finished_ms'),
                                              value.get('code') if value else None))
                    return False
                wait(borrowed_started,'Borrowed browser script started',30)
                if ending=='cancel':agent.call('farm.cancel',dict(id=tid))
                row,result=complete(tid);assert row['state']==('cancelled' if ending=='cancel' else 'failed'),row
                if ending=='timeout':assert row['code']=='wf.timeout'
                assert alive(opened['pid']) and profiles[0] in agent.call('status')['running'];agent.call('profile.stop',dict(id=profiles[0]))
                print('SCRIPT_TRIGGER_BORROWED_END: PASS',language,ending,'leaves same user browser alive',flush=True)
        # Finishing a task from an old opening must not close its replacement browser.
        id=save('javascript',"async function main(c){console.log('Generation started');await new Promise(r=>setTimeout(r,1500));await c.browser.navigate({url:"+json.dumps(url+'/old-generation')+"});return {result:1}}")
        tid=create_trigger(id,profiles[0],dict(kind='on_open',runs=1));old=agent.call('profile.launch',dict(id=profiles[0],cdp=False,background=True))
        wait(lambda:(v:=trace(tid)) and v.get('script') and 'Generation started' in v['script']['logs'],'Original generation starts',30)
        agent.call('profile.stop',dict(id=profiles[0]));replacement=agent.call('profile.launch',dict(id=profiles[0],cdp=False,background=True));row,_=complete(tid)
        assert old['run_id']!=replacement['run_id'] and alive(replacement['pid']) and row['state']=='failed';agent.call('profile.stop',dict(id=profiles[0]))
        print('SCRIPT_TRIGGER_GENERATION: PASS user close/reopen during execution; old connection fails without attaching or closing replacement generation',flush=True)
        id=save('javascript',"async function main(){console.log('Open crash started');await new Promise(r=>setTimeout(r,60000));return {result:1}}")
        tid=create_trigger(id,profiles[0],dict(kind='on_open',runs=2));opened=agent.call('profile.launch',dict(id=profiles[0],cdp=True,background=True));orphan_ws=opened['ws_endpoint']
        wait(lambda:(v:=trace(tid)) and v.get('script') and 'Open crash started' in v['script']['logs'],'Actual borrowed script before Agent crash',30)
        agent.process.kill();agent.process.wait(timeout=8);agent.log.close();agent.log=None;wf['health']['close_browser'](orphan_ws);orphan_ws=None;agent.start()
        t=task(tid);assert t['paused'] and t['review_required'] and t['history'][-1]['state']=='interrupted';time.sleep(1.2);assert len(task(tid)['history'])==1 and not agent.call('status')['running']
        agent.call('farm.acknowledge',dict(id=tid));agent.call('farm.pause',dict(id=tid,paused=False));time.sleep(1.2);assert len(task(tid)['history'])==1
        new=agent.call('profile.launch',dict(id=profiles[0],cdp=False,background=True));assert new['run_id']!=opened['run_id'];wait(lambda:len(task(tid)['history'])==2,'New opening only after crash review',20);agent.call('farm.cancel',dict(id=tid));complete(tid);assert alive(new['pid']);agent.call('profile.stop',dict(id=profiles[0]))
        print('SCRIPT_TRIGGER_CRASH: PASS actual Agent kill marks borrowed run interrupted; no replay/reopen after restart or resume; only a new random browser generation dispatches and cancel retains it',flush=True)
        # The next planned interval checks the original trust, not a freshly trusted graph.
        id=docs[0];tid=create_trigger(id,profiles[0],dict(kind='interval',every_minutes=1,runs=3,start_at_ms=int(time.time()*1000)+2000));d=doc(id);call('script.revoke',dict(id=id,revision=d['revision']));row,_=complete(tid);assert row['state']=='failed' and row['code']=='script.untrusted';assert task(tid)['paused'] and task(tid)['review_required'];assert not agent.call('status')['running']
        print('SCRIPT_TRIGGER_REVOKE: PASS next slot checks original trust, stops future dispatch and requests review',flush=True)
        if args.desktop:native(args,agent,home,url)
    def verify_trigger_backup():
        id=save('javascript','async function main(){return {result:1}}')
        created=[]
        for trigger in [dict(kind='interval',every_minutes=5,runs=3,start_at_ms=int(time.time()*1000)+300000),dict(kind='on_open',runs=3)]:
            spec=dict(request_id=str(uuid.uuid4()),action='workflow',workflow=dict(id=id,version=1,bindings={},debug=False),once_at_ms=None,trigger=trigger,close_after=trigger['kind']!='on_open',name='Trigger backup '+trigger['kind'],urls=[],days=1,sites_per_day=[1,1],hours=[0,24],dwell_seconds=[1,1],follow_link=False,at_once=1,set_stage=False)
            created.append(agent.call('farm.create',dict(spec=spec,targets=[dict(id=profiles[0],name='Script environment',origin='local',timezone='Etc/UTC')]))['id'])
        before={tid:task(tid) for tid in created};backup=runpy.run_path(str(HERE/'verify-backup.py'))['job']
        snapshot=backup(agent,dict(operation='create',directory=str(home/'backups')));assert snapshot['state']=='complete',snapshot
        with helpers['fixture_home']('fury-trigger-restore-') as restoration:
            restored=Path(restoration)/'copy';result=backup(agent,dict(operation='restore',path=snapshot['result']['path'],target=str(restored)));assert result['state']=='complete',result
            copy=helpers['Agent'](args.agent.resolve(),args.core.resolve(),restored)
            try:
                copy.start();rows=copy.call('farm.list')['farms'];assert len(rows)==2
                for d in rows:
                    assert d['paused'] and not d['history'];assert d['spec']==before[d['id']]['spec'];assert d['tracks']==before[d['id']]['tracks']
                assert not copy.call('status')['running']
                print('SCRIPT_TRIGGER_BACKUP: PASS actual encrypted full backup restores both trigger kinds, exact fixed invocation/sessions and paused schedules; no dispatch',flush=True)
            finally:copy.stop()
    def verify_recovery_storage():
        assert home.name.startswith('fury-scr-') and (home/'fury.db').is_file()
        graph=dict(inputs=[],outputs=[],steps=[])
        content=dict(name='Recovery write failure',notes='PRIVATE_RECOVERY_DATABASE_FIXTURE',graph=graph,reset_trust=False)
        opened=call('recovery.open',dict(document_id='',base_revision=0,content=content));assert set(opened)=={'recovery'},'Autosave never transfers the full flow/version library'
        updated=call('recovery.save',dict(id=opened['recovery']['id'],revision=opened['recovery']['revision'],content=content));assert set(updated)=={'recovery'};recovery=updated['recovery']
        with contextlib.closing(sqlite3.connect(home/'fury.db',timeout=5)) as db:
            before=db.execute("SELECT value FROM agent_settings WHERE key='workflow_library'").fetchone()[0]
            assert content['notes'] not in before
            db.executescript("CREATE TRIGGER recovery_fixture_insert BEFORE INSERT ON agent_settings WHEN NEW.key='workflow_library' BEGIN SELECT RAISE(ABORT,'FIXTURE_WRITE_FAILURE'); END; CREATE TRIGGER recovery_fixture_update BEFORE UPDATE ON agent_settings WHEN NEW.key='workflow_library' BEGIN SELECT RAISE(ABORT,'FIXTURE_WRITE_FAILURE'); END;")
            try:
                call('save',dict(recovery_id=recovery['id'],recovery_revision=recovery['revision']),error=True)
                assert db.execute("SELECT value FROM agent_settings WHERE key='workflow_library'").fetchone()[0]==before,'Failed commit preserves original ciphertext and unsaved buffer'
                assert not call('list')['items'] and call('recovery.read',dict(id=recovery['id'],revision=recovery['revision']))['recovery']['content']==content
            finally:db.executescript('DROP TRIGGER recovery_fixture_insert; DROP TRIGGER recovery_fixture_update;')
        result=call('save',dict(recovery_id=recovery['id'],recovery_revision=recovery['revision']))
        assert result['items'][0]['notes']==content['notes'] and not result['recoveries']
        call('delete',dict(id=result['id'],revision=1))
        print('WORKFLOW_RECOVERY_DATABASE_FAILURE: PASS actual SQLite aborted write preserves ciphertext/buffer/no formal record; same revision retries and consumes atomically; fixture only',flush=True)
    def verify_backpressure():
        body=tree_source('javascript')
        before=" await new Promise(resolve=>setTimeout(resolve,60000));return {result:'late'};"
        after=" await new Promise(resolve=>setTimeout(resolve,500)); await context.browser.navigate({url:"+json.dumps(url+'/backpressure')+"}); await context.browser.type({selector:'#name',text:'x'.repeat(12000)}); await context.browser.click({selector:'button'}); for(let i=0;i<100;i++)context.browser.read({selector:'h1'}); while(true){}"
        assert before in body
        for ending in ['timeout','cancel']:
            tid=create(save('javascript',body.replace(before,after),timeout=5000 if ending=='timeout' else 60000))
            pids=wait(lambda:tree_pids(tid),'Backpressured interpreter identities',45)
            if ending=='cancel':time.sleep(2);agent.call('farm.cancel',dict(id=tid))
            row,result=complete(tid,timeout=18)
            assert row['state']==('failed' if ending=='timeout' else 'cancelled'),row
            if ending=='timeout':assert row['code']=='wf.timeout',row
            wait(lambda:all(not alive(pid) for pid in pids),'Backpressured interpreter and detached child reclaimed',12)
            print('SCRIPT_BACKPRESSURE: PASS',ending,'100 unread 12 KiB browser replies plus CPU loop; interpreter and detached child reclaimed',flush=True)
    def verify_limits():
        flood="async function main(){console.log('x'.repeat(70000));return {result:1}}"
        tid=create(save('javascript',flood));row,result=complete(tid)
        assert row['state']=='failed' and row['code']=='script.outputLimit',row
        assert len(json.dumps(result))<70000
        for language in ['javascript','python']:
            source="async function main(){console.log('界'.repeat(6000));return {result:1}}" if language=='javascript' else "def main(c):\n    print('界'*6000)\n    return {'result':1}\n"
            tid=create(save(language,source));row,result=complete(tid)
            assert row['state']=='done' and result['script']['logs']=='界'*6000+'\n',(language,row,result)
        print('SCRIPT_LIMITS: PASS oversized output gets outputLimit; actual 18 KiB Unicode JS/Python logs fully flushed and framed; bounded encrypted record',flush=True)
    def tree_pids(id):
        value=trace(id)
        row=record(id)
        match=re.search(r'TREE (\d+) (\d+)',value['script']['logs']) if value and value.get('script') else None
        if not match and row and row['state'] not in ('running','done'):
            raise AssertionError(('tree terminated before observed identities',row,value))
        if not match:return None
        pids=[int(v) for v in match.groups()]
        trees.extend((pid,started) for pid in pids if (started:=process_generation(pid)) is not None)
        return pids
    try:
        agent.start()
        persona=next(p for p in agent.call('personas.list') if p['os'].startswith('Windows '))
        profile=agent.call('profiles.upsert',dict(id='',project_id=None,name='Script environment',notes='',tags=[],status='',persona_id=persona['id'],fp_seed=75,
            proxy_id=None,timezone='Etc/UTC',languages=['en'],overrides={},start_urls=[],allow_no_proxy=True,last_opened_at=None))['id'];profiles.append(profile)
        if args.triggers_backup_only:
            verify_trigger_backup();return
        if args.triggers_only:
            verify_triggers();return
        if args.triggers_native_only:
            native(args,agent,home,url);return
        if args.recovery_storage_only:
            verify_recovery_storage();return
        if args.backpressure_only:
            verify_backpressure()
            return
        if args.limits_only:
            verify_limits()
            return
        if args.files_only or args.recovery_only:
            assert args.desktop
            native(args,agent,home,url)
            return
        if args.native_only:
            assert args.desktop
            native(args,agent,home,url)
            return
        for language in ['javascript','python']:
            source='''async function main(context) {
 if(process.env.FURY_SECRET_PROBE)throw new Error('Inherited Agent environment');
 await context.browser.navigate({url:context.inputs.url});
 await context.browser.type({selector:'#name',text:'script-js'});await context.browser.click({selector:'button'});
 const result=await context.browser.read({selector:'h1'});console.log('Browser complete');
 return {result,env:process.env.FURY_SECRET_PROBE||null};
}''' if language=='javascript' else '''def main(context):
    import os
    assert 'FURY_SECRET_PROBE' not in os.environ
    b=context['browser']
    b.navigate({'url':context['inputs']['url']})
    b.type({'selector':'#name','text':'script-py'})
    b.click({'selector':'button'})
    print('Browser complete')
    return {'result':b.read({'selector':'h1'})}
'''
            id=save(language,source,[wf['input_']('url','text')]);create(id,dict(url=url),error=True,code='script.localOnly',origin='team')
            tid=create(id,dict(url=url+'/'+language),at=int(time.time()*1000)+2500)
            d=doc(id);call('save',dict(id=id,revision=d['revision'],name='Metadata rename',notes='Pinned source remains identical',graph=d['draft']))
            row,result=complete(tid);assert row['state']=='done',(row,result)
            assert result['outputs']['result']['value']=='Saved script-'+('js' if language=='javascript' else 'py'),result
            assert result['script']['source_digest']==doc(id)['script_trust']['source_digest'] and result['version']==1
            assert 'Browser complete' in result['script']['logs'] and not agent.call('status')['running']
            print('SCRIPT_BROWSER: PASS',language,'actual navigation/type/click/read, trusted runtime, pinned version, original farm close/readback',flush=True)

            # A changed draft invalidates a previously accepted, queued claim.
            tid=create(id,dict(url=url),at=int(time.time()*1000)+1800);d=doc(id);g=d['draft'];g['script']['source']+='\n# changed' if language=='python' else '\n// changed'
            call('save',dict(id=id,revision=d['revision'],name=d['name'],notes='',graph=g));row,result=complete(tid)
            assert row['state']=='failed' and row['code']=='script.untrusted' and not agent.call('status')['running'],row

            for ending in ['cancel','timeout','revoke','failure','return']:
                body=tree_source(language)
                if ending=='failure':body=body.replace("return {result:'late'};","throw new Error('Fixture failure');").replace("60000","1") if language=='javascript' else body.replace('time.sleep(60)','time.sleep(0.01)').replace("return {'result':'late'}","raise ValueError('Fixture failure')")
                if ending=='return':body=body.replace('60000','1') if language=='javascript' else body.replace('time.sleep(60)','time.sleep(0.01)')
                id=save(language,body,timeout=5000 if ending=='timeout' else 60000)
                tid=create(id);pids=wait(lambda:tree_pids(tid),language+' '+ending+' owned tree identities',45)
                if ending=='cancel':agent.call('farm.cancel',dict(id=tid))
                if ending=='revoke':d=doc(id);call('script.revoke',dict(id=id,revision=d['revision']))
                row,result=complete(tid);expected={'cancel':'cancelled','timeout':'failed','revoke':'failed','failure':'failed','return':'done'}[ending]
                assert row['state']==expected,(ending,row,result)
                if ending=='timeout':assert row['code']=='wf.timeout',row
                if ending=='revoke':assert row['code']=='script.untrusted',row
                wait(lambda:all(not alive(pid) for pid in pids),'Interpreter and detached descendant reclaimed',12)
                assert not agent.call('status')['running']
                print('SCRIPT_TREE: PASS',language,ending,'interpreter and detached child exited before terminal task',flush=True)

            secret='FIXTURE_SCRIPT_PRIVATE_7319'
            sid=call('secrets.save',dict(id='',name='Script credential',value=secret))['id']
            source="async function main(c){for(const ch of c.inputs.password)console.log(ch);process.stderr.write(c.inputs.password);return {result:c.inputs.password};}" if language=='javascript' else "def main(c):\n    import sys\n    for ch in c['inputs']['password']: print(ch)\n    sys.stderr.write(c['inputs']['password'])\n    return {'result':c['inputs']['password']}\n"
            id=save(language,source,[wf['input_']('password','secret')],secret=True);tid=create(id,dict(password=dict(secret_id=sid)));row,result=complete(tid)
            assert row['state']=='done' and result['script']['hidden'] and result['script']['logs']=='' and result['outputs']==dict(result=dict(sensitive=True)),result
            assert secret not in json.dumps(result) and secret not in json.dumps(task(tid)) and secret.encode() not in (home/'runtime.log').read_bytes()
            print('SCRIPT_SECRETS: PASS',language,'explicit reference; split stdout/stderr/result entirely hidden; no scheduler or Agent log plaintext',flush=True)

        # Worker shutdown when its owning Agent dies, followed by durable recovery.
        for language in ['javascript','python']:
            id=save(language,tree_source(language));tid=create(id);pids=wait(lambda:tree_pids(tid),'Crash fixture tree',45)
            port,path=(home/'profiles'/profile/'DevToolsActivePort').read_text().splitlines()[:2];orphan_ws=f'ws://127.0.0.1:{port}{path}'
            agent.process.kill();agent.process.wait(timeout=5);agent.log.close();agent.log=None
            wait(lambda:all(not alive(pid) for pid in pids),'Agent EOF reclaims interpreter tree',12)
            wf['health']['close_browser'](orphan_ws);orphan_ws=None
            agent.start();row=record(tid);assert row['state']=='interrupted' and task(tid)['paused'],row
            assert trace(tid)['state']=='interrupted';time.sleep(1.2);assert len(task(tid)['history'])==1 and not agent.call('status')['running']
            print('SCRIPT_CRASH_RECOVERY: PASS',language,'actual Agent kill, EOF cleanup, interrupted claim and no replay after restart',flush=True)
        verify_backpressure()
        verify_limits()
        if args.desktop:native(args,agent,home,url)
    finally:
        if orphan_ws:
            with contextlib.suppress(Exception):wf['health']['close_browser'](orphan_ws)
        for profile in profiles:
            with contextlib.suppress(Exception):agent.call('profile.stop',dict(id=profile))
        with contextlib.suppress(Exception):
            for item in call('list')['items']:
                if item.get('script_trust'):runtime_paths.add(Path(item['script_trust']['runtime']['path']))
        agent.stop()
        reap_fixture_interpreters(args,runtime_paths)
        assert hashlib.sha256(args.agent.read_bytes()).hexdigest()==identity,'Agent executable was overwritten during acceptance'
        reused=sum(1 for pid,started in trees if (generation:=process_generation(pid)) is not None and generation!=started)
        if reused:print('SCRIPT_PID_REUSE: PASS',reused,'new process generations excluded from original tree checks',flush=True)
        assert all(not alive(pid,started) for pid,started in trees),'No task-owned interpreter descendants left'
 print('SCRIPT_FIXTURE_CLEANUP: PASS owned home/processes removed; installed user data untouched',flush=True)

def native(args,agent,home,url):
    if args.triggers_only or args.triggers_native_only:
        for language in ['javascript','python']:
            title='Native trigger '+('JavaScript' if language=='javascript' else 'Python')
            source="async function main(c){await c.browser.navigate({url:"+json.dumps(url+'/native-trigger')+"});return {result:await c.browser.read({selector:'h1'})};}" if language=='javascript' else "def main(c):\n    c['browser'].navigate({'url':"+json.dumps(url+'/native-trigger')+"})\n    return {'result':c['browser'].read({'selector':'h1'})}\n"
            graph=dict(inputs=[],outputs=['result'],steps=[],script=dict(language=language,source=source,entrypoint='main',timeout_ms=60000,use_credentials=False))
            id=agent.call('workflows.save',dict(id='',revision=0,name=title,notes='',graph=graph))['id'];params=dict(id=id,revision=1,version=0)
            inspected=agent.call('workflows.script.inspect',params);agent.call('workflows.script.trust',{**params,**inspected,'confirmed':True});agent.call('workflows.publish',dict(id=id,revision=2))
    if os.name!='nt':return native_linux(args,agent,home,url)
    app=None
    with (home/'native-script.log').open('wb') as log:
      try:
        env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9336','WEBVIEW2_USER_DATA_FOLDER':str(home/'webview')}
        def launch():return subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        app=launch()
        def ready():
            assert app.poll() is None,'Native script desktop remains open'
            try:
                with urllib.request.urlopen('http://127.0.0.1:9336/json/version',timeout=1):return True
            except OSError:return False
        wait(ready,'Actual script WebView',30)
        resize=runpy.run_path(str(HERE/'verify-proxy-session.py'))['window_size']
        modes=[('files',1280,800),('script-minimum-dark',900,560),('script-wide-dark',1280,800),('script-minimum-light',900,560),('script-wide-light',1280,800)] if args.files_only else [('script',1280,800),('script-minimum-dark',900,560),('script-wide-dark',1280,800),('script-minimum-light',900,560),('script-wide-light',1280,800)]
        if args.triggers_only or args.triggers_native_only:
            for mode,width,height in [('triggers',1280,800),('triggers-visual-dark-900',900,560),('triggers-visual-dark-1280',1280,800),('triggers-visual-light-900',900,560),('triggers-visual-light-1280',1280,800)]:
                resize(app.pid,width,height)
                subprocess.run(['node',str(HERE/'verify-workflows.mjs'),'http://127.0.0.1:9336',mode,url],check=True,timeout=160)
            print('SCRIPT_TRIGGERS_WINDOWS_NATIVE: PASS actual interval and open-trigger task creation, readback/browser results, pause/resume/cancel; themes and keyboard',flush=True)
            return
        if args.recovery_only:
            def verify(mode,width=1280,height=800):
                resize(app.pid,width,height)
                subprocess.run(['node',str(HERE/'verify-workflows.mjs'),'http://127.0.0.1:9336',mode,url],check=True,timeout=180)
            snapshots=[]
            for language in ['js','py']:
                for stage in ['new','existing']:
                    verify('recovery-prepare-'+stage+'-'+language)
                    app.kill();app.wait(timeout=8);helpers['wait_windows_webview_exit'](home/'webview',app.pid)
                    agent.process.kill();agent.process.wait(timeout=8);agent.log.close();agent.log=None;agent.start()
                    app=launch();wait(ready,'Restarted native recovery WebView',30)
                    verify('recovery-resume-'+stage+'-'+language)
                    for task in agent.call('farm.list')['farms']:
                        if task['history']:
                            def terminal():
                                current=next(t for t in agent.call('farm.list')['farms'] if t['id']==task['id'])['history'][-1]
                                return current if current['state']!='running' else None
                            run=wait(terminal,'Actual farm terminal state after trace publication',15)
                            view=agent.call('workflows.trace',dict(task_id=task['id'],run_id=run['id']))
                            assert run['state']=='done',run
                            snapshots.append((task['id'],run['id'],view['definition']))
            verify('recovery-conflicts')
            for mode,width,height in [('recovery-visual-dark',900,560),('recovery-visual-dark',1280,800),('recovery-visual-light',900,560),('recovery-visual-light',1280,800)]:verify(mode+'-'+str(width),width,height)
            for task_id,run_id,definition in snapshots:
                assert agent.call('workflows.trace',dict(task_id=task_id,run_id=run_id))['definition']==definition,'Accepted task snapshots never change after recovery'
            assert not agent.call('workflows.list')['recoveries']
            print('WORKFLOW_RECOVERY_WINDOWS_NATIVE: PASS four manager+Agent crashes; new/existing JS/Python recovered and actually executed; version/history/accepted snapshots; quota/retry/conflicts/copy/focus/themes',flush=True)
            return
        for mode,width,height in modes:
            resize(app.pid,width,height)
            subprocess.run(['node',str(HERE/'verify-workflows.mjs'),'http://127.0.0.1:9336',mode,url],env={**os.environ,'FURY_SCRIPT_FILES_HOME':str(home),'FURY_NATIVE_OWNER_PID':str(app.pid)},check=True,timeout=240)
        for language in ['JavaScript','Python']:
            if args.files_only:
                copy=next(d for d in agent.call('workflows.list')['items'] if d['name']=='独立重导入'+language)
                assert not copy.get('script_trust') and copy['source']['name']=='export-'+('js' if language=='JavaScript' else 'py')+'.json'
            d=next(d for d in agent.call('workflows.list')['items'] if d['name']=='原生'+language+'脚本')
            assert d['versions'][0]['graph']['script']['entrypoint']=='main' and d['script_trust']
            task=next(t for t in agent.call('farm.list')['farms'] if t['spec']['name']=='试跑 · 原生'+language+'脚本')
            assert task['history'][-1]['state']=='done'
        print('SCRIPT_NATIVE_READBACK: PASS independent IPC reads source/version/trust and actual completed native tasks',flush=True)
      finally:
        if app and app.poll() is None:
            subprocess.run(['pwsh','-NoProfile','-Command',f'(Get-Process -Id {app.pid} -ErrorAction SilentlyContinue).CloseMainWindow() | Out-Null'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW,timeout=8)
            try:app.wait(timeout=12)
            except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=8)
        if app:helpers['wait_windows_webview_exit'](home/'webview',app.pid)

def native_linux(args,agent,home,url):
    import gi
    gi.require_version('Atspi','2.0')
    from gi.repository import Atspi,GLib
    Atspi.init();Atspi.set_timeout(1500,1500)
    app=None
    with (home/'native-script.log').open('wb') as log:
      try:
        env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'GDK_BACKEND':'x11','GTK_IM_MODULE':'gtk-im-context-simple','XMODIFIERS':'@im=none','WEBKIT_DISABLE_DMABUF_RENDERER':'1'}
        env.pop('WAYLAND_DISPLAY',None)
        app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log)
        def nodes():
            root=Atspi.get_desktop(0)
            def walk(queue):
                result=[]
                while queue and len(result)<2500:
                    node=queue.pop(0)
                    if node is None:continue
                    result.append(node)
                    queue.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(),2500-len(result))))
                return result
            apps=[]
            for index in range(root.get_child_count()):
                child=root.get_child_at_index(index)
                if child is not None and child.get_process_id()==app.pid:apps.append(child)
            result=walk(apps)
            dialogs=[n for n in result if n.get_role() in (Atspi.Role.DIALOG,Atspi.Role.FILE_CHOOSER) and n.get_state_set().contains(Atspi.StateType.SHOWING)]
            active=[node for node in dialogs if node.get_name() in ('Review and trust','Import workflow or script','Export workflow or script')] or dialogs
            return walk([active[-1]]) if active else result
        def find(name,roles=None,contains=False):
            observed=[]
            def locate():
                nonlocal observed
                assert app.poll() is None,'Actual Linux script desktop stays open'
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
            try:return wait(locate,'Native script control '+name,25)
            except AssertionError:
                print('SCRIPT_LINUX_CONTROLS',observed[-55:],flush=True);raise
        def click(name,roles=(Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON),contains=False):assert find(name,roles,contains).get_action_iface().do_action(0)
        def fill(name,value):linux['type_input'](app.pid,find(name,(Atspi.Role.ENTRY,Atspi.Role.TEXT)),value)
        def trace(name):
            tasks=[t for t in agent.call('farm.list')['farms'] if t['spec']['name']=='Trial · '+name]
            if not tasks or not tasks[-1]['history']:return None
            task=tasks[-1];return agent.call('workflows.trace',dict(task_id=task['id'],run_id=task['history'][-1]['id']))['trace']
        click('Tasks');click('Workflows')
        if args.triggers_only or args.triggers_native_only:
            def tasks_tab():
                matches=[n for n in nodes() if n.get_name()=='Tasks' and n.get_role()==Atspi.Role.PUSH_BUTTON]
                assert len(matches)>=2;assert matches[-1].get_action_iface().do_action(0)
            def task(title):return next(t for t in agent.call('farm.list')['farms'] if t['spec']['name']==title)
            def combo(name,index):
                node=find(name,(Atspi.Role.COMBO_BOX,));assert node.get_component_iface().grab_focus()
                linux['owned_window'](app.pid,key=0xff50)
                for _ in range(index):linux['owned_window'](app.pid,key=0xff54)
                linux['owned_window'](app.pid,key=0xff0d)
            def create_ui(title,kind):
                click('New task');fill('Task name',title);combo('Action',2);find('Workflow',(Atspi.Role.COMBO_BOX,));combo('Workflow',1+next(i for i,d in enumerate([d for d in agent.call('workflows.list')['items'] if d['versions']]) if d['name']=='Native trigger '+('JavaScript' if kind=='interval' else 'Python')))
                click('Script environment',(Atspi.Role.CHECK_BOX,));combo('Schedule',2 if kind=='interval' else 3)
                find('Local Chromium environments only. Uses the selected',contains=True)
                fill('Interval (minutes)' if kind=='interval' else 'Opening events per environment','1' if kind=='interval' else '2')
                if kind=='interval':fill('Planned slots per environment','2')
                click('Allow this task',roles=(Atspi.Role.CHECK_BOX,),contains=True);click('Save task');find(title,(Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON))
            tasks_tab();create_ui('Native interval task','interval')
            wait(lambda:len(task('Native interval task')['history'])==2 and all(r['state']=='done' for r in task('Native interval task')['history']),'Actual GTK two interval browser runs',100)
            assert task('Native interval task')['spec']['trigger']['every_minutes']==1
            create_ui('Native open task','on_open');d=task('Native open task');assert not d['history'] and not d['spec']['close_after']
            pid=d['targets'][0]['id'];opened=agent.call('profile.launch',dict(id=pid,cdp=False,background=True));wait(lambda:task('Native open task')['history'] and task('Native open task')['history'][-1]['state']=='done','GTK-created open task actual browser',40)
            assert alive(opened['pid']) and not set(opened)&{'debug_port','ws_endpoint'};agent.call('profile.stop',dict(id=pid))
            click('Native open task');click('Pause dispatch');wait(lambda:task('Native open task')['paused'],'Native pause persisted',10);click('Resume dispatch');click('Cancel task');click('Cancel task');wait(lambda:task('Native open task')['cancelled'],'Native cancellation persisted',10)
            print('SCRIPT_TRIGGERS_LINUX_FLOW: PASS actual GTK interval/open create, two browser slots, same borrowed browser and persisted pause/resume/cancel',flush=True)
            for theme,label in [('dark','Dark'),('light','Light')]:
                click('Settings');click(label);click('Done');click('Tasks');tasks_tab();click('New task');combo('Action',2);find('Workflow',(Atspi.Role.COMBO_BOX,));combo('Schedule',3);find('Runs trusted code',contains=True)
                for width,height in [(900,560),(1280,800)]:
                    path=HERE.parent/f'dist-win/script-triggers-linux-{theme}-{width}.png'
                    linux['capture_window'](app.pid,width,height,path)
                    assert find('Opening events per environment',(Atspi.Role.ENTRY,Atspi.Role.TEXT)).get_component_iface().grab_focus()
                    linux['owned_window'](app.pid,key=0xff09)
                    linux['capture_window'](app.pid,width,height,path)
                assert find('Opening events per environment',(Atspi.Role.ENTRY,Atspi.Role.TEXT)).get_component_iface().grab_focus()
                linux['owned_window'](app.pid,key=0xff1b);click('Discard draft')
            print('SCRIPT_TRIGGERS_LINUX_NATIVE: PASS actual GTK interval/open create, two browser intervals and borrowed-browser result; persisted pause/resume/cancel; themes 900/1280 and keyboard',flush=True)
            return
        if args.recovery_only:
            def call(action,**params):return agent.call('workflows.'+action,params)
            def saved(title):return next(d for d in call('list')['items'] if d['name']==title)
            def text(name):return Atspi.Text.get_text(find(name,(Atspi.Role.ENTRY,Atspi.Role.TEXT)).get_text_iface(),0,-1)
            def retained():find('Recovery point kept at',contains=True)
            def close_editor():
                assert find('Close',(Atspi.Role.PUSH_BUTTON,)).get_component_iface().grab_focus()
                linux['owned_window'](app.pid,key=0xff1b);find('Search workflows',(Atspi.Role.ENTRY,Atspi.Role.TEXT))
            def run_script(title):
                click('Review and trust');click('Trust this code and interpreter');find('Revoke trust');click('Publish version');find('published',contains=True);click('Try in one environment')
                fill('URL',url+'/recovery-native');click('Script environment',(Atspi.Role.CHECK_BOX,));click('Allow this task to launch',roles=(Atspi.Role.CHECK_BOX,),contains=True);click('Save task')
                wait(lambda:(v if v and v['state']=='paused' else None) if (v:=trace(title)) else None,'Recovered Linux script paused',45)
                click('Continue');wait(lambda:(v if v and v['state']=='complete' else None) if (v:=trace(title)) else None,'Recovered Linux script actual browser result',45)
                find('Ready');click('Close');click('Workflows')
            for language in ['JavaScript','Python']:
                for stage in ['new','existing']:
                    title='Recovery '+language+' '+stage
                    if stage=='new':click(language+' script',contains=True)
                    else:click('Recovery '+language+' new')
                    source="async function main(c){await c.browser.navigate({url:c.inputs.url});console.log('Recovery "+stage+"');return {result:await c.browser.read({selector:'h1'})};}" if language=='JavaScript' else "def main(c):\n    c['browser'].navigate({'url':c['inputs']['url']})\n    print('Recovery "+stage+"')\n    return {'result':c['browser'].read({'selector':'h1'})}\n"
                    fill('Workflow name',title);fill('Script source',source);retained()
                    summaries=call('list')['recoveries'];assert len(summaries)==1 and summaries[0]['name']==title
                    assert not any(d['name']==title for d in call('list')['items'])
                    app.kill();app.wait(timeout=8);agent.process.kill();agent.process.wait(timeout=8);agent.log.close();agent.log=None;agent.start()
                    app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log)
                    click('Tasks');click('Workflows');find('Unsaved edits to recover',contains=True);click('Review and recover')
                    assert text('Script source')==source
                    before=saved('Recovery '+language+' new') if stage=='existing' else None
                    history=json.dumps(before['versions']) if before else '[]'
                    click('Save draft');find('Draft saved');d=saved(title);assert d['draft']['script']['source']==source and not d.get('script_trust');assert json.dumps(d['versions'])==history;assert not call('list')['recoveries']
                    run_script(title)
                    if stage=='existing':
                        task=next(t for t in agent.call('farm.list')['farms'] if t['spec']['name']=='Trial · '+title)
                        run_id=task['history'][-1]['id'];view=call('trace',task_id=task['id'],run_id=run_id)['definition']
                        click(title);assert find('Published versions').get_component_iface().grab_focus();linux['owned_window'](app.pid,key=0xff0d);before=saved(title);old=before['versions'][0]['graph']['script']['source'];versions=json.dumps(before['versions'])
                        def oldest():
                            matches=[n for n in nodes() if n.get_name()=='Use as draft' and n.get_role()==Atspi.Role.PUSH_BUTTON]
                            assert matches;assert matches[-1].get_action_iface().do_action(0)
                        oldest();click('Cancel');assert text('Script source')==source
                        oldest();click('Use as draft');assert text('Script source')==old
                        click('Undo');assert text('Script source')==source;click('Redo');assert text('Script source')==old
                        click('Save draft');find('Draft saved');d=saved(title);assert json.dumps(d['versions'])==versions and not d.get('script_trust')
                        assert call('trace',task_id=task['id'],run_id=run_id)['definition']==view
                        run_script(title)
                    print('WORKFLOW_RECOVERY_LINUX_CRASH: PASS',language,stage,'actual manager+Agent kill/restart/recover/save/retrust/browser; version history and accepted snapshots preserved',flush=True)
            title='Recovery Python existing';original=saved(title);click(title);fill('Description','Unsaved Linux conflict');retained()
            call('save',id=original['id'],revision=original['revision'],name=title,notes='Other window',graph=original['draft'])
            click('Save draft');find('This workflow changed in another window',contains=True);assert text('Description')=='Unsaved Linux conflict'
            click('Save as new workflow');click('Save as new workflow');find('Draft saved');assert saved(title)['id']==original['id']
            copies=[d for d in call('list')['items'] if d['id']!=original['id'] and d['notes']=='Unsaved Linux conflict'];assert len(copies)==1 and not copies[0].get('script_trust')
            close_editor()
            for i in range(20):call('recovery.open',document_id='',base_revision=0,content=dict(name='Quota '+str(i),notes='',graph=dict(inputs=[],outputs=[],steps=[])))
            click('Python script',contains=True);fill('Workflow name','Linux recovery quota retry');find('Recovery storage is full',contains=True);click('Manage recovery points')
            click('Discard recovery');click('Discard recovery');find('19 / 20 recovery points retained');click('Done');retained()
            click('Save draft');find('Draft saved');assert saved('Linux recovery quota retry')['draft']['script']['language']=='python'
            close_editor()
            for item in call('list')['recoveries']:call('recovery.discard',id=item['id'],revision=item['revision'])
            for theme,label in [('dark','Dark'),('light','Light')]:
                click('Settings');click(label);click('Done');click('Workflows');click('Recovery JavaScript existing');fill('Description','Visual recovery');retained()
                for width,height in [(900,560),(1280,800)]:linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/workflows-recovery-linux-{theme}-{width}.png')
                linux['owned_window'](app.pid,key=0xff1b);click('Keep editing');assert text('Description')=='Visual recovery'
                linux['owned_window'](app.pid,key=0xff1b);click('Discard changes');find('Search workflows')
                assert not call('list')['recoveries']
            print('WORKFLOW_RECOVERY_LINUX_NATIVE: PASS four real crashes/new and existing/two languages/browser; old versions cancel-confirm-undo-redo; stale save/independent copy; themes 900/1280; keyboard/keep/discard',flush=True)
            return
        if args.files_only:
            def choose(path,cancel=False,save=False):
                title='Export workflow or script' if save else 'Import workflow or script'
                find(title)
                if cancel:click('Cancel');return
                linux['owned_window'](app.pid,key=ord('l'),modifiers=(0xffe3,),title=title)
                def location():
                    return next((n for n in nodes() if n.get_role() in (Atspi.Role.ENTRY,Atspi.Role.TEXT) and n.get_state_set().contains(Atspi.StateType.FOCUSED)),None)
                try:entry=wait(location,'Native GTK location entry',10)
                except AssertionError:
                    print('GTK_CHOOSER_CONTROLS',[(n.get_name(),n.get_role_name(),n.get_state_set().contains(Atspi.StateType.FOCUSED)) for n in nodes()],flush=True);raise
                linux['type_input'](app.pid,entry,str(path),window_title=title);click('Save' if save else 'Open')
                time.sleep(.3)
            for language in ['JavaScript','Python']:
                ext='js' if language=='JavaScript' else 'py';title='Native '+language+' script'
                source="async function main(c){await c.browser.navigate({url:"+json.dumps(url+'/file-js')+"});return {result:await c.browser.read({selector:'h1'})};}" if language=='JavaScript' else "def main(c):\n    c['browser'].navigate({'url':"+json.dumps(url+'/file-py')+"})\n    return {'result':c['browser'].read({'selector':'h1'})}\n"
                path=home/(title+'.'+ext);path.write_text(source,encoding='utf-8')
                click('Import file');choose(path,cancel=True)
                click('Import file');choose(path);find('Review imported workflow');fill('Returned field names','result');click('Import as new draft');find('Edit workflow')
                click('Review and trust');click('Trust this code and interpreter');find('Revoke trust');click('Publish version');find('Version 1 published');click('Try in one environment')
                click('Script environment',(Atspi.Role.CHECK_BOX,));click('Allow this task to launch',roles=(Atspi.Role.CHECK_BOX,),contains=True);click('Save task')
                wait(lambda:(v if v and v['state']=='paused' else None) if (v:=trace(title)) else None,'Imported script initial checkpoint',45)
                click('Continue');wait(lambda:(v if v and v['state']=='complete' else None) if (v:=trace(title)) else None,'Imported native '+language+' real browser',45)
                find('Ready');click('Close');click('Workflows');click(title)
                assert Atspi.Text.get_text(find('Script source',(Atspi.Role.ENTRY,Atspi.Role.TEXT)).get_text_iface(),0,-1)==source
                linux['owned_window'](app.pid,key=0xff1b)
                # Narrow the original library so every action belongs to this one row.
                fill('Search workflows',title);click('Export file');find('File format')
                click('Choose where to save');choose(home/('cancelled-'+ext+'.json'),cancel=True,save=True);assert not (home/('cancelled-'+ext+'.json')).exists();click('Cancel')
                exported=home/('export-'+ext+'.json');click('Export file');click('Choose where to save');choose(exported,save=True)
                wait(exported.exists,'Actual GTK JSON saved file',15);data=json.loads(exported.read_text(encoding='utf-8'))
                assert data['graph']['script']['source']==source and data['graph']['outputs']==['result']
                assert not set(data)&{'id','source','script_trust','versions','bindings','trust_revision'}
                click('Export file');combo=find('File format',(Atspi.Role.COMBO_BOX,));assert combo.get_component_iface().grab_focus()
                linux['owned_window'](app.pid,key=0xff54);linux['owned_window'](app.pid,key=0xff0d)
                code_file=home/('code-'+ext+'.'+ext);click('Choose where to save');choose(code_file,save=True)
                wait(code_file.exists,'Actual native source export',15);assert code_file.read_text(encoding='utf-8')==source
                click('Import file');choose(exported);find('Review imported workflow');fill('Workflow name','Independent '+language+' copy');click('Import as new draft');find('Edit workflow')
                copy=next(d for d in agent.call('workflows.list')['items'] if d['name']=='Independent '+language+' copy');assert not copy.get('script_trust') and copy['draft']['script']['source']==source
                find('Draft saved')
                linux['owned_window'](app.pid,key=0xff1b);fill('Search workflows','')
            for theme,label in [('dark','Dark'),('light','Light')]:
                click('Settings');click(label);click('Done');click('Workflows');click('Native Python script')
                for width,height in [(900,560),(1280,800)]:linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/workflow-files-linux-{theme}-{width}.png')
                linux['owned_window'](app.pid,key=0xff1b)
            print('WORKFLOW_FILES_LINUX_NATIVE: PASS actual GTK import/cancel, JS/Python preview/new untrusted draft/trust/browser execution, native save cancellation/JSON file readback and independent untrusted reimport',flush=True)
            return
        for language in ['JavaScript','Python']:
            title='Native '+language+' script'
            click(language+' script',contains=True);fill('Workflow name',title)
            source="async function main(c){await c.browser.navigate({url:c.inputs.url});console.log('Native script completed');return {result:await c.browser.read({selector:'h1'})};}" if language=='JavaScript' else "def main(c):\n    c['browser'].navigate({'url':c['inputs']['url']})\n    print('Native script completed')\n    return {'result':c['browser'].read({'selector':'h1'})}\n"
            fill('Script source',source);click('Review and trust');find('Trust this code and interpreter');click('Cancel')
            click('Review and trust');click('Trust this code and interpreter');find('Revoke trust')
            click('Publish version');find('Version 1 published');click('Try in one environment')
            fill('URL',url+'/native-linux-script');click('Script environment',(Atspi.Role.CHECK_BOX,));click('Allow this task to launch',contains=True,roles=(Atspi.Role.CHECK_BOX,));click('Save task')
            wait(lambda:(v if v and v['state']=='paused' else None) if (v:=trace(title)) else None,'Native script paused before source',45)
            click('Continue');wait(lambda:(v if v and v['state']=='complete' else None) if (v:=trace(title)) else None,'Actual native '+language+' task',45)
            find('Ready');find('Native script completed',contains=True);click('Close');click('Workflows');click(title)
            field=find('Script source',(Atspi.Role.ENTRY,Atspi.Role.TEXT));assert Atspi.Text.get_text(field.get_text_iface(),0,-1)==source
            linux['owned_window'](app.pid,key=0xff1b);find(title,(Atspi.Role.PUSH_BUTTON,))
        samples={}
        for theme,label in [('dark','Dark'),('light','Light')]:
            click('Settings');click(label);click('Done');click('Workflows');click('Native Python script')
            for width,height in [(900,560),(1280,800)]:
                picture=linux['capture_window'](app.pid,width,height,HERE.parent/f'dist-win/scripts-linux-{theme}-{width}.png');samples[theme]=tuple(picture.get_pixels()[:3])
            linux['owned_window'](app.pid,key=0xff1b)
        assert samples['dark']!=samples['light']
        print('SCRIPT_LINUX_NATIVE: PASS actual GTK/WebKit JS/Python edit/trust cancel-confirm/publish/trial; same task center and actual browser result/log; saved source readback; dark/light 900/1280; Escape/focus',flush=True)
      except BaseException:
        if app and app.poll() is None:
            with contextlib.suppress(Exception):linux['capture_window'](app.pid,1280,800,HERE.parent/'dist-win/scripts-linux-failure.png')
        raise
      finally:
        if app and app.poll() is None:
            with contextlib.suppress(Exception):linux['owned_window'](app.pid,close=True)
            try:app.wait(timeout=12)
            except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=8)

if __name__=='__main__':
    sys.stdout.reconfigure(encoding='utf-8',errors='replace')
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--agent',type=Path,required=True);parser.add_argument('--core',type=Path,required=True)
    parser.add_argument('--session-root',type=Path);parser.add_argument('--desktop',type=Path);parser.add_argument('--native-only',action='store_true');parser.add_argument('--limits-only',action='store_true');parser.add_argument('--backpressure-only',action='store_true');parser.add_argument('--files-only',action='store_true');parser.add_argument('--recovery-only',action='store_true');parser.add_argument('--recovery-storage-only',action='store_true');parser.add_argument('--triggers-only',action='store_true');parser.add_argument('--triggers-native-only',action='store_true');parser.add_argument('--triggers-backup-only',action='store_true');args=parser.parse_args()
    if linux and not args.session_root:
      with linux['native_display'](True),helpers['fixture_home']('fury-scr-session-') as name:
        root=Path(name);env=dict(os.environ)
        for key in ('DBUS_SESSION_BUS_ADDRESS','FURY_HOME','FURY_SOCKET','GNOME_KEYRING_CONTROL','SSH_AUTH_SOCK'):env.pop(key,None)
        for key,folder in dict(HOME='user',XDG_DATA_HOME='data',XDG_CONFIG_HOME='config',XDG_CACHE_HOME='cache',XDG_RUNTIME_DIR='runtime',TMPDIR='tmp').items():
            path=root/folder;path.mkdir(mode=0o700);env[key]=str(path)
        command=['dbus-run-session','--',sys.executable,str(Path(__file__).resolve()),'--agent',str(args.agent.resolve()),'--core',str(args.core.resolve()),'--session-root',str(root)]
        if args.desktop:command.extend(['--desktop',str(args.desktop.resolve())])
        if args.native_only:command.append('--native-only')
        if args.limits_only:command.append('--limits-only')
        if args.backpressure_only:command.append('--backpressure-only')
        if args.files_only:command.append('--files-only')
        if args.recovery_only:command.append('--recovery-only')
        if args.recovery_storage_only:command.append('--recovery-storage-only')
        if args.triggers_only:command.append('--triggers-only')
        if args.triggers_native_only:command.append('--triggers-native-only')
        if args.triggers_backup_only:command.append('--triggers-backup-only')
        process=subprocess.Popen(command,env=env,start_new_session=True)
        try:assert process.wait(timeout=480)==0,'Isolated Linux script acceptance'
        finally:
            if process.poll() is None:
                import signal
                os.killpg(process.pid,signal.SIGTERM);process.wait(timeout=8)
            linux['stop_fixture_processes'](root)
    elif linux:
      with runpy.run_path(str(HERE/'verify-backup.py'))['secret_service'](args.session_root):run(args)
    else:run(args)
