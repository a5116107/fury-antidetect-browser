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
import json
from pathlib import Path
import runpy
import select
import socket
import socketserver
import ssl
import struct
import subprocess
import sys
import tempfile
import threading

HERE = Path(__file__).resolve().parent
driver = runpy.run_path(str(HERE / "verify-mobile.py"))
MARKER = b"FURY_OWNED_NETWORK_ORIGIN"
DNS_QUERY = bytes.fromhex("467901000001000000000000") + b"\x04fury\x07invalid\0\0\x01\0\x01"
SYSTEM_NAME = b"\x0bfury-system\x07invalid\0"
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
        if self.path=="/front-off" and hasattr(self.server,"front_routes"):
            self.server.front_routes.clear()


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


def tcp_probe(command, port, host="10.0.2.2",path="/probe"):
    return command("shell", f"printf 'GET {path} HTTP/1.0\\r\\n\\r\\n' | toybox nc -w 3 {host} {port}",
                   timeout=8, check=False)


def dns_probe(command, port, host="10.0.2.2",query=DNS_QUERY):
    escaped = "".join(f"\\{byte:03o}" for byte in query)
    # -w bounds connect, not the UDP receive loop in Android's toybox build.
    return command("shell", f"printf '{escaped}' | timeout 4 toybox nc -u -w 3 {host} {port}", timeout=8, check=False)


def isolated_guest(command, tcp_port, dns_port, network_mode):
    # This fixture qualifies Ethernet transport, not a production DHCP server.
    # Give the owned guest a static route so no second Wi-Fi NAT wins routing.
    if network_mode=="proxy":
        try:
            driver["wait"](lambda:b"10.0.2.15/24" in command("shell","ip","-o","-4","addr","show","dev","wlan0"),"Android Wi-Fi receives real DHCP lease",45)
        except AssertionError:
            print("ANDROID_ETHERNET_STATE: "+command("shell","dumpsys wifi 2>&1; su 0 ip -o link show 2>&1",check=False).decode(errors="replace")[-6000:],flush=True)
            raise
    else:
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
    if network_mode=="proxy":
        assert MARKER in tcp_probe(command,tcp_port,"203.0.113.81"),"Actual Android TCP traverses front and exit"
        assert MARKER in tcp_probe(command,tcp_port,"fury-system.invalid"),"Actual Android system resolver uses configured DNS; resolved TCP still uses the same proxy chain"
        assert dns_probe(command,53,"10.0.2.3")==DNS_QUERY[:2]+b"\x81\x83"+DNS_QUERY[4:],"Actual Android UDP DNS traverses explicit HTTPS DNS over same two-hop chain"
        assert not dns_probe(command,53,"10.0.2.3",b"XX"+DNS_QUERY[2:]),"Mismatched encrypted DNS reply rejected"
        assert MARKER in tcp_probe(command,tcp_port,"203.0.113.81","/front-off"),"Owned fixture turns front off after a confirmed response"
        assert MARKER not in tcp_probe(command,tcp_port,"203.0.113.81"),"Unavailable front never retries the actual guest request directly"
        print("ANDROID_PROXY_DATA: PASS (guest TCP and explicit encrypted DNS use authenticated front → exit)",flush=True)
    # QUIC/STUN-style UDP is never forwarded by this TCP-only data plane.
    command("shell",f"printf 'FURY_UDP_BLOCKED' | timeout 2 toybox nc -u -w 1 203.0.113.81 {dns_port}",timeout=5,check=False)
    interface="wlan0" if network_mode=="proxy" else "eth0"
    command("shell", "su", "0", "ip", "-6", "addr", "add", "fd00:6675:7279::15/64", "dev", interface, "nodad")
    command("shell", "su", "0", "ip", "-6", "route", "replace", "fd00:6675:7279::/64", "dev", interface)
    command("shell", "su", "0", "ip", "-6", "rule", "add", "priority", "1", "lookup", "main")
    command("shell", "su", "0", "ip", "-6", "neigh", "replace", "fd00:6675:7279::2", "lladdr", "02:00:00:00:00:02", "nud", "permanent", "dev", interface)
    print("ANDROID_IPV6_PROBE: " + command("shell", f"su 0 sh -c 'ping6 -I {interface} -c 1 -W 2 fd00:6675:7279::2 2>&1'", check=False).decode(errors="replace"), flush=True)


@contextlib.contextmanager
def wifi_bridge(fd):
    subprocess.run(["ip","tuntap","add","dev","furywifi","mode","tap"],check=True)
    subprocess.run(["ip","link","set","furywifi","up","promisc","on"],check=True)
    wire=socket.socket(fileno=fd)
    wire.settimeout(3)
    raw=socket.socket(socket.AF_PACKET,socket.SOCK_RAW,socket.htons(3));raw.bind(("furywifi",0))
    stop=threading.Event();errors=[]
    def transfer():
        pending=bytearray()
        try:
            while not stop.is_set():
                ready,_,_=select.select([raw,wire],[],[],.2)
                if raw in ready:
                    frame,address=raw.recvfrom(65536)
                    if address[2]!=socket.PACKET_OUTGOING:
                        wire.sendall(struct.pack("!I",len(frame))+frame)
                if wire in ready:
                    data=wire.recv(65536)
                    if not data:break
                    pending.extend(data)
                    while len(pending)>=4:
                        length=struct.unpack("!I",pending[:4])[0]
                        assert 14<=length<=1514,"Bounded adapter frame"
                        if len(pending)<length+4:break
                        raw.send(pending[4:length+4]);del pending[:length+4]
        except (OSError,AssertionError) as error:
            if not stop.is_set():errors.append(str(error))
    thread=threading.Thread(target=transfer,name="fury-private-wifi");thread.start()
    try:yield
    finally:
        stop.set();thread.join(timeout=3);raw.close();wire.close()
        assert not thread.is_alive(),"Owned Wi-Fi TAP worker exits"
        assert not errors,errors


def proxy_data_plane(args,evidence,root,origin,dns,stack):
    class DoH(http.server.BaseHTTPRequestHandler):
        def log_message(self,*_):pass
        def do_POST(self):
            query=self.rfile.read(int(self.headers.get("Content-Length","0")))
            assert self.headers.get("Content-Type")=="application/dns-message" and len(query)>=12
            cursor=12
            while query[cursor]:cursor+=query[cursor]+1
            question=query[12:cursor+5]
            owned=query[2:]==DNS_QUERY[2:]
            if owned:self.server.hits+=1
            is_system=question[:-4]==SYSTEM_NAME
            has_address=is_system and question[-4:-2]==b"\0\x01"
            if is_system:self.server.system_hits+=1
            answer=(DNS_QUERY[:2] if owned else query[:2])+b"\x81\x80\0\x01"+struct.pack("!H",int(has_address))+b"\0\0\0\0"+question
            if has_address:answer+=b"\xc0\x0c\0\x01\0\x01\0\0\0\x1e\0\x04"+socket.inet_aton("203.0.113.81")
            elif not is_system:answer=answer[:3]+b"\x83"+answer[4:]
            self.send_response(200);self.send_header("Content-Type","application/dns-message")
            self.send_header("Content-Length",str(len(answer)));self.end_headers();self.wfile.write(answer)
    cert,key,_=driver["support"]["certificate"](root)
    doh=http.server.ThreadingHTTPServer(("127.0.0.1",0),DoH);doh.hits=doh.system_hits=0
    context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);context.load_cert_chain(cert,key)
    doh.socket=context.wrap_socket(doh.socket,server_side=True)
    stack.enter_context(driver["support"]["serving"](doh))
    helpers=driver["helpers"]
    exit_proxy=stack.enter_context(helpers["serve"](helpers["proxy"]("device-exit","device-pass",{
        f"203.0.113.81:{origin.server_port}":origin.server_address,
        f"127.0.0.1:{doh.server_port}":doh.server_address})))
    exit_target=f"exit.invalid:{exit_proxy.server_address[1]}"
    front_routes={exit_target:exit_proxy.server_address}
    front=stack.enter_context(helpers["serve"](helpers["proxy"]("device-front","front-pass",front_routes)))
    origin.front_routes=front_routes
    original=origin.hits,dns.hits
    host,guest=socket.socketpair()
    process=None
    try:
        process=subprocess.Popen([str(args.agent.resolve()),"android-network",str(host.fileno())],pass_fds=(host.fileno(),),
            stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        host.close()
        settings={"proxy_url":f"http://device-exit:device-pass@{exit_target}",
            "front_url":f"http://device-front:front-pass@127.0.0.1:{front.server_address[1]}",
            "dns_url":f"https://127.0.0.1:{doh.server_port}/dns-query","dns_ca_pem":cert.read_text()}
        process.stdin.write(json.dumps(settings).encode());process.stdin.close()
        subprocess.run(["unshare","--user","--map-root-user","--net","--",sys.executable,str(Path(__file__).resolve()),
            "--isolated-child","--sdk",str(args.sdk.resolve()),"--apk",str(args.apk.resolve()),
            "--evidence",str((evidence/"proxy").resolve()),"--socket-fd",str(guest.fileno()),
            "--tcp-port",str(origin.server_port),"--dns-port",str(dns.server_address[1]),"--network-mode","proxy"],
            pass_fds=(guest.fileno(),),check=True,timeout=300)
        guest.close()
        assert process.wait(timeout=15)==0,process.stderr.read().decode(errors="replace")
        counts=json.loads(process.stdout.read())
        assert counts["tcp"]>0 and counts["dns"]>0 and counts["udp_blocked"]>0 and counts["ipv6_blocked"]>0,counts
        assert counts["dhcp"]>=2,"Actual Android DHCP discover/request handled without static ADB network setup"
        assert origin.hits==original[0]+3 and dns.hits==original[1] and doh.hits==2 and doh.system_hits>0
        assert counts["dns_failed"]>=1,"Invalid DNS identity is recorded, never passed to guest"
        assert front.targets.count(exit_target)>=2 and f"203.0.113.81:{origin.server_port}" in exit_proxy.targets
        assert f"127.0.0.1:{doh.server_port}" in exit_proxy.targets
        print("ANDROID_DATA_PLANE: PASS "+json.dumps(counts)+" (real TCP/DNS, both hops observed, bad DNS reply rejected, front outage fail-closed, no private/UDP/IPv6 bypass)",flush=True)
    finally:
        host.close();guest.close()
        if process:
            if process.poll() is None:
                try:process.wait(timeout=5)
                except subprocess.TimeoutExpired:process.terminate();process.wait(timeout=10)
            if process.stdout:
                diagnostics=process.stdout.read()
                if diagnostics:print("ANDROID_ADAPTER_FINAL: "+diagnostics.decode(errors="replace")[:1000],flush=True)
            if process.stderr:
                diagnostics=process.stderr.read()
                if diagnostics:print("ANDROID_ADAPTER_ERROR: "+diagnostics.decode(errors="replace")[:1000],flush=True)
            if process.stdout:process.stdout.close()
            if process.stderr:process.stderr.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--agent",type=Path,help="Also exercise the real device TCP/DNS data plane")
    parser.add_argument("--proxy-only",action="store_true",help="Reuse prior control/drop evidence; exercise only the changed data plane")
    parser.add_argument("--isolated-child", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--socket-fd", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--tcp-port", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--dns-port", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--network-mode",choices=("drop","proxy"),default="drop",help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.proxy_only and not args.agent:parser.error("--proxy-only requires --agent")
    evidence = args.evidence
    args.boot_only = True
    if args.isolated_child:
        subprocess.run(["ip", "link", "set", "lo", "up"], check=True)
        assert not subprocess.check_output(["ip", "route"]), "No IPv4 host route"
        assert not subprocess.check_output(["ip", "-6", "route"]), "No IPv6 host route"
        args.evidence.mkdir(parents=True, exist_ok=True)
        with contextlib.ExitStack() as stack:
            if args.network_mode=="proxy":
                stack.enter_context(wifi_bridge(args.socket_fd))
                unused=stack.enter_context(EthernetSink(args.dns_port))
                args.extra_emulator_args=["-net-socket",f"connect=127.0.0.1:{unused.port}",
                    "-feature","-WiFiPacketStream","-wifi-tap","furywifi","-verbose"]
            else:
                args.emulator_fds = (args.socket_fd,)
                args.extra_emulator_args = ["-net-socket", f"fd={args.socket_fd}",
                    "-feature", "-Wifi,-VirtioWifi,-WiFiPacketStream", "-verbose"]
            directory=stack.enter_context(tempfile.TemporaryDirectory(prefix="fury-android-network-"))
            driver["run"](args, Path(directory), lambda command: isolated_guest(command, args.tcp_port, args.dns_port,args.network_mode))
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

        if not args.proxy_only:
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
        if args.agent:
            proxy_data_plane(args,evidence,root,origin,dns,stack)
    assert not root.exists()
    print("ANDROID_NETWORK_SCRATCH: PASS (both owned devices/socket/ADB workers and writable data reclaimed)", flush=True)


if __name__ == "__main__":
    main()
