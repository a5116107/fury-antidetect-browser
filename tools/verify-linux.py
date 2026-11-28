#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Native Linux agent/Secret Service and optional GTK desktop acceptance.

The optional desktop check verifies the manager shell, not a Linux Chromium engine.
All data, keyring entries and the DBus session belong to one disposable fixture.
"""
import argparse
import contextlib
import ctypes
import os
from pathlib import Path
import re
import runpy
import signal
import sqlite3
import stat
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / 'verify-front-proxy.py'))


def stop_fixture_processes(home):
    """Reap only this private namespace, including a fatally exited consumer."""
    def identity(pid):
        try:
            path = Path('/proc') / str(pid)
            if path.stat().st_uid != os.getuid(): return None
            values = dict(item.split(b'=', 1) for item in (path/'environ').read_bytes().split(b'\0') if b'=' in item)
            if values.get(b'HOME') != os.fsencode(home/'user') or values.get(b'XDG_RUNTIME_DIR') != os.fsencode(home/'runtime'):
                return None
            fields = (path/'stat').read_text().rsplit(')', 1)[1].split()
            return None if fields[0] == 'Z' else fields[19]
        except (OSError, ValueError, IndexError): return None
    def members():
        result = {}
        for path in Path('/proc').iterdir():
            if path.name.isdigit():
                value = identity(int(path.name))
                if value is not None: result[int(path.name)] = value
        return result
    seen = set()
    for action, seconds in ((signal.SIGTERM, 3), (signal.SIGKILL, 2)):
        targets = members()
        seen.update(targets)
        for pid, start in targets.items():
            if identity(pid) == start:
                with contextlib.suppress(ProcessLookupError): os.kill(pid, action)
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline and members(): time.sleep(.05)
        if not members(): break
    assert not members(), 'Owned Linux fixture processes did not exit'
    return len(seen)


def owned_window(pid, close=False):
    """Find the owned X11 window; optionally send normal WM_DELETE_WINDOW."""
    x = ctypes.CDLL('libX11.so.6')
    pointer = ctypes.c_void_p
    ulong = ctypes.c_ulong
    x.XOpenDisplay.argtypes = [ctypes.c_char_p]; x.XOpenDisplay.restype = pointer
    x.XDefaultRootWindow.argtypes = [pointer]; x.XDefaultRootWindow.restype = ulong
    x.XInternAtom.argtypes = [pointer, ctypes.c_char_p, ctypes.c_int]; x.XInternAtom.restype = ulong
    x.XQueryTree.argtypes = [pointer, ulong, ctypes.POINTER(ulong), ctypes.POINTER(ulong), ctypes.POINTER(ctypes.POINTER(ulong)), ctypes.POINTER(ctypes.c_uint)]
    x.XGetWindowProperty.argtypes = [pointer, ulong, ulong, ctypes.c_long, ctypes.c_long, ctypes.c_int, ulong,
        ctypes.POINTER(ulong), ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ulong), ctypes.POINTER(ulong), ctypes.POINTER(pointer)]
    x.XFree.argtypes = [pointer]; x.XCloseDisplay.argtypes = [pointer]
    x.XGetGeometry.argtypes = [pointer, ulong, ctypes.POINTER(ulong), ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int),
        ctypes.POINTER(ctypes.c_uint), ctypes.POINTER(ctypes.c_uint), ctypes.POINTER(ctypes.c_uint), ctypes.POINTER(ctypes.c_uint)]
    x.XSendEvent.argtypes = [pointer, ulong, ctypes.c_int, ctypes.c_long, pointer]
    x.XFlush.argtypes = [pointer]
    class Data(ctypes.Union):
        _fields_ = [('longs', ctypes.c_long * 5), ('bytes', ctypes.c_char * 20)]
    class Client(ctypes.Structure):
        _fields_ = [('type', ctypes.c_int), ('serial', ulong), ('send_event', ctypes.c_int),
            ('display', pointer), ('window', ulong), ('message_type', ulong), ('format', ctypes.c_int), ('data', Data)]
    class Event(ctypes.Union):
        _fields_ = [('client', Client), ('padding', ctypes.c_long * 24)]
    display = x.XOpenDisplay(None)
    assert display
    try:
        def descendants(window):
            children = ctypes.POINTER(ulong)(); root = ulong(); parent = ulong(); count = ctypes.c_uint()
            try:
                if not x.XQueryTree(display, window, ctypes.byref(root), ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count)):
                    return []
                return list(children[:count.value])
            finally:
                if children: x.XFree(children)
        # WSLg reparents a client into its decoration frame. The outer frame
        # has no application PID; inspect descendants instead of taking the
        # first same-PID GTK leader at the display root.
        queue = descendants(x.XDefaultRootWindow(display)); visited = 0
        while queue and visited < 1500:
            window = queue.pop(0); visited += 1
            queue.extend(descendants(window))
            actual = ulong(); form = ctypes.c_int(); size = ulong(); after = ulong(); value = pointer()
            x.XGetWindowProperty(display, window, x.XInternAtom(display, b'_NET_WM_PID', 0), 0, 1, 0, 6,
                ctypes.byref(actual), ctypes.byref(form), ctypes.byref(size), ctypes.byref(after), ctypes.byref(value))
            try:
                owned = size.value == 1 and form.value == 32 and value and ctypes.cast(value, ctypes.POINTER(ulong))[0] == pid
            finally:
                if value: x.XFree(value)
            if owned:
                rx = ctypes.c_int(); ry = ctypes.c_int(); width = ctypes.c_uint(); height = ctypes.c_uint()
                border = ctypes.c_uint(); depth = ctypes.c_uint(); drawable_root = ulong()
                if not x.XGetGeometry(display, window, ctypes.byref(drawable_root), ctypes.byref(rx), ctypes.byref(ry),
                    ctypes.byref(width), ctypes.byref(height), ctypes.byref(border), ctypes.byref(depth)):
                    continue
                # GTK also owns a tiny, unmapped leader window. It is not the
                # visible application and cannot be used as a screenshot GC.
                if width.value < 400 or height.value < 300 or depth.value == 0: continue
                if not close: return window
                event = Event(); event.client.type = 33; event.client.display = display
                event.client.window = window; event.client.message_type = x.XInternAtom(display, b'WM_PROTOCOLS', 0)
                event.client.format = 32; event.client.data.longs[0] = x.XInternAtom(display, b'WM_DELETE_WINDOW', 0)
                assert x.XSendEvent(display, window, 0, 0, ctypes.byref(event))
                x.XFlush(display)
                return
        raise AssertionError('The native fixture has no owned top-level window')
    finally:
        x.XCloseDisplay(display)


def desktop_smoke(desktop, client, home):
    app = None
    prior = {key: os.environ.get(key) for key in ('DISPLAY', 'GDK_BACKEND', 'WAYLAND_DISPLAY')}
    with (home / 'desktop.log').open('wb') as log:
        try:
            assert os.environ.get('DISPLAY'), 'Use the existing graphical Linux display'
            os.environ['GDK_BACKEND'] = 'x11'; os.environ.pop('WAYLAND_DISPLAY', None)
            env = {**client.env, 'DISPLAY': os.environ['DISPLAY'], 'GDK_BACKEND': 'x11',
                'FURY_AGENT': str(client.executable), 'GTK_A11Y': 'always', 'NO_AT_BRIDGE': '0', 'WEBKIT_DISABLE_DMABUF_RENDERER': '1'}
            env.pop('WAYLAND_DISPLAY', None)
            client.start()
            app = subprocess.Popen([str(desktop)], env=env, stdout=log, stderr=log)
            import gi
            gi.require_version('Atspi', '2.0'); gi.require_version('Gdk', '3.0'); gi.require_version('GdkX11', '3.0')
            from gi.repository import Atspi, Gdk, GdkX11, GLib
            Atspi.init(); Atspi.set_timeout(2000, 2000)
            def nodes():
                desktop_root = Atspi.get_desktop(0)
                queue = [desktop_root.get_child_at_index(i) for i in range(desktop_root.get_child_count())]
                queue = [node for node in queue if node.get_process_id() == app.pid]
                result = []
                while queue and len(result) < 1500:
                    node = queue.pop(0); result.append(node)
                    queue.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(), 1500-len(result))))
                return result
            def button(names):
                deadline = time.monotonic() + 35
                observed = []
                while time.monotonic() < deadline:
                    assert app.poll() is None, 'Native desktop exited before its UI loaded'
                    try:
                        observed = []
                        for node in nodes():
                            name = node.get_name()
                            if name: observed.append(name)
                            if name in names and node.get_role() == Atspi.Role.PUSH_BUTTON and node.get_state_set().contains(Atspi.StateType.SHOWING):
                                return node
                    except GLib.GError as error:
                        # WebKit replaces its initial accessible document while
                        # loading. Re-query only this live fixture, within the
                        # same deadline; never manufacture a control/result.
                        if error.domain != 'atspi_error': raise
                    time.sleep(.15)
                raise AssertionError('Native accessible control not found: '+repr((names, observed[:40])))
            assert button(('Settings', 'Настройки', '设置')).get_action_iface().do_action(0)
            done = button(('Done', 'Готово', '完成'))
            Gdk.init([])
            window = GdkX11.X11Window.foreign_new_for_display(Gdk.Display.get_default(), owned_window(app.pid))
            Gdk.error_trap_push()
            picture = Gdk.pixbuf_get_from_window(window, 0, 0, window.get_width(), window.get_height())
            Gdk.Display.get_default().sync()
            error = Gdk.error_trap_pop()
            assert not error and picture, 'Capture the actual owned application, not a hidden GTK leader'
            picture.savev(str(HERE.parent / 'dist-win/linux-desktop.png'), 'png', [], [])
            assert done.get_action_iface().do_action(0)
            button(('Settings', 'Настройки', '设置'))
            owned_window(app.pid, close=True)
            assert app.wait(timeout=12) == 0
            print('LINUX_DESKTOP_NATIVE: PASS (embedded native GTK/WebKit UI; real accessible Settings/Done controls; screenshot; normal owned WM_DELETE_WINDOW exit; no browser/core download)', flush=True)
        except BaseException:
            log.flush()
            (HERE.parent / 'dist-win/linux-desktop-failure.log').write_bytes((home / 'desktop.log').read_bytes()[-65536:])
            raise
        finally:
            if app and app.poll() is None:
                app.terminate(); app.wait(timeout=8)
            client.stop()
            for key, value in prior.items():
                if value is None: os.environ.pop(key, None)
                else: os.environ[key] = value


def session(agent_path, home, desktop):
    assert Path(os.environ['HOME']) == home / 'user'
    assert Path(os.environ['XDG_DATA_HOME']) == home / 'data'
    assert Path(os.environ['XDG_RUNTIME_DIR']) == home / 'runtime'
    keyring = None
    local = home / 'agent'
    local.mkdir()
    client = helpers['Agent'](agent_path, local / 'missing-core', local)
    with (home / 'keyring.log').open('wb') as log:
        try:
            # --unlock creates only this session's isolated login collection.
            keyring = subprocess.Popen(
                ['gnome-keyring-daemon', '--foreground', '--unlock', '--components=secrets'],
                stdin=subprocess.PIPE, stdout=log, stderr=log)
            keyring.stdin.write(b'fixture-session-passphrase')
            keyring.stdin.close()
            deadline = time.monotonic() + 15
            while True:
                assert keyring.poll() is None, 'The fixture Secret Service exited'
                probe = subprocess.run(
                    ['gdbus', 'call', '--session', '--dest', 'org.freedesktop.DBus',
                     '--object-path', '/org/freedesktop/DBus', '--method',
                     'org.freedesktop.DBus.NameHasOwner', 'org.freedesktop.secrets'],
                    capture_output=True, timeout=3)
                if probe.returncode == 0 and probe.stdout.strip() == b'(true,)':
                    break
                assert time.monotonic() < deadline, 'Fixture Secret Service readiness'
                time.sleep(.1)
            owner = subprocess.run(['gdbus', 'call', '--session', '--dest', 'org.freedesktop.DBus',
                '--object-path', '/org/freedesktop/DBus', '--method',
                'org.freedesktop.DBus.GetConnectionUnixProcessID', 'org.freedesktop.secrets'],
                check=True, capture_output=True, timeout=3)
            assert int(re.search(rb'(\d+),\)', owner.stdout).group(1)) == keyring.pid, 'Own the actual credential service, not an auto-activated duplicate'
            client.start()
            assert stat.S_IMODE(Path(client.pipe).stat().st_mode) == 0o600
            assert Path(client.pipe).stat().st_uid == os.getuid()
            assert client.call('status')['running'] == []
            assert client.call('vault.retry')['available'], 'Use the real isolated Linux credential service'
            client.call('network.front_proxy.set', dict(enabled=True, kind='http',
                host='127.0.0.1', port=1, username='fixture-user', password='fixture-only-password', clear_auth=False))
            saved = client.call('network.front_proxy.get')
            with contextlib.closing(sqlite3.connect(local / 'fury.db')) as db:
                cipher = db.execute("SELECT value FROM agent_settings WHERE key='front_proxy'").fetchone()[0]
                assert 'fury:v1:' in cipher and 'fixture-only-password' not in cipher
                assert db.execute('PRAGMA integrity_check').fetchone()[0] == 'ok'
            client.stop()
            client.start()
            assert client.call('network.front_proxy.get') == saved
            assert client.call('vault.retry')['available']
            assert not client.call('core.versions')['installed'], 'No Windows or stock browser masquerades as a Linux core'
            client.stop()
            print('LINUX_AGENT_KEYRING: PASS (native ELF/Unix socket; real isolated Secret Service; encrypted settings/restart; integrity=ok; no browser claimed)', flush=True)
            if desktop:
                desktop_smoke(desktop, client, home)
            for name in ('verify-proxy-import.py', 'verify-proxy-source.py'):
                subprocess.run([sys.executable, str(HERE / name), '--agent', str(agent_path)],
                               check=True, timeout=210)
            print('LINUX_PROXY_RUNTIME: PASS (existing import/source verifiers; real native IPC, local chained transport, encryption/restart/error recovery; no live supplier)', flush=True)
        finally:
            client.stop()
            if keyring and keyring.poll() is None:
                keyring.terminate()
                try:
                    keyring.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    keyring.kill()
                    keyring.wait(timeout=5)


def run(args):
    assert sys.platform.startswith('linux'), 'Run this entrypoint inside Linux'
    agent = args.agent.resolve()
    with agent.open('rb') as source:
        assert source.read(4) == b'\x7fELF', 'Provide the real native Linux agent'
    if args.session_home:
        session(agent, args.session_home.resolve(), args.desktop.resolve() if args.desktop else None)
        return
    with helpers['fixture_home']('fury-linux-') as directory:
        home = Path(directory)
        env = dict(os.environ)
        for name, value in dict(HOME='user', XDG_DATA_HOME='data', XDG_CONFIG_HOME='config',
                                XDG_CACHE_HOME='cache', XDG_RUNTIME_DIR='runtime', TMPDIR='tmp').items():
            path = home / value
            path.mkdir(mode=0o700)
            env[name] = str(path)
        command = ['dbus-run-session', '--', sys.executable, str(Path(__file__).resolve()),
            '--agent', str(agent), '--session-home', str(home)]
        if args.desktop: command.extend(['--desktop', str(args.desktop.resolve())])
        process = subprocess.Popen(command, env=env, start_new_session=True)
        try:
            assert process.wait(timeout=460) == 0, 'Native Linux acceptance failed'
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait(timeout=5)
            stop_fixture_processes(home)
    assert not home.exists()
    print('LINUX_FIXTURE_CLEANUP: PASS (owned DBus/keyring/agent exited; private data/keyring/scratch removed)', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', required=True, type=Path)
    parser.add_argument('--desktop', type=Path, help='Also exercise a native desktop built with tauri/custom-protocol')
    parser.add_argument('--session-home', type=Path, help=argparse.SUPPRESS)
    run(parser.parse_args())
