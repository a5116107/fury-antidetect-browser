#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Regression for the shared native verifier's scratch lifecycle."""
import argparse
import ast
import contextlib
import ctypes
import gc
import hashlib
import os
from pathlib import Path
import runpy
import json
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request
from types import SimpleNamespace
from unittest.mock import Mock, patch

helpers = runpy.run_path(str(Path(__file__).with_name("verify-front-proxy.py")))
fixture_home = helpers["fixture_home"]


class AgentStopTests(unittest.TestCase):
    def setUp(self):
        self.agent = helpers['Agent'](Path(sys.executable), Path(sys.executable), Path(tempfile.gettempdir()) / 'fury-stop-fixture')
        self.agent.process = Mock()
        self.agent.log = Mock()
        self.log = self.agent.log
        self.agent.process.poll.return_value = 0
        self.agent.connect = Mock(side_effect=OSError('endpoint closed'))

    def test_exited_original_still_stops_its_replacement_on_the_private_endpoint(self):
        self.agent.call = Mock(return_value={'stopping': True})
        self.agent.connect = Mock(side_effect=[contextlib.nullcontext(), OSError('endpoint closed')])
        with patch.object(time, 'sleep'):
            self.agent.stop()
        self.agent.call.assert_called_once_with('agent.shutdown')
        self.assertEqual(self.agent.connect.call_count, 2)
        self.agent.process.wait.assert_not_called()
        self.agent.process.terminate.assert_not_called()
        self.log.close.assert_called_once()
        self.assertIsNone(self.agent.log)

    def test_an_absent_endpoint_does_not_restart_the_exited_agent(self):
        self.agent.call = Mock(side_effect=FileNotFoundError('closed'))
        with patch.object(self.agent, 'start') as start:
            self.agent.stop()
        start.assert_not_called()
        self.log.close.assert_called_once()

    def test_tracked_process_timeout_keeps_the_existing_termination_fallback(self):
        self.agent.process.poll.return_value = None
        self.agent.process.wait.side_effect = [subprocess.TimeoutExpired('fixture', 5), 0]
        self.agent.call = Mock(return_value={'stopping': True})
        self.agent.stop()
        self.agent.process.terminate.assert_called_once()
        self.assertEqual(self.agent.process.wait.call_count, 2)
        self.log.close.assert_called_once()

    def test_a_replacement_that_does_not_exit_is_reported_before_reclaiming_files(self):
        self.agent.call = Mock(return_value={'running': []})
        self.agent.connect = Mock(side_effect=lambda: contextlib.nullcontext())
        with patch.object(time, 'monotonic', side_effect=[10, 16]), self.assertRaisesRegex(AssertionError, 'Owned Agent endpoint'):
            self.agent.stop()
        self.agent.process.terminate.assert_not_called()
        self.log.close.assert_called_once()


class NativePolicyExportAssertionsTests(unittest.TestCase):
    def setUp(self):
        self.inspect = runpy.run_path(str(Path(__file__).resolve().parent.parent /
                                         'core/verify/verify-gecko-policy.py'))['inspect_exports']
        self.modules = dict.fromkeys(('login_retained', 'automatic_backup', 'bookmark_retained', 'native',
                                      'password_sidebar', 'profile_archive_status', 'profile_archive_manual',
                                      'profile_archive_idle', 'profile_archive_no_output'), True)
        for name in ('password_csv', 'password_csv_explicit', 'bookmark_html', 'bookmark_json'):
            self.modules.update(dict.fromkeys((name + suffix for suffix in
                                               ('_new', '_existing', '_new_tmp', '_existing_tmp')), True))

    def check(self, locked, *, modules=None, parent=None, count=None, library=None, page='undefined'):
        if parent is None:
            names = ('Subscribe', 'ExportPasswords', 'PrimaryPasswordRequest',
                     'CreateLogin', 'UpdateLogin', 'DeleteLogin') if locked else ('Subscribe',)
            parent = dict.fromkeys(names, True)
        if library is None:
            names = ['OrganizerCommand_export', 'OrganizerCommand_backup']
            if locked:
                names += [name + '_replay' for name in names]
            library = dict.fromkeys(names, True)
        if modules is None:
            modules = {key: value for key, value in self.modules.items()
                       if locked or key not in ('profile_archive_manual', 'profile_archive_idle', 'profile_archive_no_output')}
        evaluator = Mock(side_effect=[modules, True, parent,
                                      (0 if locked else 1) if count is None else count, library, page])
        with patch.dict(self.inspect.__globals__, evaluate=evaluator), patch('builtins.print'):
            self.inspect(Mock(), locked)
        self.assertEqual(evaluator.call_count, 6)

    def test_complete_allow_and_deny_observations(self):
        for locked in (False, True):
            with self.subTest(locked=locked):
                self.check(locked)

    def test_every_native_export_and_preservation_assertion_is_required(self):
        for key in self.modules:
            for value in (False, 1, 'true', None):
                with self.subTest(key=key, value=value), self.assertRaisesRegex(AssertionError, 'Native data export boundary'):
                    self.check(True, modules={**self.modules, key: value})
            with self.subTest(missing=key), self.assertRaisesRegex(AssertionError, 'Native data export boundary'):
                self.check(True, modules={name: value for name, value in self.modules.items() if name != key})

    def test_password_record_and_replay_denial_fail_closed(self):
        cases = [dict(parent={'Subscribe': True}), dict(count=1),
                 dict(library={'OrganizerCommand_export': True, 'OrganizerCommand_backup': True}),
                 dict(page='function')]
        for observation in cases:
            with self.subTest(observation=observation), self.assertRaises(AssertionError):
                self.check(True, **observation)

    def test_allowed_password_page_must_observe_a_real_record(self):
        with self.assertRaisesRegex(AssertionError, 'Restricted password page'):
            self.check(False, count=2)

    def test_policy_selection_covers_malformed_reopen_combined_and_native_controls(self):
        run = self.inspect.__globals__['run']
        with fixture_home('fury-policy-selector-') as name:
            binary = Path(name) / ('camoufox.exe' if os.name == 'nt' else 'camoufox')
            binary.write_bytes(b'owned executable identity fixture')
            binary.with_name('xul.dll' if os.name == 'nt' else 'libxul.so').write_bytes(b'owned library identity fixture')
            for policy in ('all', 'devtools', 'data-export', 'credential', 'media'):
                launches = []
                loopbacks = []

                @contextlib.contextmanager
                def browser(_binary, home, config, graphical, debug_port=None, loopback=False):
                    launches.append((home.name, config))
                    loopbacks.append((home.name, loopback))
                    yield Mock()

                exports, devtools, keys, remote = Mock(), Mock(), Mock(), Mock()
                credentials, media = Mock(), Mock()
                with self.subTest(policy=policy), patch.dict(run.__globals__, browser=browser,
                        inspect_exports=exports, inspect=devtools, native_shortcuts=keys,
                        remote_listener=remote, inspect_credential_targets=credentials, media_matrix=media,
                        credential_origin=lambda: contextlib.nullcontext('http://127.0.0.1:12345')), patch('builtins.print'):
                    run(SimpleNamespace(binary=binary, graphical=True, policy=policy))
                self.assertEqual(media.call_count, 1 if policy in ('all', 'media') else 0)
                self.assertEqual(credentials.call_count, 3 if policy in ('all', 'credential') else 0)
                self.assertTrue(all(row.args[1] == 'http://127.0.0.1:12345' for row in credentials.call_args_list))
                self.assertTrue(all(enabled == name.startswith('credential-') for name, enabled in loopbacks))
                credential_launches = [(name, config) for name, config in launches if name.startswith('credential-')]
                self.assertEqual(credential_launches, [
                    ('credential-peer', {}),
                    ('credential-target', {'fury:lockDataExport': True, 'fury:lockDevTools': True}),
                ] if policy in ('all', 'credential') else [])
                if policy in ('credential', 'media'):
                    for check in (exports, devtools, keys, remote):
                        check.assert_not_called()
                    continue
                self.assertEqual(exports.call_count, {'all': 18, 'data-export': 16, 'devtools': 0}[policy])
                self.assertEqual(devtools.call_count, {'all': 17, 'data-export': 0, 'devtools': 16}[policy])
                self.assertEqual(remote.call_count, 0 if policy == 'data-export' else 2)
                self.assertEqual(keys.call_count, {'all': 3, 'data-export': 0, 'devtools': 2}[policy])
                locked = [config['fury:lockDataExport'] for name, config in launches if name == 'export-locked']
                self.assertEqual(locked, [] if policy == 'devtools' else [True, True, 'true', 1, None, {}, []])
                combined = [config for name, config in launches if name == 'combined-locked']
                self.assertEqual(combined, [{'fury:lockDataExport': True, 'fury:lockDevTools': True}] if policy == 'all' else [])


class NativePolicyMediaTests(unittest.TestCase):
    def setUp(self):
        self.module = runpy.run_path(str(Path(__file__).resolve().parent.parent /
                                        'core/verify/verify-gecko-policy.py'))

    def source_fixture(self, home):
        root = Path(home)
        (root / 'browser').mkdir()
        binary = root / ('camoufox.exe' if os.name == 'nt' else 'camoufox')
        files = [binary.name, 'xul.dll' if os.name == 'nt' else 'libxul.so', 'application.ini',
                 'platform.ini', 'properties.json', 'camoufox.cfg', 'omni.ja', 'browser/omni.ja']
        hashes = {}
        for name in files:
            body = ('owned-' + name).encode()
            (root / name).write_bytes(body)
            hashes[name] = hashlib.sha256(body).hexdigest()
        manifest = dict(schema='fury.local-source-qualification.v1', version='camoufox-159.0-beta.43',
                        executable=binary.name, files_sha256=hashes)
        (root / 'manifest.json').write_text(json.dumps(manifest), encoding='utf-8')
        return binary, manifest

    def test_resource_qualification_binds_existing_eight_files_and_reclaims_failed_atomic_write(self):
        inspect, qualify = self.module['resource_manifest'], self.module['qualify_resource_manifest']
        with fixture_home('fury-media-manifest-') as home:
            binary, manifest = self.source_fixture(home)
            path = binary.parent / 'manifest.json'
            original = path.read_bytes()
            self.assertEqual(inspect(binary), manifest)
            with patch.object(os, 'replace', side_effect=OSError('owned replace failed')), \
                    self.assertRaisesRegex(OSError, 'owned replace failed'):
                qualify(binary, manifest)
            self.assertEqual(path.read_bytes(), original)
            self.assertEqual(list(binary.parent.glob('.fury-resource-*')), [])
            for name in manifest['files_sha256']:
                file = binary.parent / name
                before = file.read_bytes()
                file.write_bytes(b'changed')
                with self.subTest(file=name), self.assertRaises(AssertionError):
                    qualify(binary, manifest)
                self.assertEqual(path.read_bytes(), original)
                file.write_bytes(before)
            changed = dict(manifest, version='wrong-engine')
            path.write_text(json.dumps(changed), encoding='utf-8')
            with self.assertRaises(AssertionError):
                qualify(binary, manifest)
            path.write_bytes(original)
            with patch('builtins.print'):
                qualify(binary, manifest)
            qualified = inspect(binary)
            self.assertEqual(qualified['capabilities'], {'resource_policy': 1})
            self.assertEqual(qualified['files_sha256'], manifest['files_sha256'])

    def test_qualification_entry_rejects_non_media_policy_before_running_or_writing(self):
        entry = Path(__file__).resolve().parent.parent / 'core/verify/verify-gecko-policy.py'
        with fixture_home('fury-media-selector-') as home:
            binary, _ = self.source_fixture(home)
            path = binary.parent / 'manifest.json'
            original = path.read_bytes()
            result = subprocess.run([sys.executable, '-B', str(entry), '--binary', str(binary),
                                     '--policy', 'devtools', '--qualify-resource-manifest'],
                                    capture_output=True, encoding='utf-8', env={**os.environ, 'PYTHONIOENCODING': 'utf-8'}, timeout=10)
            self.assertEqual(result.returncode, 2)
            self.assertIn('requires --policy media or all', result.stderr)
            self.assertEqual(path.read_bytes(), original)
            result = subprocess.run([sys.executable, '-B', str(entry), '--binary', str(binary),
                                     '--desktop', str(binary), '--policy', 'media'],
                                    capture_output=True, encoding='utf-8', timeout=10)
            self.assertEqual(result.returncode, 2)
            self.assertIn('--desktop requires --agent', result.stderr)
            self.assertEqual(path.read_bytes(), original)

    def test_origins_serve_fixed_media_and_release_listeners_on_success_and_failure(self):
        origin = self.module['media_origins']
        server_module = self.module['http'].server
        factory = server_module.ThreadingHTTPServer
        for fail in (False, True):
            servers = []
            def create(*args, **kwargs):
                server = factory(*args, **kwargs)
                servers.append(server)
                return server
            expectation = self.assertRaisesRegex(RuntimeError, 'owned media failure') if fail else contextlib.nullcontext()
            with self.subTest(failure=fail), patch.object(server_module,
                    'ThreadingHTTPServer', side_effect=create), expectation:
                with origin() as (origins, counts, states, lock):
                    for host, url in zip(('127.0.0.1', '127.0.0.2'), origins):
                        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
                        for path, signature in (('/page', b'<!doctype html>'), ('/image', b'BM'),
                                                ('/audio', b'RIFF'), ('/video', b'\x1aE\xdf\xa3')):
                            with opener.open(url + path + '?rid=fixture&kind=owned', timeout=3) as response:
                                body = response.read()
                                self.assertTrue(body.startswith(signature))
                                if path == '/page':
                                    self.assertIn(b'srcset=', body)
                                    self.assertIn(b'captureStream', body)
                                    self.assertIn(b"opaque.sandbox='allow-scripts'", body)
                        request = urllib.request.Request(url + '/state?rid=fixture',
                                                         data=b'{"owned":true}', method='POST')
                        with opener.open(request, timeout=3) as response:
                            self.assertEqual(response.status, 204)
                        with lock:
                            self.assertEqual(counts[(host, 'fixture', 'owned')], 3)
                            self.assertEqual(states[(host, 'fixture')], {'owned': True})
                    if fail:
                        raise RuntimeError('owned media failure')
            for server in servers:
                self.assertEqual(server.fileno(), -1)
                with self.assertRaises(OSError):
                    socket.create_connection(server.server_address, timeout=.2)

    def test_partial_listener_setup_closes_unstarted_server_without_shutdown_deadlock(self):
        origin = self.module['media_origins']
        server_module = self.module['http'].server
        factory = server_module.ThreadingHTTPServer
        servers = []
        def create(*args, **kwargs):
            if servers:
                raise OSError('second owned bind failed')
            server = factory(*args, **kwargs)
            servers.append(server)
            return server
        with patch.object(server_module, 'ThreadingHTTPServer', side_effect=create), \
                self.assertRaisesRegex(OSError, 'second owned bind failed'):
            with origin():
                self.fail('Partial setup must not yield')
        self.assertEqual(servers[0].fileno(), -1)

    def observe(self, images, video, *, result_change=None, count_change=None, cache_reopen=False):
        inspect = self.module['inspect_media']
        origins = ['http://127.0.0.1:12345', 'http://127.0.0.2:23456']
        rid = 'same-cache-url'
        counts, states = {}, {}
        def state():
            value = dict.fromkeys(('image', 'crossimage', 'srcset', 'picture'), 0 if images else 1)
            value.update(setup=True, playFinished=True, mseSupported=True)
            value.update({kind: dict(metadata=not video, played=not video, error=4 if video else 0)
                          for kind in ('video', 'source', 'blob', 'mse', 'stream')})
            value.update({kind: dict(metadata=True, played=True, error=0) for kind in ('audio', 'crossaudio')})
            return value
        result = state()
        if result_change:
            result_change(result)
        def native(method, args):
            if method == 'WebDriver:Navigate':
                for host, suffix in (('127.0.0.1', ''), ('127.0.0.2', '_frame'), ('127.0.0.1', '_opaque')):
                    for kind in ('img', 'crossimg', 'srcset', 'picture', 'css', 'preload', 'poster', 'video',
                                 'source', 'msefetch', 'audio', 'crossaudio', 'blobfetch', 'fetch'):
                        denied = images if kind in ('img', 'crossimg', 'srcset', 'picture', 'css', 'preload', 'poster') else \
                                 video if kind in ('video', 'source', 'msefetch') else False
                        counts[(host, rid + suffix, kind)] = 0 if denied or (cache_reopen and kind != 'fetch') else 1
                    states[(host, rid + suffix)] = state()
                if count_change:
                    count_change(counts)
            return {'value': {'element-6066-11e4-a52e-4f735466cecf': 'owned-button'}}
        call = Mock(side_effect=native)
        def evaluate(_call, script):
            return json.dumps(result) if 'dataset.result' in script else True
        ticks = iter(range(0, 200, 20))
        with patch.dict(inspect.__globals__, evaluate=evaluate), patch.object(time, 'sleep'), \
                patch.object(time, 'monotonic', side_effect=lambda: next(ticks)), patch('builtins.print'):
            observed = inspect(call, (origins, counts, states, threading.Lock()), images, video,
                               rid=rid, cache_reopen=cache_reopen)
        self.assertIn(unittest.mock.call('WebDriver:ElementClick', {'id': 'owned-button'}), call.call_args_list)
        return observed

    def test_media_assertions_accept_independent_flags_and_real_cache_reopen(self):
        for images, video in ((False, False), (True, False), (False, True), (True, True)):
            for cached in (False, True):
                with self.subTest(images=images, video=video, cached=cached):
                    self.observe(images, video, cache_reopen=cached)

    def test_media_assertions_reject_network_leaks_pixels_playback_and_missing_audio(self):
        changes = [dict(count_change=lambda rows: rows.update({('127.0.0.1', 'same-cache-url', 'srcset'): 1})),
                   dict(result_change=lambda result: result.update(srcset=1)),
                   dict(result_change=lambda result: result['stream'].update(played=True)),
                   dict(result_change=lambda result: result['blob'].update(metadata=True)),
                   dict(result_change=lambda result: result['audio'].update(played=False)),
                   dict(count_change=lambda rows: rows.update({('127.0.0.1', 'same-cache-url_opaque', 'video'): 1}))]
        for change in changes:
            for cached in (False, True):
                with self.subTest(change=change, cached=cached), self.assertRaises(AssertionError):
                    self.observe(True, True, cache_reopen=cached, **change)
        with self.assertRaises(AssertionError):
            self.observe(False, False, result_change=lambda result: result['mse'].update(played=False))

    def test_media_matrix_keeps_origin_boundaries_and_reopens_the_same_cached_urls(self):
        matrix = self.module['media_matrix']
        origins = ['http://127.0.0.1:12345', 'http://127.0.0.2:23456']
        launches = []
        @contextlib.contextmanager
        def browser(_binary, home, config, _graphical, loopback=False):
            self.assertTrue(loopback)
            launches.append((home, config))
            yield Mock()
        inspector = Mock(return_value={'img': 0, 'srcset': 0})
        with patch.dict(matrix.__globals__, media_origins=lambda: contextlib.nullcontext((origins, {}, {}, None)),
                        browser=browser, inspect_media=inspector):
            matrix(Path('owned-binary'), Path('owned-home'), False)
        allowed = [config.get('fury:mediaAllowedOrigins') for _, config in launches]
        for value in ([origins[0]], [origins[1]], origins, [origins[0] + '\0suffix'],
                      [origins[0], 7], [origins[0], 'x' * 2049], [origins[0]] * 100, [origins[0]] * 101):
            self.assertIn(value, allowed)
        self.assertEqual([config['fury:blockVideo'] for _, config in launches[-3:]], [False, True, False])
        self.assertEqual(len({home for home, _ in launches[-3:]}), 1)
        reopens = [row.kwargs for row in inspector.call_args_list[-3:]]
        self.assertEqual(len({row['rid'] for row in reopens}), 1)
        self.assertEqual([row['cache_reopen'] for row in reopens], [False, True, True])


@unittest.skipUnless(os.name == 'nt', 'Native Windows fixture job ownership')
class NativePolicyProcessTests(unittest.TestCase):
    def setUp(self):
        self.launch = runpy.run_path(str(Path(__file__).resolve().parent.parent/'core/verify/verify-gecko-policy.py'))['windows_process']
        self.generation = runpy.run_path(str(Path(__file__).with_name('verify-scripts.py')))['process_generation']

    def test_title_activation_waits_for_owned_surface_without_clicking_foreign_or_moved_points(self):
        click = runpy.run_path(str(Path(__file__).with_name('verify-proxy-session.py')))['native_click']
        for mode in ('transient', 'foreign', 'moved'):
            with self.subTest(mode=mode):
                user = Mock()
                hwnd, pid, cursor = 101, 707, [0, 0]
                user.GetWindowLongW.return_value = 0
                user.GetForegroundWindow.return_value = hwnd
                user.GetDpiForWindow.return_value = 96
                def outer(_hwnd, pointer):
                    pointer._obj.left, pointer._obj.top = 30, 30
                    pointer._obj.right, pointer._obj.bottom = 830, 630
                    return True
                def set_cursor(x, y):
                    cursor[:] = [x, y]
                    return True
                def get_cursor(pointer):
                    pointer._obj.x, pointer._obj.y = cursor[0] + int(mode == 'moved'), cursor[1]
                    return True
                def client(_hwnd, pointer):
                    pointer._obj.right, pointer._obj.bottom = 600, 400
                    return True
                def origin(_hwnd, pointer):
                    pointer._obj.x, pointer._obj.y = 30, 50
                    return True
                def owner(_hwnd, pointer):
                    pointer._obj.value = pid
                user.GetWindowRect.side_effect = outer
                user.SetCursorPos.side_effect = set_cursor
                user.GetCursorPos.side_effect = get_cursor
                user.GetClientRect.side_effect = client
                user.ClientToScreen.side_effect = origin
                user.GetWindowThreadProcessId.side_effect = owner
                user.GetAncestor.side_effect = lambda window, _flag: window
                user.WindowFromPoint.side_effect = [999, hwnd, hwnd] if mode == 'transient' else [999, 999]
                expectation = contextlib.nullcontext() if mode == 'transient' else self.assertRaises(AssertionError)
                with patch.object(ctypes, 'WinDLL', return_value=user), \
                     patch.dict(click.__globals__, native_window=Mock(return_value=hwnd)), \
                     patch.object(time, 'monotonic', side_effect=[0, 0, 2]), \
                     patch.object(time, 'sleep'), expectation:
                    result = click(pid, .5, .5, 1, 1)
                if mode == 'transient':
                    self.assertEqual(result['pixel'], [330, 250])
                    self.assertEqual(user.mouse_event.call_count, 4)
                else:
                    user.mouse_event.assert_not_called()
                self.assertEqual(user.SetCursorPos.call_count, 2 if mode == 'transient' else 1)

    def test_shortcuts_never_send_keys_to_foreign_focus_or_held_keys(self):
        native = runpy.run_path(str(Path(__file__).resolve().parent.parent/'core/verify/verify-gecko-policy.py'))['native_shortcuts']
        call = Mock(return_value={'value': 0})
        call.pid = os.getpid()
        for foreign, held, message in [(True, False, 'exact native browser'),
                                       (False, True, 'held keys')]:
            with self.subTest(foreign=foreign, held=held):
                user = Mock()
                def owner(_window, pointer):
                    pointer._obj.value = call.pid + int(foreign)
                user.GetWindowThreadProcessId.side_effect = owner
                user.GetAsyncKeyState.return_value = 0x8000 if held else 0
                click = Mock()
                with patch.object(ctypes, 'WinDLL', return_value=user), \
                     patch.object(runpy, 'run_path', return_value={'native_click': click}), \
                     self.assertRaisesRegex(AssertionError, message):
                    native(call, True)
                click.assert_called_once_with(call.pid, .5, .5, 1, 1)
                user.keybd_event.assert_not_called()

    def test_exited_launcher_descendants_reclaimed_on_success_failure_and_repeat(self):
        other = subprocess.Popen([sys.executable, '-I', '-c', 'import time;time.sleep(60)'],
                                 creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            for failed_body in (False, True, False):
                with self.subTest(failed_body=failed_body), fixture_home('fury-policy-job-') as name:
                    root = Path(name)
                    marker = root/'child.pid'
                    code = ("import subprocess,sys; from pathlib import Path; "
                            "p=subprocess.Popen([sys.executable,'-I','-c','import time;time.sleep(60)'],"
                            "stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); "
                            "Path(sys.argv[1]).write_text(str(p.pid))")
                    expectation = self.assertRaisesRegex(RuntimeError, 'owned fixture failure') if failed_body else contextlib.nullcontext()
                    with (root/'launch.log').open('wb') as log, expectation:
                        with self.launch([sys.executable, '-I', '-c', code, str(marker)], dict(os.environ), log) as process:
                            self.assertEqual(process.wait(timeout=8), 0, 'The original fixture launcher has already exited')
                            child = int(marker.read_text())
                            self.assertIsNotNone(self.generation(child), 'The descendant is alive after its launcher exits')
                            if failed_body:
                                raise RuntimeError('owned fixture failure')
                    self.assertIsNone(self.generation(child), 'The exact fixture descendant was reclaimed')
                    self.assertIsNone(other.poll(), 'An unrelated process is preserved')
                self.assertFalse(root.exists())
        finally:
            other.terminate()
            other.wait(timeout=8)

    def test_failed_browser_start_reclaims_the_admitted_launcher(self):
        with fixture_home('fury-policy-job-') as name:
            root = Path(name)
            with (root/'launch.log').open('wb') as log:
                with self.launch([str(root/'absent-browser.exe')], dict(os.environ), log) as process:
                    self.assertNotEqual(process.wait(timeout=8), 0)
                self.assertIsNotNone(process.returncode)
        self.assertFalse(root.exists())


class ScriptProcessIdentityTests(unittest.TestCase):
    def test_real_process_generation_survives_repeated_reads_and_rejects_a_new_generation(self):
        verifier=runpy.run_path(str(Path(__file__).with_name('verify-scripts.py')))
        process=subprocess.Popen([sys.executable,'-c','import time;time.sleep(30)'],
                                 stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            generation=verifier['process_generation'](process.pid)
            self.assertIsNotNone(generation)
            self.assertEqual(verifier['process_generation'](process.pid),generation)
            self.assertTrue(verifier['alive'](process.pid,generation))
            self.assertFalse(verifier['alive'](process.pid,generation+1))
        finally:
            process.terminate()
            process.wait(timeout=8)
        self.assertFalse(verifier['alive'](process.pid,generation))


class LinuxHealthContractTests(unittest.TestCase):
    def test_health_entrypoint_exposes_private_native_linux_session(self):
        result = subprocess.run([sys.executable, '-B', str(Path(__file__).with_name('verify-health.py')), '--help'],
                                capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('--session-root', result.stdout)
        self.assertIn('--virtual-display', result.stdout)

    @unittest.skipUnless(sys.platform.startswith('linux'), 'Private native DBus and X11 session')
    def test_health_session_activates_accessibility_on_its_display_and_reclaims_both_outcomes(self):
        session = runpy.run_path(str(Path(__file__).with_name('verify-health.py')))['linux_session']
        args = argparse.Namespace(agent=Path(sys.executable), core=Path(sys.executable), desktop=None,
                                  gecko_root=None, virtual_display=True, headless=False, build_ui=False)
        popen = subprocess.Popen
        roots = []
        prior = {key: os.environ.get(key) for key in ('DISPLAY', 'XAUTHORITY', 'DBUS_SESSION_BUS_ADDRESS')}
        probe = '''import os,subprocess,sys
from pathlib import Path
subprocess.run(['gdbus','call','--session','--dest','org.freedesktop.DBus',
    '--object-path','/org/freedesktop/DBus','--method','org.freedesktop.DBus.StartServiceByName','org.a11y.Bus','0'],check=True,capture_output=True)
assert os.environ['DISPLAY'].startswith('127.0.0.1:')
assert Path(os.environ['XAUTHORITY']).is_file()
assert os.environ['HOME'] == str(Path(os.environ['XDG_RUNTIME_DIR']).parent/'user')
for p in Path('/proc').iterdir():
    try:
        if b'at-spi-bus-launcher' not in (p/'cmdline').read_bytes():continue
        values=dict(v.split(b'=',1) for v in (p/'environ').read_bytes().split(b'\\0') if b'=' in v)
        if values.get(b'HOME') != os.fsencode(os.environ['HOME']):continue
        assert values[b'DISPLAY'] == os.fsencode(os.environ['DISPLAY'])
        assert values[b'XAUTHORITY'] == os.fsencode(os.environ['XAUTHORITY'])
        print('HEALTH_ACCESSIBILITY_PRIVATE_DISPLAY: PASS',flush=True)
        sys.exit(int(sys.argv[1]))
    except (OSError,ValueError):continue
raise AssertionError('Owned accessibility launcher not found')
'''
        for failed in (False, True):
            def launch(command, **kwargs):
                if command[0] == 'dbus-run-session':
                    roots.append(Path(kwargs['env']['HOME']).parent)
                    command = ['dbus-run-session', '--', sys.executable, '-c', probe, str(int(failed))]
                return popen(command, **kwargs)
            with patch.object(subprocess, 'Popen', side_effect=launch):
                if failed:
                    with self.assertRaisesRegex(AssertionError, 'Private Linux health acceptance'):
                        session(args)
                else:
                    session(args)
            self.assertFalse(roots[-1].exists(), 'Session scratch is reclaimed after success and failure')
            self.assertEqual({key: os.environ.get(key) for key in prior}, prior)

    def test_original_linux_session_supplies_the_current_health_options(self):
        # Exercise the actual cross-module Namespace expression without creating
        # a DBus session or a real browser in this platform-independent check.
        source = Path(__file__).with_name('verify-linux.py')
        tree = ast.parse(source.read_text(encoding='utf-8'))
        calls = [node for node in ast.walk(tree) if isinstance(node, ast.Call)
                 and isinstance(node.func, ast.Subscript)
                 and isinstance(node.func.value, ast.Name) and node.func.value.id == 'health']
        self.assertEqual(len(calls), 1)
        for headless in (False, True):
            args = eval(compile(ast.Expression(calls[0].args[0]), str(source), 'eval'),
                        dict(argparse=argparse, agent_path=Path(sys.executable),
                             core=Path(sys.executable), headless=headless))
            self.assertFalse(args.build_ui)
            self.assertIsNone(args.gecko_root)
            self.assertIsNone(args.desktop)
            self.assertEqual(args.headless, headless)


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


class BrowserWebSocketTests(unittest.TestCase):
    def test_existing_cdp_reader_preserves_bracketed_ipv6_and_request_path(self):
        ws = runpy.run_path(str(Path(__file__).resolve().parent.parent / 'core/verify/cdp.py'))['WS']
        for host, authority in [('127.0.0.1', '127.0.0.1:9222'), ('::1', '[::1]:9222')]:
            stream = Mock()
            stream.recv.return_value = b'HTTP/1.1 101 Switching Protocols\r\n\r\n'
            with patch.object(socket, 'create_connection', return_value=stream) as connect:
                client = ws('ws://' + authority + '/devtools/browser/fixture?keep=1', timeout=2)
                client.close()
            connect.assert_called_once_with((host, 9222), timeout=2)
            request = stream.sendall.call_args.args[0]
            self.assertTrue(request.startswith(b'GET /devtools/browser/fixture?keep=1 HTTP/1.1\r\n'))
            self.assertIn(('Host: ' + authority + '\r\n').encode(), request)


@unittest.skipUnless(os.name == 'nt', 'Native Windows desktop lifecycle')
class DesktopLifecycleTests(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(fixture_home('fury-desktop-regression-')))
        self.profile = self.home / 'webview'
        self.args = argparse.Namespace(agent=Path(sys.executable), desktop=Path(sys.executable),
            core=None, build_ui=True, csv_proxies=False, continuity=False, switching=False,
            transfer=False, group_creation=False, group_performance=False, preview_zoom=False, groups=False)
        self.app = Mock(pid=12345)
        self.app.poll.return_value = None
        self.command = self.enterContext(patch.object(subprocess, 'run', return_value=Mock(returncode=0)))
        self.release = Mock()
        self.enterContext(patch.dict(helpers['wait_windows_webview_exit'].__globals__,
            {'wait_windows_webview_exit': self.release}))

    def test_exited_desktop_only_needs_the_webview_check(self):
        self.app.poll.return_value = 0
        helpers['close_windows_desktop'](self.app, self.profile)
        self.command.assert_not_called()
        self.app.wait.assert_not_called()
        self.app.terminate.assert_not_called()
        self.release.assert_called_once_with(self.profile, self.app.pid)

    def test_unowned_profile_or_invalid_pid_sends_no_close_request(self):
        for profile, pid in [(self.home / 'other', 12345), (self.home.parent / 'other' / 'webview', 12345),
                             (self.profile, 0), (self.profile, True)]:
            self.app.pid = pid
            with self.subTest(profile=profile, pid=pid), self.assertRaises(AssertionError):
                helpers['close_windows_desktop'](self.app, profile)
        self.command.assert_not_called()
        self.app.terminate.assert_not_called()
        self.release.assert_not_called()

    def test_close_request_errors_still_wait_for_graceful_exit(self):
        for error in [subprocess.TimeoutExpired('pwsh', 8), OSError('launch'), subprocess.CalledProcessError(1, 'pwsh')]:
            with self.subTest(error=type(error).__name__), patch('builtins.print') as diagnostic:
                self.command.side_effect = error
                self.app.wait.reset_mock()
                self.release.reset_mock()
                helpers['close_windows_desktop'](self.app, self.profile)
                diagnostic.assert_called_once()
                self.app.wait.assert_called_once()
                self.app.terminate.assert_not_called()
                self.release.assert_called_once_with(self.profile, self.app.pid)

    def test_timeout_only_terminates_the_still_live_child_before_release(self):
        self.app.wait.side_effect = [subprocess.TimeoutExpired('desktop', 12), 1]
        self.release.side_effect = lambda *_: self.assertEqual(self.app.wait.call_count, 2)
        helpers['close_windows_desktop'](self.app, self.profile)
        self.assertIn(f'-Id {self.app.pid} ', self.command.call_args.args[0][-1])
        self.app.terminate.assert_called_once_with()
        self.release.assert_called_once_with(self.profile, self.app.pid)

    def test_still_running_desktop_never_releases_the_profile(self):
        self.app.wait.side_effect = subprocess.TimeoutExpired('desktop', 12)
        with self.assertRaises(subprocess.TimeoutExpired):
            helpers['close_windows_desktop'](self.app, self.profile)
        self.assertEqual(self.app.wait.call_count, 2)
        self.release.assert_not_called()

    def workspace(self, agent):
        run = runpy.run_path(str(Path(__file__).with_name('verify-profile-workspace.py')))['run']
        agent.call.side_effect = lambda method, *args: {
            'personas.list': [{'os': 'Windows test', 'id': 1}], 'profiles.upsert': {'id': 1}, 'profiles.list': [],
            'status': {'running': ['owned']}, 'profile.stop': {},
        }[method]
        self.args.build_ui = False
        self.enterContext(patch.object(runpy, 'run_path', side_effect=[
            {**helpers, 'Agent': Mock(return_value=agent)}, {'window_size': Mock()}]))
        self.enterContext(patch.object(socket, 'socket'))
        self.enterContext(patch('urllib.request.urlopen'))
        self.enterContext(patch('time.sleep'))
        self.launch = self.enterContext(patch.object(subprocess, 'Popen', side_effect=[self.app, OSError('second launch')]))
        run(self.args)

    def test_workspace_releases_first_window_before_restarting(self):
        agent = Mock(env={}, process=None)
        events = []
        self.release.side_effect = lambda profile, pid: events.append(('released', pid))
        agent.start.side_effect = lambda: events.append('agent')
        with self.assertRaisesRegex(OSError, 'second launch'):
            self.workspace(agent)
        self.assertEqual(events, ['agent', ('released', self.app.pid), 'agent'])
        self.assertTrue(all(call.kwargs['stdout'].closed for call in self.launch.call_args_list))
        self.assertEqual(agent.stop.call_count, 2)

    def test_release_failure_aborts_restart_and_closes_log_and_agent(self):
        agent = Mock(env={})
        agent.process.poll.return_value = None
        self.release.side_effect = OSError('still owned')
        with self.assertRaisesRegex(OSError, 'still owned'):
            self.workspace(agent)
        self.release.assert_called_once()
        agent.start.assert_called_once_with()
        agent.call.assert_any_call('profile.stop', {'id': 'owned'})
        agent.stop.assert_called()
        self.assertTrue(self.launch.call_args.kwargs['stdout'].closed)

    def test_tree_second_launch_failure_does_not_reclaim_the_first_pid_again(self):
        native = runpy.run_path(str(Path(__file__).with_name('verify-group-tree.py')))['native_windows']
        self.app.wait.side_effect = lambda timeout: setattr(self.app.poll, 'return_value', 0)
        with patch.dict(native.__globals__, {'helpers': helpers}), \
                patch.object(runpy, 'run_path', return_value={'window_size': Mock()}), \
                patch('urllib.request.urlopen'), patch.object(subprocess, 'Popen', side_effect=[self.app, OSError('second launch')]):
            with self.assertRaisesRegex(OSError, 'second launch'):
                native(self.args, Mock(env={}), self.home)
        self.release.assert_called_once_with(self.profile, self.app.pid)


class GroupBuildTests(unittest.TestCase):
    def setUp(self):
        tree = runpy.run_path(str(Path(__file__).with_name('verify-group-tree.py')))
        self.build = tree['build_embedded_ui']
        self.status = self.enterContext(patch('builtins.print'))
        self.target = Path(self.enterContext(fixture_home('fury-build-target-')))
        self.desktop = self.target / 'debug' / 'fury-desktop'
        self.enterContext(patch.dict(os.environ, {
            'CARGO_TARGET_DIR': str(self.target), 'FURY_UI_NODE': 'node', 'TAURI_CONFIG': 'outer',
        }))
        self.commands = []
        self.output = None
        self.failure_step = None
        self.enterContext(patch.object(subprocess, 'run', side_effect=self.run_step))

    def run_step(self, command, **kwargs):
        self.assertTrue(kwargs['check'])
        step = 'cargo' if command[0] == 'cargo' else 'instrument' if '--instrument-build' in command else 'vite'
        self.commands.append(step)
        if step == 'vite':
            self.output = Path(command[command.index('--outDir') + 1])
            self.assertTrue(self.output.parent.name.startswith('fury-tree-build-'))
            self.output.mkdir(exist_ok=True)
            (self.output / 'index.html').write_text('<head></head>', encoding='utf-8')
        elif step == 'instrument':
            self.assertEqual(Path(command[command.index('--instrument-build') + 1]), self.output)
        else:
            self.assertIn('--locked', command)
            self.assertIn('--offline', command)
            self.assertEqual(Path(kwargs['env']['CARGO_TARGET_DIR']), self.target.resolve())
            config = json.loads(kwargs['env']['TAURI_CONFIG'])
            frontend = Path(config['build']['frontendDist'])
            if self.desktop.suffix == '.exe':
                self.assertFalse(frontend.is_absolute())
                self.assertNotIn(':', frontend.as_posix())
                frontend = (self.target / 'desktop/src-tauri' / frontend).resolve()
            self.assertEqual(frontend, self.output)
            self.assertTrue((self.output / 'index.html').is_file())
            self.desktop.parent.mkdir(exist_ok=True)
            self.desktop.touch()
        if step == self.failure_step:
            raise subprocess.CalledProcessError(1, command)

    def test_windows_build_uses_relative_assets_and_returns_the_embedded_index(self):
        self.desktop = self.target / 'debug/fury-desktop.exe'
        (self.target / 'desktop').mkdir()
        with patch.dict(self.build.__globals__['workspace'], {'DESKTOP': self.target / 'desktop'}), \
                patch.dict(os.environ, {'FURY_UI_NODE': 'node.exe'}):
            index = self.build(self.desktop, False)
        self.assertEqual(index, '<head></head>')
        self.assertEqual(self.commands, ['vite', 'cargo'])
        self.assertFalse(self.output.parent.exists())
        self.assertTrue(self.desktop.is_file())
        self.assertEqual(os.environ['TAURI_CONFIG'], 'outer')

    def test_private_cookie_session_never_rebuilds_the_parent_ui(self):
        run = runpy.run_path(str(Path(__file__).with_name('verify-cookie-import.py')))['run']
        with patch.dict(run.__globals__, {'verify_short_writes': Mock()}), \
                patch.dict(run.__globals__['HELPERS'], {'desktop_config_digest': Mock()}), \
                patch.object(runpy, 'run_path') as load, \
                patch('http.server.ThreadingHTTPServer', side_effect=OSError('fixture boundary')):
            with self.assertRaisesRegex(OSError, 'fixture boundary'):
                run(argparse.Namespace(build_ui=True, desktop=self.desktop, pending=True))
        load.assert_not_called()
        self.assertEqual(self.commands, [])

    def test_site_fixture_preserves_expected_index_and_reclaims_failed_setup(self):
        run = runpy.run_path(str(Path(__file__).with_name('verify-site-data.py')))['run']
        homes = []
        create_home = run.__globals__['HELPERS']['fixture_home']
        @contextlib.contextmanager
        def home(*args, **kwargs):
            with create_home(*args, **kwargs) as name:
                homes.append(Path(name))
                yield name
        def fail(*args, **kwargs):
            self.assertEqual((homes[0] / 'index.html').read_text(encoding='utf-8'), 'embedded-site-index')
            raise OSError('site setup boundary')
        with patch.dict(run.__globals__['HELPERS'], {'fixture_home': home, 'desktop_config_digest': Mock()}), \
                patch('http.server.ThreadingHTTPServer', side_effect=fail):
            with self.assertRaisesRegex(OSError, 'site setup boundary'):
                run(argparse.Namespace(gecko_root=None, gecko_archive=None), embedded_index='embedded-site-index')
        self.assertEqual(len(homes), 1)
        self.assertFalse(homes[0].exists())

    def test_gtk_build_releases_only_frontend_after_embedding(self):
        for instrument in (False, True):
            with self.subTest(instrument=instrument):
                self.commands.clear()
                self.status.reset_mock()
                self.build(self.desktop, instrument)
                self.status.assert_called_once()
                self.assertEqual(self.commands, ['vite', 'instrument', 'cargo'] if instrument else ['vite', 'cargo'])
                self.assertFalse(self.output.parent.exists())
                self.assertTrue(self.desktop.is_file())
                self.assertEqual(os.environ['TAURI_CONFIG'], 'outer')

    def test_gtk_build_failure_propagates_and_reclaims_each_stage(self):
        for self.failure_step in ('vite', 'instrument', 'cargo'):
            with self.subTest(step=self.failure_step):
                self.commands.clear()
                with self.assertRaises(subprocess.CalledProcessError):
                    self.build(self.desktop, True)
                self.status.assert_not_called()
                self.assertEqual(self.commands[-1], self.failure_step)
                self.assertFalse(self.output.parent.exists())
                self.assertEqual(os.environ['TAURI_CONFIG'], 'outer')

    def test_gtk_build_reclaims_cookie_timing_assets_after_embedding(self):
        self.build(self.desktop, False, observer='cookie-preview-timing.mjs')
        instrument = subprocess.run.call_args_list[1].args[0]
        self.assertEqual(instrument[-1], 'cookie-preview-timing.mjs')
        self.assertEqual(self.commands, ['vite', 'instrument', 'cargo'])
        self.assertFalse(self.output.parent.exists())
        self.assertTrue(self.desktop.is_file())

    def test_gtk_release_build_keeps_the_requested_profile_and_reclaims_assets(self):
        self.desktop = self.target / 'release' / 'fury-desktop'
        self.build(self.desktop, False, observer='cookie-preview-timing.mjs')
        command = subprocess.run.call_args_list[-1].args[0]
        self.assertIn('--release', command)
        self.assertTrue(self.desktop.is_file())
        self.assertFalse(self.output.parent.exists())

    def test_gtk_build_requires_the_requested_desktop_after_cargo(self):
        with patch.object(Path, 'touch'):
            with self.assertRaises(FileNotFoundError):
                self.build(self.desktop, False)
        self.status.assert_not_called()
        self.assertEqual(self.commands, ['vite', 'cargo'])
        self.assertFalse(self.output.parent.exists())

    def test_missing_wsl_destination_never_falls_back_to_the_checkout(self):
        with patch.dict(os.environ, {'FURY_UI_NODE': 'node.exe'}), \
                patch.object(subprocess, 'check_output', return_value='') as convert:
            with self.assertRaisesRegex(ValueError, 'Missing WSL'):
                self.build(self.desktop, True)
        output = Path(convert.call_args.args[0][-1])
        self.assertFalse(output.parent.exists())
        self.assertEqual(self.commands, [])

    def test_gtk_build_rejects_a_different_desktop_before_building(self):
        with self.assertRaises(ValueError):
            self.build(self.target / 'other' / 'fury-desktop', True)
        self.assertEqual(self.commands, [])


class ExtensionSessionTests(unittest.TestCase):
    def test_team_credential_native_mode_rejects_unscoped_runs_before_setup(self):
        script = Path(__file__).with_name("verify-focus.py")
        for flags in ([], ["--server", "unused"], ["--server", "unused", "--desktop", "unused"]):
            with self.subTest(flags=flags):
                result = subprocess.run([sys.executable, "-B", str(script), "--agent", "unused", "--core", "unused",
                    "--team-credentials", *flags], capture_output=True, text=True, timeout=10)
                self.assertEqual(result.returncode, 2)
                self.assertIn("Linux --team-credentials requires --server --desktop --native-only", result.stderr)

    def test_team_credential_native_session_keeps_private_scope_on_success_and_failure(self):
        focus = runpy.run_path(str(Path(__file__).with_name("verify-focus.py")))["linux"]
        loader = runpy.run_path
        for failed in (False, True):
            with self.subTest(failed=failed):
                args = argparse.Namespace(**dict.fromkeys((
                    "session_root", "build_ui", "workspace_api", "gecko_archive", "gecko_root",
                    "compatibility_api", "extension_install", "csv_proxies", "xlsx", "vendor_proxies",
                    "http_cache_helper", "http_cache_qualify", "site_data", "cookie_import",
                    "cookie_pending", "team_cookies", "gecko_bridge", "activity", "identity",
                ), False))
                args.agent = args.core = args.window_manager = args.server = args.desktop = Path(sys.executable)
                args.native_only = args.team_credentials = True
                cleanup = Mock()
                def load(path, *more, **kwargs):
                    return dict(native_display=lambda _: contextlib.nullcontext(), stop_fixture_processes=cleanup) if Path(path).name == "verify-linux.py" else loader(path, *more, **kwargs)
                child = Mock(side_effect=subprocess.CalledProcessError(7, "owned fixture") if failed else None)
                with patch.object(runpy, "run_path", side_effect=load), patch.object(subprocess, "run", child), \
                        patch.dict(os.environ, {"DBUS_SESSION_BUS_ADDRESS": "existing-bus", "FURY_HOME": "real-data", "AT_SPI_BUS_ADDRESS": "existing-a11y"}):
                    if failed:
                        with self.assertRaises(subprocess.CalledProcessError): focus(args)
                    else:
                        focus(args)
                command = child.call_args.args[0]
                env = child.call_args.kwargs["env"]
                root = Path(command[command.index("--session-root") + 1])
                self.assertIn("--team-credentials", command)
                self.assertIn("--native-only", command)
                self.assertEqual(command[command.index("--desktop") + 1], str(args.desktop.resolve()))
                self.assertEqual(command[command.index("--server") + 1], str(args.server.resolve()))
                self.assertTrue(Path(env["HOME"]).is_relative_to(root))
                self.assertTrue(Path(env["TMPDIR"]).is_relative_to(root))
                self.assertFalse(any(key in env for key in ("DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS", "FURY_HOME")))
                cleanup.assert_called_once_with(root)
                self.assertFalse(root.exists())

    def test_windowless_credential_consumer_reaps_success_failed_body_and_early_exit(self):
        consumer = runpy.run_path(str(Path(__file__).with_name('verify-gecko-team.py')))['credential_consumer']
        native_popen = subprocess.Popen
        for mode in ('success', 'body-failure', 'early-exit', 'startup-failure'):
            with self.subTest(mode=mode), fixture_home('fury-credential-consumer-test-') as name:
                home = Path(name)
                agent = SimpleNamespace(home=home, env=os.environ.copy())
                children = []
                def launch(command, **options):
                    if mode == 'startup-failure':
                        raise OSError('fixture startup failed')
                    source = ("import json,sys\n"
                        "json.loads(sys.stdin.readline())\n"
                        + ("sys.exit(3)\n" if mode == 'early-exit' else "")
                        + "print('FURY_TEAM_FILL_RESPONSE '+json.dumps({'ok':{'ready':True}}),flush=True)\n"
                        "for line in sys.stdin:\n"
                        " json.loads(line);print('FURY_TEAM_FILL_RESPONSE '+json.dumps({'ok':{'fixture':True}}),flush=True)\n")
                    child = native_popen([sys.executable, '-I', '-u', '-c', source], **options)
                    children.append(child)
                    return child
                def exercise():
                    with consumer(Path('fixture-native-consumer'), agent, 'http://127.0.0.1:1', 'fixture-token', {}) as call:
                        self.assertEqual(call('probe'), {'fixture': True})
                        if mode == 'body-failure':
                            raise RuntimeError('fixture body failed')
                with patch.object(subprocess, 'Popen', side_effect=launch):
                    if mode == 'success':
                        exercise()
                    else:
                        error, message = {'body-failure': (RuntimeError, 'fixture body failed'),
                            'early-exit': (AssertionError, 'consumer exited before its reply'),
                            'startup-failure': (OSError, 'fixture startup failed')}[mode]
                        with self.assertRaisesRegex(error, message):
                            exercise()
                self.assertTrue(all(child.poll() is not None for child in children))
                self.assertFalse(any(thread.name == 'credential-consumer-reader' and thread.is_alive() for thread in threading.enumerate()))
            self.assertFalse(home.exists(), 'No consumer log or fixture directory survives cleanup')

    def test_credential_fill_mode_rejects_foreground_and_unscoped_runs_before_setup(self):
        root = Path(__file__).resolve().parent.parent
        for flags in ([], ['--gecko-team-only', '--gecko-headed'], ['--gecko-team-only', '--credential-tabs-only']):
            with self.subTest(flags=flags):
                result = subprocess.run([sys.executable, '-B', str(root / 'tools/verify-profile-metadata-team.py'),
                    '--server', 'unused-fixture-server', '--credential-fill-consumer', 'unused-fixture-consumer', *flags],
                    cwd=root, capture_output=True, text=True, timeout=10)
                self.assertEqual(result.returncode, 2)
                self.assertIn('--credential-fill-consumer requires --gecko-team-only without foreground or credential-tabs-only modes', result.stderr)

    def test_credential_tabs_mode_rejects_foreground_and_unscoped_runs_before_setup(self):
        root = Path(__file__).resolve().parent.parent
        for flags in ([], ['--gecko-team-only', '--gecko-headed']):
            with self.subTest(flags=flags):
                result = subprocess.run([sys.executable, '-B', str(root / 'tools/verify-profile-metadata-team.py'),
                    '--server', 'unused-fixture-server', '--credential-tabs-only', *flags],
                    cwd=root, capture_output=True, text=True, timeout=10)
                self.assertEqual(result.returncode, 2)
                self.assertIn('--credential-tabs-only requires --gecko-team-only without foreground/native modes', result.stderr)

    def test_gecko_marker_requires_owned_profile_bounded_loopback_and_exact_port(self):
        endpoint = runpy.run_path(str(Path(__file__).with_name('verify-gecko-team.py')))['native_bidi_endpoint']
        with fixture_home('fury-gecko-marker-') as name:
            home = Path(name)
            profile = home / 'profiles' / 'fixture-id'
            profile.mkdir(parents=True)
            marker = profile / 'WebDriverBiDiServer.json'
            marker.write_text(json.dumps(dict(ws_host='127.0.0.1', ws_port=12345)))
            self.assertEqual(endpoint(home, 'fixture-id'), 'ws://127.0.0.1:12345/session')
            for host, port in (('0.0.0.0', 12345), ('example.invalid', 12345), ('127.0.0.1', True),
                               ('127.0.0.1', 0), ('127.0.0.1', 65536), ('127.0.0.1', '12345')):
                marker.write_text(json.dumps(dict(ws_host=host, ws_port=port)))
                with self.subTest(host=host, port=port), self.assertRaises(AssertionError):
                    endpoint(home, 'fixture-id')
            marker.write_bytes(b' ' * 1025)
            with self.assertRaises(AssertionError):
                endpoint(home, 'fixture-id')
            with self.assertRaises(AssertionError):
                endpoint(home, '../../..')

    def test_gecko_first_write_witness_waits_only_for_actual_sqlite_lock(self):
        count = runpy.run_path(str(Path(__file__).with_name('verify-gecko-team.py')))['pending_cookie_count']
        with fixture_home('fury-gecko-cookie-witness-') as name:
            database = Path(name) / 'cookies.sqlite'
            with contextlib.closing(sqlite3.connect(database)) as writer:
                writer.execute('CREATE TABLE moz_cookies(name TEXT)')
                writer.executemany('INSERT INTO moz_cookies VALUES (?)', [('team_cancel_1',), ('peer',)])
                writer.commit()
                self.assertEqual(count(database, 'team_cancel_'), 1)
                self.assertEqual(count(database, 'team_revoke_'), 0)
                writer.execute('BEGIN EXCLUSIVE')
                self.assertIsNone(count(database, 'team_cancel_'))
                writer.rollback()
                self.assertEqual(count(database, 'team_cancel_'), 1)
                writer.execute('DROP TABLE moz_cookies')
                writer.commit()
                with self.assertRaisesRegex(sqlite3.OperationalError, 'no such table'):
                    count(database, 'team_cancel_')
            with self.assertRaises(sqlite3.OperationalError):
                count(Path(name) / 'missing.sqlite', 'team_cancel_')
            self.assertFalse((Path(name) / 'missing.sqlite').exists(), 'Read-only witness never manufactures a database')
        self.assertFalse(Path(name).exists())

    def test_team_database_shares_only_owned_private_network_and_reclaims_setup_failure(self):
        run = runpy.run_path(str(Path(__file__).with_name('verify-profile-metadata-team.py')))['run']
        metadata = dict(Id='a' * 64, Config=dict(Hostname='owned-linux', Labels={'fury.task': 'linux-verify'}),
            State=dict(Running=True), HostConfig=dict(NetworkMode='bridge'))
        is_file = Path.is_file
        for label, mode, stage in (('linux-verify', 'bridge', 'setup'), ('other-task', 'bridge', 'ownership'),
                                   ('linux-verify', 'host', 'network'), ('linux-verify', 'bridge', 'setup')):
            with self.subTest(label=label, mode=mode, stage=stage):
                metadata['Config']['Labels']['fury.task'] = label
                metadata['HostConfig']['NetworkMode'] = mode
                commands = []
                roots = []
                @contextlib.contextmanager
                def home(prefix):
                    with fixture_home(prefix) as name:
                        roots.append(Path(name))
                        yield name
                def cmd(*args):
                    commands.append(args)
                    if args[1:3] == ('context', 'inspect'):
                        return 'unix:///var/run/docker.sock'
                    if args[1:] == ('inspect', 'owned-linux'):
                        return json.dumps([metadata])
                    if args[1] == 'ps':
                        return ''
                    if args[1] == 'run':
                        return 'fixture-id'
                    if args[1] == 'inspect':
                        if args[3] == '{{.HostConfig.NetworkMode}}':
                            return 'container:' + metadata['Id']
                        if args[3] == '{{json .HostConfig.PortBindings}}':
                            return '{}'
                        if args[3] == '{{json .Mounts}}':
                            return '[]'
                        return 'profile-workspace'
                    if args[1] == 'exec':
                        if args[-1] == 'SHOW listen_addresses;':
                            return '127.0.0.1'
                        if str(args[-1]).startswith('CREATE ROLE'):
                            raise AssertionError('original setup failure')
                        return ''
                    if args[1] == 'stop':
                        return 'fixture-id'
                    raise AssertionError('Unexpected fixture command')
                def file(path):
                    return path.name == '.dockerenv' or is_file(path)
                with patch.dict(run.__globals__, dict(cmd=cmd, os=SimpleNamespace(name='posix', environ={}),
                        runpy=SimpleNamespace(run_path=lambda _: dict(fixture_home=home)))), \
                        patch.object(Path, 'is_file', file), patch.object(socket, 'gethostname', return_value='owned-linux'):
                    with self.assertRaisesRegex(AssertionError, 'original setup failure' if stage == 'setup' else 'owned native' if stage == 'ownership' else 'host-network'):
                        run(argparse.Namespace())
                launches = [command for command in commands if command[1] == 'run']
                self.assertEqual(len(launches), int(stage == 'setup'))
                if launches:
                    command = launches[0]
                    self.assertIn('container:' + metadata['Id'], command)
                    self.assertNotIn('-p', command)
                    self.assertEqual(command[-3:], ('postgres', '-c', 'listen_addresses=127.0.0.1'))
                    self.assertIn(('docker', 'stop', '-t', '3', 'fixture-id'), commands)
                self.assertTrue(all(not root.exists() for root in roots))

    def test_team_cookie_gecko_arguments_and_cleanup_survive_child_failure(self):
        focus = runpy.run_path(str(Path(__file__).with_name('verify-focus.py')))['linux']
        loader = runpy.run_path
        for gecko, native, failed in ((True, True, False), (True, True, True), (False, True, False),
                                      (True, False, False), (True, False, True), (False, False, False)):
            with self.subTest(gecko=gecko, native=native, failed=failed):
                args = argparse.Namespace(**dict.fromkeys((
                    'session_root', 'build_ui', 'workspace_api', 'gecko_archive',
                    'compatibility_api', 'csv_proxies', 'xlsx', 'vendor_proxies',
                    'http_cache_helper', 'http_cache_qualify', 'site_data', 'cookie_import',
                    'cookie_pending', 'gecko_bridge', 'activity', 'identity',
                ), False))
                args.agent = args.core = args.window_manager = args.server = Path(sys.executable)
                args.desktop = Path(sys.executable) if native else None
                args.gecko_root = Path(tempfile.gettempdir()) / 'retained-gecko-core' if gecko else None
                args.team_cookies, args.native_only = True, native
                cleanup = Mock()
                native_tools = dict(native_display=lambda _: contextlib.nullcontext(), stop_fixture_processes=cleanup)
                def load(path, *more, **kwargs):
                    return native_tools if Path(path).name == 'verify-linux.py' else loader(path, *more, **kwargs)
                child = Mock(side_effect=subprocess.CalledProcessError(7, 'owned fixture') if failed else None)
                with patch.object(runpy, 'run_path', side_effect=load), patch.object(subprocess, 'run', child):
                    if failed:
                        with self.assertRaises(subprocess.CalledProcessError):
                            focus(args)
                    else:
                        focus(args)
                command = child.call_args.args[0]
                root = Path(command[command.index('--session-root') + 1])
                self.assertIn('--team-cookies', command)
                self.assertEqual('--native-only' in command, native)
                self.assertEqual(command[command.index('--server') + 1], str(args.server.resolve()))
                self.assertEqual('--desktop' in command, native)
                if native:
                    self.assertEqual(command[command.index('--desktop') + 1], str(args.desktop.resolve()))
                self.assertEqual('--gecko-root' in command, gecko)
                if gecko:
                    self.assertEqual(command[command.index('--gecko-root') + 1], str(args.gecko_root.resolve()))
                self.assertEqual(child.call_args.kwargs['timeout'], 720 if gecko else 360 if native else 260)
                cleanup.assert_called_once_with(root)
                self.assertFalse(root.exists(), 'Both cores release private scratch after success, failure and repetition')

    def test_gecko_native_record_comparison_rejects_partition_and_field_loss(self):
        exact = runpy.run_path(str(Path(__file__).with_name('verify-gecko-team.py')))['assert_cookie_records']
        original = [dict(name='same', value=f'value-{store}-{site}', domain='cookie.fixture.invalid', path='/',
            secure=True, httpOnly=bool(site), expires=1234567890 if site == 'a' else None,
            partition=dict(type='gecko', storeId=store, firstPartyDomain=''),
            **(dict(partitionKey=dict(topLevelSite=f'https://{site}.invalid', hasCrossSiteAncestor=False)) if site else {}))
            for store in ('firefox-default', 'firefox-container-1') for site in ('', 'a', 'b')]
        exact(list(reversed(original)), original)
        mutations = [original[:-1], original + original[:1]]
        for field, value in (('value', 'changed'), ('expires', 999), ('secure', False), ('httpOnly', True),
                             ('partition', dict(type='gecko', storeId='firefox-default', firstPartyDomain='first.invalid')),
                             ('partitionKey', dict(topLevelSite='https://other.invalid', hasCrossSiteAncestor=True))):
            mutations.append([{**original[0], field: value}, *original[1:]])
        for changed in mutations:
            with self.subTest(changed=changed), self.assertRaises(AssertionError):
                exact(changed, original)

    def test_gecko_recovery_snapshot_preserves_every_file_directory_and_link(self):
        snapshot = runpy.run_path(str(Path(__file__).with_name('verify-gecko-team.py')))['profile_snapshot']
        with fixture_home('fury-recovery-snapshot-') as name:
            root = Path(name)
            (root / 'empty').mkdir()
            (root / 'cookies.sqlite').write_bytes(b'KEPT')
            expected = {'empty': 'directory', 'cookies.sqlite': [4, hashlib.sha256(b'KEPT').hexdigest()]}
            self.assertEqual(snapshot(root), expected)
            (root / 'cookies.sqlite').write_bytes(b'EDIT')
            self.assertNotEqual(snapshot(root), expected, 'Same-size data edits must change the snapshot')
            if os.name != 'nt':
                (root / 'parent.lock').symlink_to('absent-runtime-target')
                self.assertEqual(snapshot(root)['parent.lock'], ['symlink', 'absent-runtime-target'])
        self.assertFalse(root.exists())

    @unittest.skipUnless(os.name == 'nt', 'Native Windows long-path semantics')
    def test_gecko_recovery_snapshot_reads_long_paths_without_omissions(self):
        snapshot = runpy.run_path(str(Path(__file__).with_name('verify-gecko-team.py')))['profile_snapshot']
        with fixture_home('fury-recovery-snapshot-') as name:
            native = Path('\\\\?\\' + name)
            directory = native / 'profiles' / ('a' * 36) / 'storage/default' / ('moz-extension+++' + 'b' * 80) / 'idb'
            directory.mkdir(parents=True)
            journal = directory / ('c' * 100 + '.sqlite-shm')
            self.assertGreater(len(str(journal)), 260)
            journal.write_bytes(b'RETAINED JOURNAL')
            values = snapshot(Path(name))
            key = journal.relative_to(native).as_posix()
            self.assertEqual(values[key], [16, hashlib.sha256(b'RETAINED JOURNAL').hexdigest()])
            self.assertEqual(values[directory.relative_to(native).as_posix()], 'directory')
            self.assertEqual(len(values), 7, 'No directories or long-path journals are omitted')
        self.assertFalse(Path(name).exists())

    def test_linux_extension_arguments_and_owned_cleanup_survive_child_failure(self):
        focus = runpy.run_path(str(Path(__file__).with_name('verify-focus.py')))['linux']
        loader = runpy.run_path
        for team, native, failed in ((False, False, False), (True, False, False), (True, True, False), (True, True, True), (False, False, False)):
            with self.subTest(team=team, native=native, failed=failed):
                args = argparse.Namespace(**dict.fromkeys((
                    'session_root', 'desktop', 'build_ui', 'native_only', 'workspace_api',
                    'gecko_archive', 'compatibility_api', 'csv_proxies', 'xlsx', 'vendor_proxies',
                    'http_cache_helper', 'http_cache_qualify', 'site_data', 'cookie_import',
                    'cookie_pending', 'team_cookies', 'gecko_bridge', 'activity', 'identity',
                ), False))
                args.agent = args.core = args.window_manager = args.server = Path(sys.executable)
                args.gecko_root = Path(tempfile.gettempdir()) / 'retained-gecko-core'
                args.manage_gecko_xpi = Path(tempfile.gettempdir()) / 'retained-signed.xpi'
                args.gecko_xpi_sha256 = '1' * 64
                args.gecko_store_addon = None if team else 'fixture-slug'
                args.gecko_headed = True
                args.extension_install, args.gecko_team_extensions = not team, team
                args.native_only = native
                args.desktop = Path(sys.executable) if native else None
                cleanup = Mock()
                native_tools = dict(native_display=lambda _: contextlib.nullcontext(),
                              stop_fixture_processes=cleanup)
                def load(path, *more, **kwargs):
                    return native_tools if Path(path).name == 'verify-linux.py' else loader(path, *more, **kwargs)
                child = Mock(side_effect=subprocess.CalledProcessError(7, 'owned fixture') if failed else None)
                with patch.object(runpy, 'run_path', side_effect=load), patch.object(subprocess, 'run', child), \
                        patch.dict(os.environ, {'DBUS_SESSION_BUS_ADDRESS': 'inherited-private-bus',
                                                'FURY_HOME': 'inherited-real-data', 'AT_SPI_BUS_ADDRESS': 'inherited-a11y'}):
                    if failed:
                        with self.assertRaises(subprocess.CalledProcessError): focus(args)
                    else:
                        focus(args)
                command = child.call_args.args[0]
                env = child.call_args.kwargs['env']
                root = Path(command[command.index('--session-root') + 1])
                self.assertIn('--gecko-team-extensions' if team else '--extension-install', command)
                self.assertEqual(command[command.index('--manage-gecko-xpi') + 1], str(args.manage_gecko_xpi.resolve()))
                self.assertEqual(command[command.index('--gecko-xpi-sha256') + 1], args.gecko_xpi_sha256)
                self.assertEqual(command[command.index('--gecko-root') + 1], str(args.gecko_root.resolve()))
                self.assertIn('--gecko-headed', command)
                self.assertEqual('--server' in command, team)
                self.assertEqual('--native-only' in command, native)
                self.assertEqual('--desktop' in command, native)
                self.assertEqual('--gecko-store-addon' in command, not team)
                self.assertEqual(child.call_args.kwargs['timeout'], 1200)
                self.assertTrue(Path(env['HOME']).is_relative_to(root))
                self.assertTrue(Path(env['TMPDIR']).is_relative_to(root))
                for name in ('DBUS_SESSION_BUS_ADDRESS', 'AT_SPI_BUS_ADDRESS', 'FURY_HOME'):
                    self.assertNotIn(name, env)
                cleanup.assert_called_once_with(root)
                self.assertFalse(root.exists(), 'Success, failure and repetition reclaim the same owned namespace')


class FixtureCleanupTests(unittest.TestCase):
    def test_disconnected_diagnostics_keep_exact_grant_schemas_and_receipts(self):
        verifier = runpy.run_path(str(Path(__file__).with_name('verify-mcp.py')))
        for kind, known in (('console', True), ('har', True), ('console', False), ('har', False)):
            with self.subTest(kind=kind, known=known):
                target = dict(id='profile', expected_run_id='run', tab_id='tab')
                grant_args = dict(target, action='grant', confirmed=True)
                if kind == 'har':
                    grant_args['fields'] = dict(request_headers=True, response_headers=False,
                                               request_body=False, response_body=False)
                args = dict(profile='profile', expected_run_id='run', tab_id='tab')
                cookies = dict(cookies=[dict(name='diagnostic_retained')])
                result = dict(state='observed', engine='chromium') if kind == 'console' else dict(
                    log=dict(version='1.2', entries=[], _fury=dict(state='no_activity')), engine='chromium')
                if not known:
                    result = dict(state='result_unknown', engine='chromium')
                stages, reads, grants = [], [], []
                @contextlib.contextmanager
                def connect():
                    yield 'private-stream'
                    stages.append('closed')
                def write(stream, payload):
                    self.assertEqual(stream, 'private-stream')
                    reads.append(json.loads(payload)['params'])
                    stages.append('written')
                def ipc(method, body):
                    if method == 'profile.cookies.import':
                        return {}
                    if method == 'profile.cookies.export':
                        return cookies
                    self.assertEqual(method, 'page.' + kind)
                    if body['action'] == 'grant':
                        expected = dict(grant_args)
                        if kind == 'har':
                            expected['sample_ms'] = 5000 if not grants else 1000
                        self.assertEqual(body, expected)
                        grants.append('grant-' + str(len(grants)))
                        return dict(grant_id=grants[-1])
                    if body['action'] == 'list':
                        self.assertEqual(stages, ['written'])
                        raise AssertionError('profile.operationBusy')
                    self.assertEqual(stages, ['written', 'closed'])
                    self.assertEqual(body, reads[0])
                    return result
                def call(tool, body, error=False):
                    if tool == 'fury_list_tabs':
                        return dict(selected_tab='selected')
                    if tool == 'fury_read_page':
                        return dict(tab_id='tab')
                    self.assertEqual(tool, 'fury_read_' + kind)
                    replay = {key: value for key, value in reads[0].items() if key not in ('id', 'action')}
                    replay['profile'] = 'profile'
                    if error:
                        self.assertNotEqual(body.pop('request_id'), replay.pop('request_id'))
                        self.assertEqual(body, replay)
                        return dict(isError=True)
                    if body['grant_id'] == grants[0]:
                        self.assertEqual(body, replay)
                    else:
                        self.assertEqual(body['grant_id'], grants[1])
                        if kind == 'console':
                            self.assertEqual(body['sample_ms'], 1000)
                    return result
                agent = SimpleNamespace(call=ipc, connect=connect)
                mcp = SimpleNamespace(call=call)
                with patch.dict(verifier['helpers'], write_all=write):
                    if known:
                        verifier['disconnected_diagnostic_receipt'](mcp, agent, kind, args, grant_args)
                    else:
                        with self.assertRaisesRegex(AssertionError, 'bounded server operation'):
                            verifier['disconnected_diagnostic_receipt'](mcp, agent, kind, args, grant_args)
                self.assertEqual(len(grants), 2 if known else 1)
                self.assertEqual(len(reads), 1, 'Receipt replay never writes another IPC capture')

    def test_unreaped_agent_closes_its_log_and_reports_the_timeout(self):
        with fixture_home('fury-agent-regression-') as name:
            home = Path(name)
            agent = helpers['Agent'](Path(sys.executable), home / 'missing', home)
            agent.log = log = (home / 'runtime.log').open('wb')
            agent.call = Mock()
            agent.process = Mock()
            agent.process.poll.return_value = None
            agent.process.wait.side_effect = subprocess.TimeoutExpired('agent', 5)
            with self.assertRaises(subprocess.TimeoutExpired):
                agent.stop()
            self.assertTrue(log.closed)
            self.assertIsNone(agent.log)
            agent.process.terminate.assert_called_once_with()

    @unittest.skipUnless(os.name == "nt", "Native Windows assistant profile")
    def test_assistant_profile_is_coherent_and_all_client_configs_stay_isolated(self):
        verifier=runpy.run_path(str(Path(__file__).with_name("verify-mcp.py")))
        with fixture_home("fury-assistant-profile-") as name:
            root=Path(name)
            agent=Mock(env=os.environ.copy())
            env,configs=verifier['assistant_test_environment'](agent,root)
            user=Path(env['USERPROFILE'])
            self.assertTrue(user.is_relative_to(root))
            self.assertEqual(env['HOMEDRIVE']+env['HOMEPATH'],str(user))
            for folder in ('AppData/Local','AppData/LocalLow','AppData/Roaming','Desktop','Documents','Downloads'):
                self.assertTrue((user/folder).is_dir())
            self.assertTrue(Path(env['FURY_PLAYWRIGHT']).is_absolute())
            for key,path in configs.items():
                self.assertTrue(path.is_relative_to(root),key)
                self.assertTrue(path.is_file(),key)
                self.assertFalse(verifier['assistant_fixture_has_fury'](configs,key),key)
        self.assertFalse(root.exists())

    @unittest.skipUnless(os.name == "nt", "Native Windows verifier diagnostics")
    def test_native_failure_evidence_redacts_credentials_and_fixture_paths(self):
        verifier=runpy.run_path(str(Path(__file__).with_name("verify-mcp.py")))
        with fixture_home("fury-native-diagnostics-") as name:
            root=Path(name)
            home=root/"owned"
            home.mkdir()
            (home/"native.log").write_text(
                "[ERROR] WebView2 failed password=diagnostic-secret --profile="+str(root)+"\n",
                encoding="utf-8")
            (home/"native-processes.log").write_text(
                "remote-debug command --user-data-dir=\""+str(root)+"\\webview\"\n",
                encoding="utf-8")
            evidence=verifier["native_failure_evidence"](home)
            self.assertIn("WebView2 failed",evidence)
            self.assertIn("remote-debug",evidence)
            self.assertIn("[redacted]",evidence)
            self.assertNotIn("diagnostic-secret",evidence)
            self.assertNotIn(str(root),evidence)
        self.assertFalse(root.exists())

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
                    if process.poll() is None:
                        process.terminate()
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
                self.assertEqual(len(command),4,"No unbound trailing PowerShell arguments")
                self.assertEqual(run.call_args.kwargs['env']['FURY_FIXTURE_WEBVIEW_PROFILE'],str(root/'webview'))
                self.assertEqual(run.call_args.kwargs['env']['FURY_FIXTURE_WEBVIEW_OWNER'],'12345')
                self.assertIn("$live.CreationDate -eq $candidate.CreationDate",command[3])
                self.assertIn("$_.ParentProcessId -eq $Owner",command[3])
                wait_exit(root/"member"/"webview",12345)
                self.assertEqual(run.call_args.kwargs['env']['FURY_FIXTURE_WEBVIEW_PROFILE'],str(root/'member'/'webview'))
                with self.assertRaises(AssertionError):
                    wait_exit(root/"other-profile",12345)
                with self.assertRaises(AssertionError):
                    wait_exit(root.parent/"unowned"/"webview",12345)
                with self.assertRaises(AssertionError):
                    wait_exit(root.parent.parent/"fury-outside"/"webview",12345)
                with self.assertRaises(AssertionError):
                    wait_exit(root/'webview',0)
                self.assertEqual(run.call_count,2,"Invalid scope starts no process cleanup")
        self.assertFalse(root.exists())

    @unittest.skipUnless(os.name == "nt", "Native Windows WebView command parsing")
    def test_webview_data_directory_matches_exact_root_and_native_child(self):
        with fixture_home("fury-webview-match-") as name:
            profile=Path(name)/'member space'/'webview'
            with patch.object(subprocess,"run") as called:
                helpers['wait_windows_webview_exit'](profile,12345)
                script=called.call_args.args[0][3].split('$deadline=')[0]
            commands=[
                f'webview.exe --user-data-dir="{profile}" --flag',
                f'webview.exe --user-data-dir="{profile / "EBWebView"}" --flag',
                f'webview.exe --user-data-dir="{str(profile / "EBWebView").upper()}"',
                f'webview.exe --user-data-dir="{profile}-other" --flag',
                f'webview.exe --user-data-dir="{profile / "other"}" --flag',
                f'webview.exe --url=https://example.invalid/--user-data-dir={profile}',
                f'webview.exe --user-data-dir="{profile.parent / "unrelated"}"',
                'webview.exe --user-data-dir="bad\x00path"',
            ]
            rows=[dict(ProcessId=index+1,CommandLine=command) for index,command in enumerate(commands)]
            probe='& {\n'+script+'''
function Get-CimInstance { param([string]$ClassName,[string]$Filter) ConvertFrom-Json $env:FURY_FIXTURE_PROCESSES }
ConvertTo-Json -Compress -InputObject @((Owned) | ForEach-Object { $_.ProcessId })
} -Profile $env:FURY_FIXTURE_WEBVIEW_PROFILE -Owner $env:FURY_FIXTURE_WEBVIEW_OWNER
'''
            result=subprocess.run(['pwsh','-NoProfile','-Command',probe],
                env={**os.environ,'FURY_FIXTURE_PROCESSES':json.dumps(rows),'FURY_FIXTURE_WEBVIEW_PROFILE':str(profile),'FURY_FIXTURE_WEBVIEW_OWNER':'12345'},capture_output=True,text=True,
                creationflags=subprocess.CREATE_NO_WINDOW,timeout=10)
            self.assertEqual(result.returncode,0,result.stderr)
            self.assertEqual(json.loads(result.stdout),[1,2,3],"Native EBWebView suffix is included; sibling, deeper and URL lookalikes stay out")

            # Native paths without spaces also arrive without quotes.
            plain=Path(name)/'webview'
            rows=[dict(ProcessId=index+1,CommandLine=command) for index,command in enumerate([
                f'webview.exe --user-data-dir={plain} --flag',
                f'webview.exe --user-data-dir={plain / "EBWebView"} --flag',
                f'webview.exe --user-data-dir={plain}-other --flag',
            ])]
            result=subprocess.run(['pwsh','-NoProfile','-Command',probe],
                env={**os.environ,'FURY_FIXTURE_PROCESSES':json.dumps(rows),'FURY_FIXTURE_WEBVIEW_PROFILE':str(plain),'FURY_FIXTURE_WEBVIEW_OWNER':'12345'},capture_output=True,text=True,
                creationflags=subprocess.CREATE_NO_WINDOW,timeout=10)
            self.assertEqual(result.returncode,0,result.stderr)
            self.assertEqual(json.loads(result.stdout),[1,2])
        self.assertFalse(Path(name).exists())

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

    @unittest.skipUnless(os.name == "nt", "Native Windows long-path semantics")
    def test_long_gecko_database_paths_are_reclaimed_with_plain_caller_paths(self):
        root = None
        try:
            with patch("time.sleep"), fixture_home("fury-cleanup-regression-") as name:
                self.assertFalse(name.startswith("\\\\?\\"), "Callers retain ordinary paths")
                root = Path(name)
                native = Path("\\\\?\\" + name)
                database = native / "profiles" / ("a" * 36) / "storage/default" / ("moz-extension+++" + "b" * 80) / "idb"
                database.mkdir(parents=True)
                journal = database / ("c" * 100 + ".sqlite-wal")
                self.assertGreater(len(str(journal)), 260)
                journal.write_bytes(b"released Gecko database journal")
            self.assertFalse(root.exists(), "The fixture reclaims every long database path")
        finally:
            if root is not None and root.exists():
                shutil.rmtree("\\\\?\\" + str(root))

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


@unittest.skipUnless(sys.platform.startswith('linux'),'Native Linux AT-SPI error semantics')
class NativeAccessibilityTests(unittest.TestCase):
    def setUp(self):
        import gi
        gi.require_version('Atspi','2.0')
        from gi.repository import GLib
        self.GLib=GLib
        native=runpy.run_path(str(Path(__file__).with_name('verify-devices-native-linux.py')))
        self.read=native['read_accessibility']
        self.details=native['device_task_details']
        self.app=Mock()
        self.app.poll.return_value=None

    def tree(self,*titles):
        return [Mock(get_name=Mock(return_value=title)) for title in titles]

    def test_replaced_tree_is_reread_without_replaying_an_action(self):
        stale=Mock(get_name=Mock(side_effect=self.GLib.Error('The application no longer exists','atspi_error',0)))
        current=self.tree('Results reflect the confirmed device state.')
        nodes=Mock(side_effect=[[stale],current])
        with patch('time.sleep'):
            self.assertEqual(self.read(self.app,lambda:self.details(nodes),'real device details'),[current[0].get_name()])
        self.assertEqual(nodes.call_count,2)
        self.assertEqual(self.app.poll.call_count,2)

    def test_url_fields_fail_the_actual_detail_assertion_in_both_locales(self):
        for marker,url in (('Results reflect the confirmed device state.','URLs (one per line)'),
                           ('结果以设备实际状态为准。','访问网址（每行一个）')):
            with self.subTest(marker=marker):
                nodes=Mock(return_value=self.tree(marker,url))
                with self.assertRaisesRegex(AssertionError,'no browser URL fields'):
                    self.read(self.app,lambda:self.details(nodes),'real device details')
                nodes.assert_called_once_with()

    def test_unnamed_webkit_paragraph_uses_its_real_text_interface(self):
        from gi.repository import Atspi
        paragraph=Mock(get_name=Mock(return_value=''))
        marker='Results reflect the confirmed device state. Select a device below to return to its workspace.'
        with patch.object(Atspi.Text,'get_text',return_value=marker) as text:
            self.assertEqual(self.read(self.app,lambda:self.details(lambda:[paragraph]),'real device details'),[marker])
        text.assert_called_once_with(paragraph,0,-1)

    def test_package_static_text_is_not_an_enabled_button_or_document(self):
        from gi.repository import Atspi
        package=runpy.run_path(str(Path(__file__).with_name('verify-extension-install.py')))
        document=Mock(get_name=Mock(return_value=''),get_role=Mock(return_value=Atspi.Role.DOCUMENT_WEB))
        paragraph=Mock(get_name=Mock(return_value=''),get_role=Mock(return_value=Atspi.Role.PARAGRAPH))
        for node in (document,paragraph):
            node.get_text_iface.return_value=node
            node.get_state_set.return_value.contains.side_effect=lambda state:state==Atspi.StateType.SHOWING
        with patch.object(Atspi.Text,'get_text',return_value='install test 1.0 addon@example.test'):
            controls=package['gtk_package_controls'](Mock(),lambda:[document,paragraph],'addon@example.test')
            self.assertIs(controls.find('install test'),paragraph)
            self.assertIs(controls.find('addon@example.test'),paragraph)
            self.assertTrue(controls.visible('install test'))
        paragraph.get_state_set.return_value.contains.return_value=False
        paragraph.get_state_set.return_value.contains.side_effect=None
        with patch.object(Atspi.Text,'get_text',return_value='install test'):
            controls=package['gtk_package_controls'](Mock(),lambda:[paragraph],'addon@example.test')
            self.assertIsNone(controls.locate('install test'))
            self.assertFalse(controls.visible('install test'))

    def test_package_action_still_requires_exact_enabled_control(self):
        from gi.repository import Atspi
        package=runpy.run_path(str(Path(__file__).with_name('verify-extension-install.py')))
        button=Mock(get_name=Mock(return_value='Add'),get_role=Mock(return_value=Atspi.Role.PUSH_BUTTON))
        button.get_state_set.return_value.contains.side_effect=lambda state:state==Atspi.StateType.SHOWING
        controls=package['gtk_package_controls'](Mock(),lambda:[button],'addon@example.test')
        roles=(Atspi.Role.PUSH_BUTTON,)
        self.assertIsNone(controls.locate('Add',roles))
        button.get_state_set.return_value.contains.side_effect=None
        button.get_state_set.return_value.contains.return_value=True
        self.assertIs(controls.locate('Add',roles),button)
        self.assertIsNone(controls.locate('Ad',roles))

    def test_package_offscreen_action_scrolls_but_hidden_action_is_not_used(self):
        from gi.repository import Atspi
        package=runpy.run_path(str(Path(__file__).with_name('verify-extension-install.py')))
        button=Mock(get_name=Mock(return_value='Cancel'),get_role=Mock(return_value=Atspi.Role.PUSH_BUTTON))
        states={Atspi.StateType.VISIBLE,Atspi.StateType.SENSITIVE}
        button.get_state_set.return_value.contains.side_effect=lambda state:state in states
        button.get_component_iface.return_value.scroll_to.side_effect=lambda _:states.add(Atspi.StateType.SHOWING) or True
        controls=package['gtk_package_controls'](Mock(),lambda:[button],'addon@example.test')
        self.assertIs(controls.click('Cancel'),button)
        button.get_component_iface.return_value.scroll_to.assert_called_once_with(Atspi.ScrollType.ANYWHERE)
        states.difference_update((Atspi.StateType.VISIBLE,Atspi.StateType.SHOWING))
        self.assertIsNone(controls.locate('Cancel',(Atspi.Role.PUSH_BUTTON,)))

    def test_package_chooser_selects_the_focused_native_text_field(self):
        from gi.repository import Atspi
        package=runpy.run_path(str(Path(__file__).with_name('verify-extension-install.py')))
        fields=[Mock(get_role=Mock(return_value=Atspi.Role.TEXT)) for _ in range(2)]
        for index,field in enumerate(fields):
            field.get_state_set.return_value.contains.side_effect=lambda state,index=index:state!=Atspi.StateType.FOCUSED or index==1
        controls=package['gtk_package_controls'](Mock(),lambda:fields,'addon@example.test')
        self.assertIs(controls.find(roles=(Atspi.Role.TEXT,Atspi.Role.ENTRY),focused=True),fields[1])

    def test_missing_details_are_not_a_passing_empty_snapshot(self):
        for titles in ((),('Tasks',)):
            with self.subTest(titles=titles),patch('time.sleep'),patch('time.monotonic',side_effect=[0,0,2]):
                with self.assertRaisesRegex(AssertionError,'real device details'):
                    self.read(self.app,lambda:self.details(lambda:self.tree(*titles)),'real device details',1)

    def test_unrelated_error_is_not_suppressed(self):
        read=Mock(side_effect=self.GLib.Error('Access denied','g-io-error-quark',0))
        with self.assertRaises(self.GLib.Error):
            self.read(self.app,read,'real device details')
        read.assert_called_once_with()

    def test_exited_window_fails_before_reading_a_cached_tree(self):
        self.app.poll.return_value=17
        read=Mock(return_value=True)
        with self.assertRaisesRegex(AssertionError,'workspace stays open'):
            self.read(self.app,read,'real device details')
        read.assert_not_called()

    def test_permanently_stale_tree_has_a_bounded_failure(self):
        read=Mock(side_effect=self.GLib.Error('The application no longer exists','atspi_error',0))
        with patch('time.sleep'),patch('time.monotonic',side_effect=[0,0,2]):
            with self.assertRaisesRegex(AssertionError,'real device details'):
                self.read(self.app,read,'real device details',1)
        read.assert_called_once_with()


class NativeCaptureTests(unittest.TestCase):
    def test_window_snapshot_always_releases_the_server_before_closing(self):
        native = runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))
        for error in (None, RuntimeError('owned scan failed')):
            with self.subTest(error=error):
                x = Mock()
                x.XOpenDisplay.return_value = 1
                x.XQueryTree.return_value = 0
                x.XQueryTree.side_effect = error
                with patch.object(ctypes, 'CDLL', return_value=x), self.assertRaisesRegex(
                        RuntimeError if error else AssertionError,
                        'owned scan failed' if error else 'no owned top-level window'):
                    native['owned_window'](os.getpid())
                calls = [call[0] for call in x.mock_calls]
                self.assertLess(calls.index('XGrabServer'), calls.index('XQueryTree'))
                self.assertEqual(calls[-3:], ['XUngrabServer', 'XFlush', 'XCloseDisplay'])

    @unittest.skipUnless(sys.platform.startswith('linux'), 'Native X11 input contract')
    def test_empty_native_input_deletes_the_selected_previous_value(self):
        import gi
        gi.require_version('Atspi', '2.0')
        native = runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))
        x, xtest, control = Mock(), Mock(), Mock()
        x.XOpenDisplay.return_value = 1
        x.XKeysymToKeycode.side_effect = lambda _display, symbol: symbol
        x.XGetInputFocus.side_effect = lambda _display, current, _revert: setattr(current._obj, 'value', 123)
        control.get_state_set().contains.return_value = True
        with patch.object(ctypes, 'CDLL', side_effect=lambda name: xtest if 'Xtst' in name else x), \
             patch.dict(native['type_input'].__globals__, {'owned_window': Mock(return_value=123)}), \
             patch.dict(os.environ, {'DISPLAY': '127.0.0.1:12345'}), patch.object(time, 'sleep'):
            native['type_input'](os.getpid(), control, '')
        keys = [(call.args[1], call.args[2]) for call in xtest.XTestFakeKeyEvent.call_args_list]
        self.assertEqual(keys, [(0xffe3, 1), (ord('a'), 1), (ord('a'), 0), (0xffe3, 0), (0xff08, 1), (0xff08, 0)])

    @unittest.skipUnless(sys.platform.startswith('linux'),'Native X11 child focus semantics')
    def test_keyboard_accepts_owned_child_focus_and_rejects_another_window(self):
        import gi
        gi.require_version('Atspi','2.0')
        native=runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))
        with native['native_display'](True):
            x=ctypes.CDLL('libX11.so.6')
            pointer=ctypes.c_void_p
            ulong=ctypes.c_ulong
            x.XOpenDisplay.restype=pointer
            x.XDefaultRootWindow.argtypes=[pointer]
            x.XDefaultRootWindow.restype=ulong
            x.XCreateSimpleWindow.argtypes=[pointer,ulong,ctypes.c_int,ctypes.c_int,ctypes.c_uint,ctypes.c_uint,ctypes.c_uint,ulong,ulong]
            x.XCreateSimpleWindow.restype=ulong
            x.XMapWindow.argtypes=[pointer,ulong]
            x.XSetInputFocus.argtypes=[pointer,ulong,ctypes.c_int,ulong]
            x.XSync.argtypes=[pointer,ctypes.c_int]
            x.XCloseDisplay.argtypes=[pointer]
            display=x.XOpenDisplay(None)
            if not display:
                self.fail("Private X11 display must accept the regression client")
            try:
                root=x.XDefaultRootWindow(display)
                parent=x.XCreateSimpleWindow(display,root,0,0,640,480,0,0,0)
                child=x.XCreateSimpleWindow(display,parent,10,10,200,40,0,0,0)
                sibling=x.XCreateSimpleWindow(display,root,650,0,640,480,0,0,0)
                for window in (parent,child,sibling):
                    x.XMapWindow(display,window)
                x.XSync(display,False)
                control=Mock()
                control.get_state_set().contains.return_value=True
                def focus(window):
                    x.XSetInputFocus(display,window,1,0)
                    x.XSync(display,False)
                    return True
                with patch.dict(native['type_input'].__globals__,{'owned_window':Mock(return_value=parent)}):
                    control.get_component_iface().grab_focus.side_effect=lambda:focus(child)
                    native['type_input'](os.getpid(),control,'child')
                    control.get_component_iface().grab_focus.side_effect=lambda:focus(sibling)
                    with self.assertRaisesRegex(AssertionError,'owned window and input'):
                        native['type_input'](os.getpid(),control,'must not type')
            finally:
                x.XCloseDisplay(display)

    @unittest.skipUnless(sys.platform.startswith('linux'),'Native DBus activation environment')
    def test_focus_session_activates_accessibility_on_its_private_display(self):
        focus=runpy.run_path(str(Path(__file__).with_name('verify-focus.py')))['linux']
        args=argparse.Namespace(session_root=None,agent=Path(sys.executable),core=Path(sys.executable),
            window_manager=Path(sys.executable),desktop=None,native_only=False,workspace_api=False,
            gecko_root=None,gecko_archive=None,compatibility_api=False,extension_install=False,
            csv_proxies=False,xlsx=False,vendor_proxies=False,http_cache_helper=False,
            http_cache_qualify=False,site_data=False,cookie_import=True,cookie_pending=False,
            team_cookies=False,gecko_bridge=False,activity=False,identity=False)
        run=subprocess.run
        probe=r'''import ctypes,os,re,subprocess
from pathlib import Path
def call(method,*args):
    return subprocess.check_output(['gdbus','call','--session','--dest','org.freedesktop.DBus',
        '--object-path','/org/freedesktop/DBus','--method','org.freedesktop.DBus.'+method,*args],text=True,timeout=5)
call('StartServiceByName','org.a11y.Bus','0')
pid=re.search(r'uint32 (\d+)',call('GetConnectionUnixProcessID','org.a11y.Bus'))[1]
env=dict(item.split(b'=',1) for item in (Path('/proc')/pid/'environ').read_bytes().split(b'\0') if b'=' in item)
assert env[b'DISPLAY'].startswith(b'127.0.0.1:'),'Activated accessibility must inherit the owned display'
assert env[b'DISPLAY']==os.fsencode(os.environ['DISPLAY'])
assert env[b'XAUTHORITY']==os.fsencode(os.environ['XAUTHORITY'])
assert Path(os.fsdecode(env[b'XAUTHORITY'])).is_file()
x=ctypes.CDLL('libX11.so.6');x.XOpenDisplay.restype=ctypes.c_void_p;x.XCloseDisplay.argtypes=[ctypes.c_void_p]
display=x.XOpenDisplay(None);assert display,'Activated accessibility can authenticate to the owned X11 server'
x.XCloseDisplay(display)
print('FOCUS_ACCESSIBILITY_DISPLAY: PASS',flush=True)
'''
        def check(command,**kwargs):
            if command[0]=='dbus-run-session':
                return run(['dbus-run-session','--',sys.executable,'-c',probe],**kwargs)
            return run(command,**kwargs)
        with patch.dict(os.environ,{'DISPLAY':':65534','XAUTHORITY':'/missing-focus-display'}),patch.object(subprocess,'run',side_effect=check):
            focus(args)
            self.assertEqual(os.environ['DISPLAY'],':65534')
            self.assertEqual(os.environ['XAUTHORITY'],'/missing-focus-display')

    @unittest.skipUnless(sys.platform.startswith('linux'),'Native X11 process lifecycle')
    def test_private_display_releases_server_and_restores_shared_session_on_failure(self):
        display=runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))['native_display']
        prior={key:os.environ.get(key) for key in ('DISPLAY','XAUTHORITY','LIBGL_ALWAYS_SOFTWARE')}
        with self.assertRaisesRegex(AssertionError,'shared desktop'), display(False,manager=True):
            self.fail('A fixture manager never replaces the shared window manager')
        for managed,failed_body in ((False,False),(True,False),(True,True),(False,False)):
            server=None
            authority=None
            managers=[]
            popen=subprocess.Popen
            def launch(*args,**kwargs):
                child=popen(*args,**kwargs)
                if args[0][0]=='openbox':managers.append(child)
                return child
            try:
                with patch.object(subprocess,'Popen',side_effect=launch), display(True,manager=managed) as server:
                    self.assertIsNone(server.poll())
                    authority=Path(os.environ['XAUTHORITY'])
                    self.assertTrue(authority.is_file())
                    self.assertEqual(authority.stat().st_mode & 0o777,0o600)
                    self.assertTrue(os.environ['DISPLAY'].startswith('127.0.0.1:'))
                    self.assertEqual(os.environ['LIBGL_ALWAYS_SOFTWARE'],'1')
                    self.assertEqual(len(managers),int(managed))
                    self.assertTrue(all(child.poll() is None for child in managers))
                    if failed_body:
                        raise RuntimeError('Original native display fixture failure')
            except RuntimeError as error:
                self.assertTrue(failed_body)
                self.assertEqual(str(error),'Original native display fixture failure')
            self.assertIsNotNone(server.returncode)
            self.assertTrue(all(child.returncode is not None for child in managers))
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
