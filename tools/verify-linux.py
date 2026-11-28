#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Native Linux agent/Secret Service acceptance using existing proxy verifiers.

This verifies the Linux agent, not a Linux Chromium engine or graphical shell.
All data, keyring entries and the DBus session belong to one disposable fixture.
"""
import argparse
import contextlib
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


def session(agent_path, home):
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
        session(agent, args.session_home.resolve())
        return
    with helpers['fixture_home']('fury-linux-') as directory:
        home = Path(directory)
        env = dict(os.environ)
        for name, value in dict(HOME='user', XDG_DATA_HOME='data', XDG_CONFIG_HOME='config',
                                XDG_CACHE_HOME='cache', XDG_RUNTIME_DIR='runtime', TMPDIR='tmp').items():
            path = home / value
            path.mkdir(mode=0o700)
            env[name] = str(path)
        process = subprocess.Popen(['dbus-run-session', '--', sys.executable, str(Path(__file__).resolve()),
            '--agent', str(agent), '--session-home', str(home)], env=env, start_new_session=True)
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
    assert not home.exists()
    print('LINUX_FIXTURE_CLEANUP: PASS (owned DBus/keyring/agent exited; private data/keyring/scratch removed)', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--agent', required=True, type=Path)
    parser.add_argument('--session-home', type=Path, help=argparse.SUPPRESS)
    run(parser.parse_args())
