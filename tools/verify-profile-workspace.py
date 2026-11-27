#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual packaged profile workspace in disposable native/SQLite data."""
import argparse
import contextlib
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
import uuid

sys.stdout.reconfigure(encoding='utf-8',errors='replace')
sys.stderr.reconfigure(encoding='utf-8',errors='replace')

def seed_scale(home, count, template_id):
    with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
        columns=[r[1] for r in db.execute('PRAGMA table_info(profiles)')]
        template=db.execute('SELECT * FROM profiles WHERE id=?',(template_id,)).fetchone()
        before=db.execute("SELECT count(*) FROM profiles WHERE name LIKE 'Scale %'").fetchone()[0]
        sql='INSERT INTO profiles ('+','.join(columns)+') VALUES ('+','.join('?' for _ in columns)+')'
        rows=[]
        for i in range(before,count):
            row=list(template)
            for key,value in [('id',str(uuid.uuid4())),('name',f'Scale {i:05}'),('fp_seed',i+5000),('notes','Scale fixture'),('status','new'),('tags','[]')]:row[columns.index(key)]=value
            rows.append(row)
        db.executemany(sql,rows);db.commit()

def run(args):
    helper=runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    resize=runpy.run_path(str(Path(__file__).with_name('verify-proxy-session.py')))['window_size']
    with helper['fixture_home']('fury-profile-workspace-') as temp:
        home=Path(temp);agent=helper['Agent'](args.agent.resolve(),args.core.resolve() if args.core else home/'missing-core.exe',home);app=None;log=None
        def start():
            nonlocal app,log
            env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9331','WEBVIEW2_USER_DATA_FOLDER':str(home/'webview')}
            with socket.socket() as s:s.bind(('127.0.0.1',9331))
            log=(home/'desktop.log').open('ab')
            app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
            end=time.monotonic()+25
            while time.monotonic()<end:
                assert app.poll() is None,'Close other Fury management windows before the single-instance fixture'
                try:
                    with urllib.request.urlopen('http://127.0.0.1:9331/json/version',timeout=1):break
                except OSError:time.sleep(.2)
            else:raise AssertionError('Fixture native WebView readiness')
            resize(app.pid,1280,800)
        def close():
            nonlocal app,log
            if app and app.poll() is None:
                subprocess.run([shutil.which('pwsh') or 'powershell','-NoProfile','-Command',f'(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW,timeout=5)
                try:app.wait(timeout=10)
                except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=5)
            if log:log.close();log=None
            agent.stop();time.sleep(.5)
        def ui(mode):
            result=subprocess.run(['node',str(Path(__file__).with_name('verify-profile-workspace-ui.mjs')),'http://127.0.0.1:9331',mode],timeout=130)
            assert result.returncode==0,f'Native workspace {mode} acceptance'
        try:
            agent.start();persona=next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            ids=[]
            for name in ['Workspace Alpha','Workspace Beta','Workspace Gamma']:
                body=dict(id='',project_id=None,name=name,notes='Original note',tags=['original'],status='new',persona_id=persona,fp_seed=len(ids)+19,
                    proxy=None,proxy_id=None,timezone='Etc/UTC',languages=['en'],start_urls=[],overrides={},allow_no_proxy=False,last_opened_at=None)
                ids.append(agent.call('profiles.upsert',body)['id'])
            start();ui('main')
            original={p['id']:(p['status'],p['tags'],p['notes'],p['fp_seed'],p['persona_id']) for p in agent.call('profiles.list')}
            assert all(v[:3]==('new',['original'],'Original note') for v in original.values()),'Undo restored every annotation'
            resize(app.pid,900,560);ui('minimum');close()
            agent.start();start();ui('restart')
            assert original=={p['id']:(p['status'],p['tags'],p['notes'],p['fp_seed'],p['persona_id']) for p in agent.call('profiles.list')}
            seed_scale(home,1000,ids[0]);ui('scale-1000')
            seed_scale(home,10000,ids[0]);ui('scale-10000')
            ui('preferences')
            close();agent.start()
            assert len(agent.call('profiles.list'))==10003
            print('PROFILE_WORKSPACE_RUNTIME: PASS (real packaged UI/IPC/SQLite, scoped preferences/restart, bulk conflict/retry/undo, 1k/10k virtual list, no provider traffic or user-data write)')
        finally:close()

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--agent',type=Path,required=True);p.add_argument('--desktop',type=Path,required=True);p.add_argument('--core',type=Path);run(p.parse_args())
