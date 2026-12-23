#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Windows runtime regression with local proxies, an isolated agent and real core.

python tools/verify-front-proxy.py --agent PATH --core PATH
No provider account, external website, TUN or change to the user's Fury data.
"""

import argparse
import base64
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import select
import shutil
import socket
import socketserver
import sqlite3
import subprocess
import tempfile
import threading
import time


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True
    block_on_close = False


def desktop_config_digest():
    """Hash actual Windows Known Folder preferences, not APPDATA overrides."""
    import ctypes
    folder = ctypes.create_unicode_buffer(32768)
    assert ctypes.windll.shell32.SHGetFolderPathW(None, 0x1a, None, 0, folder) == 0
    root = Path(folder.value) / 'dev.fury.desktop'
    return {name: hashlib.sha256((root/name).read_bytes()).hexdigest() if (root/name).exists() else None
            for name in ('settings.json', '.window-state.json')}


@contextlib.contextmanager
def serve(server):
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield server
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=3)


def origin(ip):
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path.startswith('/fixture-status/'):
                setting = self.path.rsplit('/', 1)[1]
                self.server.check_delay = 8 if setting == 'slow' else 0
                self.server.check_status = 200 if setting == 'slow' else int(setting)
                self.send_response(200)
                self.send_header('Content-Length', '0')
                self.end_headers()
                return
            delay = getattr(self.server, 'check_delay', 0)
            if delay:
                time.sleep(delay)
            check_status = getattr(self.server, 'check_status', 200)
            if check_status != 200:
                body = b'{"error":"CHECKER_PRIVATE_RESPONSE"}'
                self.send_response(check_status)
                self.send_header('Content-Length', str(len(body)))
                self.end_headers()
                with contextlib.suppress(OSError):
                    self.wfile.write(body)
                return
            if self.path.startswith("/browse"):
                body = b"<title>Fury two-hop verified</title><h1>Local proxy chain verified</h1>"
                content_type = "text/html"
            else:
                body = json.dumps({"ip": ip, "country": "US", "timezone": "Etc/UTC"}).encode()
                content_type = "application/json"
            body = getattr(self.server, 'check_body', None) or body
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            self.end_headers()
            with contextlib.suppress(OSError):
                self.wfile.write(body)

        def log_message(self, *args):
            pass

    return Server(("127.0.0.1", 0), Handler)


def proxy(user, password, routes, hide_unauthenticated=False):
    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            client = self.request
            client.settimeout(3)
            head = bytearray()
            try:
                while not head.endswith(b"\r\n\r\n") and len(head) < 16384:
                    part = client.recv(1)
                    if not part:
                        return
                    head.extend(part)
                text = head.decode("ascii")
                expected = base64.b64encode(f"{user}:{password}".encode()).decode()
                headers = {key.lower(): value.strip() for key, value in
                           (line.split(":", 1) for line in text.splitlines()[1:] if ":" in line)}
                if headers.get("proxy-authorization") != f"Basic {expected}":
                    if hide_unauthenticated and "proxy-authorization" not in headers:
                        return
                    client.sendall(b"HTTP/1.1 407 Authentication Required\r\n\r\n")
                    return
                method, target, _ = text.splitlines()[0].split()
                if getattr(self.server, "watch_cookie_bridge", False):
                    # Evidence is boolean only: never retain capability values,
                    # random routes or Cookie bodies, even on a regression.
                    self.server.cookie_bridge_seen |= "x-fury-cookie-bridge" in headers or "gecko-cookies" in target
                if method != "CONNECT" or target not in routes:
                    client.sendall(b"HTTP/1.1 502 Bad Gateway\r\n\r\n")
                    return
                self.server.targets.append(target)
                with socket.create_connection(routes[target], timeout=3) as remote:
                    client.sendall(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    client.settimeout(None)
                    remote.settimeout(None)
                    receiving = [client, remote]
                    while receiving:
                        readable, _, _ = select.select(receiving, [], [], 15)
                        if not readable:
                            return
                        for source in readable:
                            data = source.recv(65536)
                            if getattr(self.server,"watch_cookie_bridge",False):
                                watch = (getattr(self.server,"cookie_bridge_tail",b"")+data).lower()
                                self.server.cookie_bridge_seen |= any(marker in watch for marker in (
                                    b"x-fury-cookie-bridge", b"gecko-cookies", b"bridge_private_", b"bridge_import_private"))
                                self.server.cookie_bridge_tail = watch[-64:]
                            other = remote if source is client else client
                            if not data:
                                with contextlib.suppress(OSError):
                                    other.shutdown(socket.SHUT_WR)
                                receiving.remove(source)
                                continue
                            other.sendall(data)
            except (OSError, UnicodeError, ValueError):
                return

    server = Server(("127.0.0.1", 0), Handler)
    server.targets = []
    return server


def write_all(stream, data):
    """File/socket writes may be short; never wait for a reply to half a frame."""
    remaining = memoryview(data)
    while remaining:
        count = stream.write(remaining)
        if count is None or count <= 0:
            raise OSError("IPC stream closed during request write")
        remaining = remaining[count:]


class Agent:
    def __init__(self, executable, core, home, native_endpoint=False):
        self.env = os.environ.copy()
        self.env.update(FURY_HOME=str(home), FURY_CORE=str(core), FURY_IP_CHECK="http://check.invalid/json")
        tag = hashlib.sha256(str(home).encode("utf-8")).hexdigest()[:8]
        if os.name == "nt":
            self.pipe = "\\\\.\\pipe\\fury-" + tag
        else:
            if native_endpoint:
                self.pipe = str(Path(self.env.get('TMPDIR', '/tmp')) / f'fury-{tag}.sock')
                self.env.pop('FURY_SOCKET', None)
            else:
                self.pipe = str(home / "agent.sock")
                self.env['FURY_SOCKET'] = self.pipe
        self.executable = executable
        self.home = home
        self.process = None
        self.log = None

    def start(self):
        self.log = open(self.home / "runtime.log", "ab")
        self.process = subprocess.Popen([str(self.executable), "serve"], env=self.env,
                                        stdout=self.log, stderr=self.log,
                                        creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise AssertionError("Isolated agent exited before readiness")
            try:
                self.call("status")
                return
            except OSError:
                time.sleep(0.1)
            except AssertionError as error:
                # A just-stopped named-pipe instance can accept the first
                # reconnect and close before the replacement starts serving.
                # Readiness still requires a full actual status response.
                if str(error) != "Agent closed the IPC response":
                    raise
                time.sleep(0.1)
        raise AssertionError("Isolated agent did not become ready")

    @contextlib.contextmanager
    def connect(self):
        if os.name != "nt":
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
                connection.settimeout(60)
                connection.connect(self.pipe)
                with connection.makefile("rwb", buffering=0) as stream:
                    yield stream
            return
        # Match the native client's bounded ERROR_PIPE_BUSY handling. CRT open()
        # maps this expected contention to EINVAL and loses the Windows code.
        import ctypes
        import msvcrt
        from ctypes import wintypes
        kernel = ctypes.WinDLL('kernel32', use_last_error=True)
        kernel.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD,
                                      ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
        kernel.CreateFileW.restype = wintypes.HANDLE
        deadline = time.monotonic() + 5
        while True:
            handle = kernel.CreateFileW(self.pipe, 0xC0000000, 0, None, 3, 0, None)
            if handle != ctypes.c_void_p(-1).value:
                break
            last_error = ctypes.get_last_error()
            if last_error != 231 or time.monotonic() >= deadline:
                raise ctypes.WinError(last_error)
            time.sleep(0.05)
        with os.fdopen(msvcrt.open_osfhandle(handle, os.O_RDWR | os.O_BINARY), "r+b", buffering=0) as stream:
            yield stream

    def call(self, method, params=None, error=False, code=None, not_code=None):
        with self.connect() as stream:
            write_all(stream, (json.dumps({"id": 1, "method": method, "params": params or {}}) + "\n").encode())
            raw = bytearray()
            while not raw.endswith(b"\n"):
                part = stream.read(1)
                if not part:
                    raise AssertionError("Agent closed the IPC response")
                raw.extend(part)
            result = json.loads(raw)
        if error:
            assert result.get("err"), "Expected a rejected operation"
            if code is not None:
                assert result.get('code') == code, f'Expected recovery code {code}, got {result.get("code")}'
            if not_code is not None:
                assert result.get('code') != not_code, f'Unexpected recovery code {not_code}'
            return result["err"]
        assert not_code is None, "not_code is only meaningful for an expected rejection"
        assert "ok" in result, result.get("err", "No IPC result")
        return result["ok"]

    def stop(self):
        try:
            if self.process:
                # A desktop can replace an exited fixture Agent on this same
                # private endpoint. The original PID alone is not its owner.
                with contextlib.suppress(Exception):
                    self.call("agent.shutdown")
                if self.process.poll() is None:
                    try:
                        self.process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        self.process.terminate()
                        self.process.wait(timeout=5)
                deadline = time.monotonic() + 5
                while True:
                    try:
                        # `status` cancels idle shutdown by design. Checking
                        # only the transport must not keep the Agent alive.
                        with self.connect():
                            pass
                    except OSError:
                        break
                    assert time.monotonic() < deadline, "Owned Agent endpoint did not close after shutdown"
                    time.sleep(0.05)
        finally:
            if self.log:
                self.log.close()
                self.log = None


@contextlib.contextmanager
def fixture_core(home, root):
    """Borrow an already verified Gecko tree; reclaim only its owned link."""
    home, root = Path(home).resolve(), Path(root).resolve()
    assert home.is_relative_to(Path(tempfile.gettempdir()).resolve())
    manifest = json.loads((root / 'manifest.json').read_text(encoding='utf-8'))
    version = manifest['version']
    assert version == 'camoufox-159.0-beta.43'
    binary = (root / manifest['executable']).resolve()
    assert binary.is_relative_to(root) and binary.is_file()
    with binary.open('rb') as source:
        assert hashlib.file_digest(source, 'sha256').hexdigest() == manifest['executable_sha256']
    parent = home / 'core-versions'
    parent.mkdir(exist_ok=True)
    link = parent / version
    assert not link.exists() and link.parent.resolve() == parent.resolve()
    if os.name == 'nt':
        subprocess.run(['cmd', '/d', '/c', 'mklink', '/J', str(link), str(root)],
                       check=True, capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
    else:
        link.symlink_to(root, target_is_directory=True)
    try:
        assert link.resolve() == root
        yield manifest
    finally:
        assert link.parent.resolve().is_relative_to(home) and link.resolve() == root
        if os.name == 'nt':
            import stat
            assert os.lstat(link).st_reparse_tag == stat.IO_REPARSE_TAG_MOUNT_POINT
            os.rmdir(link)
        else:
            assert link.is_symlink()
            link.unlink()
        assert binary.is_file() and not link.exists(), 'Reusable core retained; owned link released'


@contextlib.contextmanager
def fixture_home(prefix, *, parent=None):
    """Browser descendants may release database handles after their parent exits."""
    root = Path(parent or tempfile.gettempdir()).resolve()
    native_root = str(root)
    if os.name == 'nt' and not native_root.startswith('\\\\?\\'):
        native_root = '\\\\?\\UNC\\' + native_root[2:] if native_root.startswith('\\\\') else '\\\\?\\' + native_root
    # Gecko extension databases can exceed MAX_PATH. Only the cleanup owner
    # needs the extended form; subprocesses keep the ordinary absolute path.
    temp = tempfile.TemporaryDirectory(prefix=prefix, dir=native_root)
    target = root / Path(temp.name).name
    assert target.parent == root and target.name.startswith(prefix), 'Cleanup stays inside the task-owned temporary directory'
    try:
        yield str(target)
    finally:
        # WebView can flush its DIPS/LevelDB stores after the window is gone.
        # Keep reclamation bounded, but allow up to ten seconds for that owner
        # to release handles rather than abandoning a successful native run.
        for attempt in range(50):
            try:
                temp.cleanup()
                break
            except OSError:
                if attempt == 49:
                    raise
                time.sleep(0.2)


def _windows_webview_profile(profile, owner_pid):
    profile = Path(profile).resolve()
    temp_root = Path(tempfile.gettempdir()).resolve()
    if os.name != 'nt' or profile.name != 'webview' or not profile.is_relative_to(temp_root):
        raise AssertionError('Expected a temporary Windows WebView profile')
    if not profile.relative_to(temp_root).parts[0].startswith('fury-'):
        raise AssertionError('Only task-owned Fury fixture profiles may be reclaimed')
    if type(owner_pid) is not int or owner_pid <= 0:
        raise AssertionError('An exact native fixture owner is required')
    return profile


def close_windows_desktop(app, profile):
    """Reap this launch before its WebView directory can be reused."""
    profile = _windows_webview_profile(profile, app.pid)
    if app.poll() is None:
        try:
            subprocess.run([
                shutil.which('pwsh') or 'powershell', '-NoProfile', '-Command',
                f'$app=Get-Process -Id {app.pid} -ErrorAction SilentlyContinue; '
                'if ($app) { $app.CloseMainWindow() | Out-Null }',
            ], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                creationflags=subprocess.CREATE_NO_WINDOW, timeout=8, check=True)
        except (OSError, subprocess.SubprocessError) as error:
            # A timed-out command may already have delivered the close request.
            print('Desktop close request failed:', type(error).__name__, flush=True)
        try:
            app.wait(timeout=12)
        except subprocess.TimeoutExpired:
            if app.poll() is None:
                app.terminate()
            app.wait(timeout=8)
    wait_windows_webview_exit(profile, app.pid)


def wait_windows_webview_exit(profile, owner_pid):
    """Wait for the exact owned WebView profile, not every desktop WebView."""
    profile = _windows_webview_profile(profile, owner_pid)
    script=r'''
$ErrorActionPreference='Stop'
$Profile=[IO.Path]::GetFullPath($env:FURY_FIXTURE_WEBVIEW_PROFILE).TrimEnd('\')
$Owner=[uint32]::Parse($env:FURY_FIXTURE_WEBVIEW_OWNER)
$directories=@($Profile,(Join-Path $Profile 'EBWebView'))
function OwnsDirectory([string]$CommandLine) {
    if (!$CommandLine) { return $false }
    $match=[regex]::Match($CommandLine,'(?i)(?:^|\s)--user-data-dir=(?:"([^\"]+)"|([^\s"]+))(?=\s|$)')
    if (!$match.Success) { return $false }
    $value=if($match.Groups[1].Success){$match.Groups[1].Value}else{$match.Groups[2].Value}
    try { $value=[IO.Path]::GetFullPath($value).TrimEnd('\') } catch { return $false }
    return $directories -icontains $value
}
function Owned {
    @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
        Where-Object { OwnsDirectory $_.CommandLine })
}
$deadline=[DateTime]::UtcNow.AddSeconds(25)
do {
    $remaining=Owned
    if (!$remaining.Count) { exit 0 }
    Start-Sleep -Milliseconds 250
} while ([DateTime]::UtcNow -lt $deadline)
$root=@($remaining | Where-Object { $_.ParentProcessId -eq $Owner })
if (!$root.Count) { throw 'Owned WebView parent identity changed; retained for inspection' }
foreach ($candidate in $remaining) {
    $live=Get-CimInstance Win32_Process -Filter ('ProcessId='+$candidate.ProcessId)
    if ($live -and $live.CreationDate -eq $candidate.CreationDate -and
        $live.CommandLine -eq $candidate.CommandLine) {
        Stop-Process -Id $live.ProcessId -ErrorAction SilentlyContinue
    }
}
$deadline=[DateTime]::UtcNow.AddSeconds(8)
while ((Owned).Count -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 200 }
if ((Owned).Count) { throw 'Task-owned WebView did not release its profile' }
'''
    # -Command's trailing words are script text, not param-block bindings.
    # Pass only these two non-secret fixture identities in the child environment.
    subprocess.run(["pwsh","-NoProfile","-Command",script],
        env={**os.environ,'FURY_FIXTURE_WEBVIEW_PROFILE':str(profile),'FURY_FIXTURE_WEBVIEW_OWNER':str(owner_pid)},
        check=True,timeout=45,capture_output=True,creationflags=subprocess.CREATE_NO_WINDOW)


def verify_startup(executable,core):
    """Real process checks: a duplicate never opens data; a cold race has one owner."""
    with fixture_home('fury-startup-') as name:
        root=Path(name)
        blocked=root/'locked'
        blocked.mkdir()
        marker=blocked/'fury.db'
        marker.write_bytes(b'UNCHANGED_NOT_SQLITE_FIXTURE')
        client=Agent(executable,core,blocked)
        with (blocked/'agent.lock').open('w+b') as lease:
            lease.write(b'0')
            lease.flush()
            lease.seek(0)
            if os.name=='nt':
                import msvcrt
                msvcrt.locking(lease.fileno(),msvcrt.LK_NBLCK,1)
            else:
                import fcntl
                fcntl.flock(lease,fcntl.LOCK_EX|fcntl.LOCK_NB)
            rejected=subprocess.run([str(executable),'serve'],env=client.env,capture_output=True,
                creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0),timeout=12)
            assert rejected.returncode!=0 and b'another fury-agent' in rejected.stderr,'Duplicate exits before SQLite/vault/job initialization'
            assert marker.read_bytes()==b'UNCHANGED_NOT_SQLITE_FIXTURE'
        home=root/'cold'
        home.mkdir()
        client=Agent(executable,core,home)
        processes=[]
        try:
            for _ in range(8):
                processes.append(subprocess.Popen([str(executable),'serve'],env=client.env,
                    stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,
                    creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0)))
            deadline=time.monotonic()+20
            while True:
                live=[p for p in processes if p.poll() is None]
                try:
                    ready=client.call('status')
                except (OSError,AssertionError):
                    ready=None
                if ready and len(live)==1:
                    break
                assert time.monotonic()<deadline,'Concurrent cold start has exactly one real ready daemon'
                time.sleep(.05)
            assert not ready['running']
            for process in processes:
                if process is live[0]:
                    continue
                assert process.returncode!=0 and b'another fury-agent' in process.stderr.read()
            assert client.call('agent.shutdown').get('stopping')
            assert live[0].wait(timeout=10)==0
            client.start()
            assert not client.call('status')['running']
            client.stop()
            for failed_body in (False, True):
                client.start()
                client.call('agent.shutdown')
                client.process.wait(timeout=8)
                replacement=Agent(executable,core,home)
                try:
                    replacement.start()
                    try:
                        if failed_body:
                            raise RuntimeError('Intentional fixture body failure')
                    finally:
                        client.stop()
                        replacement.process.wait(timeout=8)
                except RuntimeError as error:
                    assert failed_body and str(error)=='Intentional fixture body failure'
                finally:
                    replacement.stop()
                    client.stop()
            print('AGENT_REPLACEMENT_TEARDOWN: PASS (actual private-endpoint replacement exits after success and body failure; shutdown wait sends no status)',flush=True)
            print('AGENT_STARTUP_RUNTIME: PASS (locked invalid database untouched; eight cold starts/one daemon; duplicate exits; ordinary shutdown and stale-lock restart)',flush=True)
        finally:
            client.stop()
            for process in processes:
                if process.poll() is None:
                    process.terminate()
                process.wait(timeout=8)
                process.stderr.close()
    assert not root.exists()


def run(args):
    assert os.name == "nt", "This runtime check exercises the Windows named-pipe boundary"
    verify_startup(args.agent.resolve(),args.core.resolve())
    with fixture_home(prefix="fury-front-proxy-") as name, contextlib.ExitStack() as stack:
        home = Path(name)
        a = stack.enter_context(serve(origin("198.51.100.24")))
        b = stack.enter_context(serve(origin("203.0.113.42")))
        exit_proxy = stack.enter_context(serve(proxy("exit-user", "exit-password", {"check.invalid:80": b.server_address})))
        exit_name = f"exit.invalid:{exit_proxy.server_address[1]}"
        front = stack.enter_context(serve(proxy("front-user", "front-password", {exit_name: exit_proxy.server_address, "check.invalid:80": a.server_address})))
        agent = Agent(args.agent.resolve(), args.core.resolve(), home)
        profile_id = None
        try:
            agent.start()
            assert not agent.call("network.front_proxy.get")["enabled"]
            config = {"enabled": True, "kind": "http", "host": "127.0.0.1", "port": front.server_address[1],
                      "username": "front-user", "password": "front-password", "clear_auth": False}
            saved = agent.call("network.front_proxy.set", config)
            assert saved["enabled"] and saved["has_password"] and "password" not in saved
            with contextlib.closing(sqlite3.connect(home / "fury.db")) as db:
                cipher = db.execute("SELECT value FROM agent_settings WHERE key='front_proxy'").fetchone()[0]
                assert cipher.startswith("fury:v1:") and "front-password" not in cipher
            agent.stop()
            agent.start()
            assert agent.call("network.front_proxy.get")["enabled"]
            print("PASS encrypted settings survive an independent agent restart; password is redacted")

            front_test = agent.call("network.front_proxy.test", config)
            assert front_test["ip"] == "198.51.100.24"
            before_test = agent.call('network.front_proxy.get')
            for status in [429, 403, 502]:
                a.check_status = status
                limited = agent.call('network.front_proxy.test', config)
                assert not limited['ok'] and limited['proxy_ok'] and limited['checker_status'] == status
                assert limited.get('ip') is None
                assert 'CHECKER_PRIVATE_RESPONSE' not in json.dumps(limited)
            a.check_status = 200
            a.check_body = b'{"message":"CHECKER_PRIVATE_RESPONSE"}'
            no_ip = agent.call('network.front_proxy.test', config)
            assert not no_ip['ok'] and no_ip['proxy_ok'] and no_ip['error_code'] == 'noIp'
            assert 'CHECKER_PRIVATE_RESPONSE' not in json.dumps(no_ip)
            a.check_body = b'x' * (64 * 1024 + 1)
            oversized = agent.call('network.front_proxy.test', config)
            assert oversized['proxy_ok'] and oversized['error_code'] == 'responseTooLarge'
            a.check_body = None
            a.check_delay = 8
            start = time.monotonic()
            timed_out = agent.call('network.front_proxy.test', config)
            assert not timed_out['ok'] and timed_out['error_code'] == 'timedOut'
            assert time.monotonic() - start < 6.5, 'The entire front-hop test has one deadline'
            a.check_delay = 0
            assert agent.call('network.front_proxy.get') == before_test, 'Testing must not save the draft'
            assert agent.call('network.front_proxy.test', config)['ok']
            wrong_front = agent.call('network.front_proxy.test', {**config, 'password': 'wrong-front-password'})
            assert not wrong_front['ok'] and not wrong_front['proxy_ok'], 'A local relay error is not a checker response'
            assert wrong_front['error_code'] == 'authenticationFailed'
            assert 'checker_status' not in wrong_front, 'Only a real checker reply has a checker HTTP status'
            print('PASS checker 429/403/502, missing IP, 64KiB limit and 6-second deadline; read-only and recoverable')
            exit_url = f"http://exit-user:exit-password@{exit_name}"
            checked = agent.call("proxies.check", {"url": exit_url})
            assert checked["ok"] and checked["ip"] == "203.0.113.42"
            assert exit_name in front.targets and "check.invalid:80" in exit_proxy.targets
            sniffed = agent.call("proxies.sniff", {"host": "exit.invalid", "port": exit_proxy.server_address[1]})
            assert sniffed["kind"] == "http"
            diagnosis = agent.call("proxies.diagnose", {"url": exit_url})
            assert diagnosis["ok"] and diagnosis["exit"]["ip"] == "203.0.113.42"
            print("PASS front-only and two-hop checks report different final exits; exit DNS is remote")

            invalid = {**config, "port": 0}
            agent.call("network.front_proxy.set", invalid, error=True)
            assert agent.call("network.front_proxy.get")["port"] == config["port"]
            before = len(exit_proxy.targets)
            agent.call("network.front_proxy.set", {**config, "password": "wrong-front-password"})
            failed = agent.call("proxies.check", {"url": exit_url})
            assert not failed["ok"] and len(exit_proxy.targets) == before
            agent.call("network.front_proxy.set", config)
            print("PASS invalid settings are atomic and front authentication failure never contacts the exit")

            proxy_id = agent.call("proxies.upsert", {
                "id": "", "name": "Local exit fixture", "kind": "http", "host": "exit.invalid",
                "port": exit_proxy.server_address[1], "username": "exit-user", "password": "exit-password",
                "last_country": None, "last_ip": None, "last_timezone": None, "last_location": None,
                "rotate_url": "http://check.invalid/rotate", "checker_url": None,
            })["id"]
            before = len(exit_proxy.targets)
            assert agent.call("proxies.rotate", {"id": proxy_id})["ok"]
            assert len(exit_proxy.targets) > before
            print("PASS import protocol detection, diagnosis and rotation all use the same two-hop route")
            persona = next(p for p in agent.call("personas.list") if p["os"].startswith("Windows "))
            profile_id = agent.call("profiles.upsert", {
                "id": "", "project_id": None, "name": "Local chain regression", "notes": "", "tags": [],
                "status": "", "persona_id": persona["id"], "fp_seed": 17, "proxy": None, "proxy_id": proxy_id,
                "timezone": "Etc/UTC", "languages": None, "overrides": {},
                "start_urls": ["http://check.invalid/browse"], "allow_no_proxy": False, "last_opened_at": None,
            })["id"]
            started = agent.call("profile.launch", {"id": profile_id, "cdp": True, "background": True})
            assert started.get("ws_endpoint"), "Browser launch did not return a CDP endpoint"
            agent.call("network.front_proxy.set", {**config, "enabled": False}, error=True)
            saved_proxy = next(p for p in agent.call("proxies.list") if p["id"] == proxy_id)
            assert "Close profiles" in agent.call("proxies.upsert", {**saved_proxy, "name": "Changed while running"}, error=True, code="ux.runningProtected")
            assert "Close profiles" in agent.call("proxies.rotate", {"id": proxy_id}, error=True, code="ux.runningProtected")
            agent.call("proxies.delete", {"id": proxy_id}, error=True, code="ux.deleteProtected")
            assert agent.call("proxies.get", {"id": proxy_id})["id"] == proxy_id, "Protected deletion retains the saved proxy"
            running_profile = next(p for p in agent.call("profiles.list") if p["id"] == profile_id)
            assert "Close the profile" in agent.call("profiles.upsert", {**running_profile, "proxy": None, "proxy_id": None}, error=True, code="ux.closeProfileBeforeBinding")
            print("PASS real running profile blocks proxy edits, rotation, deletion and rebinding at IPC")
            # Exercise a navigation, rather than depending on the startup tab
            # selected by a cold Chromium instance for its CDP connection.
            agent.call("page.navigate", {"id": profile_id, "url": "http://check.invalid/browse"})
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                page = agent.call("page.read", {"id": profile_id})
                if "Fury two-hop verified" in json.dumps(page):
                    break
                time.sleep(0.2)
            else:
                print("FIXTURE_PAGE", json.dumps({k: page.get(k) for k in ('url', 'title', 'text')})[:800])
                raise AssertionError("The real browser did not load through both proxies")
            agent.call("profile.stop", {"id": profile_id})
            profile_id = None
            agent.call("network.front_proxy.set", {**config, "enabled": False})
            assert not agent.call("network.front_proxy.get")["enabled"]
            print("PASS real Chromium page loads through both hops; route changes are blocked until the browser closes")
            print("FRONT_PROXY_RUNTIME: PASS (isolated local fixtures only)")
        finally:
            if profile_id:
                with contextlib.suppress(Exception):
                    agent.call("profile.stop", {"id": profile_id})
            agent.stop()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    run(parser.parse_args())
