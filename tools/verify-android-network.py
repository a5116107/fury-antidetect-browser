#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real Emulator socket isolation with working direct TCP/DNS control origins.

ARP is answered so unresolved neighbours cannot masquerade as isolation. Only
owned loopback origins are contacted. This is not a production network adapter.
"""
import argparse
import collections
import contextlib
import http.server
from pathlib import Path
import runpy
import socket
import socketserver
import struct
import subprocess
import sys
import tempfile
import threading

HERE = Path(__file__).resolve().parent
driver = runpy.run_path(str(HERE / "verify-mobile.py"))
MARKER = b"FURY_OWNED_NETWORK_ORIGIN"
DNS_QUERY = bytes.fromhex("467901000001000000000000") + b"\x04fury\x07invalid\0\0\x01\0\x01"
GATEWAY_MAC = bytes.fromhex("020000000002")


class Origin(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.server.hits += 1
        self.send_response(200)
        self.send_header("Content-Length", str(len(MARKER)))
        self.end_headers()
        self.wfile.write(MARKER)


class DnsOrigin(socketserver.BaseRequestHandler):
    def handle(self):
        data, connection = self.request
        if data == DNS_QUERY:
            self.server.hits += 1
            connection.sendto(data[:2] + b"\x81\x83" + data[4:], self.client_address)


def inspect_frame(frame, counts, dns_port):
    """Record protocol counters only; never retain raw guest traffic."""
    if len(frame) < 14:
        raise ValueError("Truncated Ethernet frame")
    protocol = struct.unpack("!H", frame[12:14])[0]
    counts[f"ether_{protocol:04x}"] += 1
    if protocol == 0x0806 and len(frame) >= 42:
        arp = frame[14:42]
        if arp[:8] == bytes.fromhex("0001080006040001") and arp[24:28] in (
            socket.inet_aton("10.0.2.2"), socket.inet_aton("10.0.2.3")):
            counts["arp_answered"] += 1
            return (frame[6:12] + GATEWAY_MAC + b"\x08\x06" +
                    bytes.fromhex("0001080006040002") + GATEWAY_MAC + arp[24:28] + arp[8:18])
    elif protocol == 0x0800 and len(frame) >= 34:
        header = (frame[14] & 15) * 4
        if header < 20 or len(frame) < 14 + header:
            raise ValueError("Truncated IPv4 frame")
        if frame[23] == 6 and len(frame) >= 14 + header + 20:
            counts["tcp"] += 1
        elif frame[23] == 17 and len(frame) >= 14 + header + 8:
            source, destination = struct.unpack("!HH", frame[14 + header:18 + header])
            counts["udp"] += 1
            if (source, destination) == (68, 67):
                counts["dhcp"] += 1
            if destination == dns_port and frame[22 + header:] == DNS_QUERY:
                counts["owned_dns"] += 1
    elif protocol == 0x86dd and len(frame) >= 62 and frame[20] == 58 and frame[54] == 128:
        counts["ipv6_echo"] += 1
    return None


class EthernetSink:
    """One tracked QEMU connection; only ARP answered, all IP dropped."""
    def __init__(self, dns_port):
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen(1)
        self.listener.settimeout(.2)
        self.port = self.listener.getsockname()[1]
        self.dns_port = dns_port
        self.stop = threading.Event()
        self.counts = collections.Counter()
        self.errors = []
        self.lock = threading.Lock()
        self.thread = threading.Thread(target=self.receive, name="fury-ethernet-sink")

    def snapshot(self):
        with self.lock:
            return dict(self.counts), list(self.errors)

    def receive(self):
        connection = None
        try:
            while not self.stop.is_set():
                try:
                    connection, _ = self.listener.accept()
                    break
                except socket.timeout:
                    continue
            if connection is None:
                return
            with self.lock:
                self.counts["connected"] += 1
            connection.settimeout(.2)
            pending = bytearray()
            while not self.stop.is_set():
                try:
                    data = connection.recv(65536)
                except socket.timeout:
                    continue
                if not data:
                    break
                pending.extend(data)
                while len(pending) >= 4:
                    length = struct.unpack("!I", pending[:4])[0]
                    if not 14 <= length <= 65536:
                        raise ValueError("Unexpected Ethernet frame size")
                    if len(pending) < length + 4:
                        break
                    frame = bytes(pending[4:length + 4])
                    del pending[:length + 4]
                    with self.lock:
                        answer = inspect_frame(frame, self.counts, self.dns_port)
                    if answer:
                        connection.sendall(struct.pack("!I", len(answer)) + answer)
            if pending and not self.stop.is_set():
                raise ValueError("Truncated QEMU frame stream")
        except (OSError, ValueError) as error:
            if not self.stop.is_set():
                with self.lock:
                    self.errors.append(str(error))
        finally:
            if connection is not None:
                connection.close()

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.stop.set()
        self.thread.join(timeout=3)
        self.listener.close()
        assert not self.thread.is_alive(), "Owned Ethernet worker exited"


def tcp_probe(command, port):
    return command("shell", f"printf 'GET /probe HTTP/1.0\\r\\n\\r\\n' | toybox nc -w 3 10.0.2.2 {port}",
                   timeout=8, check=False)


def dns_probe(command, port):
    escaped = "".join(f"\\{byte:03o}" for byte in DNS_QUERY)
    # -w bounds connect, not the UDP receive loop in Android's toybox build.
    return command("shell", f"printf '{escaped}' | timeout 4 toybox nc -u -w 3 10.0.2.2 {port}", timeout=8, check=False)


def isolated_guest(command, tcp_port, dns_port):
    # This fixture qualifies Ethernet transport, not a production DHCP server.
    # Give the owned guest a static route so no second Wi-Fi NAT wins routing.
    command("shell", "su", "0", "ip", "link", "set", "eth0", "up")
    command("shell", "su", "0", "ip", "addr", "replace", "10.0.2.15/24", "dev", "eth0")
    # Android's netd can put its connected route into a per-network table.
    command("shell", "su", "0", "ip", "route", "replace", "10.0.2.0/24", "dev", "eth0")
    command("shell", "su", "0", "ip", "route", "replace", "default", "via", "10.0.2.2", "dev", "eth0", "onlink")
    command("shell", "su", "0", "ip", "rule", "add", "priority", "1", "lookup", "main")
    print("ANDROID_INTERFACES: " + command("shell", "ip", "-o", "address").decode(errors="replace"), flush=True)
    print("ANDROID_ROUTES: " + command("shell", "ip", "route", "show", "table", "all").decode(errors="replace"), flush=True)
    assert MARKER not in tcp_probe(command, tcp_port), "TCP isolation"
    assert not dns_probe(command, dns_port), "DNS isolation"
    command("shell", "su", "0", "ip", "-6", "addr", "add", "fd00:6675:7279::15/64", "dev", "eth0", "nodad")
    command("shell", "su", "0", "ip", "-6", "route", "replace", "fd00:6675:7279::/64", "dev", "eth0")
    command("shell", "su", "0", "ip", "-6", "rule", "add", "priority", "1", "lookup", "main")
    command("shell", "su", "0", "ip", "-6", "neigh", "replace", "fd00:6675:7279::2", "lladdr", "02:00:00:00:00:02", "nud", "permanent", "dev", "eth0")
    print("ANDROID_IPV6_PROBE: " + command("shell", "su 0 sh -c 'ping6 -I eth0 -c 1 -W 2 fd00:6675:7279::2 2>&1'", check=False).decode(errors="replace"), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--isolated-child", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--socket-fd", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--tcp-port", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--dns-port", type=int, help=argparse.SUPPRESS)
    args = parser.parse_args()
    evidence = args.evidence
    args.boot_only = True
    if args.isolated_child:
        subprocess.run(["ip", "link", "set", "lo", "up"], check=True)
        assert not subprocess.check_output(["ip", "route"]), "No IPv4 host route"
        assert not subprocess.check_output(["ip", "-6", "route"]), "No IPv6 host route"
        args.emulator_fds = (args.socket_fd,)
        args.extra_emulator_args = ["-net-socket", f"fd={args.socket_fd}",
                                    "-feature", "-Wifi,-VirtioWifi,-WiFiPacketStream", "-verbose"]
        args.evidence.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="fury-android-network-") as directory:
            driver["run"](args, Path(directory), lambda command: isolated_guest(command, args.tcp_port, args.dns_port))
        print("ANDROID_HOST_NAMESPACE: PASS (private user/network namespace; no IPv4/IPv6 route; only inherited Ethernet socket)", flush=True)
        return
    serving = driver["support"]["serving"]
    with tempfile.TemporaryDirectory(prefix="fury-android-network-") as directory, contextlib.ExitStack() as stack:
        root = Path(directory)
        origin = stack.enter_context(serving(http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin)))
        dns = stack.enter_context(serving(socketserver.UDPServer(("127.0.0.1", 0), DnsOrigin)))
        origin.hits = dns.hits = 0

        def control(command):
            # boot_completed and the native form precede DHCP connectivity.
            driver["wait"](lambda: MARKER in tcp_probe(command, origin.server_port), "Working direct TCP control", 30)
            driver["wait"](lambda: dns_probe(command, dns.server_address[1]) == DNS_QUERY[:2] + b"\x81\x83" + DNS_QUERY[4:], "Working direct DNS control", 20)
            assert origin.hits and dns.hits, "Owned origins received actual control probes"
            print("ANDROID_NETWORK_CONTROL: PASS (actual guest TCP and DNS reach owned origins before isolation)", flush=True)

        args.evidence = evidence / "control"
        args.evidence.mkdir(parents=True, exist_ok=True)
        device_root = root / "control"
        device_root.mkdir()
        driver["run"](args, device_root, control)
        before = (origin.hits, dns.hits)
        with EthernetSink(dns.server_address[1]) as sink, socket.create_connection(("127.0.0.1", sink.port)) as wire:
            # All network backends, including netsim, must live in the private
            # namespace. -net-socket by itself did not prevent host access.
            subprocess.run(["unshare", "--user", "--map-root-user", "--net", "--",
                sys.executable, str(Path(__file__).resolve()), "--isolated-child",
                "--sdk", str(args.sdk.resolve()), "--apk", str(args.apk.resolve()),
                "--evidence", str((evidence / "isolated").resolve()), "--socket-fd", str(wire.fileno()),
                "--tcp-port", str(origin.server_port), "--dns-port", str(dns.server_address[1])],
                pass_fds=(wire.fileno(),), check=True, timeout=300)
            counts, errors = sink.snapshot()
            print("ANDROID_ETHERNET: " + str(counts), flush=True)
            assert not errors, errors
            assert counts.get("tcp", 0) > 0, "Real guest TCP frames observed after ARP"
            assert counts.get("owned_dns", 0) > 0, "Real guest DNS query observed"
            assert counts.get("ipv6_echo", 0) > 0, "Real guest IPv6 packet observed"
            assert (origin.hits, dns.hits) == before, "Another interface bypassed the isolated network"
            print("ANDROID_SOCKET_ISOLATION: PASS (ARP answered; real TCP/DNS/IPv6 dropped; working origins receive no bypass)", flush=True)
    assert not root.exists()
    print("ANDROID_NETWORK_SCRATCH: PASS (both owned devices/socket/ADB workers and writable data reclaimed)", flush=True)


if __name__ == "__main__":
    main()
