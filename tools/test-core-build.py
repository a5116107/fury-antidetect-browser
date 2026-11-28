#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Offline behavior regressions for the actual core build/fetch entrypoints."""
import os
from pathlib import Path
import shutil
import subprocess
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
        self.assertIn('CXX fixture', (out/'build-progress.log').read_text())
        self.env['TEST_NINJA_EXIT'] = '23'
        result = self.run_script('build.sh', 'linux-x64')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('failed', result.stderr)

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
