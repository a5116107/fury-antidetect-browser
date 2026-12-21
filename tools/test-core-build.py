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
import textwrap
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
        for name in ('build.sh', 'fetch.sh', 'apply.sh'):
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

    def gecko_source(self):
        source = self.root/'gecko source'
        for directory in ('browser/config', 'camoucfg', 'dom/base'):
            (source/directory).mkdir(parents=True)
        for name in ('version.txt', 'version_display.txt'):
            (source/'browser/config'/name).write_text('159.0-beta.43\n')
        for name in ('mach', 'moz.configure'):
            (source/name).write_text('fixture\n')
        header = source/'camoucfg/MaskConfig.hpp'
        header.write_text('namespace MaskConfig { /* owned offline fixture */ }\n')
        identity = subprocess.check_output(
            ['git', 'hash-object', '--no-filters', str(header)], text=True).strip()
        script = self.core/'build/apply.sh'
        original = script.read_text()
        self.assertEqual(original.count('47cb17cd521948ee8b8bfe4644ed12e235cd7427'), 1)
        # Only the archive sentinel changes in this offline fixture; all entrypoint
        # validation, Git discovery and application use the real script and Git.
        script.write_text(original.replace('47cb17cd521948ee8b8bfe4644ed12e235cd7427', identity))
        (source/'dom/base/ChromeUtils.cpp').write_text(
            '#include "MaskConfig.hpp"\nvoid ChromeUtils::CamouGetBool() {}\n')
        (source/'owned.txt').write_text('old\n')
        patches = self.core/'patches/gecko'
        patches.mkdir(parents=True)
        (patches/'series').write_text('# isolated Gecko series\npolicy.patch! # hot file\n')
        (patches/'policy.patch').write_text(
            'diff --git a/owned.txt b/owned.txt\n--- a/owned.txt\n+++ b/owned.txt\n'
            '@@ -1 +1 @@\n-old\n+new\n')
        return source, patches

    def test_gecko_apply_checks_without_writes_and_is_idempotent(self):
        source, _ = self.gecko_source()
        before = {str(p.relative_to(source)): p.read_bytes() for p in source.rglob('*') if p.is_file()}
        result = self.run_script('apply.sh', '--gecko-source', str(source), '--check')
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertIn('dry run', result.stdout)
        self.assertEqual(before, {str(p.relative_to(source)): p.read_bytes() for p in source.rglob('*') if p.is_file()})
        result = self.run_script('apply.sh', '--gecko-source', str(source))
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertEqual((source/'owned.txt').read_text(), 'new\n')
        for arguments in ((), ('--check',)):
            result = self.run_script('apply.sh', '--gecko-source', str(source), *arguments)
            self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
            self.assertIn('already applied', result.stdout)
        self.assertFalse((source/'.git').exists(), 'No dependency checkout or index is created')
        self.assertFalse(list((self.core/'src').iterdir()), 'Chromium default source remains untouched')

    def test_gecko_apply_ignores_parent_repository_and_inherited_git_context(self):
        source, _ = self.gecko_source()
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True, capture_output=True)
        (self.root/'owned.txt').write_text('parent-owned\n')
        self.env.update(GIT_DIR=str(self.root/'.git'), GIT_WORK_TREE=str(self.root),
                        GIT_INDEX_FILE=str(self.root/'must-not-create-index'))
        result = self.run_script('apply.sh', '--gecko-source', str(source))
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertEqual((source/'owned.txt').read_text(), 'new\n')
        self.assertEqual((self.root/'owned.txt').read_text(), 'parent-owned\n')
        self.assertFalse((self.root/'must-not-create-index').exists())

    def test_gecko_apply_rejects_wrong_or_unprepared_source_before_writes(self):
        source, _ = self.gecko_source()
        for relative, replacement in (
            ('browser/config/version.txt', '158.0\n'),
            ('browser/config/version_display.txt', '159.0-beta.35\n'),
            ('camoucfg/MaskConfig.hpp', 'different upstream\n'),
            ('dom/base/ChromeUtils.cpp', 'unpatched Firefox\n'),
            ('mach', None),
        ):
            with self.subTest(relative=relative):
                path = source/relative
                original = path.read_bytes()
                if replacement is None:
                    path.unlink()
                else:
                    path.write_text(replacement)
                for arguments in ((), ('--check',)):
                    result = self.run_script('apply.sh', '--gecko-source', str(source), *arguments)
                    self.assertNotEqual(result.returncode, 0, result.stdout+result.stderr)
                    self.assertIn('Gecko source', result.stderr)
                    self.assertEqual((source/'owned.txt').read_text(), 'old\n')
                path.write_bytes(original)
        (source/'.git').mkdir()
        result = self.run_script('apply.sh', '--gecko-source', str(source))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('archive', result.stderr)
        self.assertEqual((source/'owned.txt').read_text(), 'old\n')

    def test_gecko_apply_reports_missing_and_conflicting_patches(self):
        source, patches = self.gecko_source()
        (patches/'series').write_text('missing.patch\n')
        result = self.run_script('apply.sh', '--gecko-source', str(source), '--check')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('LISTED BUT NOT WRITTEN', result.stdout)
        result = self.run_script('apply.sh', '--gecko-source', str(source), '--check', '--allow-missing')
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        (patches/'series').write_text('policy.patch\n')
        (source/'owned.txt').write_text('local edit\n')
        result = self.run_script('apply.sh', '--gecko-source', str(source))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('DOES NOT APPLY', result.stdout)
        self.assertNotIn('--3way', result.stdout, 'Archive sources have no merge base')
        self.assertEqual((source/'owned.txt').read_text(), 'local edit\n')
        (patches/'series').unlink()
        result = self.run_script('apply.sh', '--gecko-source', str(source), '--check')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('series', result.stderr)

    def test_gecko_apply_requires_one_explicit_source(self):
        for arguments in (('--gecko-source',), ('--gecko-source', '--check'),
                          ('--gecko-source', 'missing'),
                          ('--gecko-source', str(self.core/'src'), '--gecko-source', 'other')):
            with self.subTest(arguments=arguments):
                result = self.run_script('apply.sh', *arguments)
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse(list((self.core/'src').iterdir()))

    def test_chromium_apply_keeps_default_source_and_series(self):
        patches = self.core/'patches'
        patches.mkdir()
        (patches/'series').write_text('original.patch! # existing Chromium series\n')
        (patches/'original.patch').write_text(
            'diff --git a/owned.txt b/owned.txt\n--- a/owned.txt\n+++ b/owned.txt\n'
            '@@ -1 +1 @@\n-old\n+new\n')
        subprocess.run(['git', 'init', '-q', str(self.core/'src')], check=True, capture_output=True)
        (self.core/'src/owned.txt').write_text('old\n')
        result = self.run_script('apply.sh', '--check')
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertEqual((self.core/'src/owned.txt').read_text(), 'old\n')
        result = self.run_script('apply.sh')
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertEqual((self.core/'src/owned.txt').read_text(), 'new\n')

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


class PatchValidationTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='fury-patch-checks-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.patches = self.root/'core/patches'
        (self.patches/'gecko').mkdir(parents=True)

    def check(self, name):
        return subprocess.run([sys.executable, '-B', str(ROOT/'tools/ci'/name)],
                              cwd=self.root, text=True, encoding='utf-8', capture_output=True, timeout=10,
                              env={**os.environ, 'PYTHONIOENCODING': 'utf-8'})

    def test_hunk_check_covers_nested_gecko_and_utf8_context(self):
        patch = self.patches/'gecko/native.patch'
        text = ('diff --git a/file b/file\n--- a/file\n+++ b/file\n'
                '@@ -1 +1 @@\n-旧值\n+新值\n')
        patch.write_text(text, encoding='utf-8')
        result = self.check('check-hunks.py')
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        patch.write_text(text.replace('@@ -1 +1 @@', '@@ -1,2 +1 @@'), encoding='utf-8')
        result = self.check('check-hunks.py')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('native.patch', result.stderr)
        self.assertIn('header says 2/1, body has 1/1', result.stderr)

    def test_duplicate_creates_are_checked_within_each_engine(self):
        text = ('diff --git a/shared/file b/shared/file\nnew file mode 100644\n'
                '--- /dev/null\n+++ b/shared/file\n@@ -0,0 +1 @@\n+原生\n')
        (self.patches/'chromium.patch').write_text(text, encoding='utf-8')
        (self.patches/'gecko/native.patch').write_text(text, encoding='utf-8')
        result = self.check('check-duplicate-creates.py')
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertIn('2 file(s) created', result.stdout)
        (self.patches/'gecko/duplicate.patch').write_text(text, encoding='utf-8')
        result = self.check('check-duplicate-creates.py')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('gecko', result.stderr)
        self.assertIn('shared/file', result.stderr)
        self.assertIn('native.patch', result.stderr)
        self.assertIn('duplicate.patch', result.stderr)
        self.assertNotIn('chromium.patch', result.stderr)

    @unittest.skipUnless(os.name == 'posix', 'Execute the actual CI Bash step')
    def test_ci_series_checks_both_engines_and_crlf_markers(self):
        workflow = (ROOT/'.github/workflows/ci.yml').read_text(encoding='utf-8')
        block = workflow.split('      - name: series and files agree\n        run: |\n', 1)[1].split('\n      #', 1)[0]
        script = textwrap.dedent(block).encode()
        def check():
            return subprocess.run(['bash', '-se'], input=script, cwd=self.root,
                                  capture_output=True, timeout=10)
        for directory in (self.patches, self.patches/'gecko'):
            (directory/'series').write_bytes(b'# preserved comments\r\n\r\npolicy.patch! # hot file\r\n')
            (directory/'policy.patch').write_text('owned fixture')
        result = check()
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertIn(b'core/patches/gecko: 1 patches, all accounted for', result.stdout)
        (self.patches/'gecko/policy.patch').unlink()
        result = check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b'listed, not written: core/patches/gecko/policy.patch', result.stdout)
        (self.patches/'gecko/policy.patch').write_text('owned fixture')
        (self.patches/'gecko/unlisted.patch').write_text('owned fixture')
        result = check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b'written, not listed: core/patches/gecko/unlisted.patch', result.stdout)


if __name__ == '__main__':
    unittest.main()
