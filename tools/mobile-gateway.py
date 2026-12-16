#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Explicit TLS ingress for Fury's unchanged, scoped loopback API.

No token registry, IPC dispatcher or shell execution lives in this process.
Operators supply a certificate/key and an explicit listen address/authority.
"""
import argparse
import hashlib
import http.client
import http.server
import json
from pathlib import Path
import re
import ssl
import threading
from urllib.parse import urlsplit

MAX_BODY = 1024 * 1024
MAX_REPLY = 8 * MAX_BODY
ID = r"[A-Za-z0-9_.-]{1,128}"
ROUTES = {
    "GET": re.compile(rf"/v1/(identity|profiles|devices|tasks|profiles/{ID}/health)\Z"),
    "POST": re.compile(rf"/v1/((profiles|devices)/{ID}/(start|stop)|tasks/{ID}/cancel)\Z"),
}


def allowed_route(method, target):
    parsed = urlsplit(target)
    return (not parsed.scheme and not parsed.netloc and not parsed.fragment
            and method in ROUTES and ROUTES[method].fullmatch(parsed.path) is not None)


class Gateway(http.server.ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = False

    def __init__(self, address, context, authority, api_port):
        self.context, self.authority, self.api_port = context, authority, api_port
        self.slots = threading.BoundedSemaphore(32)
        super().__init__(address, Handler)

    def process_request(self, request, address):
        if not self.slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, address)
        except BaseException:
            self.slots.release()
            raise

    def process_request_thread(self, request, address):
        try:
            request.settimeout(3)
            # A stalled unauthenticated handshake owns one bounded worker,
            # not the accept loop. Plain HTTP never reaches the API.
            with self.context.wrap_socket(request, server_side=True) as encrypted:
                self.finish_request(encrypted, address)
        except (OSError, ssl.SSLError):
            pass
        finally:
            self.shutdown_request(request)
            self.slots.release()

    def handle_error(self, request, client_address):
        # BaseServer's default traceback can include request data.
        pass


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "Fury"
    sys_version = ""

    def log_message(self, *_):
        pass

    def reply(self, code, value, content_type="application/problem+json"):
        data = value if isinstance(value, bytes) else json.dumps({"status": code, "code": value}).encode()
        self.send_response_only(code)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True
        self.wfile.write(data)

    def send_error(self, code, message=None, explain=None):
        self.reply(code, "invalid_http_request")

    def do_GET(self):
        self.forward()

    def do_POST(self):
        self.forward()

    def do_DELETE(self):
        self.forward()

    def do_OPTIONS(self):
        self.reply(403, "origin_present")

    def forward(self):
        if len(self.requestline) + sum(len(k) + len(v) + 4 for k, v in self.headers.items()) > 16 * 1024:
            return self.reply(431, "request_headers_too_large")
        if any(len(self.headers.get_all(k, [])) > 1 for k in self.headers):
            return self.reply(400, "duplicate_header")
        if "Origin" in self.headers:
            return self.reply(403, "origin_present")
        if self.headers.get("Host", "").lower() != self.server.authority:
            return self.reply(403, "bad_host")
        if "Transfer-Encoding" in self.headers or "Expect" in self.headers:
            return self.reply(400, "unsupported_framing")
        if not re.fullmatch(r"Bearer [A-Fa-f0-9]{64}", self.headers.get("Authorization", "")):
            return self.reply(401, "unauthenticated")
        raw_length = self.headers.get("Content-Length", "0")
        if not raw_length.isdecimal() or len(raw_length) > 8:
            return self.reply(400, "invalid_content_length")
        length = int(raw_length)
        if length > MAX_BODY:
            return self.reply(413, "request_body_too_large")
        if self.command == "GET" and length:
            return self.reply(400, "get_body_not_supported")
        body = self.rfile.read(length) if length else None
        if body is not None and len(body) != length:
            return self.reply(400, "incomplete_body")
        # Consume the bounded body before rejecting a route. Closing TLS with
        # unread POST bytes can reset the connection and truncate the problem
        # response, leaving the phone with an ambiguous network failure.
        if not allowed_route(self.command, self.path):
            return self.reply(404, "not_found")
        headers = {"Host": f"127.0.0.1:{self.server.api_port}", "Connection": "close"}
        for name in ("Authorization", "Content-Type", "Idempotency-Key", "If-Match"):
            if name in self.headers:
                headers[name] = self.headers[name]
        # A saved device start verifies the pinned SDK before acknowledging it.
        device_start = self.command == "POST" and re.fullmatch(rf"/v1/devices/{ID}/start", urlsplit(self.path).path) is not None
        upstream = http.client.HTTPConnection("127.0.0.1", self.server.api_port, timeout=90 if device_start else 30)
        try:
            upstream.request(self.command, self.path, body=body, headers=headers)
            response = upstream.getresponse()
            data = response.read(MAX_REPLY + 1)
            if len(data) > MAX_REPLY:
                return self.reply(502, "upstream_response_too_large")
            return self.reply(response.status, data, response.getheader("Content-Type", "application/json"))
        except (OSError, http.client.HTTPException):
            # A write may have reached the agent. Never retry automatically.
            return self.reply(502, "upstream_unconfirmed_refresh_before_retry")
        finally:
            upstream.close()


def tls_context(cert, key):
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    context.load_cert_chain(cert, key)
    return context


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bind", required=True, help="Explicit local interface address")
    parser.add_argument("--port", type=int, default=35443)
    parser.add_argument("--authority", required=True, help="Exact HTTPS host[:port] used by the phone")
    parser.add_argument("--api-port", type=int, default=35000)
    parser.add_argument("--cert", type=Path, required=True)
    parser.add_argument("--key", type=Path, required=True)
    args = parser.parse_args()
    if not 1024 <= args.port <= 65535 or not 1024 <= args.api_port <= 65535:
        parser.error("Both ports must be 1024..65535")
    authority = args.authority.lower()
    if any(c in authority for c in "/\\@?#\r\n ") or not authority:
        parser.error("Authority must contain only an explicit host and optional port")
    leaf = re.search(r"-----BEGIN CERTIFICATE-----.*?-----END CERTIFICATE-----",
        args.cert.read_text(encoding="ascii"),re.S)
    if leaf is None:
        parser.error("Certificate file must contain a PEM certificate")
    cert = ssl.PEM_cert_to_DER_cert(leaf.group())
    print("TLS_SHA256=" + hashlib.sha256(cert).hexdigest(), flush=True)
    with Gateway((args.bind, args.port), tls_context(args.cert, args.key), authority, args.api_port) as server:
        print("FURY_MOBILE_GATEWAY_READY", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
