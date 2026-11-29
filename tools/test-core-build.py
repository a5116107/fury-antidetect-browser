#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Offline behavior regressions for the actual core build/fetch entrypoints."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent


@unittest.skipUnless(os.name == 'posix', 'Execute the actual POSIX entrypoints')
class CoreBuildTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='fury-core-build-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.core = self.root / 'core'
        for directory in ('build', 'args', 'src', 'depot_tools'):
            (self.core/directory).mkdir(parents=True, exist_ok=True)
        (self.core/'depot_tools/.git').mkdir()
        for name in ('build.sh', 'fetch.sh'):
            shutil.copy2(ROOT/'core/build'/name, self.core/'build'/name)
        (self.root/'tools').mkdir()
        shutil.copy2(ROOT/'tools/build-status.sh', self.root/'tools/build-status.sh')
        (self.root/'tools/release').mkdir()
        shutil.copy2(ROOT/'tools/release/package.sh', self.root/'tools/release/package.sh')
        for path in (ROOT/'core/args').glob('*.gn'):
            shutil.copy2(path, self.core/'args'/path.name)
        self.env = {**os.environ, 'PATH':str(self.core/'depot_tools')+':'+os.environ['PATH']}

    def command(self, name, script):
        path = self.core/'depot_tools'/name
        path.write_text('#!/bin/sh\n'+script, encoding='utf-8')
        path.chmod(0o700)

    def run_script(self, name, *args):
        return subprocess.run(['bash', str(self.core/'build'/name), *args],
                              env=self.env, text=True, capture_output=True, timeout=10)

    def test_invalid_target_and_missing_source_fail_before_bootstrap(self):
        self.command('ensure_bootstrap', 'echo unexpected > bootstrap-called\n')
        result = self.run_script('build.sh', '../outside')
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.core/'depot_tools/bootstrap-called').exists())
        self.assertFalse((self.core/'src/out').exists())
        result = self.run_script('build.sh', 'linux-x64')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('source', result.stderr.lower())
        self.assertFalse((self.core/'depot_tools/bootstrap-called').exists())

    def test_linux_build_uses_native_args_and_propagates_failure(self):
        (self.core/'src/.gn').write_text('fixture')
        (self.core/'depot_tools/python3_bin_reldir.txt').write_text('fixture')
        self.command('gn', 'test "$1" = gen || exit 17\n')
        self.command('autoninja', 'echo "[1/2] CXX fixture"\nexit "${TEST_NINJA_EXIT:-0}"\n')
        result = self.run_script('build.sh', 'linux-x64')
        self.assertEqual(result.returncode, 0, result.stderr)
        out = self.core/'src/out/linux-x64.noindex'
        self.assertEqual((out/'args.gn').read_bytes(), (self.core/'args/linux-x64.gn').read_bytes())
        self.assertRegex((out/'args.gn').read_text(), r'(?m)^is_cfi = false$')
        self.assertRegex((out/'args.gn').read_text(), r'(?m)^use_thin_lto = false$')
        self.assertRegex((out/'args.gn').read_text(), r'(?m)^enable_cdm_host_verification = false$')
        self.assertRegex((out/'args.gn').read_text(), r'(?m)^enable_cdm_storage_id = false$')
        self.assertIn('CXX fixture', (out/'build-progress.log').read_text())
        self.env['TEST_NINJA_EXIT'] = '23'
        result = self.run_script('build.sh', 'linux-x64')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('failed', result.stderr)

    def linux_runtime(self):
        runtime = self.core/'runtime'
        runtime.mkdir()
        subprocess.run(['cc', '-x', 'c', '-', '-o', str(runtime/'chrome')],
            input=b'#include <stdio.h>\nint main(void){puts("Fury 158.0.8127.89");return 0;}\n',
            check=True, capture_output=True, timeout=20)
        shutil.copy2(runtime/'chrome', runtime/'chrome_crashpad_handler')
        for name in ('chrome_100_percent.pak', 'chrome_200_percent.pak', 'icudtl.dat',
                     'resources.pak', 'v8_context_snapshot.bin', 'snapshot_blob.bin'):
            (runtime/name).write_bytes(b'runtime-fixture')
        (runtime/'locales').mkdir(); (runtime/'locales/en-US.pak').write_bytes(b'locale')
        (runtime/'obj').mkdir(); (runtime/'obj/private-build-cache').write_bytes(b'NEVER_SHIP')
        (self.root/'tmp').mkdir()
        self.env['TMPDIR'] = str(self.root/'tmp')
        self.env['FURY_CAPTURE'] = str(self.root/'no-capture.json')
        return runtime

    def package(self, runtime):
        return subprocess.run(['bash', str(self.root/'tools/release/package.sh'),
            '--core', str(runtime), '--version', '0.7.2', '--out', str(self.root/'dist')],
            cwd=self.root, env=self.env, text=True, capture_output=True, timeout=30)

    @unittest.skipUnless(shutil.which('cc'), 'Native ELF fixture needs the installed C compiler')
    def test_packaging_uses_measurement_capture_only_when_explicitly_selected(self):
        runtime = self.linux_runtime()
        self.env.pop('FURY_CAPTURE')
        capture = self.root/'tools/detect-suite/baselines/ctx-fury-redacted.json'
        capture.parent.mkdir(parents=True)
        capture.write_text('{"unrelated_previous_platform_capture": true}')
        invoked = self.root/'report-invoked'
        self.command('cargo', f'printf "%s\\n" "$*" > "{invoked}"\n')
        result = self.package(runtime)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(invoked.exists(), 'A previous-platform baseline must not become this release\'s measurement evidence')
        self.assertFalse((self.root/'dist/REPORT.md').exists())
        self.env['FURY_CAPTURE'] = str(capture)
        result = self.package(runtime)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(str(capture), invoked.read_text(), 'Explicitly selected captures still use the existing report command')
        self.assertEqual(list((self.root/'tmp').iterdir()), [])

    @unittest.skipUnless(shutil.which('cc'), 'Native ELF fixture needs the installed C compiler')
    def test_linux_package_is_runtime_only_deterministic_and_reclaims_scratch(self):
        runtime = self.linux_runtime()
        result = self.package(runtime)
        self.assertEqual(result.returncode, 0, result.stderr)
        archive = next((self.root/'dist').glob('fury-core-0.7.2-linux-*.tar.xz'))
        first = archive.read_bytes()
        with tarfile.open(archive) as package:
            names = package.getnames()
            self.assertIn('Fury/chrome', names)
            self.assertIn('Fury/locales/en-US.pak', names)
            self.assertFalse(any('obj' in name or 'private-build-cache' in name for name in names))
            self.assertTrue(all(item.uid == 0 and item.mtime == 0 for item in package.getmembers()))
        self.assertEqual(list((self.root/'tmp').iterdir()), [])
        result = self.package(runtime)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(archive.read_bytes(), first)
        self.assertEqual(list((self.root/'tmp').iterdir()), [])
        (runtime/'resources.pak').unlink()
        result = self.package(runtime)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('missing Linux runtime file', result.stderr)
        self.assertEqual(archive.read_bytes(), first, 'A failed pack preserves the last usable archive')
        self.assertEqual(list((self.root/'tmp').iterdir()), [])

    @unittest.skipUnless(shutil.which('cc'), 'Native ELF fixture needs the installed C compiler')
    def test_linux_package_rejects_non_native_core_and_resource_links(self):
        runtime = self.linux_runtime()
        (runtime/'locales/linked').symlink_to('../obj/private-build-cache')
        result = self.package(runtime)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('must not link outside', result.stderr)
        self.assertEqual(list((self.root/'tmp').iterdir()), [])
        (runtime/'locales/linked').unlink()
        (runtime/'chrome').write_text('#!/bin/sh\necho "Fury 158.0.8127.89"\n')
        result = self.package(runtime)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('native ELF', result.stderr)
        self.assertFalse(list((self.root/'dist').glob('*.tar.xz')))

    @unittest.skipUnless(sys.platform.startswith('linux') and shutil.which('cc') and shutil.which('dpkg-deb'), 'Native Debian package tooling')
    def test_linux_shell_packages_adjacent_native_agent_and_preserves_last_good_package(self):
        runtime = self.linux_runtime()
        desktop = runtime/'fury-desktop'
        agent = runtime/'fury-agent'
        shutil.copy2(runtime/'chrome', desktop)
        shutil.copy2(runtime/'chrome', agent)
        icon = self.root/'desktop/src-tauri/icons/128x128.png'
        icon.parent.mkdir(parents=True)
        shutil.copy2(ROOT/'desktop/src-tauri/icons/128x128.png', icon)
        def package():
            return subprocess.run(['bash', str(self.root/'tools/release/package.sh'),
                '--shell', str(desktop), '--version', '0.7.2', '--out', str(self.root/'dist')],
                env=self.env, text=True, capture_output=True, timeout=15)
        result = package()
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        archive = next((self.root/'dist').glob('fury-0.7.2-linux-*.deb'))
        first = archive.read_bytes()
        metadata = subprocess.check_output(['dpkg-deb', '-f', str(archive)], text=True)
        self.assertIn('Package: fury-browser', metadata)
        self.assertIn('Version: 0.7.2', metadata)
        self.assertIn('libwebkit2gtk-4.1-0', metadata)
        self.assertIn('fonts-noto-cjk',metadata,'Chinese interface glyphs are included in default APT recommendations')
        extracted = self.root/'installed'
        subprocess.run(['dpkg-deb', '-x', str(archive), str(extracted)], check=True, timeout=10)
        self.assertEqual((extracted/'usr/lib/fury/fury-desktop').read_bytes(), desktop.read_bytes())
        self.assertEqual((extracted/'usr/lib/fury/fury-agent').read_bytes(), agent.read_bytes())
        launcher = (extracted/'usr/share/applications/dev.fury.desktop.desktop').read_text()
        self.assertIn('Exec=/usr/lib/fury/fury-desktop', launcher)
        self.assertTrue((extracted/'usr/share/icons/hicolor/128x128/apps/dev.fury.desktop.png').is_file())
        self.assertFalse(any('private-build-cache' in str(p) for p in extracted.rglob('*')))
        self.assertEqual(list((self.root/'tmp').iterdir()), [])
        agent.unlink()
        result = package()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('agent', result.stderr)
        self.assertEqual(archive.read_bytes(), first)
        self.assertEqual(list((self.root/'tmp').iterdir()), [])

    def test_fetch_preserves_edited_source_and_never_uses_force_checkout(self):
        self.command('git', '''
case "$*" in
 *"status --porcelain"*) printf ' M owned.cc\\n';;
 *"fetch --depth"*) printf 'fetch ran\\n' >> "$TEST_COMMAND_LOG";;
 *"checkout"*|*"reset"*|*"clean"*) printf 'destructive\\n' >> "$TEST_COMMAND_LOG"; exit 33;;
esac
''')
        self.command('ensure_bootstrap', 'echo fixture > python3_bin_reldir.txt\n')
        self.command('gclient', 'exit 0\n')
        (self.core/'src/.git').mkdir()
        (self.core/'.gclient').write_text('solutions=[]')
        (self.core/'src/owned.cc').write_text('keep me')
        self.env.update(FURY_MIN_FREE_GB='0', TEST_COMMAND_LOG=str(self.root/'commands'))
        result = self.run_script('fetch.sh', '158.0.8127.89')
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual((self.core/'src/owned.cc').read_text(), 'keep me')
        self.assertFalse((self.root/'commands').exists(), 'Fail before fetching or overwriting edited source')

    def test_fetch_rejects_cross_device_cipd_staging_before_bootstrap(self):
        self.command('stat', '''
case "$3" in
 */src) echo 11;;
 *) echo 22;;
esac
''')
        self.command('git', 'echo unexpected >> "$TEST_COMMAND_LOG"\n')
        self.command('ensure_bootstrap', 'echo unexpected >> "$TEST_COMMAND_LOG"\n')
        self.command('gclient', 'echo unexpected >> "$TEST_COMMAND_LOG"\n')
        self.env.update(FURY_MIN_FREE_GB='0', TEST_COMMAND_LOG=str(self.root/'commands'))
        result = self.run_script('fetch.sh', '158.0.8127.89')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('same filesystem', result.stderr)
        self.assertFalse((self.root/'commands').exists())

    def test_fetch_resumes_initialized_source_with_missing_gclient(self):
        self.command('git', '''
case "$*" in
 *"rev-parse --is-inside-work-tree"*) echo true;;
 *"remote get-url origin"*) echo https://chromium.googlesource.com/chromium/src.git;;
 *"--show-toplevel"*) printf '%s/src\\n' "$TEST_CORE";;
 *"status --porcelain"*) :;;
 *" checkout "*) printf '%s\\n' "$*" >> "$TEST_COMMAND_LOG";;
esac
''')
        self.command('ensure_bootstrap', 'echo fixture > python3_bin_reldir.txt\n')
        self.command('gclient', 'exit 0\n')
        (self.core/'src/.git').mkdir()
        self.env.update(FURY_MIN_FREE_GB='0', TEST_COMMAND_LOG=str(self.root/'commands'), TEST_CORE=str(self.core))
        result = self.run_script('fetch.sh', '158.0.8127.89')
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertIn('chromium.googlesource.com/chromium/src.git', (self.core/'.gclient').read_text())
        self.assertNotIn(' -f ', (self.root/'commands').read_text())
        self.assertEqual((self.core/'CHROMIUM_VERSION').read_text().strip(), '158.0.8127.89')

    def test_local_status_needs_no_remote_and_does_not_claim_completion(self):
        out = self.core/'src/out/linux-x64.noindex'
        out.mkdir(parents=True)
        (out/'args.gn').write_text('fixture')
        (out/'build-progress.log').write_text('[1/2] CXX fixture\n')
        self.env.pop('FURY_BUILD_SERVER', None)
        result = subprocess.run(['bash', str(self.root/'tools/build-status.sh'), 'linux-x64'],
                                env=self.env, text=True, capture_output=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertIn('50%', result.stdout)
        self.assertIn('1 of 2 steps', result.stdout)
        self.assertNotIn('integer expression', result.stderr)
        self.assertEqual(list(self.root.glob('fury-status*')), [])
        (out/'build-progress.log').write_text('[1/2] CXX fixture\nninja: build stopped: subcommand failed.\n')
        result = subprocess.run(['bash', str(self.root/'tools/build-status.sh'), 'linux-x64'],
                                env=self.env, text=True, capture_output=True, timeout=10)
        self.assertIn('STOPPED', result.stdout)


if __name__ == '__main__':
    unittest.main()
