#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Regression for the shared native verifier's scratch lifecycle."""
import ctypes
import gc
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
from unittest.mock import patch

helpers = runpy.run_path(str(Path(__file__).with_name("verify-front-proxy.py")))
fixture_home = helpers["fixture_home"]


class FixtureCleanupTests(unittest.TestCase):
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


if __name__ == "__main__":
    unittest.main()
