#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Exercise compiled Gecko policy boundaries with owned disposable profiles.

The inspection-only Marionette system opt-in belongs to this verifier, not the
Agent. Product launches must continue to strip it. No installed files are changed.
"""
import argparse
import contextlib
import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import runpy
import signal
import socket
import subprocess
import sys
import struct
import tempfile
import threading
import time
import urllib.parse
import uuid
import wave

ROOT = Path(__file__).resolve().parents[2]
helpers = runpy.run_path(str(ROOT / 'tools/verify-front-proxy.py'))
linux = runpy.run_path(str(ROOT / 'tools/verify-linux.py')) if os.name != 'nt' else None
DENIED = 'Fury: DevTools are locked for this environment'
EXPORT_DENIED = 'Fury: Data export is locked for this environment'


def read_frame(stream):
    size = bytearray()
    while True:
        byte = stream.read(1)
        assert byte, 'Native response ended before its size'
        if byte == b':':
            break
        assert byte.isdigit() and len(size) < 7, 'Bounded native size'
        size.extend(byte)
    count = int(size)
    assert 0 < count <= 1024 * 1024, 'Bounded native body'
    raw = stream.read(count)
    assert len(raw) == count, 'Complete native response'
    return json.loads(raw)


@contextlib.contextmanager
def windows_process(command, env, log):
    """Own the complete fixture tree even after its original launcher exits."""
    import ctypes
    from ctypes import wintypes

    class BasicLimits(ctypes.Structure):
        _fields_ = [('process_time', ctypes.c_longlong), ('job_time', ctypes.c_longlong),
                    ('flags', wintypes.DWORD), ('min_set', ctypes.c_size_t),
                    ('max_set', ctypes.c_size_t), ('active_limit', wintypes.DWORD),
                    ('affinity', ctypes.c_size_t), ('priority', wintypes.DWORD),
                    ('scheduling', wintypes.DWORD)]

    class Limits(ctypes.Structure):
        _fields_ = [('basic', BasicLimits), ('io', ctypes.c_ulonglong * 6),
                    ('process_memory', ctypes.c_size_t), ('job_memory', ctypes.c_size_t),
                    ('peak_process_memory', ctypes.c_size_t), ('peak_job_memory', ctypes.c_size_t)]

    class Accounting(ctypes.Structure):
        _fields_ = [('times', ctypes.c_longlong * 4), ('page_faults', wintypes.DWORD),
                    ('total', wintypes.DWORD), ('active', wintypes.DWORD),
                    ('terminated', wintypes.DWORD)]

    kernel = ctypes.WinDLL('kernel32', use_last_error=True)
    kernel.CreateJobObjectW.argtypes = [ctypes.c_void_p, wintypes.LPCWSTR]
    kernel.CreateJobObjectW.restype = wintypes.HANDLE
    kernel.SetInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
    kernel.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
    kernel.QueryInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p]
    kernel.TerminateJobObject.argtypes = [wintypes.HANDLE, wintypes.UINT]
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]

    def checked(result):
        if not result:
            raise ctypes.WinError(ctypes.get_last_error())
        return result

    job = checked(kernel.CreateJobObjectW(None, None))
    process = None
    assigned = False
    try:
        limits = Limits()
        limits.basic.flags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        checked(kernel.SetInformationJobObject(job, 9, ctypes.byref(limits), ctypes.sizeof(limits)))
        # The launcher waits for admission before creating any browser children.
        launch = ("import subprocess,sys; "
                  "admitted=sys.stdin.buffer.read(1)==b'1'; "
                  "sys.stdin.close(); "
                  "sys.exit(subprocess.call(sys.argv[1:],stdin=subprocess.DEVNULL) if admitted else 125)")
        process = subprocess.Popen([sys.executable, '-I', '-c', launch, *command], env=env,
                                   stdin=subprocess.PIPE, stdout=log, stderr=log,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
        handle = checked(kernel.OpenProcess(0x0101, False, process.pid))
        try:
            checked(kernel.AssignProcessToJobObject(job, handle))
            assigned = True
        finally:
            kernel.CloseHandle(handle)
        process.stdin.write(b'1')
        process.stdin.flush()
        process.stdin.close()
        yield process
    finally:
        try:
            if process and not process.stdin.closed:
                process.stdin.close()
            if assigned:
                def active():
                    counts = Accounting()
                    checked(kernel.QueryInformationJobObject(job, 1, ctypes.byref(counts), ctypes.sizeof(counts), None))
                    return counts.active
                deadline = time.monotonic() + 3
                while active() and time.monotonic() < deadline:
                    time.sleep(.05)
                forced = active()
                if forced:
                    checked(kernel.TerminateJobObject(job, 1))
                if process:
                    process.wait(timeout=8)
                deadline = time.monotonic() + 5
                while active() and time.monotonic() < deadline:
                    time.sleep(.05)
                assert active() == 0, 'Owned native Windows job did not exit'
                print(f'GECKO_NATIVE_WINDOWS_JOB_CLEANUP: PASS (remaining=0; forced={forced})', flush=True)
            elif process:
                process.wait(timeout=8)
        finally:
            kernel.CloseHandle(job)


@contextlib.contextmanager
def native_session(profile, process=None):
    """Content-only control shared by native and real Agent qualification."""
    marker = profile / 'MarionetteActivePort'
    connection = stream = None
    try:
        deadline = time.monotonic() + 35
        while True:
            assert process is None or process.poll() is None, 'Owned native browser exited during startup'
            if marker.is_file() and marker.stat().st_size in range(1, 6):
                port = int(marker.read_text(encoding='ascii'))
                try:
                    connection = socket.create_connection(('127.0.0.1', port), timeout=15)
                    break
                except OSError:
                    pass
            assert time.monotonic() < deadline, 'Owned native listener startup deadline'
            time.sleep(.05)
        sequence = 0
        stream = connection.makefile('rb')

        def call(method, params=None):
            nonlocal sequence
            sequence += 1
            raw = json.dumps([0, sequence, method, params or {}]).encode()
            connection.sendall(str(len(raw)).encode() + b':' + raw)
            row = read_frame(stream)
            assert isinstance(row, list) and len(row) == 4 and row[:2] == [1, sequence]
            assert row[2] is None, f'Native command failed: {method}'
            return row[3]

        greeting = read_frame(stream)
        assert greeting['applicationType'] == 'gecko' and greeting['marionetteProtocol'] == 3
        session = call('WebDriver:NewSession', {'capabilities': {'alwaysMatch': {}}})
        assert Path(session['capabilities']['moz:profile']).resolve() == profile.resolve()
        call.pid = session['capabilities']['moz:processID']
        yield call
    finally:
        if stream:
            stream.close()
        if connection:
            connection.close()


@contextlib.contextmanager
def browser(binary, home, config, graphical, debug_port=None, loopback=False):
    home.mkdir(exist_ok=True)
    profile = home / 'profile'
    profile.mkdir(exist_ok=True)
    env = dict(os.environ)
    for key in list(env):
        if key.upper().startswith(('CAMOU_CONFIG', 'CAMOU_PREFS', 'MOZ_MARIONETTE')):
            del env[key]
    for key, part in dict(HOME='user', XDG_DATA_HOME='data', XDG_CONFIG_HOME='config',
                          XDG_CACHE_HOME='cache', XDG_RUNTIME_DIR='runtime', TMPDIR='tmp').items():
        path = home / part
        path.mkdir(mode=0o700, exist_ok=True)
        env[key] = str(path)
    prefs = {
        'marionette.port': 0, 'marionette.prefs.recommended': False,
        'devtools.policy.disabled': False, 'devtools.chrome.enabled': True,
        'devtools.debugger.remote-enabled': True, 'browser.aboutwelcome.enabled': False,
        'devtools.debugger.prompt-connection': False, 'devtools.debugger.force-local': True,
        'browser.shell.checkDefaultBrowser': False, 'browser.startup.page': 0,
        'network.proxy.type': 1, 'network.proxy.http': '127.0.0.1',
        'network.proxy.http_port': 9, 'network.proxy.ssl': '127.0.0.1',
        'network.proxy.ssl_port': 9,
        'network.proxy.no_proxies_on': '127.0.0.1,127.0.0.2' if loopback else '',
    }
    (profile / 'user.js').write_text(''.join(
        f'user_pref({json.dumps(key)}, {json.dumps(value)});\n' for key, value in prefs.items()), encoding='utf-8')
    marker = profile / 'MarionetteActivePort'
    if marker.exists():
        marker.unlink()
    env.update(CAMOU_CONFIG_1=json.dumps(config), MOZ_REMOTE_ALLOW_SYSTEM_ACCESS='1')
    command = [str(binary), '-no-remote', '-new-instance', '-profile', str(profile), '--marionette']
    if debug_port is not None:
        command.extend(['--start-debugger-server', str(debug_port)])
    if os.name == 'nt':
        command.append('-wait-for-browser')
    if not graphical:
        command.append('-headless')
    process = None
    with (home / 'browser.log').open('wb') as log, contextlib.ExitStack() as processes:
        try:
            if os.name == 'nt':
                process = processes.enter_context(windows_process(command, env, log))
            else:
                process = subprocess.Popen(command, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log,
                                           start_new_session=True)
            with native_session(profile, process) as call:
                try:
                    yield call
                finally:
                    # This native normal Quit is also part of the qualified boundary.
                    closed = call('Marionette:Quit', {'flags': ['eAttemptQuit']})
                    assert closed['cause'] == 'shutdown' and not closed['forced'] and closed['in_app']
                    process.wait(timeout=20)
                    assert process.returncode == 0, 'Normal native Quit exits cleanly'
        except BaseException:
            log.flush()
            evidence = ROOT / 'dist-win/gecko-native-policy-browser-failure.log'
            evidence.write_bytes((home / 'browser.log').read_bytes()[-12000:])
            raise
        finally:
            if os.name != 'nt' and process and process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait(timeout=5)
            if linux:
                linux['stop_fixture_processes'](home)


def evaluate(call, script, asynchronous=False):
    method = 'WebDriver:ExecuteAsyncScript' if asynchronous else 'WebDriver:ExecuteScript'
    return call(method, {'script': script, 'args': []})['value']


def inspect(call, locked):
    call('Marionette:SetContext', {'value': 'content'})
    page = """<title>Owned policy fixture</title><p>ordinary page</p><script>
document.documentElement.dataset.policyNamespace = typeof ChromeUtils;
document.documentElement.dataset.policyReader =
  typeof ChromeUtils === 'undefined' ? 'undefined' : typeof ChromeUtils.furyDevToolsLocked;
</script>"""
    call('WebDriver:Navigate', {'url': 'data:text/html,' + urllib.parse.quote(page)})
    # Marionette runs in a privileged sandbox even in content context. Observe
    # values recorded by the page's own script, not the inspection sandbox.
    content = evaluate(call, 'return [document.title, document.documentElement.dataset.policyNamespace, document.documentElement.dataset.policyReader]')
    assert content == ['Owned policy fixture', 'undefined', 'undefined'], 'Ordinary page script cannot see the privileged policy namespace or function'
    call('Marionette:SetContext', {'value': 'chrome'})
    policy = evaluate(call, """
const {DevToolsShim} = ChromeUtils.importESModule('chrome://devtools-startup/content/DevToolsShim.sys.mjs');
const startup = Cc['@mozilla.org/devtools/startup-clh;1'].getService(Ci.nsICommandLineHandler).wrappedJSObject;
Services.prefs.setBoolPref('devtools.policy.disabled', false);
return {shim:DevToolsShim.isDisabledByPolicy(), startup:startup.isDisabledByPolicy(),
        native:typeof ChromeUtils.furyDevToolsLocked === 'function' ? ChromeUtils.furyDevToolsLocked() : null};
""")
    assert policy['shim'] == locked and policy['startup'] == locked, 'Native DevTools policy must survive writable preferences'
    if locked:
        assert policy['native'] is True, 'The compiled, system-only config reader is active'
    script = """
const done = arguments[arguments.length-1];
(async()=>{
  const {require} = ChromeUtils.importESModule('resource://devtools/shared/loader/Loader.sys.mjs');
  const {DevToolsServer:server} = require('devtools/server/devtools-server');
  const locked = LOCKED;
  const result = {};
  async function denied(name, work) {
    try { await work(); result[name] = false; }
    catch(e) { result[name] = e.message === DENIED_MESSAGE; }
  }
  if (locked) {
    await denied('server_init',()=>server.init());
    await denied('server_check',()=>server._checkInit());
    let closed=false;
    await denied('server_connection',()=>server._onConnection({close(){closed=true;}}));
    result.transport_closed=closed;
    const {DevToolsShim} = ChromeUtils.importESModule('chrome://devtools-startup/content/DevToolsShim.sys.mjs');
    await denied('registration',()=>DevToolsShim.register({}));
    // Module construction itself registers gDevTools. Keep that stronger denial
    // distinct from the toolbox function, which is not reached in that case.
    let gDevTools;
    try { gDevTools = require('devtools/client/framework/devtools').gDevTools; }
    catch(e) { result.framework_load = e.message === DENIED_MESSAGE; }
    if (gDevTools) await denied('toolbox',()=>gDevTools.showToolbox({}));
    let consoleManager;
    try { consoleManager = require('devtools/client/webconsole/browser-console-manager').BrowserConsoleManager; }
    catch(e) { result.browser_console_load = e.message === DENIED_MESSAGE; }
    if (consoleManager) await denied('browser_console',()=>consoleManager.openBrowserConsole(null));
    const startup=Cc['@mozilla.org/devtools/startup-clh;1'].getService(Ci.nsICommandLineHandler).wrappedJSObject;
    await denied('startup',()=>startup.initDevTools('FuryPolicyFixture'));
  } else {
    server.init();server.registerAllActors();
    const transport=server.connectPipe();
    result.server_init=server.initialized;
    result.connection=!!transport._serverConnection;
    transport.close();server.destroy();
  }
  done(result);
})().catch(()=>done({unexpected_error:true}));
""".replace('LOCKED', 'true' if locked else 'false').replace('DENIED_MESSAGE', json.dumps(DENIED))
    result = evaluate(call, script, asynchronous=True)
    expected = {'server_init', 'server_check', 'server_connection', 'transport_closed', 'registration', 'startup'} if locked else {'server_init', 'connection'}
    if locked:
        assert ('framework_load' in result) != ('toolbox' in result), 'Observe which toolbox boundary actually refused'
        expected.add('framework_load' if 'framework_load' in result else 'toolbox')
        assert ('browser_console_load' in result) != ('browser_console' in result), 'Observe which Browser Console boundary actually refused'
        expected.add('browser_console_load' if 'browser_console_load' in result else 'browser_console')
    assert set(result) == expected and all(value is True for value in result.values()), f'Native DevTools entry checks failed: {result}'
    print('GECKO_NATIVE_DEVTOOLS_' + ('DENY' if locked else 'CONTROL') + ': PASS ' + json.dumps(result, sort_keys=True), flush=True)


def native_shortcuts(call, locked):
    if os.name == 'nt':
        import ctypes
        from ctypes import wintypes
        native_click = runpy.run_path(str(ROOT / 'tools/verify-proxy-session.py'))['native_click']
        user = ctypes.WinDLL('user32', use_last_error=True)
        user.GetForegroundWindow.restype = wintypes.HWND
        user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
        user.GetAsyncKeyState.argtypes = [ctypes.c_int]
        user.GetAsyncKeyState.restype = ctypes.c_short
        user.keybd_event.argtypes = [wintypes.BYTE, wintypes.BYTE, wintypes.DWORD, ctypes.c_size_t]
        shortcuts = [('F12', 0x7b, ()), ('CtrlShiftI', ord('I'), (0x11, 0x10))]
    else:
        shortcuts = [('F12', 0xffc9, ()), ('CtrlShiftI', ord('i'), (0xffe3, 0xffe1))]

    def toolboxes():
        return evaluate(call, """
const {DevToolsShim} = ChromeUtils.importESModule('chrome://devtools-startup/content/DevToolsShim.sys.mjs');
return DevToolsShim.getToolboxes().length;
""")
    assert toolboxes() == 0, 'Shortcut observation starts without a toolbox'
    for name, key, modifiers in shortcuts:
        if os.name == 'nt':
            # Reuse the existing exact-PID native activation/occlusion checks.
            # Send OS input only after the owned browser has foreground focus.
            native_click(call.pid, .5, .5, 1, 1)
            owner = wintypes.DWORD()
            user.GetWindowThreadProcessId(user.GetForegroundWindow(), ctypes.byref(owner))
            assert owner.value == call.pid, 'The exact native browser must own keyboard input'
            assert not any(user.GetAsyncKeyState(code) & 0x8000 for code in
                           (0x10, 0x11, 0x12, 0x5b, 0x5c, key)), 'Do not combine fixture input with held keys'
            pressed = []
            try:
                for code in (*modifiers, key):
                    user.keybd_event(code, 0, 0, 0)
                    pressed.append(code)
            finally:
                for code in reversed(pressed):
                    user.keybd_event(code, 0, 2, 0)
        else:
            linux['owned_window'](call.pid, key=key, modifiers=modifiers)
        deadline = time.monotonic() + (1.5 if locked else 15)
        while time.monotonic() < deadline:
            count = toolboxes()
            if locked:
                assert count == 0, 'Locked native shortcut opened DevTools'
            elif count == 1:
                break
            time.sleep(.1)
        if not locked:
            assert toolboxes() == 1, 'Allowed native shortcut opens a real toolbox'
            closed = evaluate(call, """
const done = arguments[arguments.length-1];
const {DevToolsShim} = ChromeUtils.importESModule('chrome://devtools-startup/content/DevToolsShim.sys.mjs');
Promise.all(DevToolsShim.getToolboxes().map(toolbox => toolbox.destroy())).then(
  () => done(DevToolsShim.getToolboxes().length === 0), () => done(false));
""", asynchronous=True)
            assert closed, 'Diagnostic teardown closes the observed toolbox'
        print(f'GECKO_NATIVE_SHORTCUT_{name}: PASS (locked={locked})', flush=True)


def inspect_exports(call, locked):
    call('Marionette:SetContext', {'value': 'chrome'})
    script = """
const done = arguments[arguments.length-1];
(async()=>{
  const locked = LOCKED;
  const result = {};
  const {PlacesUtils} = ChromeUtils.importESModule('resource://gre/modules/PlacesUtils.sys.mjs');
  const {PlacesBackups} = ChromeUtils.importESModule('resource://gre/modules/PlacesBackups.sys.mjs');
  const {BookmarkHTMLUtils} = ChromeUtils.importESModule('resource://gre/modules/BookmarkHTMLUtils.sys.mjs');
  const {LoginExport} = ChromeUtils.importESModule('resource://gre/modules/LoginExport.sys.mjs');
  // Writable legacy/profile preferences never grant export permission.
  Services.prefs.setBoolPref('fury:lockDataExport', false);
  Services.prefs.setBoolPref('fury.lockDataExport', false);
  Services.prefs.setBoolPref('signon.management.page.enabled', true);
  const origin = 'https://fury-export-fixture.invalid';
  let logins = await Services.logins.searchLoginsAsync({origin});
  if (!logins.length) {
    const login = Cc['@mozilla.org/login-manager/loginInfo;1'].createInstance(Ci.nsILoginInfo);
    login.init(origin, origin, null, 'owned-export-fixture', Services.uuid.generateUUID().toString(), 'username', 'password');
    await Services.logins.addLoginAsync(login);
    logins = await Services.logins.searchLoginsAsync({origin});
  }
  result.login_retained = logins.length === 1;
  let bookmark = await PlacesUtils.bookmarks.fetch({url: origin});
  if (!bookmark) bookmark = await PlacesUtils.bookmarks.insert({
    parentGuid: PlacesUtils.bookmarks.unfiledGuid, url: origin, title: 'Owned export fixture'
  });
  const directory = PathUtils.join(PathUtils.profileDir, 'fury-export-fixture');
  await IOUtils.makeDirectory(directory, {ignoreExisting: true});
  const sentinel = 'owned-existing-export-preserved';
  async function check(name, work, valid) {
    for (const exists of [false, true]) {
      const path = PathUtils.join(directory, name + (exists ? '-existing' : '-new'));
      if (exists) await IOUtils.writeUTF8(path, sentinel);
      let denied = false, wrote = false;
      try { await work(path); wrote = true; }
      catch (error) { denied = error.message === EXPORT_DENIED_MESSAGE; }
      const present = await IOUtils.exists(path);
      const body = present ? await IOUtils.readUTF8(path) : '';
      result[name + (exists ? '_existing' : '_new')] = locked
        ? denied && !wrote && present === exists && (!exists || body === sentinel)
        : wrote && !denied && present && valid(body);
      result[name + (exists ? '_existing_tmp' : '_new_tmp')] = !(await IOUtils.exists(path + '.tmp'));
      if (present) await IOUtils.remove(path);
    }
  }
  await check('password_csv', p=>LoginExport.exportAsCSV(p), body=>body.includes(logins[0].password));
  await check('password_csv_explicit', p=>LoginExport.exportAsCSV(p, logins), body=>body.includes(logins[0].password));
  await check('bookmark_html', p=>BookmarkHTMLUtils.exportToFile(p), body=>body.includes('fury-export-fixture.invalid'));
  await check('bookmark_json', p=>PlacesBackups.saveBookmarksToJSONFile(p), body=>body.includes('fury-export-fixture.invalid'));
  await PlacesBackups.create(2, true);
  const backup = await PlacesBackups.getMostRecentBackup();
  result.automatic_backup = !!backup && (await IOUtils.readUTF8(backup, {decompress: true})).includes('fury-export-fixture.invalid');
  result.bookmark_retained = !!(await PlacesUtils.bookmarks.fetch(bookmark.guid));
  const {DefaultAggregator} = ChromeUtils.importESModule('resource://gre/modules/megalist/aggregator/DefaultAggregator.sys.mjs');
  if (locked) {
    try { new DefaultAggregator(); result.password_sidebar = false; }
    catch(error) { result.password_sidebar = error.message === EXPORT_DENIED_MESSAGE; }
  } else {
    const {setTimeout} = ChromeUtils.importESModule('resource://gre/modules/Timer.sys.mjs');
    const aggregator = new DefaultAggregator();
    try {
      const deadline = Date.now() + 10000;
      while (true) {
        const lines = [...aggregator.enumerateLines('')];
        if (lines.some(line=>line.record?.origin === origin)) { result.password_sidebar = true; break; }
        if (Date.now() > deadline) { result.password_sidebar = false; break; }
        await new Promise(resolve=>setTimeout(resolve, 25));
      }
    } finally { aggregator.detachViewModel(null); }
  }
  const {BackupService} = ChromeUtils.importESModule('moz-src:///browser/components/backup/BackupService.sys.mjs');
  Services.prefs.setBoolPref('browser.backup.archive.enabled', true);
  Services.prefs.setBoolPref('browser.backup.enabled', true);
  const service = new BackupService({});
  const status = service.archiveEnabledStatus;
  result.profile_archive_status = locked ? !status.enabled && status.internalReason === 'fury-export' : status.enabled;
  if (locked) {
    for (const reason of ['manual', 'idle']) {
      try { await service.createBackup({profilePath: directory, reason}); result['profile_archive_' + reason] = false; }
      catch(error) { result['profile_archive_' + reason] = error.message === EXPORT_DENIED_MESSAGE; }
    }
    result.profile_archive_no_output = (await IOUtils.getChildren(directory)).length === 0;
  }
  result.native = typeof ChromeUtils.furyDataExportLocked === 'function'
    ? ChromeUtils.furyDataExportLocked() === locked : !locked;
  done(result);
})().catch(()=>done({unexpected_error: true}));
""".replace('LOCKED', 'true' if locked else 'false').replace('EXPORT_DENIED_MESSAGE', json.dumps(EXPORT_DENIED))
    result = evaluate(call, script, asynchronous=True)
    expected = {'login_retained', 'automatic_backup', 'bookmark_retained', 'native',
                'password_sidebar', 'profile_archive_status'}
    if locked:
        expected |= {'profile_archive_manual', 'profile_archive_idle', 'profile_archive_no_output'}
    for name in ('password_csv', 'password_csv_explicit', 'bookmark_html', 'bookmark_json'):
        for suffix in ('_new', '_existing', '_new_tmp', '_existing_tmp'):
            expected.add(name + suffix)
    assert set(result) == expected and all(value is True for value in result.values()), f'Native data export boundary failed: {result}'
    print(f'GECKO_NATIVE_DATA_EXPORT_MODULES: PASS (locked={locked}) ' + json.dumps(result, sort_keys=True), flush=True)

    call('Marionette:SetContext', {'value': 'content'})
    call('WebDriver:Navigate', {'url': 'about:logins'})
    deadline = time.monotonic() + 15
    while not evaluate(call, "return !!document.querySelector('login-list')?.shadowRoot"):
        assert time.monotonic() < deadline, 'Actual about:logins initialized'
        time.sleep(.05)
    call('Marionette:SetContext', {'value': 'chrome'})
    result = evaluate(call, """
const done = arguments[arguments.length-1];
(async()=>{
  const actor = window.gBrowser.selectedBrowser.browsingContext.currentWindowGlobal.getActor('AboutLogins');
  const result = {};
  if (LOCKED) {
    for (const name of ['Subscribe', 'ExportPasswords', 'PrimaryPasswordRequest', 'CreateLogin', 'UpdateLogin', 'DeleteLogin']) {
      try { await actor.receiveMessage({name: 'AboutLogins:' + name, data: {}}); result[name] = false; }
      catch(error) { result[name] = error.message === EXPORT_DENIED_MESSAGE; }
    }
  } else {
    await actor.receiveMessage({name: 'AboutLogins:Subscribe'}); result.Subscribe = true;
  }
  done(result);
})().catch(()=>done({unexpected_error: true}));
""".replace('LOCKED', 'true' if locked else 'false').replace('EXPORT_DENIED_MESSAGE', json.dumps(EXPORT_DENIED)), asynchronous=True)
    expected = {'Subscribe', 'ExportPasswords', 'PrimaryPasswordRequest', 'CreateLogin', 'UpdateLogin', 'DeleteLogin'} if locked else {'Subscribe'}
    assert set(result) == expected and all(value is True for value in result.values()), f'Actual about:logins parent boundary failed: {result}'
    call('Marionette:SetContext', {'value': 'content'})
    deadline = time.monotonic() + 10
    while True:
        count = evaluate(call, "return Object.keys(document.querySelector('login-list')._logins).length")
        if locked or count != 0:
            break
        assert time.monotonic() < deadline, 'Allowed password page received its fixture record'
        time.sleep(.05)
    assert count == (0 if locked else 1), 'Restricted password page receives no records, including reveal/copy material'

    call('Marionette:SetContext', {'value': 'chrome'})
    result = evaluate(call, """
const done = arguments[arguments.length-1];
(async()=>{
  const {setTimeout} = ChromeUtils.importESModule('resource://gre/modules/Timer.sys.mjs');
  window.PlacesCommandHook.showPlacesOrganizer('AllBookmarks');
  let organizer;
  const deadline = Date.now() + 10000;
  while (!(organizer = Services.wm.getMostRecentWindow('Places:Organizer'))) {
    if (Date.now() > deadline) throw new Error('Library startup deadline');
    await new Promise(resolve=>setTimeout(resolve, 25));
  }
  if (organizer.document.readyState !== 'complete') await new Promise(resolve=>organizer.addEventListener('load', resolve, {once: true}));
  const result = {};
  try {
    for (const id of ['OrganizerCommand_export', 'OrganizerCommand_backup']) {
      const command = organizer.document.getElementById(id);
      result[id] = !!command && (command.getAttribute('disabled') === 'true') === LOCKED;
      if (LOCKED) {
        command.removeAttribute('disabled');
        try { organizer.PlacesOrganizer.handleEvent({type: 'command', target: command}); result[id + '_replay'] = false; }
        catch(error) { result[id + '_replay'] = error.message === EXPORT_DENIED_MESSAGE; }
      }
    }
  } finally { organizer.close(); }
  done(result);
})().catch(()=>done({unexpected_error: true}));
""".replace('LOCKED', 'true' if locked else 'false').replace('EXPORT_DENIED_MESSAGE', json.dumps(EXPORT_DENIED)), asynchronous=True)
    expected = {'OrganizerCommand_export', 'OrganizerCommand_backup'}
    if locked:
        expected |= {name + '_replay' for name in expected}
    assert set(result) == expected and all(value is True for value in result.values()), f'Actual Library export commands failed: {result}'
    call('Marionette:SetContext', {'value': 'content'})
    page = "<title>Owned export fixture</title><script>document.documentElement.dataset.policyReader=typeof ChromeUtils === 'undefined' ? 'undefined' : typeof ChromeUtils.furyDataExportLocked;</script>"
    call('WebDriver:Navigate', {'url': 'data:text/html,' + urllib.parse.quote(page)})
    assert evaluate(call, 'return document.documentElement.dataset.policyReader') == 'undefined', 'Export policy reader not exposed to page script'
    print(f'GECKO_NATIVE_DATA_EXPORT_UI: PASS (locked={locked}; password page records={count}; Library replay checked)', flush=True)



@contextlib.contextmanager
def credential_origin():
    """A disposable loopback page, not an external account or login."""
    body = b"""<!doctype html><meta charset="utf-8"><title>Owned credential target</title>
<form onsubmit="event.preventDefault();document.body.dataset.submits++">
<label>Account password <input id="password" name="login" type="password" autocomplete="current-password"></label>
<label>Other <input id="other"></label></form>
<iframe id="embedded" srcdoc="<input type=password id=inside>"></iframe>
<script>
Object.assign(document.body.dataset,{inputs:0,changes:0,messages:0,submits:0,setters:0,mode:''});
const native=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');
Object.defineProperty(HTMLInputElement.prototype,'value',{...native,set(v){document.body.dataset.setters++;native.set.call(this,v);}});
window.addEventListener('message',()=>document.body.dataset.messages++);
document.addEventListener('input',e=>{
 if(e.target.id!=='password')return;
 document.body.dataset.inputs++;
 if(document.body.dataset.mode==='rewrite')native.set.call(e.target,'page rewrite');
 if(document.body.dataset.mode==='replace')e.target.replaceWith(e.target.cloneNode(true));
});
document.addEventListener('change',e=>{if(e.target.id==='password')document.body.dataset.changes++;});
document.documentElement.dataset.privileged=typeof ChromeUtils;
document.documentElement.dataset.nativeSetter=typeof document.querySelector('#password').setUserInput;
</script>"""
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path != '/credential':
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            with contextlib.suppress(OSError):
                self.wfile.write(body)
        def log_message(self, *args):
            pass
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f'http://127.0.0.1:{server.server_port}'
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=3)
        assert not thread.is_alive(), 'Owned credential origin released'


def inspect_credential_targets(call, origin):
    call('Marionette:SetContext', {'value': 'content'})
    call('WebDriver:Navigate', {'url': origin + '/credential'})
    def system(script):
        # The explicit diagnostic system sandbox never enters Agent launches.
        # A normal page-origin sandbox cannot read the imported system export.
        return call('WebDriver:ExecuteScript', {'script': script, 'args': [], 'sandbox': 'system'})['value']
    exports = system("""
try {
 const {FuryCredentialTargets} = ChromeUtils.importESModule('resource://gre/modules/FuryCredentialTargets.sys.mjs');
 return ['prepare','use','revoke'].every(k=>typeof FuryCredentialTargets[k]==='function');
} catch (_) {return false;}
""")
    assert exports, 'Compiled candidate is missing the privileged one-shot credential target service'
    assert evaluate(call, """
try { const {FuryCredentialTargets}=ChromeUtils.importESModule('resource://gre/modules/FuryCredentialTargets.sys.mjs'); return typeof FuryCredentialTargets.prepare !== 'function'; }
catch (_) { return true; }
"""), 'An ordinary page-origin automation sandbox cannot access the system module export'
    secret = 'Owned-Native-Only-Password-87!'
    module = "const {FuryCredentialTargets:T}=ChromeUtils.importESModule('resource://gre/modules/FuryCredentialTargets.sys.mjs');"
    def inspect(script):
        return system(module + script)
    def fresh():
        call('WebDriver:Navigate', {'url': origin + '/credential'})
        inspect("document.querySelector('#password').focus();return true;")
        state = inspect("return {focused:document.activeElement?.id,documentFocus:document.hasFocus(),pageNamespace:document.documentElement.dataset.privileged,pageNativeSetter:document.documentElement.dataset.nativeSetter};")
        assert state == dict(focused='password', documentFocus=True, pageNamespace='undefined', pageNativeSetter='undefined'), state
    def prepare(ttl=30000):
        return inspect('return T.prepare(document,' + json.dumps(origin) + ',' + str(ttl) + ');')
    def consume(grant, request=None, password=secret):
        request = request or str(uuid.uuid4())
        script = 'return T.use(document,' + ','.join(map(json.dumps, (grant['grant_id'], request, password))) + ');'
        result = inspect(script)
        assert secret not in json.dumps(result), 'Only status, never a password, returns from the native service'
        return result, request
    def outcome():
        return inspect("const d=document.body.dataset;return {inputs:+d.inputs,changes:+d.changes,messages:+d.messages,submits:+d.submits,setters:+d.setters,matches:document.querySelector('#password').value===" + json.dumps(secret) + ",otherEmpty:document.querySelector('#other').value===''};")
    fresh()
    grant = prepare()
    assert set(grant) == {'grant_id', 'origin', 'frame', 'field', 'ttl_ms'} and grant['frame'] == 'top'
    filled, request = consume(grant)
    assert filled['status'] == 'filled', filled
    assert outcome() == dict(inputs=1, changes=1, messages=0, submits=0, setters=0, matches=True, otherEmpty=True), outcome()
    assert consume(grant, request)[0] == filled
    replay = inspect('try {T.use(document,' + ','.join(map(json.dumps, (grant['grant_id'], str(uuid.uuid4()), secret))) + ');return false;}catch(e){return e.message==="cred.fillSpent";}')
    assert replay and outcome()['inputs'] == 1, 'A different request cannot replay the secret write'
    print('GECKO_NATIVE_CREDENTIAL_ONCE: PASS (native setter; one input/change; no page setter/message/submit; receipt replay only)', flush=True)
    fresh()
    first, second = prepare(), prepare()
    filled, request = consume(first)
    assert filled['status'] == 'filled'
    conflict = inspect('try {T.use(document,' + ','.join(map(json.dumps, (second['grant_id'], request, secret))) + ');return false;}catch(e){return e.message==="cred.fillConflict";}')
    assert conflict and outcome()['inputs'] == 1, 'Request IDs cannot be reassigned to a different target'
    assert consume(second)[0]['status'] == 'filled' and outcome()['inputs'] == 2
    fresh()
    grant = prepare()
    for bad_id in ('', 'not-a-uuid', grant['grant_id']):
        rejected = inspect('try {T.use(document,' + ','.join(map(json.dumps, (grant['grant_id'], bad_id, secret))) + ');return false;}catch(e){return e.message==="cred.fillArguments";}')
        assert rejected and outcome()['inputs'] == 0, 'Invalid request IDs never consume or write'
    assert consume(grant)[0]['status'] == 'filled' and outcome()['inputs'] == 1
    fresh()
    for ttl in (0, -1, 30001, 1.5):
        assert inspect('try {T.prepare(document,' + json.dumps(origin) + ',' + json.dumps(ttl) + ');return false;}catch(e){return e.message==="cred.fillTarget";}')
    grants = [prepare() for _ in range(20)]
    assert len({grant['grant_id'] for grant in grants}) == 20
    assert inspect('try {T.prepare(document,' + json.dumps(origin) + ');return false;}catch(e){return e.message==="cred.fillLimit";}')
    assert outcome()['inputs'] == 0, 'Target limit has no secret write side effect'
    print('GECKO_NATIVE_CREDENTIAL_AUTHORITY: PASS (ordinary sandbox denied; bounded grants/TTL; independent UUID; request collision rejected)', flush=True)
    mutations = {
        'focus-away-back': "document.querySelector('#other').focus();document.querySelector('#password').focus();",
        'attribute-revert-same-turn': "let e=document.querySelector('#password');e.name='changed';e.name='login';",
        'remove-reinsert-same-turn': "let e=document.querySelector('#password'),p=e.parentNode;e.remove();p.append(e);e.focus();",
        'replace-node': "let e=document.querySelector('#password');e.replaceWith(e.cloneNode(true));document.querySelector('#password').focus();",
        'form-action-revert': "let e=document.querySelector('form');e.action='/other';e.removeAttribute('action');",
        'disabled': "document.querySelector('#password').disabled=true;",
        'readonly': "document.querySelector('#password').readOnly=true;",
        'hidden': "document.querySelector('#password').style.display='none';",
    }
    for name, mutation in mutations.items():
        fresh()
        grant = prepare()
        # Mutation and consumption intentionally share one JS turn: pending
        # observer records must be drained before the guarded native setter.
        result = inspect(mutation + 'return T.use(document,' + ','.join(map(json.dumps, (grant['grant_id'], str(uuid.uuid4()), secret))) + ');')
        assert result['status'] == 'rejected', (name, result)
        assert outcome()['inputs'] == 0 and not outcome()['matches'], name
    for name, mutation in {
        'otp': "document.querySelector('#password').autocomplete='one-time-code';",
        'new-password': "document.querySelector('#password').autocomplete='new-password';",
        'payment': "document.querySelector('#password').autocomplete='cc-number';",
        'text-input': "document.querySelector('#password').type='text';",
        'iframe-focus': "document.querySelector('#embedded').contentDocument.querySelector('input').focus();",
    }.items():
        fresh()
        denied = inspect(mutation + 'try {T.prepare(document,' + json.dumps(origin) + ');return {denied:false};}catch(e){return {denied:e.message==="cred.fillTarget",code:e.message};}')
        assert denied['denied'] and outcome()['inputs'] == 0, (name, denied)
    fresh()
    assert inspect('try {T.prepare(document,' + json.dumps(origin + ':wrong') + ');return false;}catch(e){return e.message==="cred.fillTarget";}')
    grant = prepare()
    assert inspect('return T.revoke(document,' + json.dumps(grant['grant_id']) + ');')['status'] == 'revoked'
    assert consume(grant)[0]['status'] == 'rejected' and outcome()['inputs'] == 0
    fresh()
    grant = prepare(ttl=30)
    time.sleep(.1)
    assert consume(grant)[0]['status'] == 'rejected' and outcome()['inputs'] == 0
    fresh()
    grant = prepare()
    assert consume(grant, password='bad\npassword')[0]['status'] == 'rejected' and outcome()['inputs'] == 0
    fresh()
    grant = prepare()
    fresh()
    assert inspect('try {T.use(document,' + ','.join(map(json.dumps, (grant['grant_id'], str(uuid.uuid4()), secret))) + ');return false;}catch(e){return e.message==="cred.fillMissing";}') and outcome()['inputs'] == 0
    for mode in ('rewrite', 'replace'):
        fresh()
        grant = prepare()
        result = inspect('document.body.dataset.mode=' + json.dumps(mode) + ';return T.use(document,' + ','.join(map(json.dumps, (grant['grant_id'], str(uuid.uuid4()), secret))) + ');')
        assert result['status'] == 'unverified' and outcome()['inputs'] == 1 and outcome()['changes'] == 0, mode
    print('GECKO_NATIVE_CREDENTIAL_TARGETS: PASS (same-turn changes/reverts; wrong origin/frame/document; readonly/hidden/OTP; revoke/expiry; event replacement; no retries)', flush=True)

@contextlib.contextmanager
def media_origins(*, proxied=False):
    """Two real loopback origins with independent resource counts and states."""
    video = (ROOT / 'core/verify/fixtures/bipbop_short_vp8.webm').read_bytes()
    assert hashlib.sha256(video).hexdigest() == '90c398fd74200a9efbb15dcabdee061a3b90f6b4288c292c5bd950f5f20fec78'
    pcm = io.BytesIO()
    with wave.open(pcm, 'wb') as output:
        output.setparams((1, 2, 8000, 0, 'NONE', 'not compressed'))
        output.writeframes(b'\0\0' * 8000)
    audio = pcm.getvalue()
    image = (b'BM' + struct.pack('<IHHI', 58, 0, 0, 54) +
             struct.pack('<IiiHHIIiiII', 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0) + b'\0\0\xff\0')
    lock = threading.Lock()
    counts, states = {}, {}
    origins = []
    page = '''<!doctype html><meta charset="utf-8"><title>Owned resource policy</title>
<style>#css{width:20px;height:20px;background-image:url('/image?rid=RID&kind=css')}</style>
<link rel="preload" as="image" href="/image?rid=RID&kind=preload">
<img id="picture" src="/image?rid=RID&kind=img"><img id="cross" src="PEER/image?rid=RID&kind=crossimg">
<img id="responsive" srcset="/image?rid=RID&kind=srcset 1x">
<picture><source srcset="PEER/image?rid=RID&kind=picture"><img id="pictureSet"></picture>
<div id="css"></div><video id="video" muted preload="auto" poster="/image?rid=RID&kind=poster" src="/video?rid=RID&kind=video"></video>
<video id="source" muted preload="auto"><source src="PEER/video?rid=RID&kind=source" type="video/webm"></video>
<audio id="audio" preload="auto" src="/audio?rid=RID&kind=audio"></audio>
<audio id="crossaudio" preload="auto" src="PEER/audio?rid=RID&kind=crossaudio"></audio>
<video id="blob" muted preload="auto"></video><video id="mse" muted></video><video id="stream" muted></video>
<button id="manual">Play manually</button><div id="frames"></div>
<script>
const watched=['video','source','audio','crossaudio','blob','mse','stream'];
const played={};let blobURL,mediaURL;
for(const id of watched){const e=document.getElementById(id);e.muted=true;
 e.addEventListener('playing',()=>{played[id]=true;});}
const attempts=[];
document.getElementById('manual').onclick=()=>{
 for(const id of watched){if(id==='mse'&&document.body.dataset.mse!=='true')continue;const e=document.getElementById(id);attempts.push(e.play().then(()=>true,()=>false));}
 document.body.dataset.clicked='true';
 Promise.all(attempts).then(()=>{document.body.dataset.playFinished='true';});
};
const canvas=document.createElement('canvas');canvas.width=canvas.height=16;
const context=canvas.getContext('2d');let tick=0;
const draw=()=>{context.fillStyle=(++tick%2)?'red':'blue';context.fillRect(0,0,16,16);};draw();
const stream=canvas.captureStream(10);document.getElementById('stream').srcObject=stream;
const streamTimer=setInterval(draw,100);
const setup=(async()=>{
 const bytes=await fetch('/blobdata?rid=RID&kind=blobfetch').then(r=>r.arrayBuffer());
 blobURL=URL.createObjectURL(new Blob([bytes],{type:'video/webm'}));document.getElementById('blob').src=blobURL;
 if(typeof MediaSource!=='undefined'&&MediaSource.isTypeSupported('video/webm; codecs="vp8, vorbis"')){
  const media=new MediaSource();mediaURL=URL.createObjectURL(media);document.getElementById('mse').src=mediaURL;
  media.addEventListener('sourceopen',async()=>{
   const data=await fetch('/msedata?rid=RID&kind=msefetch').then(r=>r.arrayBuffer());
   const buffer=media.addSourceBuffer('video/webm; codecs="vp8, vorbis"');buffer.addEventListener('updateend',()=>media.endOfStream(),{once:true});buffer.appendBuffer(data);
  },{once:true});document.body.dataset.mse='true';
 }
 await fetch('/probe?rid=RID&kind=fetch');document.body.dataset.setup='true';
})();
if(!location.search.includes('frame=1')){
 const f=document.createElement('iframe');f.src='PEER/page?rid=RID_frame&frame=1';document.getElementById('frames').append(f);
 const opaque=document.createElement('iframe');opaque.sandbox='allow-scripts';opaque.src='/page?rid=RID_opaque&frame=1';document.getElementById('frames').append(opaque);
}
function report(){
 const r={};for(const id of watched){const e=document.getElementById(id);r[id]={metadata:e.readyState>0,played:!!played[id],error:e.error?.code||0};}
 r.image=document.getElementById('picture').naturalWidth;r.crossimage=document.getElementById('cross').naturalWidth;
  r.srcset=document.getElementById('responsive').naturalWidth;r.picture=document.getElementById('pictureSet').naturalWidth;
  r.setup=document.body.dataset.setup==='true';r.playFinished=document.body.dataset.playFinished==='true';r.mseSupported=document.body.dataset.mse==='true';
 document.body.dataset.result=JSON.stringify(r);fetch('/state?rid=RID',{method:'POST',body:JSON.stringify(r)});
}
setInterval(report,100);
window.addEventListener('pagehide',()=>{clearInterval(streamTimer);stream.getTracks().forEach(t=>t.stop());if(blobURL)URL.revokeObjectURL(blobURL);if(mediaURL)URL.revokeObjectURL(mediaURL);});
</script>'''
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            parsed = urllib.parse.urlparse(self.path)
            args = urllib.parse.parse_qs(parsed.query)
            rid, kind = args.get('rid', [''])[0], args.get('kind', [''])[0]
            if parsed.path != '/page':
                with lock:
                    key = (self.server.server_address[0], rid, kind)
                    counts[key] = counts.get(key, 0) + 1
            if parsed.path == '/page':
                peer = origins[1 if self.server.server_address[0] == '127.0.0.1' else 0]
                body, content_type = page.replace('PEER', peer).replace('RID', rid).encode(), 'text/html'
            elif parsed.path in ('/video', '/blobdata', '/msedata'):
                body, content_type = video, 'video/webm'
            elif parsed.path == '/audio':
                body, content_type = audio, 'audio/wav'
            elif parsed.path == '/image':
                body, content_type = image, 'image/bmp'
            elif parsed.path == '/probe':
                body, content_type = b'ordinary fetch', 'text/plain'
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header('Content-Type', content_type)
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Cache-Control', 'no-store' if parsed.path in ('/page', '/probe') else 'public,max-age=3600')
            self.send_header('Access-Control-Allow-Origin', '*')
            self.end_headers()
            with contextlib.suppress(OSError):
                self.wfile.write(body)
        def do_POST(self):
            args = urllib.parse.parse_qs(urllib.parse.urlparse(self.path).query)
            size = int(self.headers['Content-Length'])
            assert 0 < size < 8000
            value = json.loads(self.rfile.read(size))
            with lock:
                states[(self.server.server_address[0], args['rid'][0])] = value
            self.send_response(204)
            self.send_header('Content-Length', '0')
            self.end_headers()
        def log_message(self, *args):
            pass
    servers, threads = [], []
    try:
        for host in ('127.0.0.1', '127.0.0.2'):
            server = http.server.ThreadingHTTPServer((host, 0), Handler)
            server.daemon_threads = True
            servers.append(server)
            name = ('resource-a.invalid' if host == '127.0.0.1' else 'resource-b.invalid') if proxied else host
            origins.append(f'http://{name}:{server.server_port}')
        for server in servers:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            threads.append(thread)
        yield origins, counts, states, lock
    finally:
        for server in servers[:len(threads)]:
            server.shutdown()
        for server in servers:
            server.server_close()
        for thread in threads:
            thread.join(timeout=3)
            assert not thread.is_alive(), 'Owned media origin thread released'


def inspect_media(call, fixture, blocked_images, blocked_video, frame_images=None, frame_video=None,
                  *, rid=None, cache_reopen=False, opaque_images=None, opaque_video=None):
    origins, counts, states, lock = fixture
    rid = rid or str(uuid.uuid4())
    frame_images = blocked_images if frame_images is None else frame_images
    frame_video = blocked_video if frame_video is None else frame_video
    opaque_images = blocked_images if opaque_images is None else opaque_images
    opaque_video = blocked_video if opaque_video is None else opaque_video
    with lock:
        before = dict(counts)
        for host, suffix in (('127.0.0.2', '_frame'), ('127.0.0.1', '_opaque')):
            states.pop((host, rid + suffix), None)
    call('Marionette:SetContext', {'value': 'content'})
    call('WebDriver:Navigate', {'url': origins[0] + '/page?rid=' + rid})
    deadline = time.monotonic() + 15
    while not evaluate(call, "return document.body.dataset.setup==='true';"):
        assert time.monotonic() < deadline, 'Owned media fixture setup finished'
        time.sleep(.05)
    element = call('WebDriver:FindElement', {'using': 'css selector', 'value': '#manual'})['value']
    call('WebDriver:ElementClick', {'id': element['element-6066-11e4-a52e-4f735466cecf']})
    assert evaluate(call, "return document.body.dataset.clicked==='true';"), 'Actual native manual-play click delivered'

    def ready(state, images, video, manual):
        if not state or not state.get('setup'):
            return False
        if not all(bool(state.get(kind)) != images for kind in ('image', 'crossimage', 'srcset', 'picture')):
            return False
        media = ['video', 'source', 'blob', 'stream'] + (['mse'] if state.get('mseSupported') else [])
        if not all(state.get(kind, {}).get('error') if video else state.get(kind, {}).get('metadata') for kind in media):
            return False
        if not all(state.get(kind, {}).get('metadata') for kind in ('audio', 'crossaudio')):
            return False
        return not manual or (state.get('playFinished') and
                              all(state.get(kind, {}).get('played') for kind in
                                  ['audio', 'crossaudio'] + ([] if video else media)))

    deadline = time.monotonic() + 15
    while True:
        raw = evaluate(call, "return document.body.dataset.result||'{}';")
        result = json.loads(raw)
        with lock:
            frame = states.get(('127.0.0.2', rid + '_frame'))
            opaque = states.get(('127.0.0.1', rid + '_opaque'))
        if (ready(result, blocked_images, blocked_video, True) and
                ready(frame, frame_images, frame_video, False) and
                ready(opaque, opaque_images, opaque_video, False)):
            break
        assert time.monotonic() < deadline, ('Owned media states ready', result, frame, opaque)
        time.sleep(.05)
    time.sleep(.3)

    def requests(suffix, kinds):
        return {kind: sum(n - before.get((host, key, item), 0)
                          for (host, key, item), n in counts.items() if key == rid + suffix and item == kind)
                for kind in kinds}

    with lock:
        observed = requests('', ('img', 'crossimg', 'srcset', 'picture', 'css', 'preload', 'poster',
                                 'video', 'source', 'audio', 'crossaudio', 'blobfetch', 'msefetch', 'fetch'))
        child_counts = requests('_frame', ('img', 'srcset', 'picture', 'video', 'audio'))
        opaque_counts = requests('_opaque', ('img', 'srcset', 'picture', 'video', 'audio'))
    for kind in ('img', 'crossimg', 'srcset', 'picture', 'css', 'preload', 'poster'):
        if blocked_images or not cache_reopen:
            assert (observed[kind] == 0) == blocked_images, ('Image load decision', kind, observed)
    assert all(bool(result[kind]) != blocked_images for kind in ('image', 'crossimage', 'srcset', 'picture')), ('Actual image pixels', result)
    for kind in ('video', 'source'):
        if blocked_video or not cache_reopen:
            assert (observed[kind] == 0) == blocked_video, ('Video load decision', kind, observed)
    for kind in ('video', 'source', 'blob', 'stream'):
        assert result[kind]['metadata'] != blocked_video and result[kind]['played'] != blocked_video, ('Actual video consumption', kind, result)
    assert observed['fetch'] > 0, ('Ordinary fetch preserved', observed)
    if not cache_reopen:
        assert all(observed[kind] > 0 for kind in ('audio', 'crossaudio', 'blobfetch')), observed
    assert result['audio']['played'] and result['crossaudio']['played'], ('Standalone audio preserved', result)
    if result['mseSupported']:
        if blocked_video or not cache_reopen:
            assert (observed['msefetch'] == 0) == blocked_video, ('MSE resource selection', observed)
        assert result['mse']['played'] != blocked_video, ('MSE playback', result)
    for label, subset, images, video in (('Frame', child_counts, frame_images, frame_video),
                                          ('Opaque', opaque_counts, opaque_images, opaque_video)):
        for kind in ('img', 'srcset', 'picture'):
            if images or not cache_reopen:
                assert (subset[kind] == 0) == images, (label + ' images', subset)
        if video or not cache_reopen:
            assert (subset['video'] == 0) == video, (label + ' video', subset)
        if not cache_reopen:
            assert subset['audio'] > 0, (label + ' standalone audio', subset)
    print('GECKO_NATIVE_MEDIA: PASS ' + json.dumps(dict(images_blocked=blocked_images, video_blocked=blocked_video,
          audio_played=True, cache_reopen=cache_reopen, requests=observed, frame_requests=child_counts,
          opaque_requests=opaque_counts), sort_keys=True), flush=True)
    return observed


def media_matrix(binary, home, graphical):
    with media_origins() as fixture:
        origins = fixture[0]
        with browser(binary, home / 'media-peer', {}, graphical, loopback=True) as peer:
            inspect_media(peer, fixture, False, False)
            cases = [
                ({'fury:blockImages': True}, True, False, None, None),
                ({'fury:blockVideo': True}, False, True, None, None),
                ({'fury:blockImages': True, 'fury:blockVideo': True}, True, True, None, None),
                ({'fury:blockImages': False, 'fury:blockVideo': False}, False, False, None, None),
                ({'fury:blockImages': 'false', 'fury:blockVideo': 0}, True, True, None, None),
            ]
            cases.extend(({'fury:blockImages': value, 'fury:blockVideo': value}, True, True, None, None)
                         for value in (None, {}, []))
            for allowed, images, video, frame_images, frame_video in [
                ([origins[0]], False, False, True, True),
                ([origins[1]], True, True, False, False),
                ([origins[0], origins[1]], False, False, False, False),
                ([origins[0] + '/'], True, True, None, None),
                ([origins[0].replace('http:', 'https:')], True, True, None, None),
                ([origins[0] + '.invalid'], True, True, None, None),
                ([origins[0].rsplit(':', 1)[0] + ':1'], True, True, None, None),
                ([origins[0] + '\0suffix'], True, True, None, None),
                ([origins[0], 7], True, True, None, None),
                ([origins[0], 'x' * 2049], True, True, None, None),
                (origins[0], True, True, None, None),
                (None, True, True, None, None),
                ([origins[0]] * 100, False, False, True, True),
                ([origins[0]] * 101, True, True, None, None),
            ]:
                cases.append(({'fury:blockImages': True, 'fury:blockVideo': True, 'fury:mediaAllowedOrigins': allowed}, images, video, frame_images, frame_video))
            for index, (config, images, video, frame_images, frame_video) in enumerate(cases):
                with browser(binary, home / 'media-target', config, graphical, loopback=True) as target:
                    inspect_media(target, fixture, images, video, frame_images, frame_video,
                                  opaque_images=config.get('fury:blockImages', False) is not False,
                                  opaque_video=config.get('fury:blockVideo', False) is not False)
                if index in (1, len(cases) - 1):
                    inspect_media(peer, fixture, False, False)
            # Use the very same profile and resource URLs across normal Quit.
            # New request IDs would test reopening, not a warmed media cache.
            rid = str(uuid.uuid4())
            for index, restricted in enumerate((False, True, False)):
                with browser(binary, home / 'media-target',
                             {'fury:blockImages': restricted, 'fury:blockVideo': restricted},
                             graphical, loopback=True) as target:
                    observed = inspect_media(target, fixture, restricted, restricted, rid=rid,
                                             cache_reopen=index > 0)
                    if index == 2:
                        assert observed['img'] == 0 and observed['srcset'] == 0, ('Actual warmed image cache reused', observed)


def agent_media_matrix(binary, executable, home, desktop=None):
    """Original profile API -> original launcher -> qualified native guards."""
    with media_origins(proxied=True) as fixture, contextlib.ExitStack() as resources:
        origins = fixture[0]
        ip = resources.enter_context(helpers['serve'](helpers['origin']('198.18.0.1')))
        routes = {'check.invalid:80': ip.server_address}
        for index, address in enumerate(origins):
            parsed = urllib.parse.urlsplit(address)
            routes[parsed.netloc] = ('127.0.0.1' if index == 0 else '127.0.0.2', parsed.port)
        proxy = resources.enter_context(helpers['serve'](helpers['proxy']('fixture', 'fixture', routes)))
        realm = home / 'agent'
        realm.mkdir()
        agent = helpers['Agent'](executable.resolve(), binary, realm)
        profiles = []
        try:
            agent.start()
            proxy_id = agent.call('proxies.upsert', dict(id='', name='Resource policy fixture', kind='http',
                host='127.0.0.1', port=proxy.server_address[1], username='fixture', password='fixture'))['id']
            persona = next(row['id'] for row in agent.call('personas.list') if row['os'].startswith('Windows '))
            for name in ('Target', 'Unrestricted peer'):
                profiles.append(agent.call('profiles.upsert', dict(id='', name=name, notes='', tags=[], status='',
                    persona_id=persona, fp_seed=0, proxy_id=proxy_id, timezone='America/New_York', languages=['en-US', 'en'],
                    overrides={'core_version': 'camoufox-159.0-beta.43'}, start_urls=[], allow_no_proxy=False))['id'])
            target, peer = profiles

            def saved(identifier):
                return next(row for row in agent.call('profiles.list') if row['id'] == identifier)

            def update(policy):
                row = saved(target)
                row['overrides']['resource_policy'] = policy
                agent.call('profiles.upsert', row)
                assert saved(target)['overrides']['resource_policy'] == {
                    'block_images': policy.get('block_images', False), 'block_video': policy.get('block_video', False),
                    'allowed_origins': policy.get('allowed_origins', [])}, 'Saved resource policy read back'

            def inspect(identifier, images, video, **kwargs):
                with native_session(realm / 'profiles' / identifier) as call:
                    inspect_media(call, fixture, images, video, **kwargs)
                    call('WebDriver:DeleteSession')

            if desktop:
                gecko = runpy.run_path(str(ROOT / 'tools/verify-gecko.py'))
                args = argparse.Namespace(agent=executable, desktop=desktop, archive=binary, virtual_display=False)
                gecko['native_windows' if os.name == 'nt' else 'native_linux'](args, agent, realm, 'resource')
                assert saved(target)['overrides']['resource_policy'] == dict(block_images=True, block_video=True,
                    allowed_origins=['https://example.test:8443']), 'Native editor policy independently read back'
                agent.call('profile.launch', dict(id=target, cdp=True, headless=True))
                inspect(target, True, True)
                agent.call('profile.stop', {'id': target})
                print('GECKO_RESOURCE_EDITOR_CONSUMED: PASS (actual saved native editor policy consumed by original Agent/browser; real image/video counts; independent audio retained)', flush=True)

            agent.call('profile.launch', dict(id=peer, cdp=True, headless=True))
            inspect(peer, False, False)
            rid = str(uuid.uuid4())
            for index, (policy, images, video) in enumerate([
                ({}, False, False),
                ({'block_images': True, 'block_video': True}, True, True),
                ({'block_images': True, 'block_video': True, 'allowed_origins': [origins[0]]}, False, False),
                ({}, False, False),
            ]):
                update(policy)
                original = saved(target)
                old = json.loads(json.dumps(original))
                old['overrides'].pop('resource_policy')
                old['name'] = 'Edited by an older client'
                agent.call('profiles.upsert', old)
                assert saved(target)['overrides']['resource_policy'] == original['overrides']['resource_policy'], 'Older client preserves native policy'
                old['overrides']['resource_policy'] = None
                agent.call('profiles.upsert', old)
                assert saved(target)['overrides']['resource_policy'] == original['overrides']['resource_policy'], 'Null from an older client preserves native policy'
                agent.call('profile.launch', dict(id=target, cdp=True, headless=True))
                changed = saved(target)
                changed['overrides']['resource_policy'] = {'block_video': not video}
                agent.call('profiles.upsert', changed, error=True, code='core.inUse')
                inspect(target, images, video, rid=rid, cache_reopen=index > 0,
                        frame_images=True if index == 2 else images, frame_video=True if index == 2 else video,
                        opaque_images=True if index == 2 else images, opaque_video=True if index == 2 else video)
                agent.call('profile.stop', {'id': target})
            before = saved(target)
            copied = agent.call('profiles.clone', {'id': target})
            assert not copied['failed'] and len(copied['created']) == 1, 'Original clone operation succeeded'
            clone = copied['created'][0]
            profiles.append(clone)
            assert saved(clone)['overrides']['resource_policy'] == before['overrides']['resource_policy'], 'Existing clean clone retains resource settings'
            for invalid in ([], {'block_video': 'false'}, {'allowed_origins': [origins[0] + '/']},
                            {'allowed_origins': [origins[0]] * 101}, {'extra': True}):
                row = saved(target)
                row['overrides']['resource_policy'] = invalid
                agent.call('profiles.upsert', row, error=True)
                assert saved(target) == before, 'Invalid resource config has no persistent side effects'
            inspect(peer, False, False)
            assert saved(peer)['overrides'].get('resource_policy') is None, 'Independent peer setting retained'
            denied = dict(before)
            denied.update(id='', name='Unqualified launch must not write', fp_seed=0)
            denied['overrides'] = {'core_version': 'camoufox-159.0-beta.43', 'resource_policy': {'block_video': True}}
            identifier = agent.call('profiles.upsert', denied)['id']
            profiles.append(identifier)
            manifest = binary.parent / 'manifest.json'
            original = manifest.read_bytes()
            try:
                unqualified = json.loads(original)
                unqualified.pop('capabilities')
                manifest.write_text(json.dumps(unqualified), encoding='utf-8')
                requests = proxy.targets.count('check.invalid:80')
                agent.call('profile.launch', dict(id=identifier, cdp=True, headless=True), error=True,
                           code='core.mediaPolicyUnsupported')
                assert proxy.targets.count('check.invalid:80') == requests and not (realm / 'profiles' / identifier).exists(), 'Rejected before proxy traffic or profile data writes'
            finally:
                manifest.write_bytes(original)
            assert proxy.targets, 'Original authenticated proxy used by the actual managed launch'
            agent.call('profile.stop', {'id': peer})
            agent.stop()
            agent.start()
            assert saved(target)['overrides']['resource_policy'] == before['overrides']['resource_policy'], 'Policy survives an actual Agent restart'
            print('GECKO_AGENT_MEDIA: PASS (profile save/read-back; old-client preservation; active-edit denial; same-profile cache/reopen; exact-origin/opaque frames; independent audio/peer; invalid write preservation; unqualified core rejected before proxy/profile writes)', flush=True)
        finally:
            for identifier in reversed(profiles):
                with contextlib.suppress(Exception):
                    agent.call('profile.stop', {'id': identifier})
            agent.stop()


def remote_listener(port, locked):
    deadline = time.monotonic() + (1.5 if locked else 15)
    while True:
        try:
            connection = socket.create_connection(('127.0.0.1', port), timeout=1)
        except (ConnectionRefusedError, TimeoutError):
            if time.monotonic() < deadline:
                time.sleep(.1)
                continue
            assert locked, 'Allowed native RDP listener did not start'
            break
        with connection, connection.makefile('rb') as stream:
            assert not locked, 'Locked process exposed the requested RDP port'
            greeting = read_frame(stream)
            assert greeting.get('applicationType') == 'browser' and greeting.get('from') == 'root', 'Actual native RDP root greeting'
        break
    print(f'GECKO_NATIVE_RDP_STARTUP: PASS (locked={locked})', flush=True)


def resource_manifest(binary):
    """Check the existing local source identity, never manufacture an archive."""
    root = binary.parent
    path = root / 'manifest.json'
    assert path.stat().st_size <= 32 * 1024, 'Bounded source qualification manifest'
    manifest = json.loads(path.read_text(encoding='utf-8'))
    assert manifest['schema'] == 'fury.local-source-qualification.v1', 'Local source qualification only'
    assert manifest['version'] == 'camoufox-159.0-beta.43' and manifest['executable'] == binary.name, 'Exact qualified engine'
    for name in (binary.name, 'xul.dll' if os.name == 'nt' else 'libxul.so', 'application.ini',
                 'platform.ini', 'properties.json', 'camoufox.cfg', 'omni.ja', 'browser/omni.ja'):
        with (root / name).open('rb') as stream:
            digest = hashlib.file_digest(stream, 'sha256').hexdigest()
        assert manifest['files_sha256'][name] == digest, ('Current qualified source artifact', name)
    return manifest


def qualify_resource_manifest(binary, before):
    manifest = resource_manifest(binary)
    assert manifest == before, 'Source qualification unchanged during resource acceptance'
    manifest.setdefault('capabilities', {})['resource_policy'] = 1
    encoded = (json.dumps(manifest, ensure_ascii=False, indent=2) + '\n').encode('utf-8')
    pending = None
    try:
        with tempfile.NamedTemporaryFile(dir=binary.parent, prefix='.fury-resource-', delete=False) as stream:
            pending = Path(stream.name)
            stream.write(encoded)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(pending, binary.parent / 'manifest.json')
    finally:
        if pending is not None:
            pending.unlink(missing_ok=True)
    print('GECKO_NATIVE_RESOURCE_CAPABILITY: PASS (version=1; existing 8-file source identity; media matrix passed)', flush=True)


def run(args):
    binary = args.binary.resolve(strict=True)
    def identity():
        result = {}
        paths = [binary, binary.with_name('xul.dll' if os.name == 'nt' else 'libxul.so')]
        paths.extend(path for name in ('omni.ja', 'browser/omni.ja', 'camoufox.cfg')
                     if (path := binary.parent / name).is_file())
        for path in paths:
            with path.open('rb') as stream:
                result[path.relative_to(binary.parent).as_posix()] = hashlib.file_digest(stream, 'sha256').hexdigest()
        return result
    before = identity()
    print('GECKO_NATIVE_POLICY_RUNTIME: ' + json.dumps(before, sort_keys=True), flush=True)
    home = None
    try:
        with helpers['fixture_home']('fury-gecko-policy-') as name:
            home = Path(name)
            if getattr(args, 'agent', None):
                assert args.policy == 'media', 'Agent integration selects the resource policy matrix'
                agent_media_matrix(binary, args.agent, home, getattr(args, 'desktop', None))
                return
            if args.policy in ('all', 'media'):
                media_matrix(binary, home, args.graphical)
                if args.policy == 'media':
                    return
            if args.policy in ('all', 'credential'):
                with credential_origin() as origin:
                    with browser(binary, home / 'credential-peer', {}, args.graphical, loopback=True) as peer:
                        inspect_credential_targets(peer, origin)
                        with browser(binary, home / 'credential-target',
                                     {'fury:lockDataExport': True, 'fury:lockDevTools': True},
                                     args.graphical, loopback=True) as target:
                            inspect_credential_targets(target, origin)
                        inspect_credential_targets(peer, origin)
                if args.policy == 'credential':
                    return
            with browser(binary, home / 'peer', {}, args.graphical) as peer:
                if args.policy in ('all', 'data-export'):
                    inspect_exports(peer, False)
                    for value in [True, True, 'true', 1, None, {}, []]:
                        with browser(binary, home / 'export-locked', {'fury:lockDataExport': value}, args.graphical) as target:
                            inspect_exports(target, True)
                        inspect_exports(peer, False)
                    with browser(binary, home / 'export-allowed', {'fury:lockDataExport': False}, args.graphical) as target:
                        inspect_exports(target, False)
                    if args.policy == 'all':
                        with browser(binary, home / 'combined-locked',
                                     {'fury:lockDataExport': True, 'fury:lockDevTools': True}, args.graphical) as target:
                            inspect(target, True)
                            if args.graphical:
                                # Observe the main-window shortcut before Library
                                # opens/closes another native window on this PID.
                                native_shortcuts(target, True)
                            inspect_exports(target, True)
                        inspect_exports(peer, False)
                if args.policy == 'data-export':
                    return
                inspect(peer, False)
                if args.graphical:
                    native_shortcuts(peer, False)
                # The second true case reopens the same profile with permissive
                # prefs again; malformed explicit restrictions must fail closed.
                for index, value in enumerate([True, True, 'true', 1, None]):
                    with browser(binary, home / 'locked', {'fury:lockDevTools': value}, args.graphical) as target:
                        inspect(target, True)
                        if index == 0 and args.graphical:
                            native_shortcuts(target, True)
                    inspect(peer, False)
                with browser(binary, home / 'allowed', {'fury:lockDevTools': False}, args.graphical) as target:
                    inspect(target, False)
                for locked in (False, True):
                    with socket.socket() as reservation:
                        reservation.bind(('127.0.0.1', 0))
                        port = reservation.getsockname()[1]
                    with browser(binary, home / ('rdp-locked' if locked else 'rdp-allowed'),
                                 {'fury:lockDevTools': locked}, args.graphical, debug_port=port) as target:
                        remote_listener(port, locked)
                        inspect(target, locked)
                    inspect(peer, False)
    finally:
        if home is not None:
            assert not home.exists(), 'Owned native browser data reclaimed'
        assert identity() == before, 'Executable, native library and packaged modules unchanged during acceptance'
        print('GECKO_NATIVE_POLICY_CLEANUP: PASS (unchanged core; owned profiles reclaimed after browser teardown)', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--graphical', action='store_true')
    parser.add_argument('--agent', type=Path, help='Use the original profile save/launch API for --policy media integration')
    parser.add_argument('--desktop', type=Path, help='Also exercise the existing native environment editor with --agent')
    parser.add_argument('--policy', choices=('all', 'devtools', 'data-export', 'credential', 'media'), default='all')
    parser.add_argument('--qualify-resource-manifest', action='store_true',
                        help='After actual media acceptance, qualify the existing local-source manifest (not an official archive)')
    args = parser.parse_args()
    if args.desktop and not args.agent:
        parser.error('--desktop requires --agent')
    if args.qualify_resource_manifest and args.policy not in ('all', 'media'):
        parser.error('--qualify-resource-manifest requires --policy media or all')
    if args.agent and (args.policy != 'media' or args.qualify_resource_manifest):
        parser.error('--agent requires --policy media and an already-qualified source manifest')
    before = resource_manifest(args.binary.resolve(strict=True)) if args.qualify_resource_manifest else None
    with linux['native_display'](True, manager=args.graphical) if linux else contextlib.nullcontext():
        run(args)
    if before is not None:
        qualify_resource_manifest(args.binary.resolve(strict=True), before)
