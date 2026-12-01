#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""One isolated native network journey. Reuses the front-proxy protocol fixtures."""
import argparse
import contextlib
import ctypes
import http.server
import json
import os
from pathlib import Path
import runpy
import shutil
import socket
import sqlite3
import subprocess
import time
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")


def crash_owned_agent(agent):
    """Crash only the server behind this disposable fixture's named pipe."""
    import msvcrt
    from ctypes import wintypes
    assert agent.home.resolve().parent == Path(os.environ['TEMP']).resolve()
    assert agent.home.name.startswith('fury-network-ui-')
    kernel=ctypes.WinDLL('kernel32',use_last_error=True)
    kernel.GetNamedPipeServerProcessId.argtypes=[wintypes.HANDLE,ctypes.POINTER(wintypes.ULONG)]
    kernel.OpenProcess.argtypes=[wintypes.DWORD,wintypes.BOOL,wintypes.DWORD];kernel.OpenProcess.restype=wintypes.HANDLE
    kernel.QueryFullProcessImageNameW.argtypes=[wintypes.HANDLE,wintypes.DWORD,wintypes.LPWSTR,ctypes.POINTER(wintypes.DWORD)]
    kernel.TerminateProcess.argtypes=[wintypes.HANDLE,wintypes.UINT]
    kernel.WaitForSingleObject.argtypes=[wintypes.HANDLE,wintypes.DWORD]
    kernel.CloseHandle.argtypes=[wintypes.HANDLE]
    with open(agent.pipe,'r+b',buffering=0) as connection:
        pid=wintypes.ULONG()
        assert kernel.GetNamedPipeServerProcessId(msvcrt.get_osfhandle(connection.fileno()),ctypes.byref(pid))
        handle=kernel.OpenProcess(0x00100001|0x1000,False,pid.value);assert handle
        try:
            path=ctypes.create_unicode_buffer(32768);size=wintypes.DWORD(len(path))
            assert kernel.QueryFullProcessImageNameW(handle,0,path,ctypes.byref(size))
            assert Path(path.value).resolve()==agent.executable.resolve()
            assert kernel.TerminateProcess(handle,91)
            assert kernel.WaitForSingleObject(handle,5000)==0
            return pid.value
        finally:kernel.CloseHandle(handle)


def run(args):
    fixtures = runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    with fixtures['fixture_home']('fury-network-ui-') as name, contextlib.ExitStack() as stack:
        home = Path(name)
        origin = stack.enter_context(fixtures['serve'](fixtures['origin']('198.51.100.24')))
        front = stack.enter_context(fixtures['serve'](fixtures['proxy']('front-user', 'front-password', {'check.invalid:80': origin.server_address})))
        agent = fixtures['Agent'](args.agent.resolve(), args.core.resolve(), home)
        app = None
        log = None
        try:
            origin.check_status = 429
            assert args.agent.resolve().parent==args.desktop.resolve().parent,'Native startup uses the packaged adjacent Agent'
            env = {**agent.env,
                   'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS': '--remote-debugging-port=9331',
                   'WEBVIEW2_USER_DATA_FOLDER': str(home / 'webview')}
            env.pop('FURY_AGENT',None)
            with socket.socket() as test_port:
                test_port.bind(('127.0.0.1', 9331))
            log = (home / 'desktop.log').open('wb')
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
            import urllib.request
            deadline = time.monotonic() + 25
            while time.monotonic() < deadline:
                assert app.poll() is None, 'The native candidate exited before its WebView was ready'
                try:
                    with urllib.request.urlopen('http://127.0.0.1:9331/json/version', timeout=1):
                        break
                except OSError:
                    time.sleep(.2)
            else:
                raise AssertionError('Native WebView debugging endpoint was not ready')
            deadline=time.monotonic()+20
            while True:
                try:agent.call('status');break
                except (OSError,AssertionError):assert time.monotonic()<deadline,'Ordinary desktop startup must start its adjacent Agent';time.sleep(.1)
            print('AGENT_NATIVE_COLD_START: PASS (only the native desktop launched; no Agent override or fixture prestart)',flush=True)
            config = dict(enabled=True, kind='http', host='127.0.0.1', port=front.server_address[1], username='front-user', password='front-password', clear_auth=False)
            expected = agent.call('network.front_proxy.set', config)
            persona=agent.call('personas.list')[0]['id']
            agent.call('profiles.upsert',dict(id='',project_id=None,name='Recovery retained profile',notes='',tags=[],status='',
                persona_id=persona,fp_seed=741,proxy_id=None,timezone='Etc/UTC',languages=['en'],start_urls=[],overrides={},allow_no_proxy=True,last_opened_at=None))
            start=time.monotonic()
            for _ in range(10):
                discovery=agent.call('network.front_proxy.system')
                assert discovery['status'] in ('ready','off','pac','unsupported','invalid','unavailable')
                assert 'password' not in json.dumps(discovery) and 'AutoConfigURL' not in json.dumps(discovery)
            print('PASS actual read-only system discovery (10 calls, total {:.3f}s, status={}, candidates={})'.format(time.monotonic()-start,discovery['status'],len(discovery['candidates'])))
            lease=stack.enter_context((home/'agent.lock').open('a+b'))
            class Recovery(http.server.BaseHTTPRequestHandler):
                def log_message(self,*_):pass
                def do_POST(self):
                    try:
                        import msvcrt
                        if self.path in ('/crash','/hold'):
                            pid=crash_owned_agent(agent)
                            if self.path=='/hold':
                                lease.seek(0);msvcrt.locking(lease.fileno(),msvcrt.LK_NBLCK,1)
                            body=json.dumps({'crashed':pid}).encode()
                        else:
                            assert self.path=='/release'
                            lease.seek(0);msvcrt.locking(lease.fileno(),msvcrt.LK_UNLCK,1);body=b'{}'
                        self.send_response(200);self.end_headers();self.wfile.write(body)
                    except Exception:
                        self.send_error(500,'Owned fixture crash assertion failed')
            recovery=stack.enter_context(fixtures['serve'](http.server.ThreadingHTTPServer(('127.0.0.1',0),Recovery)))
            result = subprocess.run(['node', str(Path(__file__).with_suffix('.mjs')), 'http://127.0.0.1:9331', str(front.server_address[1]), f'http://127.0.0.1:{origin.server_address[1]}',f'http://127.0.0.1:{recovery.server_port}'], timeout=170)
            assert result.returncode == 0, 'Native control journey must pass'
            assert agent.call('status')['running']==[], 'Update rejection and recovery leave the actual idle Agent responsive'
            origin.check_status = 429
            native = subprocess.run([shutil.which('pwsh') or 'powershell', '-NoProfile', '-File', str(Path(__file__).with_name('verify-front-proxy-ui.ps1')),
                                     '-FuryProcessId', str(app.pid), '-FrontPort', str(front.server_address[1]),
                                     '-ExpectCheckerRejection', '-Screenshot', 'dist-win/maturity-network-native-minimum.png'],
                                    env=env, creationflags=subprocess.CREATE_NO_WINDOW, timeout=60, capture_output=True)
            print(native.stdout.decode('utf-8', errors='replace'))
            if native.stderr:
                print(native.stderr.decode('utf-8', errors='replace'))
            assert native.returncode == 0, f'Native accessibility and minimum-width flow must pass (exit {native.returncode})'
            assert agent.call('network.front_proxy.get') == expected, 'Independent IPC readback matches the saved UI entry'
            assert agent.call('network.front_proxy.system') == discovery, 'Reading/following never edits OS proxy settings'
            with contextlib.closing(sqlite3.connect(home / 'fury.db')) as db:
                value = db.execute("SELECT value FROM agent_settings WHERE key='front_proxy'").fetchone()[0]
                assert value.startswith('fury:v1:') and 'front-password' not in value
            print('PASS independent IPC/SQLite readback retains the entry and encrypted authentication')
        finally:
            if app and app.poll() is None:
                subprocess.run([shutil.which('pwsh') or 'powershell', '-NoProfile', '-Command',
                                f'(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null'],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               creationflags=subprocess.CREATE_NO_WINDOW, timeout=5)
                try:
                    app.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=5)
            agent.stop()
            # A failing browser observer may leave native requests finishing
            # after its window exits. Tear down the exact fixture owner too.
            with contextlib.suppress(OSError,AssertionError):agent.call('agent.shutdown')
            deadline=time.monotonic()+8
            while True:
                try:agent.call('status')
                except (OSError,AssertionError):break
                if time.monotonic()>=deadline:
                    crash_owned_agent(agent)
                    print('NATIVE_FAILURE_CLEANUP: owned unresponsive Agent handle reclaimed',flush=True)
                    break
                time.sleep(.1)
            if log:
                log.close()
            # WebView descendants may briefly retain the task-owned profile.
            time.sleep(1)
    assert not home.exists(), 'Native network fixture is reclaimed after consumers exit'
    print('NETWORK_FIXTURE_CLEANUP: PASS; SYSTEM_SETTINGS_UNCHANGED: PASS')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', type=Path, required=True)
    parser.add_argument('--desktop', type=Path, required=True)
    parser.add_argument('--core', type=Path, required=True)
    run(parser.parse_args())
