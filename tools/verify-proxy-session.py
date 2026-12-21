#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Provider-session regressions; only synthetic credentials and local servers."""
import argparse
import contextlib
import ctypes
from ctypes import wintypes
import json
from pathlib import Path
import runpy
import shutil
import socket
import sqlite3
import subprocess
import sys
import time

sys.stdout.reconfigure(encoding='utf-8', errors='replace')
sys.stderr.reconfigure(encoding='utf-8', errors='replace')
USER_A = 'ACCOUNT-region-US-sid-ABCDEFGH-t-5'
USER_B = 'ACCOUNT-zone-custom-region-SG-asn-ASN123-session-12345678-sessTime-10-sessAuto-1'


def saved(agent, proxy_id):
    return next(p for p in agent.call('proxies.list') if p['id'] == proxy_id)


def proxy_body(name, host, port, user):
    return dict(id='', name=name, kind='http', host=host, port=port, username=user,
                password='PASSWORD', last_country=None, last_ip=None, last_timezone=None,
                last_location=None, rotate_url=None, checker_url=None)


def verify_backend(agent, origin, front, exit_proxy):
    lines = [f'HOST:3000:ACCOUNT-region-US-sid-SERIAL{i:02}-t-5:PASSWORD' for i in range(19)]
    lines += ['HOST:3000:ACCOUNT-region-US-sid-SERIAL99-t-5:PASSWORDsecond.example:10000:'+USER_B+':PASSWORD']
    lines += [f'HOST:10000:ACCOUNT-zone-custom-region-SG-session-{12345670+i}-sessTime-10-sessAuto-1:PASSWORD' for i in range(9)]
    preview = agent.call('proxies.previewImport', dict(text='\n'.join(lines), protocol='http'))
    assert sum(r['status'] == 'valid' for r in preview['rows']) == 28
    assert sum(r['status'] == 'error' and r['code'] == 'joinedRecords' for r in preview['rows']) == 1
    assert 'ACCOUNT' not in json.dumps(preview) and 'PASSWORD' not in json.dumps(preview)
    print('PASS 29-line synthetic supplier batch: 28 valid, 1 joined-record error; preview redacted')
    first = proxy_body('Gateway US', 'exit.invalid', exit_proxy.server_address[1], USER_A)
    second = proxy_body('Gateway SG', 'HOST', 10000, USER_B)
    ids = [agent.call('proxies.upsert', first)['id'], agent.call('proxies.upsert', second)['id']]
    plain = proxy_body('Static proxy', 'HOST', 8080, 'ORDINARY_ACCOUNT')
    agent.call('proxies.upsert', plain)
    before = saved(agent, ids[0])
    assert before['session']['requested_country'] == 'US' and before['session']['requested_duration'] == 5
    assert saved(agent, ids[1])['session']['requested_country'] == 'SG'
    assert all('expiry' not in json.dumps(p.get('session')) for p in agent.call('proxies.list'))
    checked = agent.call('proxies.check', {'url': 'http://'+USER_A+':PASSWORD@exit.invalid:'+str(exit_proxy.server_address[1]), 'proxy_id': ids[0]})
    assert checked['ok'] and checked['ip'] == '203.0.113.42'
    original = saved(agent, ids[0])
    revision = original['session']['revision']
    persona = next(p for p in agent.call('personas.list') if p['os'].startswith('Windows '))
    profile = agent.call('profiles.upsert', dict(id='', project_id=None, name='Session binding fixture', notes='', tags=[],
        status='', persona_id=persona['id'], fp_seed=17, proxy=None, proxy_id=ids[0], timezone='Etc/UTC', languages=None,
        overrides={}, start_urls=['http://check.invalid/browse'], allow_no_proxy=False, last_opened_at=None))['id']
    agent.call('profile.launch', {'id':profile, 'background':True, 'cdp':True})
    agent.call('proxies.renewSession', {'id':ids[0], 'expected_revision':revision}, error=True, code='ux.runningProtected')
    assert saved(agent,ids[0])['session']['revision'] == revision
    agent.call('profile.stop', {'id':profile})
    traffic = len(front.targets) + len(exit_proxy.targets)
    changed = agent.call('proxies.renewSession', {'id':ids[0], 'expected_revision':revision})
    assert changed['session']['label'] != original['session']['label']
    after = saved(agent,ids[0])
    assert after['id'] == original['id'] and after['password'] == original['password']
    assert after['username'].split('-sid-')[0] == original['username'].split('-sid-')[0]
    assert after['username'].endswith('-t-5') and after['last_ip'] is None and 'last_check' not in after
    assert next(p for p in agent.call('profiles.list') if p['id']==profile)['proxy']['id']==ids[0]
    agent.call('proxies.renewSession', {'id':ids[0], 'expected_revision':revision}, error=True, code='ps.changed')
    assert saved(agent,ids[0])['session']['revision'] == after['session']['revision']
    assert traffic == len(front.targets) + len(exit_proxy.targets), 'Changing session must not dial a provider'
    print('PASS real running browser guard; explicit change preserves binding/auth/options, clears exit; stale replay rejected; no provider request')
    b = saved(agent,ids[1])
    updated_b = agent.call('proxies.renewSession', {'id':ids[1], 'expected_revision':b['session']['revision']})
    value = saved(agent,ids[1])['username']
    assert value.split('-session-')[0] == USER_B.split('-session-')[0]
    assert value.split('-session-')[1].split('-')[0].isdigit()
    assert value.endswith('-sessTime-10-sessAuto-1') and updated_b['session']['requested_duration']==10
    print('PASS second supplier format keeps numeric session syntax and all provider options')
    return ids


def window_size(pid, width, height):
    user32 = ctypes.windll.user32
    user32.SetThreadDpiAwarenessContext.argtypes = [wintypes.HANDLE]
    user32.SetThreadDpiAwarenessContext.restype = wintypes.HANDLE
    # This Python host is DPI-unaware by default. Without a per-monitor context
    # SetWindowPos scales an already-scaled size a second time.
    previous = user32.SetThreadDpiAwarenessContext(wintypes.HANDLE(-4))
    assert previous, 'The verifier enters per-monitor DPI-aware coordinates'
    try:
        resize_window(user32, pid, width, height)
    finally:
        user32.SetThreadDpiAwarenessContext(previous)


def native_window(user32, pid):
    user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user32.IsWindowVisible.argtypes = [wintypes.HWND]
    user32.GetClientRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
    user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
    user32.GetDpiForWindow.argtypes = [wintypes.HWND]
    user32.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wintypes.UINT]
    handles = []
    callback_type = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def found(hwnd, _):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd):
            rect = wintypes.RECT()
            user32.GetWindowRect(hwnd, ctypes.byref(rect))
            handles.append(((rect.right-rect.left)*(rect.bottom-rect.top), hwnd))
        return True
    callback = callback_type(found)
    user32.EnumWindows(callback, 0)
    assert handles, 'The fixture app has a visible native window'
    return max(handles)[1]


def native_click(pid, x, y, width, height):
    """Verification input, restricted to the supplied task-owned manager PID."""
    assert width > 0 and height > 0 and 0 <= x < width and 0 <= y < height
    user = ctypes.WinDLL('user32', use_last_error=True)
    user.SetThreadDpiAwarenessContext.argtypes = [wintypes.HANDLE]
    user.SetThreadDpiAwarenessContext.restype = wintypes.HANDLE
    user.ClientToScreen.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
    user.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
    user.GetForegroundWindow.restype = wintypes.HWND
    user.SetForegroundWindow.argtypes = [wintypes.HWND]
    user.WindowFromPoint.argtypes = [wintypes.POINT]
    user.WindowFromPoint.restype = wintypes.HWND
    user.GetAncestor.argtypes = [wintypes.HWND, wintypes.UINT]
    user.GetAncestor.restype = wintypes.HWND
    user.GetWindowLongW.argtypes = [wintypes.HWND, ctypes.c_int]
    user.GetWindowLongW.restype = wintypes.LONG
    previous = user.SetThreadDpiAwarenessContext(wintypes.HANDLE(-4))
    hwnd = None
    restore_topmost = False
    try:
        hwnd = native_window(user, pid)
        restore_topmost = not bool(user.GetWindowLongW(hwnd, -20) & 8)
        user.ShowWindow(hwnd, 9)
        # An unrelated always-on-top browser must never receive fixture input.
        # Raise only the supplied window, restoring its original layer below.
        assert user.SetWindowPos(hwnd, wintypes.HWND(-1), 30, 30, 0, 0, 0x11)
        outer = wintypes.RECT()
        user.GetWindowRect(hwnd, ctypes.byref(outer))
        assert user.SetCursorPos(outer.left+80, outer.top+15), f'Native title pointer denied: {ctypes.get_last_error()}'
        title_pointer = wintypes.POINT()
        # Allow a bounded wait for title ownership without assuming why it
        # changed. Never retry a click or click through an occluder.
        deadline = time.monotonic() + 1
        while True:
            assert user.GetCursorPos(ctypes.byref(title_pointer))
            assert (title_pointer.x, title_pointer.y) == (outer.left+80, outer.top+15), 'The OS pointer must remain at the intended title before activation'
            if user.GetAncestor(user.WindowFromPoint(title_pointer), 2) == hwnd:
                break
            assert time.monotonic() < deadline, 'The supplied fixture must own the title before activation'
            time.sleep(.025)
        user.mouse_event(2, 0, 0, 0, 0)
        user.mouse_event(4, 0, 0, 0, 0)
        time.sleep(.1)
        if user.GetForegroundWindow() != hwnd:
            user.SetForegroundWindow(hwnd)
        assert user.GetForegroundWindow() == hwnd, 'The supplied fixture window must own foreground input before clicking'
        origin, rect = wintypes.POINT(), wintypes.RECT()
        assert user.ClientToScreen(hwnd, ctypes.byref(origin))
        assert user.GetClientRect(hwnd, ctypes.byref(rect))
        px, py = origin.x+round(x*rect.right/width), origin.y+round(y*rect.bottom/height)
        assert user.SetCursorPos(px, py), f'Native action pointer denied: {ctypes.get_last_error()}'
        pointer = wintypes.POINT()
        assert user.GetCursorPos(ctypes.byref(pointer))
        assert (pointer.x, pointer.y) == (px, py), 'The OS pointer must reach the intended control'
        covering = user.GetAncestor(user.WindowFromPoint(pointer), 2)
        covering_pid = wintypes.DWORD()
        user.GetWindowThreadProcessId(covering, ctypes.byref(covering_pid))
        assert covering == hwnd, (
            f'Another OS window covers the intended fixture control; owner={pid}, covering={covering_pid.value}, '
            f'point={px},{py}, client={rect.right},{rect.bottom}, dpi={user.GetDpiForWindow(hwnd)}'
        )
        user.mouse_event(2, 0, 0, 0, 0)
        user.mouse_event(4, 0, 0, 0, 0)
        return dict(pixel=[px, py], client=[rect.right, rect.bottom], css=[x, y, width, height], dpi=user.GetDpiForWindow(hwnd))
    finally:
        if hwnd and restore_topmost and user.IsWindow(hwnd):
            assert user.SetWindowPos(hwnd, wintypes.HWND(-2), 0, 0, 0, 0, 0x13), 'Restore the fixture window layer after input'
        user.SetThreadDpiAwarenessContext(previous)


def resize_window(user32, pid, width, height):
    hwnd = native_window(user32, pid)
    client, outer = wintypes.RECT(), wintypes.RECT()
    user32.GetClientRect(hwnd, ctypes.byref(client))
    user32.GetWindowRect(hwnd, ctypes.byref(outer))
    scale = user32.GetDpiForWindow(hwnd) / 96
    w = round(width*scale + outer.right-outer.left-client.right)
    h = round(height*scale + outer.bottom-outer.top-client.bottom)
    assert user32.SetWindowPos(hwnd, 0, 0, 0, w, h, 6)


def verify_ui(args, agent, home, ids):
    env = {**agent.env, 'FURY_AGENT':str(args.agent.resolve()), 'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9331',
           'WEBVIEW2_USER_DATA_FOLDER':str(home/'webview')}
    with socket.socket() as s:
        s.bind(('127.0.0.1',9331))
    app = None
    with (home/'desktop.log').open('wb') as log:
        try:
            app = subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
            import urllib.request
            end = time.monotonic()+25
            while time.monotonic()<end:
                assert app.poll() is None, f'Fixture desktop exited ({app.returncode}); close any other Fury management window before this single-instance check'
                try:
                    with urllib.request.urlopen('http://127.0.0.1:9331/json/version',timeout=1):
                        break
                except OSError:
                    time.sleep(.2)
            else:
                raise AssertionError('Fixture WebView endpoint did not open')
            before = saved(agent,ids[0])
            for mode in ['main','minimum']:
                width, height = (900, 560) if mode == 'minimum' else (1280, 800)
                window_size(app.pid, width, height)
                result = subprocess.run(['node',str(Path(__file__).with_suffix('.mjs')),'http://127.0.0.1:9331',mode,ids[0]],timeout=75)
                assert result.returncode==0, 'Native session flow must pass'
            after = saved(agent,ids[0])
            assert after['session']['label'] != before['session']['label']
            assert after['password']==before['password'] and after['bound_count']==1
            with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
                cipher=db.execute('SELECT password FROM proxies WHERE id=?',(ids[0],)).fetchone()[0]
                assert cipher.startswith('fury:v1:') and 'PASSWORD' not in cipher
            print('PASS native session save independently read through IPC/SQLite; binding/auth/encryption preserved')
            return {p['id']:p.get('session') for p in agent.call('proxies.list')}
        finally:
            if app and app.poll() is None:
                subprocess.run([shutil.which('pwsh') or 'powershell','-NoProfile','-Command',f'(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null'],
                    stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW,timeout=5)
                try:
                    app.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=5)
            time.sleep(1)


def run(args):
    f = runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    with f['fixture_home']('fury-provider-session-') as name, contextlib.ExitStack() as stack:
        home=Path(name)
        origin=stack.enter_context(f['serve'](f['origin']('203.0.113.42')))
        exit_proxy=stack.enter_context(f['serve'](f['proxy'](USER_A,'PASSWORD',{'check.invalid:80':origin.server_address})))
        front=stack.enter_context(f['serve'](f['proxy']('front-user','front-password',{f'exit.invalid:{exit_proxy.server_address[1]}':exit_proxy.server_address,'check.invalid:80':origin.server_address})))
        agent=f['Agent'](args.agent.resolve(),args.core.resolve(),home)
        try:
            agent.start()
            agent.call('network.front_proxy.set',dict(enabled=True,kind='http',host='127.0.0.1',port=front.server_address[1],username='front-user',password='front-password',clear_auth=False))
            ids=verify_backend(agent,origin,front,exit_proxy)
            traffic = len(front.targets) + len(exit_proxy.targets)
            # Normal desktop close shuts down its idle agent too. Capture the
            # expected values before that close, then read through a new agent.
            revisions=verify_ui(args,agent,home,ids) if args.desktop else {p['id']:p.get('session') for p in agent.call('proxies.list')}
            assert traffic == len(front.targets) + len(exit_proxy.targets), 'Form/session UI recognition must not contact a provider'
            agent.stop()
            agent.start()
            assert revisions=={p['id']:p.get('session') for p in agent.call('proxies.list')}
            print('PROVIDER_SESSION_RUNTIME: PASS (isolated synthetic data; restart readback; no live provider usage)')
        finally:
            agent.stop()


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent',type=Path,required=True)
    parser.add_argument('--core',type=Path,required=True)
    parser.add_argument('--desktop',type=Path)
    run(parser.parse_args())
