#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Deterministic TLS ingress, SDK transaction and native Java boundary regressions."""
import contextlib
import base64
import collections
import datetime
import hashlib
import http.client
import http.server
import ipaddress
import json
import os
from pathlib import Path
import runpy
import socket
import ssl
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch
import zipfile

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.x509.oid import NameOID

HERE = Path(__file__).resolve().parent
gateway = runpy.run_path(str(HERE / "mobile-gateway.py"))
sdk = runpy.run_path(str(HERE / "android-sdk.py"))
TOKEN = "ab" * 32


def certificate(root):
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "Fury local acceptance")])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
            .serial_number(x509.random_serial_number()).not_valid_before(now - datetime.timedelta(minutes=5))
            .not_valid_after(now + datetime.timedelta(days=2))
            .add_extension(x509.SubjectAlternativeName([x509.IPAddress(ipaddress.ip_address("127.0.0.1")),
                                                       x509.IPAddress(ipaddress.ip_address("10.0.2.2"))]), critical=False)
            .sign(key, hashes.SHA256()))
    (root / "cert.pem").write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    (root / "key.pem").write_bytes(key.private_bytes(serialization.Encoding.PEM,
        serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    (root / "key.pem").chmod(0o600)
    return root / "cert.pem", root / "key.pem", cert.fingerprint(hashes.SHA256()).hex()


@contextlib.contextmanager
def serving(server):
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield server
    finally:
        server.shutdown(); server.server_close(); thread.join(timeout=5)


class Upstream(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *_): pass
    def do_GET(self): self.answer()
    def do_POST(self): self.answer()
    def answer(self):
        self.server.calls.append((self.command, self.path, dict(self.headers)))
        if self.command == "POST":
            self.rfile.read(int(self.headers.get("Content-Length", "0")))
            delay = getattr(self.server, "start_delay", None)
            if delay is None or self.path != "/v1/devices/device-1/start":
                self.close_connection = True
                return
            time.sleep(delay)
            status, data = 202, b'{"ok":true,"data":{"state":"starting"}}'
        else:
            status, data = 200, b'{"ok":true,"data":[]}'
        self.send_response(status); self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)


class MobileGatewayTests(unittest.TestCase):
    def setUp(self):
        self.stack = contextlib.ExitStack()
        self.root = Path(self.stack.enter_context(tempfile.TemporaryDirectory(prefix="fury-mobile-test-")))
        cert, key, _ = certificate(self.root)
        self.context = ssl.create_default_context(cafile=str(cert))
        self.upstream = self.stack.enter_context(serving(http.server.ThreadingHTTPServer(("127.0.0.1", 0), Upstream)))
        self.upstream.calls = []
        self.gateway = gateway["Gateway"](("127.0.0.1", 0), gateway["tls_context"](cert, key), "", self.upstream.server_port)
        self.gateway.authority = f"127.0.0.1:{self.gateway.server_port}"
        self.stack.enter_context(serving(self.gateway))
        self.addCleanup(self.stack.close)

    def request(self, method="GET", target="/v1/identity", timeout=3, **headers):
        connection = http.client.HTTPSConnection("127.0.0.1", self.gateway.server_port, context=self.context, timeout=timeout)
        try:
            connection.request(method, target, body="{}" if method == "POST" else None,
                headers={"Authorization": "Bearer " + TOKEN, "Host":self.gateway.authority, **headers})
            reply = connection.getresponse(); data = reply.read()
            return reply.status, json.loads(data)
        finally:
            connection.close()

    def test_https_forwarding_and_unchanged_loopback_host(self):
        self.assertEqual(self.request()[0], 200)
        self.assertEqual(len(self.upstream.calls), 1)
        self.assertEqual(self.upstream.calls[0][2]["Host"], f"127.0.0.1:{self.upstream.server_port}")
        self.assertNotIn("X-Forwarded-Host", self.upstream.calls[0][2])

    def test_device_start_waits_for_preflight_and_forwards_exactly_once(self):
        self.upstream.start_delay = 31
        version = '"' + 'ab' * 32 + '"'
        code, reply = self.request("POST", "/v1/devices/device-1/start", timeout=40,
            **{"If-Match": version, "Idempotency-Key": "slow-device-start"})
        self.assertEqual(code, 202)
        self.assertEqual(reply, {"ok": True, "data": {"state": "starting"}})
        self.assertEqual(len(self.upstream.calls), 1)
        self.assertEqual(self.upstream.calls[0][2]["If-Match"], version)
        self.assertEqual(self.upstream.calls[0][2]["Idempotency-Key"], "slow-device-start")
        self.assertEqual(self.request()[0], 200)

    def test_origin_host_and_non_management_routes_do_not_reach_agent(self):
        self.assertEqual(self.request(Origin="https://example.test")[0], 403)
        self.assertEqual(self.request(Host="other.example")[0], 403)
        for path in ["/v1/ipc", "/v1/proxies", "/v1/profiles/x", "/v1/tasks/x/execute", "/v1/profiles/x/health/run", "https://other/v1/identity"]:
            self.assertEqual(self.request(target=path)[0], 404)
        self.assertEqual(self.upstream.calls, [])

    def test_post_is_forwarded_once_even_when_response_is_lost(self):
        code, body = self.request("POST", "/v1/profiles/x/start", **{"Idempotency-Key": "test-one"})
        self.assertEqual(code, 502)
        self.assertIn("unconfirmed", body["code"])
        self.assertEqual(len(self.upstream.calls), 1)
        self.assertEqual(self.upstream.calls[0][2]["Idempotency-Key"], "test-one")

    def test_device_scope_routes_forward_versions_but_keep_desktop_actions_closed(self):
        self.assertEqual(self.request(target="/v1/devices?search=phone")[0],200)
        version='"'+'ab'*32+'"'
        code,body=self.request("POST","/v1/devices/device-1/start",**{"If-Match":version,"Idempotency-Key":"device-start"})
        self.assertEqual(code,502)
        self.assertIn("unconfirmed",body["code"])
        self.assertEqual(self.upstream.calls[-1][2]["If-Match"],version)
        self.assertEqual(len(self.upstream.calls),2)
        for method,path in [("POST","/v1/devices"),("DELETE","/v1/devices/device-1"),("POST","/v1/devices/device-1/call"),
            ("GET","/v1/devices/device-1/screen"),("POST","/v1/devices/device-1/install"),("POST","/v1/devices/device-1/recover")]:
            self.assertEqual(self.request(method,path)[0],404)
        self.assertEqual(len(self.upstream.calls),2)

    def test_framing_limits_and_missing_token(self):
        self.assertEqual(self.request(Authorization="Bearer bad")[0], 401)
        self.assertEqual(self.request(**{"Content-Length": "1048577"})[0], 413)
        self.assertEqual(self.request(**{"Transfer-Encoding": "chunked"})[0], 400)
        self.assertEqual(self.upstream.calls, [])

    def test_stalled_tls_handshake_does_not_stop_accept_loop(self):
        with socket.create_connection(("127.0.0.1", self.gateway.server_port), timeout=2):
            self.assertEqual(self.request()[0], 200)

    def test_plain_http_does_not_reach_agent(self):
        with socket.create_connection(("127.0.0.1", self.gateway.server_port), timeout=2) as connection:
            connection.sendall(b"GET /v1/identity HTTP/1.1\r\nHost: x\r\n\r\n")
            try: self.assertEqual(connection.recv(1024), b"")
            except ConnectionResetError: pass
        self.assertEqual(self.upstream.calls, [])

    def test_full_chain_tls_and_cli_leaf_fingerprint(self):
        cert=self.root/"cert.pem";key=self.root/"key.pem";chain=self.root/"fullchain.pem"
        chain.write_bytes(cert.read_bytes()+cert.read_bytes())
        expected=x509.load_pem_x509_certificate(cert.read_bytes()).fingerprint(hashes.SHA256()).hex()
        # The occupied owned port makes the actual CLI exit after its startup
        # fingerprint, without leaving another server or blocking on stdout.
        result=subprocess.run([sys.executable,str(HERE/"mobile-gateway.py"),"--bind","127.0.0.1",
            "--port",str(self.gateway.server_port),"--authority",self.gateway.authority,
            "--api-port",str(self.upstream.server_port),"--cert",str(chain),"--key",str(key)],
            capture_output=True,timeout=5)
        self.assertNotEqual(result.returncode,0)
        self.assertEqual(result.stdout.splitlines(),[("TLS_SHA256="+expected).encode("ascii")])
        original=self.gateway
        with serving(gateway["Gateway"](("127.0.0.1",0),gateway["tls_context"](chain,key),"",self.upstream.server_port)) as chained:
            try:
                self.gateway=chained;chained.authority=f"127.0.0.1:{chained.server_port}"
                self.assertEqual(self.request()[0],200)
            finally:self.gateway=original


class SdkTransactionTests(unittest.TestCase):
    def test_edited_local_receipt_does_not_replace_runtime_pins(self):
        with tempfile.TemporaryDirectory(prefix="fury-sdk-test-") as temporary:
            root=Path(temporary);runtime=sdk["RUNTIME"]["adb-linux"]
            installed=root/runtime["destination"];installed.mkdir()
            (installed/"adb").write_bytes(b"changed executable")
            (installed/"fury-package.json").write_text(json.dumps({"sha1":runtime["sha1"],"required":["adb"],
                "required_sha256":{"adb":hashlib.sha256(b"changed executable").hexdigest()}}))
            with patch.object(sdk["urllib"].request,"urlopen",side_effect=AssertionError("No download during cache validation")):
                with self.assertRaisesRegex(RuntimeError,"Existing unverified SDK directory preserved"):
                    sdk["install"](root,"adb-linux")
            self.assertEqual((installed/"adb").read_bytes(),b"changed executable")

    def install(self, entry, expected_error=False, corrupt=False, low_disk=False):
        with tempfile.TemporaryDirectory(prefix="fury-sdk-test-") as temporary:
            root = Path(temporary); cache = root / ".fury-downloads"; cache.mkdir()
            retained=root/"platforms/android-34/android.jar"
            retained.parent.mkdir(parents=True);retained.write_bytes(b"previous installed image")
            archive = cache / "fixture.zip"
            with zipfile.ZipFile(archive, "w") as package: package.writestr(entry, b"fixture")
            previous = sdk["PACKAGES"]["platform"]
            sdk["PACKAGES"]["platform"] = ("platforms/android-35", "android-35", "fixture.zip", archive.stat().st_size,
                hashlib.sha1(archive.read_bytes()).hexdigest())
            try:
                if expected_error:
                    disk=sdk["shutil"].disk_usage(root)
                    with patch.object(sdk["shutil"],"disk_usage",return_value=disk._replace(free=0)) if low_disk else contextlib.nullcontext():
                        with self.assertRaises(RuntimeError): sdk["install"](root,"platform")
                    self.assertFalse((root / "platforms/android-35").exists())
                else:
                    record = sdk["install"](root,"platform")
                    self.assertEqual(record, sdk["install"](root,"platform"))
                    if corrupt:
                        installed=root/"platforms/android-35/android.jar"
                        installed.write_bytes(b"corrupted")
                        with self.assertRaises(RuntimeError): sdk["install"](root,"platform")
                        self.assertEqual(installed.read_bytes(),b"corrupted", "Corrupt cache preserved for explicit recovery")
                self.assertEqual(list(root.glob(".fury-sdk-stage-*")), [])
                self.assertFalse(archive.with_suffix(".partial").exists())
                self.assertEqual(retained.read_bytes(),b"previous installed image")
            finally: sdk["PACKAGES"]["platform"] = previous

    def test_success_and_cache_reuse(self): self.install("android-35/android.jar")
    def test_missing_files_do_not_publish_a_partial_install(self): self.install("android-35/not-android.jar", True)
    def test_traversal_is_rejected_before_extract(self): self.install("../outside", True)
    def test_corrupt_cached_package_never_silently_passes(self): self.install("android-35/android.jar",corrupt=True)
    def test_low_disk_preserves_installed_images_and_cache(self): self.install("android-35/android.jar",True,low_disk=True)

    def test_interrupted_download_removes_partial_and_preserves_cache(self):
        with tempfile.TemporaryDirectory(prefix="fury-sdk-test-") as temporary:
            root=Path(temporary);cache=root/".fury-downloads";cache.mkdir()
            archive=cache/"fixture.zip";archive.write_bytes(b"retained archive")
            previous=sdk["PACKAGES"]["platform"]
            sdk["PACKAGES"]["platform"]=("platforms/android-35","android-35","fixture.zip",100,"0"*40)
            try:
                with patch.object(sdk["urllib"].request,"urlopen",side_effect=KeyboardInterrupt):
                    with self.assertRaises(KeyboardInterrupt):sdk["install"](root,"platform")
                self.assertEqual(archive.read_bytes(),b"retained archive")
                self.assertFalse(archive.with_suffix(".partial").exists())
                self.assertFalse((root/"platforms/android-35").exists())
                self.assertEqual(list(root.glob(".fury-sdk-stage-*")),[])
            finally:sdk["PACKAGES"]["platform"]=previous


class AndroidNetworkTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.network = runpy.run_path(str(HERE / "verify-android-network.py"))

    def test_arp_reply_and_non_gateway_requests(self):
        mac = bytes.fromhex("525400123456")
        source = socket.inet_aton("10.0.2.15")
        gateway_ip = socket.inet_aton("10.0.2.2")
        request = (b"\xff" * 6 + mac + b"\x08\x06" + bytes.fromhex("0001080006040001") +
                   mac + source + b"\0" * 6 + gateway_ip)
        counts = collections.Counter()
        reply = self.network["inspect_frame"](request, counts, 5300)
        self.assertEqual(reply[:6], mac)
        self.assertEqual(reply[20:22], b"\0\x02")
        self.assertEqual(reply[28:32], gateway_ip)
        self.assertEqual(reply[32:42], mac + source)
        self.assertEqual(counts["arp_answered"], 1)
        self.assertIsNone(self.network["inspect_frame"](request[:-4] + socket.inet_aton("10.0.2.99"), counts, 5300))

    def test_dns_and_ipv6_observations_require_the_actual_payload(self):
        counts = collections.Counter()
        ethernet = b"\0" * 12 + b"\x08\x00"
        ipv4 = bytearray(20)
        ipv4[0] = 0x45
        ipv4[9] = 17
        query = self.network["DNS_QUERY"]
        frame = ethernet + ipv4 + struct.pack("!HHHH", 40000, 5300, 8 + len(query), 0) + query
        self.network["inspect_frame"](frame, counts, 5300)
        self.assertEqual(counts["owned_dns"], 1)
        self.network["inspect_frame"](frame[:-1], counts, 5300)
        self.assertEqual(counts["owned_dns"], 1)
        ipv6 = bytearray(40)
        ipv6[0] = 0x60
        ipv6[6] = 58
        self.network["inspect_frame"](b"\0" * 12 + b"\x86\xdd" + ipv6 + b"\x80" + b"\0" * 7, counts, 5300)
        self.assertEqual(counts["ipv6_echo"], 1)
        with self.assertRaises(ValueError):
            self.network["inspect_frame"](b"short", counts, 5300)

    def test_socket_fragmentation_invalid_lengths_and_early_disconnect_cleanup(self):
        for payload, expected in ((b"\0\0\0\x0d", "size"), (b"\0\x01\0\x01", "size"),
                                  (b"\0\0", "Truncated"), (b"", None)):
            with self.subTest(payload=payload):
                with self.network["EthernetSink"](5300) as sink:
                    with socket.create_connection(("127.0.0.1", sink.port), timeout=2) as connection:
                        for byte in payload:
                            connection.sendall(bytes([byte]))
                        if expected == "size":
                            self.assertEqual(connection.recv(1), b"")
                    sink.thread.join(timeout=2)
                    self.assertFalse(sink.thread.is_alive())
                    _, errors = sink.snapshot()
                    if expected:
                        self.assertEqual(len(errors), 1)
                        self.assertIn(expected, errors[0])
                    else:
                        self.assertEqual(errors, [])
                self.assertEqual(sink.listener.fileno(), -1)
                # TCP TIME_WAIT can retain this port after both sockets close.
                with socket.socket() as observer:
                    observer.settimeout(2)
                    self.assertNotEqual(observer.connect_ex(("127.0.0.1", sink.port)), 0)

    def test_worker_reclaimed_before_connection_and_on_callback_failure(self):
        with self.network["EthernetSink"](5300) as sink:
            pass
        self.assertFalse(sink.thread.is_alive())
        with self.assertRaisesRegex(RuntimeError, "owned failure"):
            with self.network["EthernetSink"](5300) as sink:
                raise RuntimeError("owned failure")
        self.assertFalse(sink.thread.is_alive())

    def test_proxy_fixture_keeps_reply_alive_after_client_half_close(self):
        helpers=self.network["driver"]["helpers"]
        with serving(http.server.ThreadingHTTPServer(("127.0.0.1",0),self.network["Origin"])) as origin:
            origin.hits=0
            with helpers["serve"](helpers["proxy"]("fixture-user","fixture-pass",{"203.0.113.81:80":origin.server_address})) as proxy:
                with socket.create_connection(proxy.server_address,timeout=3) as connection:
                    token=base64.b64encode(b"fixture-user:fixture-pass").decode()
                    connection.sendall(f"CONNECT 203.0.113.81:80 HTTP/1.1\r\nProxy-Authorization: Basic {token}\r\n\r\n".encode())
                    header=b""
                    while not header.endswith(b"\r\n\r\n"):header+=connection.recv(1)
                    self.assertIn(b"200",header)
                    connection.sendall(b"GET /probe HTTP/1.0\r\n\r\n");connection.shutdown(socket.SHUT_WR)
                    data=b""
                    while chunk:=connection.recv(65536):data+=chunk
                    self.assertIn(self.network["MARKER"],data)
                    self.assertEqual(origin.hits,1)


class JavaPolicyTests(unittest.TestCase):
    def java_test(self,sources,main):
        java = Path(os.environ["JAVA_HOME"]) / "bin"
        suffix = ".exe" if os.name == "nt" else ""
        with tempfile.TemporaryDirectory(prefix="fury-mobile-java-test-") as output:
            subprocess.run([str(java / ("javac"+suffix)),"-encoding","UTF-8","-d",output,
                *[str(HERE.parent/"mobile"/source) for source in sources]],check=True)
            subprocess.run([str(java / ("java"+suffix)),"-cp",output,main],check=True)
    def test_native_connection_policy(self):
        self.java_test(["src/org/furybrowser/manager/ApiPolicy.java","test/org/furybrowser/manager/ApiPolicyTest.java"],"org.furybrowser.manager.ApiPolicyTest")
    def test_unicode_input_protocol(self):
        self.java_test(["input/src/org/furybrowser/input/InputProtocol.java","input/test/org/furybrowser/input/InputProtocolTest.java"],"org.furybrowser.input.InputProtocolTest")


if __name__ == "__main__":
    unittest.main(verbosity=2)
