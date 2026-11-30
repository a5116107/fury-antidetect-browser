#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Regression for the shared native verifier's scratch lifecycle."""
import ctypes
import gc
import hashlib
import os
from pathlib import Path
import runpy
import json
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
from unittest.mock import Mock, patch

helpers = runpy.run_path(str(Path(__file__).with_name("verify-front-proxy.py")))
fixture_home = helpers["fixture_home"]


class BrowserCloseTests(unittest.TestCase):
    def setUp(self):
        self.close = runpy.run_path(str(Path(__file__).with_name('verify-health.py')))['close_browser']
        self.scope = self.close.__globals__
        self.control = Mock()
        self.load = patch.object(runpy, 'run_path', return_value={'WS': Mock(return_value=self.control)})
        self.loader = self.load.start()
        self.addCleanup(self.load.stop)
        self.ws = 'ws://127.0.0.1:1/devtools/browser/fixture'
        self.closed = urllib.error.URLError(ConnectionRefusedError('owned endpoint exited'))

    def test_an_already_exited_browser_needs_no_second_connection(self):
        with patch.dict(self.scope, {'pages': Mock(side_effect=self.closed)}):
            self.close(self.ws)
        self.loader.assert_not_called()

    def test_browser_switches_match_argv_and_rewritten_linux_titles(self):
        has = self.scope['has_browser_switch']
        for command in (b'chrome\0--headless=new\0--no-sandbox\0',
                        b'chrome --headless=new --no-sandbox\0\0'):
            self.assertTrue(has(command, b'--headless=new'))
            self.assertTrue(has(command, b'--no-sandbox'))
        self.assertFalse(has(b'chrome --headless=newer\0', b'--headless=new'))
        self.assertFalse(has(b'chrome https://example.invalid/--no-sandbox\0', b'--no-sandbox'))

    def test_close_requires_endpoint_exit_and_reclaims_control_socket(self):
        with patch.dict(self.scope, {'pages': Mock(side_effect=[{}, self.closed])}):
            self.close(self.ws)
        self.control.call.assert_called_once_with('Browser.close')
        self.control.close.assert_called_once_with()

    def test_exit_before_the_cdp_response_is_still_verified(self):
        self.control.call.side_effect = RuntimeError('peer closed')
        with patch.dict(self.scope, {'pages': Mock(side_effect=[{}, self.closed])}):
            self.close(self.ws)
        self.control.close.assert_called_once_with()

    def test_a_rejected_close_does_not_pass_with_an_open_endpoint(self):
        self.control.call.side_effect = RuntimeError('Browser.close: fixture rejection')
        with patch.dict(self.scope, {'pages': Mock(return_value={})}), \
                patch.object(time, 'monotonic', side_effect=[0, 9]):
            with self.assertRaisesRegex(AssertionError, 'remained open'):
                self.close(self.ws)
        self.control.close.assert_called_once_with()

    def test_http_errors_and_timeouts_are_not_evidence_of_exit(self):
        for error in (urllib.error.HTTPError('http://127.0.0.1/', 503, 'busy', {}, None),
                      urllib.error.URLError(TimeoutError('busy'))):
            with self.subTest(error=type(error).__name__), \
                    patch.dict(self.scope, {'pages': Mock(side_effect=error)}), \
                    patch.object(time, 'monotonic', side_effect=[0, 9]):
                with self.assertRaisesRegex(AssertionError, 'remained open'):
                    self.close(self.ws)


class FixtureCleanupTests(unittest.TestCase):
    @unittest.skipUnless(os.name != 'nt', 'Native desktop Unix socket semantics')
    def test_native_copy_uses_its_production_socket_without_inherited_override(self):
        with fixture_home('fury-native-ipc-') as name:
            root=Path(name)
            with patch.dict(os.environ, {'TMPDIR':str(root), 'FURY_SOCKET':'/unrelated/agent.sock'}):
                client=helpers['Agent'](Path('/no-executable'),Path('/no-core'),root/'copy',native_endpoint=True)
            tag=hashlib.sha256(str(root/'copy').encode('utf-8')).hexdigest()[:8]
            self.assertEqual(client.pipe,str(root/f'fury-{tag}.sock'))
            self.assertNotIn('FURY_SOCKET',client.env)
        self.assertFalse(root.exists())

    @unittest.skipUnless(sys.platform.startswith('linux'), 'Native Linux process ownership')
    def test_linux_fatal_consumer_cleanup_protects_unrelated_processes(self):
        stop = runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))['stop_fixture_processes']
        with fixture_home('fury-cleanup-linux-') as name:
            root = Path(name)
            env = {**os.environ, 'HOME':str(root/'user'), 'XDG_RUNTIME_DIR':str(root/'runtime')}
            owned = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'], env=env)
            other = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'])
            try:
                self.assertEqual(stop(root), 1)
                self.assertIsNotNone(owned.wait(timeout=3))
                self.assertIsNone(other.poll())
                self.assertEqual(stop(root), 0)
            finally:
                for process in (owned, other):
                    if process.poll() is None: process.terminate()
                    process.wait(timeout=3)
        self.assertFalse(root.exists())

    @unittest.skipUnless(os.name != "nt", "Native Unix socket semantics")
    def test_shared_agent_client_uses_the_isolated_unix_socket_and_reclaims_it(self):
        with fixture_home("fury-cleanup-ipc-") as name:
            root = Path(name)
            client = helpers['Agent'](Path('/no-executable'), Path('/no-core'), root)
            self.assertEqual(client.env['FURY_SOCKET'], str(root/'agent.sock'))
            outcomes = [dict(id=1, ok=dict(ready=True)), dict(id=1, err='fixture rejection', code='core.missing')]
            errors = []
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
                server.bind(client.pipe)
                server.listen(2)
                server.settimeout(3)

                def reply():
                    try:
                        for outcome in outcomes:
                            with server.accept()[0] as connection, connection.makefile('rwb', buffering=0) as stream:
                                request = json.loads(stream.readline())
                                self.assertEqual(request['method'], 'status')
                                stream.write((json.dumps(outcome)+'\n').encode())
                    except BaseException as error:
                        errors.append(error)

                worker = threading.Thread(target=reply)
                worker.start()
                try:
                    self.assertEqual(client.call('status'), dict(ready=True))
                    self.assertEqual(client.call('status', error=True, code='core.missing'), 'fixture rejection')
                finally:
                    worker.join(timeout=4)
                self.assertFalse(worker.is_alive())
                self.assertEqual(errors, [])
        self.assertFalse(root.exists())

    @unittest.skipUnless(os.name == "nt", "Native Windows Known Folder semantics")
    def test_native_preference_guard_ignores_fake_appdata(self):
        before = helpers["desktop_config_digest"]()
        with fixture_home("fury-cleanup-regression-") as name:
            root = Path(name)
            (root / "dev.fury.desktop").mkdir()
            (root / "dev.fury.desktop" / "settings.json").write_text("fixture-only")
            with patch.dict(os.environ, {"APPDATA": str(root)}):
                self.assertEqual(helpers["desktop_config_digest"](), before)
        self.assertFalse(root.exists())

    @unittest.skipUnless(os.name == "nt", "Native Windows WebView lifecycle")
    def test_webview_exit_scope_is_the_exact_owned_temporary_profile(self):
        wait_exit=helpers["wait_windows_webview_exit"]
        with fixture_home("fury-webview-regression-") as name:
            root=Path(name)
            with patch.object(subprocess,"run") as run:
                wait_exit(root/"webview",12345)
                command=run.call_args.args[0]
                self.assertEqual(command[-4:],["-Profile",str(root/"webview"),"-Owner","12345"])
                self.assertIn("$live.CreationDate -eq $candidate.CreationDate",command[3])
                self.assertIn("$_.ParentProcessId -eq $Owner",command[3])
                with self.assertRaises(AssertionError):wait_exit(root/"other-profile",12345)
                self.assertEqual(run.call_count,1,"Invalid scope starts no process cleanup")
        self.assertFalse(root.exists())

    def test_delayed_release_repetition_and_failed_body(self):
        original = tempfile.TemporaryDirectory.cleanup
        for failed_body in (False, True, False):
            attempts = 0

            def delayed(directory):
                nonlocal attempts
                attempts += 1
                if attempts <= 18:
                    raise PermissionError("The fixture consumer still owns a handle")
                return original(directory)

            root = None
            with patch.object(tempfile.TemporaryDirectory, "cleanup", delayed), patch("time.sleep"):
                try:
                    with fixture_home("fury-cleanup-regression-") as name:
                        root = Path(name)
                        (root / "fixture.db").write_bytes(b"fixture")
                        if failed_body:
                            raise RuntimeError("Original fixture failure")
                except RuntimeError as error:
                    self.assertTrue(failed_body)
                    self.assertEqual(str(error), "Original fixture failure")
            self.assertEqual(attempts, 19)
            self.assertIsNotNone(root)
            self.assertFalse(root.exists())

    def test_permanent_cleanup_failure_is_bounded_and_visible(self):
        with self.assertWarnsRegex(ResourceWarning, "Implicitly cleaning up"):
            with patch.object(tempfile.TemporaryDirectory, "cleanup", side_effect=PermissionError("Locked")) as cleanup, patch("time.sleep"):
                with self.assertRaisesRegex(PermissionError, "Locked"):
                    with fixture_home("fury-cleanup-regression-") as name:
                        root = Path(name)
                self.assertEqual(cleanup.call_count, 50)
            gc.collect()
        self.assertFalse(root.exists(), "The unmodified finalizer reclaims this synthetic fixture")

    @unittest.skipUnless(os.name == "nt", "Native Windows handle semantics")
    def test_real_windows_database_handle_release_after_four_seconds(self):
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateFileW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32,
                                     ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p]
        kernel.CreateFileW.restype = ctypes.c_void_p
        kernel.CloseHandle.argtypes = [ctypes.c_void_p]
        release = None
        try:
            with fixture_home("fury-cleanup-regression-") as name:
                root = Path(name)
                handle = kernel.CreateFileW(str(root / "DIPS"), 0xC0000000, 0, None, 2, 0x80, None)
                self.assertNotEqual(handle, ctypes.c_void_p(-1).value)

                def close():
                    time.sleep(4)
                    kernel.CloseHandle(handle)

                release = threading.Thread(target=close)
                release.start()
        finally:
            if release:
                release.join(timeout=6)
                self.assertFalse(release.is_alive())
        self.assertFalse(root.exists())


class NativeCaptureTests(unittest.TestCase):
    @unittest.skipUnless(sys.platform.startswith('linux'),'Native X11 process lifecycle')
    def test_private_display_releases_server_and_restores_shared_session_on_failure(self):
        display=runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))['native_display']
        prior={key:os.environ.get(key) for key in ('DISPLAY','XAUTHORITY','LIBGL_ALWAYS_SOFTWARE')}
        for failed_body in (False,True,False):
            server=None;authority=None
            try:
                with display(True) as server:
                    self.assertIsNone(server.poll())
                    authority=Path(os.environ['XAUTHORITY'])
                    self.assertTrue(authority.is_file())
                    self.assertEqual(authority.stat().st_mode & 0o777,0o600)
                    self.assertTrue(os.environ['DISPLAY'].startswith('127.0.0.1:'))
                    self.assertEqual(os.environ['LIBGL_ALWAYS_SOFTWARE'],'1')
                    if failed_body:raise RuntimeError('Original native display fixture failure')
            except RuntimeError as error:
                self.assertTrue(failed_body)
                self.assertEqual(str(error),'Original native display fixture failure')
            self.assertIsNotNone(server.returncode)
            self.assertFalse(authority.parent.exists())
            self.assertEqual({key:os.environ.get(key) for key in prior},prior)

    def test_flat_frames_are_rejected_and_rendered_content_survives_row_padding(self):
        rendered=runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))['rendered_picture']
        picture=Mock()
        picture.get_n_channels.return_value=3
        picture.get_width.return_value=90
        picture.get_height.return_value=50
        picture.get_rowstride.return_value=272
        self.assertFalse(rendered(None))
        for color in (b'\0\0\0',b'\xff\xff\xff'):
            picture.get_pixels.return_value=(color*90+b'\0\0')*50
            self.assertFalse(rendered(picture),'A flat GPU frame is not UI evidence')
        picture.get_pixels.return_value=b''.join(bytes((x,y,100)) for y in range(50) for x in range(90))
        picture.get_rowstride.return_value=270
        self.assertTrue(rendered(picture))
        picture.get_pixels.return_value=b''.join(b''.join(bytes((x,y,100)) for x in range(90))+b'\0\0' for y in range(50))
        picture.get_rowstride.return_value=272
        self.assertTrue(rendered(picture))


if __name__ == "__main__":
    unittest.main()
