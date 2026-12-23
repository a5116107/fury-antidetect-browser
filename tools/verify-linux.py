#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Native Linux agent/Secret Service and optional GTK desktop acceptance.

The desktop option verifies the manager shell; --core additionally exercises the
real Chromium in graphical and headless modes with the existing health verifier.
All data, keyring entries and the DBus session belong to one disposable fixture.
"""
import argparse
import contextlib
import ctypes
import hashlib
import os
from pathlib import Path
import re
import runpy
import secrets
import signal
import socket
import sqlite3
import stat
import struct
import subprocess
import sys
import time
import tomllib

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / 'verify-front-proxy.py'))


@contextlib.contextmanager
def native_display(virtual=False, *, manager=False):
    """An optional authenticated X11 fixture; preserve the user's WSLg display."""
    assert virtual or not manager, 'Never start a fixture window manager on the shared desktop'
    if not virtual:
        yield
        return
    with helpers['fixture_home']('fury-x11-') as name:
        root=Path(name);authority=root/'Xauthority';authority.touch(mode=0o600)
        with socket.socket() as reservation:
            reservation.bind(('127.0.0.1',0));port=reservation.getsockname()[1]
        display='127.0.0.1:'+str(port-6000)
        subprocess.run(['xauth','-f',str(authority),'source','-'],
            input='add '+display+' . '+secrets.token_hex(16)+'\n',text=True,check=True,timeout=5)
        prior={key:os.environ.get(key) for key in ('DISPLAY','XAUTHORITY','LIBGL_ALWAYS_SOFTWARE')}
        with (root/'Xvfb.log').open('wb') as log:
            server=subprocess.Popen(['Xvfb',':'+str(port-6000),'-screen','0','1600x1000x24',
                '-nolisten','unix','-listen','tcp','-auth',str(authority)],stdout=log,stderr=log)
            wm=None
            try:
                deadline=time.monotonic()+8
                while True:
                    assert server.poll() is None,'Owned X11 server exited: '+(root/'Xvfb.log').read_text(errors='replace')[-1000:]
                    try:
                        with socket.create_connection(('127.0.0.1',port),timeout=.2):break
                    except OSError:
                        assert time.monotonic()<deadline,'Owned X11 display starts within its deadline'
                        time.sleep(.05)
                os.environ.update(DISPLAY=display,XAUTHORITY=str(authority),LIBGL_ALWAYS_SOFTWARE='1')
                if manager:
                    wm=subprocess.Popen(['openbox','--sm-disable'],stdout=log,stderr=log,
                        env={**os.environ,'HOME':str(root),'XDG_CONFIG_HOME':str(root/'config')})
                    x=ctypes.CDLL('libX11.so.6');pointer=ctypes.c_void_p;ulong=ctypes.c_ulong
                    x.XOpenDisplay.argtypes=[ctypes.c_char_p];x.XOpenDisplay.restype=pointer
                    x.XDefaultRootWindow.argtypes=[pointer];x.XDefaultRootWindow.restype=ulong
                    x.XInternAtom.argtypes=[pointer,ctypes.c_char_p,ctypes.c_int];x.XInternAtom.restype=ulong
                    x.XGetWindowProperty.argtypes=[pointer,ulong,ulong,ctypes.c_long,ctypes.c_long,
                        ctypes.c_int,ulong,ctypes.POINTER(ulong),ctypes.POINTER(ctypes.c_int),
                        ctypes.POINTER(ulong),ctypes.POINTER(ulong),ctypes.POINTER(pointer)]
                    x.XFree.argtypes=[pointer];x.XCloseDisplay.argtypes=[pointer]
                    connection=x.XOpenDisplay(None)
                    assert connection,'The owned window manager uses its private X11 display'
                    try:
                        deadline=time.monotonic()+8
                        while True:
                            assert wm.poll() is None,'Owned EWMH manager exited before readiness'
                            actual=ulong();form=ctypes.c_int();size=ulong();after=ulong();value=pointer()
                            atom=x.XInternAtom(connection,b'_NET_SUPPORTING_WM_CHECK',1)
                            ready=False
                            if atom:
                                status=x.XGetWindowProperty(connection,x.XDefaultRootWindow(connection),atom,
                                    0,1,0,33,ctypes.byref(actual),ctypes.byref(form),ctypes.byref(size),
                                    ctypes.byref(after),ctypes.byref(value))
                                try:ready=status==0 and actual.value==33 and form.value==32 and size.value==1 and bool(value)
                                finally:
                                    if value:x.XFree(value)
                            if ready:break
                            assert time.monotonic()<deadline,'Owned EWMH manager registers within its deadline'
                            time.sleep(.05)
                    finally:x.XCloseDisplay(connection)
                yield server
            finally:
                try:
                    if wm and wm.poll() is None:
                        wm.terminate()
                        try:wm.wait(timeout=5)
                        except subprocess.TimeoutExpired:wm.kill();wm.wait(timeout=3)
                finally:
                    for key,value in prior.items():
                        if value is None:os.environ.pop(key,None)
                        else:os.environ[key]=value
                    if server.poll() is None:
                        server.terminate()
                        try:server.wait(timeout=5)
                        except subprocess.TimeoutExpired:server.kill();server.wait(timeout=3)
        print('LINUX_X11_CLEANUP: PASS (owned authenticated display exited; shared desktop unchanged)',flush=True)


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


def start_secret_service(log):
    """Start and identify the foreground Secret Service in this private DBus session."""
    keyring = subprocess.Popen(
        ['gnome-keyring-daemon', '--foreground', '--unlock', '--components=secrets'],
        stdin=subprocess.PIPE, stdout=log, stderr=log)
    try:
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
        return keyring
    except BaseException:
        stop_secret_service(keyring)
        raise


def stop_secret_service(keyring):
    """Stop only the exact fixture Secret Service child."""
    if keyring and keyring.poll() is None:
        keyring.terminate()
        try:
            keyring.wait(timeout=5)
        except subprocess.TimeoutExpired:
            keyring.kill()
            keyring.wait(timeout=5)


def owned_window(pid, close=False, key=None, modifiers=(),title=None):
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
    x.XFetchName.argtypes=[pointer,ulong,ctypes.POINTER(pointer)]
    class Attributes(ctypes.Structure):
        _fields_=[('x',ctypes.c_int),('y',ctypes.c_int),('width',ctypes.c_int),('height',ctypes.c_int),('border',ctypes.c_int),('depth',ctypes.c_int),('visual',pointer),('root',ulong),('klass',ctypes.c_int),('bit_gravity',ctypes.c_int),('win_gravity',ctypes.c_int),('backing_store',ctypes.c_int),('backing_planes',ulong),('backing_pixel',ulong),('save_under',ctypes.c_int),('colormap',ulong),('map_installed',ctypes.c_int),('map_state',ctypes.c_int),('all_events',ctypes.c_long),('your_events',ctypes.c_long),('no_events',ctypes.c_long),('override',ctypes.c_int),('screen',pointer)]
    x.XGetWindowAttributes.argtypes=[pointer,ulong,ctypes.POINTER(Attributes)]
    class Data(ctypes.Union):
        _fields_ = [('longs', ctypes.c_long * 5), ('bytes', ctypes.c_char * 20)]
    class Client(ctypes.Structure):
        _fields_ = [('type', ctypes.c_int), ('serial', ulong), ('send_event', ctypes.c_int),
            ('display', pointer), ('window', ulong), ('message_type', ulong), ('format', ctypes.c_int), ('data', Data)]
    class Event(ctypes.Union):
        _fields_ = [('client', Client), ('padding', ctypes.c_long * 24)]
    display = x.XOpenDisplay(None)
    assert display
    # A popup may disappear after its parent's XQueryTree reply but before its
    # own query, which makes Xlib's default BadWindow handler exit Python.
    # Keep this short snapshot consistent; always release even on a failed scan.
    x.XGrabServer.argtypes = [pointer]; x.XUngrabServer.argtypes = [pointer]
    x.XGrabServer(display)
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
                attributes=Attributes()
                if not x.XGetWindowAttributes(display,window,ctypes.byref(attributes)) or attributes.map_state!=2:continue
                if title is not None:
                    name=pointer()
                    try:
                        if not x.XFetchName(display,window,ctypes.byref(name)) or not name or ctypes.string_at(name).decode('utf-8',errors='replace')!=title:continue
                    finally:
                        if name:x.XFree(name)
                rx = ctypes.c_int(); ry = ctypes.c_int(); width = ctypes.c_uint(); height = ctypes.c_uint()
                border = ctypes.c_uint(); depth = ctypes.c_uint(); drawable_root = ulong()
                if not x.XGetGeometry(display, window, ctypes.byref(drawable_root), ctypes.byref(rx), ctypes.byref(ry),
                    ctypes.byref(width), ctypes.byref(height), ctypes.byref(border), ctypes.byref(depth)):
                    continue
                # GTK also owns a tiny, unmapped leader window. It is not the
                # visible application and cannot be used as a screenshot GC.
                if width.value < 400 or height.value < 300 or depth.value == 0: continue
                if key is not None:
                    xtest = ctypes.CDLL('libXtst.so.6')
                    x.XSetInputFocus.argtypes = [pointer, ulong, ctypes.c_int, ulong]
                    x.XKeysymToKeycode.argtypes = [pointer, ulong]
                    x.XKeysymToKeycode.restype = ctypes.c_uint
                    xtest.XTestFakeKeyEvent.argtypes = [pointer, ctypes.c_uint, ctypes.c_int, ulong]
                    code = x.XKeysymToKeycode(display, key)
                    assert code, 'The keyboard symbol maps to a native X11 key'
                    x.XSetInputFocus(display, window, 1, 0)
                    modifier_codes = [x.XKeysymToKeycode(display, symbol) for symbol in modifiers]
                    for modifier in modifier_codes:
                        assert modifier and xtest.XTestFakeKeyEvent(display, modifier, 1, 0)
                    assert xtest.XTestFakeKeyEvent(display, code, 1, 0)
                    assert xtest.XTestFakeKeyEvent(display, code, 0, 0)
                    for modifier in reversed(modifier_codes):
                        assert xtest.XTestFakeKeyEvent(display, modifier, 0, 0)
                    x.XFlush(display)
                    return
                if not close: return window
                event = Event(); event.client.type = 33; event.client.display = display
                event.client.window = window; event.client.message_type = x.XInternAtom(display, b'WM_PROTOCOLS', 0)
                event.client.format = 32; event.client.data.longs[0] = x.XInternAtom(display, b'WM_DELETE_WINDOW', 0)
                assert x.XSendEvent(display, window, 0, 0, ctypes.byref(event))
                x.XFlush(display)
                return
        raise AssertionError('The native fixture has no owned top-level window')
    finally:
        x.XUngrabServer(display)
        x.XFlush(display)
        x.XCloseDisplay(display)


def click_pointer(pid,x_position,y_position):
    """Send pointer events to the fixture X11 display, never the WSLg registry."""
    assert os.environ.get('DISPLAY','').startswith('127.0.0.1:'),'Native pointer acceptance owns a private X11 display'
    x=ctypes.CDLL('libX11.so.6');test=ctypes.CDLL('libXtst.so.6');pointer=ctypes.c_void_p;ulong=ctypes.c_ulong
    x.XOpenDisplay.argtypes=[ctypes.c_char_p];x.XOpenDisplay.restype=pointer
    x.XSetInputFocus.argtypes=[pointer,ulong,ctypes.c_int,ulong]
    x.XSync.argtypes=[pointer,ctypes.c_int];x.XCloseDisplay.argtypes=[pointer]
    test.XTestFakeMotionEvent.argtypes=[pointer,ctypes.c_int,ctypes.c_int,ctypes.c_int,ulong]
    test.XTestFakeButtonEvent.argtypes=[pointer,ctypes.c_uint,ctypes.c_int,ulong]
    display=x.XOpenDisplay(None);assert display
    try:
        x.XSetInputFocus(display,owned_window(pid),1,0)
        assert test.XTestFakeMotionEvent(display,-1,int(x_position),int(y_position),0)
        assert test.XTestFakeButtonEvent(display,1,1,0);x.XSync(display,False);time.sleep(.1)
        assert test.XTestFakeButtonEvent(display,1,0,0);x.XSync(display,False)
    finally:x.XCloseDisplay(display)


def type_input(pid, control, value,window_title=None):
    """Use native X11 keys/paste; never set a DOM/input value."""
    from gi.repository import Atspi
    text=str(value)
    paste=not all(' ' <= character <= '~' for character in text)
    clipboard=None;previous=None;owner=None
    if paste:
        assert os.environ.get('DISPLAY','').startswith('127.0.0.1:'),'Unicode clipboard acceptance uses only the task private X11 display'
        import gi
        gi.require_version('Gtk','3.0')
        from gi.repository import Gtk,Gdk
        Gtk.init([]);clipboard=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
        previous=clipboard.wait_for_text()
    x=ctypes.CDLL('libX11.so.6');xtest=ctypes.CDLL('libXtst.so.6')
    pointer=ctypes.c_void_p;ulong=ctypes.c_ulong
    x.XOpenDisplay.argtypes=[ctypes.c_char_p];x.XOpenDisplay.restype=pointer
    x.XSetInputFocus.argtypes=[pointer,ulong,ctypes.c_int,ulong]
    x.XGetInputFocus.argtypes=[pointer,ctypes.POINTER(ulong),ctypes.POINTER(ctypes.c_int)]
    x.XQueryTree.argtypes=[pointer,ulong,ctypes.POINTER(ulong),ctypes.POINTER(ulong),ctypes.POINTER(ctypes.POINTER(ulong)),ctypes.POINTER(ctypes.c_uint)]
    x.XFree.argtypes=[pointer]
    x.XKeysymToKeycode.argtypes=[pointer,ulong];x.XKeysymToKeycode.restype=ctypes.c_uint
    x.XSync.argtypes=[pointer,ctypes.c_int];x.XCloseDisplay.argtypes=[pointer]
    xtest.XTestFakeKeyEvent.argtypes=[pointer,ctypes.c_uint,ctypes.c_int,ulong]
    display=x.XOpenDisplay(None);assert display
    def window_focused():
        current=ulong();revert=ctypes.c_int()
        x.XGetInputFocus(display,ctypes.byref(current),ctypes.byref(revert))
        # GTK entries may focus a child X window inside the owned chooser.
        # Require exact ancestry; another same-process dialog is insufficient.
        for _ in range(32):
            if current.value==window:return control.get_state_set().contains(Atspi.StateType.FOCUSED)
            if current.value<=1:return False
            root=ulong();parent=ulong();children=ctypes.POINTER(ulong)();count=ctypes.c_uint()
            try:
                if not x.XQueryTree(display,current,ctypes.byref(root),ctypes.byref(parent),ctypes.byref(children),ctypes.byref(count)):return False
                if parent.value==current.value:return False
                current=parent
            finally:
                if children:x.XFree(children)
        return False
    def key(symbol,pressed):
        code=x.XKeysymToKeycode(display,symbol);assert code
        assert xtest.XTestFakeKeyEvent(display,code,pressed,0)
    try:
        if paste:
            # Clipboard requests originate in WebKit's process. Its synchronous
            # AT-SPI read must not block the same thread that serves the clipboard.
            owner=subprocess.Popen([sys.executable,'-u','-c',
                'import sys,gi;gi.require_version("Gtk","3.0");from gi.repository import Gtk,Gdk,GLib;'
                'Gtk.init([]);c=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD);c.set_text(sys.stdin.buffer.read().decode("utf-8"),-1);'
                'print("CLIPBOARD_READY",flush=True);GLib.timeout_add_seconds(30,lambda:(Gtk.main_quit(),False)[1]);Gtk.main()'],
                stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
            owner.stdin.write(text.encode('utf-8'));owner.stdin.close()
            import select
            assert select.select([owner.stdout],[],[],5)[0] and owner.stdout.readline()==b'CLIPBOARD_READY\n','Private native clipboard owner is ready'
        window=owned_window(pid,title=window_title)
        shared=not os.environ.get('DISPLAY','').startswith('127.0.0.1:')
        x.XSetInputFocus(display,window,1,0);x.XSync(display,False)
        assert control.get_component_iface().grab_focus()
        deadline=time.monotonic()+3
        while not control.get_state_set().contains(Atspi.StateType.FOCUSED):
            assert time.monotonic()<deadline,'The actual native input receives focus'
            time.sleep(.02)
        # WSLg can focus the accessible control before activating the X11 window.
        if shared:
            x.XSetInputFocus(display,window,1,0);x.XSync(display,False)
        time.sleep(.25 if shared else .08)
        assert window_focused(), 'The owned window and input must both have keyboard focus'
        key(0xffe3,1);key(ord('a'),1);key(ord('a'),0);key(0xffe3,0)
        x.XSync(display,False);time.sleep(.05)
        if not text:
            key(0xff08,1);key(0xff08,0)
            x.XSync(display,False)
        shifted_keys=dict(zip('~!@#$%^&*()_+{}|:"<>?', '`1234567890-=[]\\;\',./'))
        for character in text if not paste else '':
            if shared:assert window_focused(), 'Keyboard focus left the owned input'
            shifted=character.isupper() or character in shifted_keys
            symbol=ord(shifted_keys.get(character,character.lower()))
            if shifted:key(0xffe1,1)
            key(symbol,1);key(symbol,0)
            if shifted:key(0xffe1,0)
            x.XSync(display,False);time.sleep(.06 if shared else .012)
        if paste:
            key(0xffe3,1);key(ord('v'),1);key(ord('v'),0);key(0xffe3,0);x.XSync(display,False)
            deadline=time.monotonic()+4
            while True:
                if Atspi.Text.get_text(control,0,-1)==text:break
                assert time.monotonic()<deadline,'Native clipboard paste reaches the focused editor unchanged'
                time.sleep(.01)
        time.sleep(.1)
    finally:
        x.XCloseDisplay(display)
        if clipboard is not None:
            if owner is not None:
                if owner.poll() is None:owner.terminate()
                owner.wait(timeout=5);owner.stdout.close()
                if not owner.stdin.closed:owner.stdin.close()
            if previous is None:clipboard.clear()
            else:clipboard.set_text(previous,-1)


def rendered_picture(picture):
    """Reject empty/flat captures before they can become visual evidence."""
    if picture is None:return False
    pixels=picture.get_pixels();channels=picture.get_n_channels();stride=picture.get_rowstride()
    colors={tuple(pixels[y*stride+x*channels:y*stride+x*channels+3])
        for y in range(0,picture.get_height(),7) for x in range(0,picture.get_width(),7)}
    return len(colors)>16


def capture_window(pid,width,height,path):
    import gi
    gi.require_version('Gdk','3.0');gi.require_version('GdkX11','3.0')
    from gi.repository import Gdk,GdkX11,GLib
    display=Gdk.Display.get_default()
    window=GdkX11.X11Window.foreign_new_for_display(display,owned_window(pid))
    window.raise_();window.resize(width,height);display.sync()
    time.sleep(.25)
    deadline=time.monotonic()+8
    while time.monotonic()<deadline:
        while GLib.MainContext.default().pending():GLib.MainContext.default().iteration(False)
        if tuple(window.get_geometry()[2:])==(width,height):
            Gdk.error_trap_push()
            picture=Gdk.pixbuf_get_from_window(window,0,0,width,height)
            display.sync();error=Gdk.error_trap_pop()
            if not error and rendered_picture(picture):
                picture.savev(str(path),'png',[],[])
                return picture
        time.sleep(.15)
    raise AssertionError('Owned native window must render nonblank pixels at '+str((width,height)))


def desktop_smoke(desktop, client, home, expected_version=None, update_channel=None, service_recovery=False):
    app = None
    prior = {key: os.environ.get(key) for key in ('DISPLAY', 'GDK_BACKEND', 'WAYLAND_DISPLAY')}
    with (home / 'desktop.log').open('wb') as log:
        try:
            assert os.environ.get('DISPLAY'), 'Use the existing graphical Linux display'
            os.environ['GDK_BACKEND'] = 'x11'; os.environ.pop('WAYLAND_DISPLAY', None)
            env = {**client.env, 'DISPLAY': os.environ['DISPLAY'], 'GDK_BACKEND': 'x11',
                'GTK_A11Y': 'always', 'NO_AT_BRIDGE': '0', 'WEBKIT_DISABLE_DMABUF_RENDERER': '1'}
            env.pop('FURY_AGENT', None)
            env.pop('WAYLAND_DISPLAY', None)
            app = subprocess.Popen([str(desktop)], env=env, stdout=log, stderr=log)
            import gi
            gi.require_version('Atspi', '2.0'); gi.require_version('Gdk', '3.0')
            from gi.repository import Atspi, Gdk, GLib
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
            def button(names, roles=(Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON), contains=False):
                deadline = time.monotonic() + 35
                observed = []
                while time.monotonic() < deadline:
                    assert app.poll() is None, 'Native desktop exited before its UI loaded'
                    try:
                        observed = []
                        for node in nodes():
                            name = node.get_name()
                            if not name and node.get_text_iface(): name = Atspi.Text.get_text(node,0,-1)
                            if name:
                                observed.append((name, node.get_role_name(),
                                    [state.value_name for state in node.get_state_set().get_states()]))
                            # WebKit exposes the current value after an input's
                            # accessible label, e.g. "Front proxy port 1".
                            named = name in names or contains and any(label in name for label in names) or (node.get_role() in (Atspi.Role.ENTRY, Atspi.Role.SPIN_BUTTON)
                                and any(name.startswith(label+' ') for label in names))
                            if named and (roles is None or node.get_role() in roles):
                                if not node.get_state_set().contains(Atspi.StateType.SHOWING):
                                    node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                                if node.get_state_set().contains(Atspi.StateType.SHOWING):
                                    return node
                    except GLib.GError as error:
                        # WebKit replaces its initial accessible document while
                        # loading. Re-query only this live fixture, within the
                        # same deadline; never manufacture a control/result.
                        if error.domain != 'atspi_error': raise
                    time.sleep(.15)
                raise AssertionError('Native accessible control not found: '+repr((names, observed[:15], observed[-40:])))
            settings = button(('Settings', 'Настройки', '设置'))
            version = client.call('status')['version']
            if expected_version:
                assert version == expected_version, f'The actual desktop agent is {version}, expected {expected_version}'
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
                connection.connect(client.pipe)
                agent_pid, uid, _ = struct.unpack('3i', connection.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
                assert uid == os.getuid()
                assert (Path('/proc') / str(agent_pid) / 'exe').resolve(strict=True) == client.executable.resolve(), 'The installed desktop auto-starts its adjacent native agent without a path override'
            assert settings.get_component_iface().grab_focus()
            assert settings.get_action_iface().do_action(0)
            button(('Done', 'Готово', '完成'))
            Gdk.init([])
            samples = {}
            for theme, names in [('dark', ('Dark', 'Тёмная', '深色')), ('light', ('Light', 'Светлая', '浅色'))]:
                choice = button(names)
                assert choice.get_action_iface().do_action(0)
                deadline = time.monotonic() + 5
                while not button(names).get_state_set().contains(Atspi.StateType.PRESSED):
                    assert time.monotonic() < deadline, 'The actual native theme choice is pressed'
                    time.sleep(.1)
                for width, height in [(900, 560), (1280, 800)]:
                    picture=capture_window(app.pid,width,height,HERE.parent/f'dist-win/linux-desktop-{theme}-{width}.png')
                    samples[theme] = tuple(picture.get_pixels()[:3])
                    assert button(('Done', 'Готово', '完成')).get_state_set().contains(Atspi.StateType.SHOWING)
            assert samples['dark'] != samples['light'], 'Theme screenshots must show different rendered pixels'
            original_front = client.call('network.front_proxy.get')
            if service_recovery:
                assert client.home.resolve().is_relative_to(home.resolve()), 'Recovery affects only this private fixture'
                os.kill(agent_pid,signal.SIGKILL)
            network = button(('Network', '网络连接'), (Atspi.Role.PAGE_TAB,))
            assert network.get_action_iface().do_action(0)
            if service_recovery:
                with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as connection:
                    def recovered():
                        try:return client.call('network.front_proxy.get')==original_front
                        except (OSError,AssertionError):return False
                    deadline=time.monotonic()+20
                    while not recovered():
                        assert time.monotonic()<deadline,'Native settings action automatically recovers the missing Agent';time.sleep(.1)
                    connection.connect(client.pipe)
                    recovered_pid,uid,_=struct.unpack('3i',connection.getsockopt(socket.SOL_SOCKET,socket.SO_PEERCRED,12))
                    assert uid==os.getuid() and recovered_pid!=agent_pid
                    assert (Path('/proc')/str(recovered_pid)/'exe').resolve()==client.executable.resolve()
                    agent_pid=recovered_pid
                print('LINUX_AGENT_NATIVE_RECOVERY: PASS (real owned SIGKILL; ordinary settings flow restores adjacent Agent; same encrypted data; no environment replay)',flush=True)
            port = button(('Front proxy port', '前置代理端口'), (Atspi.Role.SPIN_BUTTON, Atspi.Role.ENTRY))
            def type_port(value):
                type_input(app.pid,port,value)
            type_port(0)
            save = button(('Save front proxy', '保存前置代理'))
            deadline = time.monotonic() + 5
            while save.get_state_set().contains(Atspi.StateType.ENABLED):
                assert time.monotonic() < deadline, 'An invalid port disables native Save before any write'
                time.sleep(.1)
            assert client.call('network.front_proxy.get') == original_front, 'Invalid native edits leave the saved route intact'
            type_port(original_front['port'])
            deadline = time.monotonic() + 5
            while not save.get_state_set().contains(Atspi.StateType.ENABLED):
                assert time.monotonic() < deadline, 'Correcting the port restores native Save without reopening'
                time.sleep(.1)
            general = button(('General', '常规'), (Atspi.Role.PAGE_TAB,))
            assert general.get_action_iface().do_action(0)
            print('LINUX_NATIVE_VALIDATION: PASS (actual editable proxy port, invalid save disabled, saved route preserved, correction recovers)', flush=True)
            if update_channel == 'unconfigured':
                for theme, names in [('dark', ('Dark', 'Тёмная', '深色')), ('light', ('Light', 'Светлая', '浅色'))]:
                    assert button(('General', '常规'),(Atspi.Role.PAGE_TAB,)).get_action_iface().do_action(0)
                    assert button(names).get_action_iface().do_action(0)
                    assert button(('About', '关于'),(Atspi.Role.PAGE_TAB,)).get_action_iface().do_action(0)
                    button(('Locally maintained build.', 'Локальная сборка.', '当前为本地维护版本'),None,True)
                    assert not button(('Check for updates', '检查更新')).get_state_set().contains(Atspi.StateType.ENABLED)
                    automatic=button(('Check for updates when Fury starts and every 6 hours', 'Fury 启动时及之后每 6 小时检查更新'),(Atspi.Role.CHECK_BOX,))
                    assert not automatic.get_state_set().contains(Atspi.StateType.ENABLED)
                    assert not automatic.get_state_set().contains(Atspi.StateType.CHECKED)
                    for width,height in [(900,560),(1280,800)]:
                        capture_window(app.pid,width,height,HERE.parent/f'dist-win/update-channel-linux-{theme}-{width}.png')
                assert button(('General','常规'),(Atspi.Role.PAGE_TAB,)).get_action_iface().do_action(0)
                print('LINUX_UPDATE_CHANNEL_NATIVE: PASS (actual GTK About state; unbound update/check controls disabled; real dark/light two-size captures; no false latest claim)',flush=True)
            assert button(('Light', 'Светлая', '浅色')).get_component_iface().grab_focus()
            for _ in range(24):
                owned_window(app.pid, key=Gdk.KEY_Tab)
                time.sleep(.05)
                focused = [node for node in nodes()
                    if node.get_role() in (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON,
                        Atspi.Role.COMBO_BOX, Atspi.Role.PAGE_TAB, Atspi.Role.ENTRY)
                    and node.get_state_set().contains(Atspi.StateType.FOCUSED)]
                assert focused, 'Native keyboard navigation has a real focused control'
                for node in focused:
                    ancestors = 0
                    while node and node.get_role() != Atspi.Role.DIALOG and ancestors < 30:
                        node = node.get_parent(); ancestors += 1
                    assert node and node.get_role() == Atspi.Role.DIALOG, 'Tab stays inside the actual Settings dialog'
            owned_window(app.pid, key=Gdk.KEY_Escape)
            deadline = time.monotonic() + 5
            while not button(('Settings', 'Настройки', '设置')).get_state_set().contains(Atspi.StateType.FOCUSED):
                assert time.monotonic() < deadline, 'Escape closes the real dialog and restores keyboard focus'
                time.sleep(.1)
            owned_window(app.pid, close=True)
            assert app.wait(timeout=12) == 0
            deadline = time.monotonic() + 5
            while True:
                try: (Path('/proc') / str(agent_pid) / 'exe').resolve(strict=True)
                except OSError: break
                assert time.monotonic() < deadline, 'Normal desktop exit releases the auto-started idle agent'
                time.sleep(.1)
            print('LINUX_DESKTOP_NATIVE: PASS (embedded GTK/WebKit UI; adjacent agent auto-start; actual theme controls; dark/light 900x560 and 1280x800 captures; native Tab/Escape/focus; normal owned window/idle-agent exit)', flush=True)
            return version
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


def session(agent_path, home, desktop, core=None, install_archive=None, previous_desktop=None, previous_version=None, update_channel=None, service_recovery=False):
    assert Path(os.environ['HOME']) == home / 'user'
    assert Path(os.environ['XDG_DATA_HOME']) == home / 'data'
    assert Path(os.environ['XDG_RUNTIME_DIR']) == home / 'runtime'
    keyring = None
    local = home / 'agent'
    local.mkdir()
    client = helpers['Agent'](agent_path, local / 'missing-core', local)
    current_client = client
    if previous_desktop:
        client = helpers['Agent'](previous_desktop.with_name('fury-agent'), local / 'missing-core', local)
    with (home / 'keyring.log').open('wb') as log:
        try:
            # --unlock creates only this session's isolated login collection.
            keyring = start_secret_service(log)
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
            helpers['verify_startup'](agent_path,local/'missing-core')
            if desktop:
                if previous_desktop:
                    current_version = tomllib.loads((HERE.parent/'Cargo.toml').read_text())['workspace']['package']['version']
                    # A local security rebuild can retain its application
                    # version while replacing the native SQLite engine.
                    # Require genuinely distinct artifacts, not merely names.
                    def build_identity(binary):
                        with binary.open('rb') as source:
                            desktop_hash = hashlib.file_digest(source, 'sha256').hexdigest()
                        with binary.with_name('fury-agent').open('rb') as source:
                            agent_hash = hashlib.file_digest(source, 'sha256').hexdigest()
                        return desktop_hash, agent_hash
                    assert build_identity(previous_desktop) != build_identity(desktop), 'Upgrade acceptance requires distinct actual desktop/agent builds'
                    marker = local/'retained-user-data'
                    marker.write_bytes(b'USER_DATA_BEFORE_DESKTOP_UPGRADE')
                    versions = []
                    for binary, candidate, expected in [(previous_desktop, client, previous_version),
                            (desktop, current_client, current_version), (previous_desktop, client, previous_version),
                            (desktop, current_client, current_version)]:
                        versions.append(desktop_smoke(binary, candidate, home, expected, update_channel if binary==desktop else None, service_recovery and binary==desktop))
                        candidate.start()
                        try:
                            assert candidate.call('network.front_proxy.get') == saved, 'Upgrade and rollback preserve encrypted proxy settings'
                            assert candidate.call('vault.retry')['available'], 'The same real keyring remains usable across both versions'
                            assert marker.read_bytes() == b'USER_DATA_BEFORE_DESKTOP_UPGRADE'
                            with contextlib.closing(sqlite3.connect(local/'fury.db')) as db:
                                assert db.execute('PRAGMA integrity_check').fetchone()[0] == 'ok'
                                assert db.execute("SELECT value FROM agent_settings WHERE key='front_proxy'").fetchone()[0] == cipher
                        finally:
                            candidate.stop()
                    assert versions == [previous_version, current_version, previous_version, current_version]
                    client = current_client
                    print('LINUX_DESKTOP_UPGRADE_ROLLBACK: PASS ('+' -> '.join(versions)+'; actual native UI, same encrypted database/keyring/user marker, normal agent cleanup)', flush=True)
                else:
                    for _ in range(2): desktop_smoke(desktop, client, home, update_channel=update_channel, service_recovery=service_recovery)
                    print('LINUX_DESKTOP_REOPEN: PASS (same isolated settings/window state and adjacent packaged agent used twice)', flush=True)
            if core:
                health = runpy.run_path(str(HERE / 'verify-health.py'))
                for headless in (() if install_archive else (False, True)):
                    subprocess.run([sys.executable,
                        str(HERE.parent / 'core/verify/verify-0001.py'), str(core)],
                        env={**os.environ, 'FURY_VERIFY_HEADLESS': '1' if headless else '0'},
                        check=True, timeout=90)
                    health['run'](argparse.Namespace(agent=agent_path, core=core, desktop=None,
                                                    build_ui=False, gecko_root=None, headless=headless))
                    print(f'LINUX_BROWSER_{"HEADLESS" if headless else "GRAPHICAL"}: PASS (native Chromium, enabled sandbox, real two-hop browser health, identity, cancellation and encrypted restart)', flush=True)
                tasks = runpy.run_path(str(HERE / 'verify-tasks.py'))
                tasks['run'](argparse.Namespace(agent=agent_path, core=core,
                    desktop=None, ui_only=False, install_archive=install_archive))
                print('LINUX_BROWSER_TASKS: PASS (real scheduler, batch, occupied-environment guard, cancellation, restart and failed-only retry)', flush=True)
            for name in ('verify-proxy-import.py', 'verify-proxy-source.py'):
                subprocess.run([sys.executable, str(HERE / name), '--agent', str(agent_path)],
                               check=True, timeout=210)
            print('LINUX_PROXY_RUNTIME: PASS (existing import/source verifiers; real native IPC, local chained transport, encryption/restart/error recovery; no live supplier)', flush=True)
        finally:
            client.stop()
            stop_secret_service(keyring)


def run(args):
    assert sys.platform.startswith('linux'), 'Run this entrypoint inside Linux'
    install_archive = getattr(args, 'install_archive', None)
    desktop_package = getattr(args, 'desktop_package', None)
    previous_package = getattr(args, 'previous_desktop_package', None)
    assert not install_archive or args.core, '--install-archive requires the matching --core executable'
    agent = args.agent.resolve()
    with agent.open('rb') as source:
        assert source.read(4) == b'\x7fELF', 'Provide the real native Linux agent'
    if args.session_home:
        session(agent, args.session_home.resolve(), args.desktop.resolve() if args.desktop else None,
            args.core.resolve() if args.core else None, install_archive.resolve() if install_archive else None,
            args.previous_desktop.resolve() if args.previous_desktop else None, args.previous_version, args.update_channel, args.service_recovery)
        return
    with helpers['fixture_home']('fury-linux-') as directory:
        home = Path(directory)
        desktop = args.desktop.resolve() if args.desktop else None
        previous_desktop = None
        previous_version = None
        if desktop_package:
            assert not desktop, 'Choose the packaged desktop or an explicit desktop, not both'
            installed = home / 'installation'
            subprocess.run(['dpkg-deb', '-x', str(desktop_package.resolve()), str(installed)], check=True, timeout=30)
            agent = installed / 'usr/lib/fury/fury-agent'
            desktop = installed / 'usr/lib/fury/fury-desktop'
            assert agent.is_file() and desktop.is_file(), 'The actual Debian package includes both native applications'
            assert (installed/'usr/share/applications/dev.fury.desktop.desktop').is_file()
        if previous_package:
            assert desktop, '--previous-desktop-package requires the current desktop'
            previous = home/'previous-installation'
            subprocess.run(['dpkg-deb', '-x', str(previous_package.resolve()), str(previous)], check=True, timeout=30)
            previous_desktop = previous/'usr/lib/fury/fury-desktop'
            assert previous_desktop.is_file() and previous_desktop.with_name('fury-agent').is_file()
            previous_version = subprocess.check_output(['dpkg-deb', '-f', str(previous_package.resolve()), 'Version'], text=True, timeout=10).strip()
        env = dict(os.environ)
        for name, value in dict(HOME='user', XDG_DATA_HOME='data', XDG_CONFIG_HOME='config',
                                XDG_CACHE_HOME='cache', XDG_RUNTIME_DIR='runtime', TMPDIR='tmp').items():
            path = home / value
            path.mkdir(mode=0o700)
            env[name] = str(path)
        command = ['dbus-run-session', '--', sys.executable, str(Path(__file__).resolve()),
            '--agent', str(agent), '--session-home', str(home)]
        if desktop: command.extend(['--desktop', str(desktop)])
        if previous_desktop: command.extend(['--previous-desktop', str(previous_desktop), '--previous-version', previous_version])
        if args.core: command.extend(['--core', str(args.core.resolve())])
        if install_archive: command.extend(['--install-archive', str(install_archive.resolve())])
        if args.update_channel: command.extend(['--update-channel', args.update_channel])
        if args.service_recovery: command.append('--service-recovery')
        process = subprocess.Popen(command, env=env, start_new_session=True)
        try:
            assert process.wait(timeout=700 if args.core else 460) == 0, 'Native Linux acceptance failed'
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
    parser.add_argument('--virtual-display',action='store_true',help='Use a private authenticated Xvfb, preserving the shared desktop')
    parser.add_argument('--agent', required=True, type=Path)
    parser.add_argument('--desktop', type=Path, help='Also exercise a native desktop built with tauri/custom-protocol')
    parser.add_argument('--update-channel', choices=['unconfigured'], help='Also verify the current build has no implicit publisher in native About controls')
    parser.add_argument('--service-recovery', action='store_true', help='Crash only the owned idle Agent and verify native settings recover it automatically')
    parser.add_argument('--desktop-package', type=Path, help='Extract and run the actual Debian desktop/adjacent agent in the owned fixture')
    parser.add_argument('--previous-desktop-package', type=Path, help='Also verify the actual previous desktop version, upgrade, rollback and re-upgrade with the same private data')
    parser.add_argument('--previous-desktop', type=Path, help=argparse.SUPPRESS)
    parser.add_argument('--previous-version', help=argparse.SUPPRESS)
    parser.add_argument('--core', type=Path, help='Also exercise the real Linux Chromium in graphical and headless modes')
    parser.add_argument('--install-archive', type=Path, help='Verify core installation/replacement/rejection/rollback and tasks instead of repeating display-mode health checks')
    parser.add_argument('--session-home', type=Path, help=argparse.SUPPRESS)
    args=parser.parse_args()
    with native_display(args.virtual_display):run(args)
