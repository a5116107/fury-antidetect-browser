#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real persistent Android devices through the production Agent supervisor.

Only fixture-owned data, namespaces, origins and certificates are used. No
supplier endpoint, user browser, desktop proxy or shared ADB daemon is touched.
"""
import argparse
import base64
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import runpy
import sqlite3
import ssl
import subprocess
import sys
import signal
import re
import xml.etree.ElementTree as ET
import time
import uuid
import socket
import urllib.request
import urllib.error

HERE=Path(__file__).resolve().parent
support=runpy.run_path(str(HERE/"verify-front-proxy.py"))
backup=runpy.run_path(str(HERE/"verify-backup.py"))
wait=backup["wait"]
INPUT_SAMPLE='Fury 中文 日本語 العربية café 🙂\nsecond line\t "quotes" $(); \\ %s'


class Dns(http.server.BaseHTTPRequestHandler):
    def log_message(self,*_):pass
    def do_POST(self):
        data=self.rfile.read(int(self.headers["Content-Length"]))
        assert len(data)>=12 and self.headers["Content-Type"]=="application/dns-message"
        self.server.hits+=1
        answer=data[:2]+b"\x81\x83"+data[4:]
        self.send_response(200);self.send_header("Content-Type","application/dns-message")
        self.send_header("Content-Length",str(len(answer)));self.end_headers();self.wfile.write(answer)


def guest_adb(report, device, *parts, check=True):
    """Observe only the guest holding this exact fixture's OS storage lease."""
    source = r'''
import os, subprocess, sys
from pathlib import Path
sdk, root, identity, *parts = sys.argv[1:]
lease = str((Path(root) / (identity + ".lock")).resolve())
owners = []
for process in Path("/proc").iterdir():
    if not process.name.isdigit():
        continue
    try:
        if any(os.readlink(fd) == lease for fd in (process / "fd").iterdir()):
            owners.append(int(process.name))
    except (FileNotFoundError, PermissionError, ProcessLookupError):
        pass
assert len(owners) == 1, "Expected one fixture-owned device lease holder: " + str(owners)
result = subprocess.run(["nsenter", "--target", str(owners[0]), "--user", "--net",
    "--preserve-credentials", "--", str(Path(sdk) / "platform-tools/adb"),
    "-P", "5037", "-s", "emulator-5554", *parts], timeout=20)
sys.exit(result.returncode)
'''
    command=["python3","-c",source,report["sdk_root"],report["data_root"],device["id"],*parts]
    if os.name == "nt":
        command=["wsl.exe","--distribution",device["node"]["distribution"],"--exec",*command]
    result=subprocess.run(command,timeout=25,capture_output=True,
        **({"creationflags":subprocess.CREATE_NO_WINDOW} if os.name=="nt" else {}))
    if check:
        assert result.returncode==0,result.stderr.decode(errors="replace")[:1000]
    return result.stdout.strip()


def observe_guest_dns(report, device, doh, front, exit_proxy):
    wait(lambda:b"10.0.2.15/24" in guest_adb(report,device,"shell","ip","-o","-4","addr","show","dev","wlan0"),
        "Persistent device Wi-Fi obtains its isolated DHCP lease",45)
    before=doh.hits
    # The local service deliberately returns NXDOMAIN. A failed ping is
    # expected; the actual DNS-message reaching both proxies is the assertion.
    guest_adb(report,device,"shell","ping","-c","1","-W","1","fury-device-check.invalid",check=False)
    wait(lambda:doh.hits>before,"Actual Android system DNS reaches the explicit HTTPS service",15)
    assert f"exit.invalid:{exit_proxy.server_address[1]}" in front.targets
    assert f"127.0.0.1:{doh.server_port}" in exit_proxy.targets
    print("DEVICE_GUEST_DNS: PASS (real wlan0 DHCP; Android resolver → authenticated host front → exit → explicit HTTPS DNS; NXDOMAIN observed)",flush=True)


def guest_nodes(report,device):
    guest_adb(report,device,"shell","uiautomator","dump","/sdcard/fury-input-observer.xml")
    return list(ET.fromstring(guest_adb(report,device,"exec-out","cat","/sdcard/fury-input-observer.xml")).iter("node"))


def open_input_fixture(report, device):
    guest_adb(report,device,"shell","input","keyevent","224")
    guest_adb(report,device,"shell","wm","dismiss-keyguard")
    launched=guest_adb(report,device,"shell","am","start","-W","-n","org.furybrowser.inputtest/.MainActivity")
    assert b"Error" not in launched,launched.decode(errors="replace")
    try:field=wait(lambda:[n for n in guest_nodes(report,device) if n.get("content-desc")=="Fury input fixture"],"Real Android editor is available",25)[0]
    except Exception:
        print("INPUT_EDITOR_OBSERVATION:",[(n.get("class"),n.get("content-desc"),n.get("text")) for n in guest_nodes(report,device)],flush=True)
        print("INPUT_GUEST_POWER:",guest_adb(report,device,"shell","dumpsys","power").decode(errors="replace")[-3500:],flush=True)
        print("INPUT_GUEST_ACTIVITY:",guest_adb(report,device,"shell","dumpsys","activity","activities").decode(errors="replace")[-3500:],flush=True)
        raise
    bounds=list(map(int,re.findall(r"\d+",field.get("bounds"))))
    return dict(x=(bounds[0]+bounds[2])//2,y=(bounds[1]+bounds[3])//2,text=INPUT_SAMPLE)


def verify_input_readback(report,device):
    nodes=guest_nodes(report,device)
    assert next(n for n in nodes if n.get("content-desc")=="Fury input fixture").get("text")==INPUT_SAMPLE,"Real focused Android field preserves every Unicode scalar and literal punctuation"
    peer=next(n for n in nodes if n.get("content-desc")=="Fury peer boundary").get("text")
    assert peer=="ordinary UID rejected","Ordinary APK UID is disconnected from the live native input bridge: "+peer


def install_fixture(agent,device,apk):
    def call(command):return agent.call("devices.call",dict(id=device["id"],generation=device["generation"],command=command))
    data=Path(apk).read_bytes()
    call(dict(action="install_begin",size=len(data),sha256=hashlib.sha256(data).hexdigest()))
    for offset in range(0,len(data),1024*1024):call(dict(action="install_chunk",data=base64.b64encode(data[offset:offset+1024*1024]).decode()))
    assert call(dict(action="install_finish"))["installed"]


def observe_guest_unicode(agent, report, device):
    def call(command):
        return agent.call("devices.call",dict(id=device["id"],generation=device["generation"],command=command))
    field=open_input_fixture(report,device)
    call(dict(action="tap",x=field["x"],y=field["y"]))
    guest_adb(report,device,"shell","input","keycombination","113","29")
    assert call(dict(action="text",text=INPUT_SAMPLE))["applied"]
    verify_input_readback(report,device)
    call(dict(action="key",key="home"))
    wait(lambda:not any(n.get("package")=="org.furybrowser.inputtest" for n in guest_nodes(report,device)),"Home transition removes the previous editable surface",20)
    error=agent.call("devices.call",dict(id=device["id"],generation=device["generation"],command=dict(action="text",text="not-sent")),error=True)
    assert "device.noEditor" in json.dumps(error),"No focused editor is an explicit rejection, not success"
    print("DEVICE_UNICODE: PASS (real Android editor roundtrip; CJK/Arabic/accent/emoji/quotes/shell punctuation; no-editor rejection; no text in argv)",flush=True)


def workers(home):
    # An open per-device OS lease is the process identity, not a UI state or
    # command-line convention that a running worker can forget to update.
    leases={str(p.resolve()) for p in (home/"devices").glob("*.lock")}
    owners=set()
    for process in Path("/proc").iterdir():
        if not process.name.isdigit():continue
        try:
            if any(os.readlink(fd).removesuffix(" (deleted)") in leases for fd in (process/"fd").iterdir()):
                owners.add(int(process.name))
        except (FileNotFoundError,PermissionError,ProcessLookupError):pass
    return owners


def reap_workers(home):
    for pid in workers(home):
        with contextlib.suppress(ProcessLookupError,PermissionError):os.kill(pid,signal.SIGKILL)
    wait(lambda:not workers(home),"Fixture-owned workers exited",15)


def session(args):
    root=args.session_root;home=root/"agent";home.mkdir()
    agent=support["Agent"](args.agent,home/"missing-core",home)
    evidence=HERE.parent/"dist-win/devices";evidence.mkdir(exist_ok=True)
    mobile=runpy.run_path(str(HERE/"verify-mobile.py"))
    devices=[]
    with backup["secret_service"](root),contextlib.ExitStack() as stack:
        cert,key,_=mobile["support"]["certificate"](root)
        doh=http.server.ThreadingHTTPServer(("127.0.0.1",0),Dns);doh.hits=0
        context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);context.load_cert_chain(cert,key)
        doh.socket=context.wrap_socket(doh.socket,server_side=True)
        stack.enter_context(mobile["support"]["serving"](doh))
        exit_proxy=stack.enter_context(support["serve"](support["proxy"]("exit-user","exit-pass",{f"127.0.0.1:{doh.server_port}":doh.server_address})))
        target=f"exit.invalid:{exit_proxy.server_address[1]}"
        front=stack.enter_context(support["serve"](support["proxy"]("front-user","front-pass",{target:exit_proxy.server_address})))
        def rows():return agent.call("devices.list")["items"]
        def row(device):return next((d for d in rows() if d["id"]==device["id"]),None)
        def state(device,expected,seconds=240):
            def check():
                value=row(device)
                if value and value["state"]=="needs_recovery" and expected!="needs_recovery":
                    raise AssertionError("Device unexpectedly requires recovery: "+str(value["last_error"]))
                return value if value and value["state"]==expected else None
            return wait(check,"Real device "+expected,seconds)
        def operate(device,action,**params):
            current=row(device);return agent.call("devices."+action,dict(id=device["id"],revision=current["revision"],**params))
        def call(device,command):
            current=row(device);return agent.call("devices.call",dict(id=device["id"],generation=current["generation"],command=command))
        def adb(device,*parts):
            return guest_adb(report,device,*parts)
        def task(action,device,name,other=()):
            spec=dict(request_id=str(uuid.uuid4()),action=action,once_at_ms=1,close_after=False,name=name,urls=[],days=1,
                sites_per_day=[1,1],hours=[0,24],dwell_seconds=[1,1],follow_link=False,at_once=2,set_stage=False,workflow=None)
            params=dict(spec=spec,targets=[dict(id=d["id"],name="Stale caller label",origin="local",resource="device",timezone=None) for d in (device,*other)])
            identity=agent.call("farm.create",params)["id"]
            assert agent.call("farm.create",params)["id"]==identity,"Creation reuses the sole task idempotency identity"
            return identity
        def task_row(identity):return next(f for f in agent.call("farm.list")["farms"] if f["id"]==identity)
        def task_done(identity):
            def completed():
                record=task_row(identity);history=record["history"]
                return history[-1] if len(history)>=len(record["targets"]) and all(r["state"]!="running" for r in history) else None
            return wait(completed,"Actual device task terminal result",280)
        try:
            agent.start();assert agent.call("vault.retry")["available"]
            report=agent.call("deviceHost.save",dict(distribution="",sdk_root=str(args.sdk)))["report"]
            agent.call("network.front_proxy.set",dict(enabled=True,kind="http",host="127.0.0.1",port=front.server_address[1],username="front-user",password="front-pass",clear_auth=False))
            proxies=[]
            for name in ("First exit","Second exit"):
                proxies.append(agent.call("proxies.upsert",dict(id="",name=name,kind="http",host="exit.invalid",port=exit_proxy.server_address[1],
                    username="exit-user",password="exit-pass",last_country=None,last_ip=None,last_timezone=None,last_location=None,rotate_url=None,checker_url=None))["id"])
            pool=agent.call("proxyPools.save",dict(name="Exclusive fixture pool",members=[dict(proxy_id=p,resource_kind="fixed") for p in proxies]))["id"]
            spec=dict(ram_mib=2048,cores=2,width=720,height=1280,density=320,proxy_id=None,pool_id=pool,
                dns_url=f"https://127.0.0.1:{doh.server_port}/dns-query",dns_ca_pem=cert.read_text())
            for name in ("Device A","Device B","Pool wait"):
                device=agent.call("devices.create",dict(name=name,**spec));devices.append(device);state(device,"stopped",60)
            a,b,c=devices
            with socket.socket() as reservation:reservation.bind(("127.0.0.1",0));api_port=reservation.getsockname()[1]
            agent.call("localApi.settings.save",dict(enabled=True,port=api_port))
            wait(lambda:agent.call("localApi.settings.get")["listener"]["state"]=="listening","Existing scoped HTTP API",10)
            reader=agent.call("localApi.tokens.create",dict(name="Device task reader",scopes=["tasks:read"]))["token"]
            writer=agent.call("localApi.tokens.create",dict(name="Device task cancellation",scopes=["tasks:cancel"]))["token"]
            opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
            def request(method,path,token,key=None,etag=None,timeout=10):
                headers={"Authorization":"Bearer "+token,"Content-Type":"application/json"}
                if key:headers["Idempotency-Key"]=key
                if etag:headers["If-Match"]=etag
                request=urllib.request.Request(f"http://127.0.0.1:{api_port}"+path,method=method,headers=headers,data=b"{}" if method=="POST" else None)
                try:
                    with opener.open(request,timeout=timeout) as response:return response.status,json.load(response)
                except urllib.error.HTTPError as error:return error.code,json.load(error)
            start_task=task("device_start",a,"Scheduled device start")
            wait(lambda:any(r["phase"]=="device_wait" for r in task_row(start_task)["history"]),"Task start was really submitted before cancellation",180)
            cancel_path=f"/v1/tasks/{start_task}/cancel";key=str(uuid.uuid4())
            assert request("POST",cancel_path,reader,key)[0]==403
            cancelled=request("POST",cancel_path,writer,key);assert cancelled[0]==200
            assert request("POST",cancel_path,writer,key)==cancelled,"HTTP cancel uses the existing idempotency boundary"
            listed=request("GET","/v1/tasks",reader);assert listed[0]==200
            assert any(t["id"]==start_task and t["action"]=="device_start" for t in listed[1]["data"])
            assert all("targets" not in t and "urls" not in t and "bindings" not in t for t in listed[1]["data"])
            assert request("POST",f"/v1/tasks/{start_task}/execute",writer,str(uuid.uuid4()))[0]==404
            print("DEVICE_TASK_API: PASS (actual task read/cancel, scope 403, idempotent cancellation, narrow result payload; no arbitrary execute route)",flush=True)
            device_read=agent.call("localApi.tokens.create",dict(name="Device status",scopes=["devices:read"]))["token"]
            device_start=agent.call("localApi.tokens.create",dict(name="Device start",scopes=["devices:start"]))["token"]
            device_stop=agent.call("localApi.tokens.create",dict(name="Device stop",scopes=["devices:stop"]))["token"]
            def summary(device):
                code,reply=request("GET","/v1/devices",device_read);assert code==200
                return next(d for d in reply["data"] if d["id"]==device["id"])
            before=summary(b);path=f"/v1/devices/{b['id']}/start";key=str(uuid.uuid4())
            assert request("POST",path,device_read,key,before["etag"])[0]==403
            # Start validates the pinned SDK before acknowledging submission.
            accepted=request("POST",path,device_start,key,before["etag"],timeout=100);assert accepted[0]==202 and accepted[1]["data"]["state"]=="starting"
            assert set(accepted[1]["data"])=={"id","name","state","ram_mib","cores","width","height","etag"}
            state(a,"running");state(b,"running")
            assert request("POST",path,device_start,key,before["etag"])==accepted,"Accepted HTTP start replays its receipt rather than starting a second guest"
            assert summary(b)["state"]=="running" and row(b)["generation"]
            print("DEVICE_LIFECYCLE_API_START: PASS (scope403, real202 then running, minimal DTO, stale-version receipt replay, one guest)",flush=True)
            applied=task_done(start_task)
            assert applied["state"]=="partial" and applied["code"]=="task.deviceAppliedAfterCancel","Cancellation never conceals a real device effect"
            assert task_row(start_task)["targets"][0]["name"]=="Device A"
            current_generation=row(a)["generation"]
            noop=task("device_start",a,"Already running device")
            assert task_done(noop)["code"]=="task.deviceAlready" and row(a)["generation"]==current_generation
            assert not agent.call("status")["running"],"Device scheduling creates no hidden browser profile"
            print("DEVICE_TASK_START: PASS (sole scheduler/idempotency/typed device owner; cancel-after-submission records real effect; already-target is no-op; no browser launch)",flush=True)
            observe_guest_dns(report,a,doh,front,exit_proxy)
            live=workers(home)
            if len(live)!=2:
                dump=subprocess.run(["ps","-eo","pid,ppid,args","--forest"],capture_output=True,text=True,timeout=5).stdout
                locks=[str(p) for p in (home/"devices").glob("*.lock")]
                raise AssertionError(f"Expected 2 real device lease holders; got {sorted(live)}; locks={locks}\n{dump[-5000:]}")
            print("DEVICE_SUPERVISION_BOOT: PASS (two real AOSP devices; production encrypted records/worker/PID+network namespaces)",flush=True)
            error=agent.call("devices.start",dict(id=c["id"],revision=row(c)["revision"]),error=True)
            assert "pool.exhausted" in json.dumps(error)
            assert row(c)["state"]=="stopped"
            exhausted=task("device_start",c,"Scheduled mixed device batch",other=(a,))
            task_done(exhausted);mixed=task_row(exhausted)["history"]
            failed=next(r for r in mixed if r["state"]=="failed");assert failed["code"]=="pool.exhausted"
            assert next(r for r in mixed if r["profile_id"]==a["id"])["code"]=="task.deviceAlready"
            assert row(c)["state"]=="stopped"
            print("DEVICE_TASK_FAILURE: PASS (actual pool exhaustion is an actionable task failure; no guest or supplier request)",flush=True)
            assert not agent.call("agent.shutdown",dict(when_idle=True))["stopping"]
            agent.call("agent.shutdown",error=True)
            agent.call("devices.stop",dict(id=a["id"],revision=row(a)["revision"],confirmed=False),error=True)
            agent.call("devices.call",dict(id=a["id"],generation="stale",command=dict(action="status")),error=True)
            for device,marker in ((a,"DEVICE_A_DATA"),(b,"DEVICE_B_DATA")):
                assert call(device,dict(action="status"))["booted"]
                adb(device,"shell","settings","put","system","fury_fixture_marker",marker)
                assert adb(device,"shell","settings","get","system","fury_fixture_marker")==marker.encode()
                shot=call(device,dict(action="screenshot"));(evidence/(device["name"].replace(" ","-")+".png")).write_bytes(base64.b64decode(shot["png"]))
                assert call(device,dict(action="key",key="home"))["applied"]
            install_fixture(agent,row(a),args.apk)
            assert b"org.furybrowser.inputtest" in adb(a,"shell","pm","list","packages"),"APK present immediately after confirmed installation"
            assert b"org.furybrowser.inputtest" not in adb(b,"shell","pm","list","packages")
            observe_guest_unicode(agent,report,row(a))
            print("DEVICE_POOL_INPUT_APK: PASS (same-pool exclusivity, scoped commands, actual screenshot/key/APK install, independent app/data)",flush=True)
            stop_task=task("device_stop",a,"Scheduled device stop")
            assert task_done(stop_task)["state"]=="done";state(a,"stopped",50)
            before=summary(b);path=f"/v1/devices/{b['id']}/stop";key=str(uuid.uuid4())
            accepted=request("POST",path,device_stop,key,before["etag"]);assert accepted[0]==202
            state(b,"stopped",50);assert request("POST",path,device_stop,key,before["etag"])==accepted
            assert summary(b)["state"]=="stopped"
            print("DEVICE_LIFECYCLE_API_STOP: PASS (real versioned202/stop/exit/lease release; idempotent receipt; status only becomes stopped after actual exit)",flush=True)
            print("DEVICE_TASK_STOP: PASS (real scheduled stop confirms worker exit and releases the shared proxy lease)",flush=True)
            wait(lambda:not workers(home),"Stopped namespace and ADB reclaimed",20)
            assert all(not m["lease_id"] for m in agent.call("proxyPools.list")[0]["members"])
            operate(a,"start");state(a,"running")
            assert adb(a,"shell","settings","get","system","fury_fixture_marker")==b"DEVICE_A_DATA"
            installed=adb(a,"shell","pm","list","packages")
            assert b"org.furybrowser.inputtest" in installed,"Reopened APK state: "+installed.decode(errors="replace")[-2000:]+"\n"+adb(a,"shell","ls","-l","/data/app").decode(errors="replace")[-1500:]
            print("DEVICE_PERSISTENCE: PASS (confirmed stop releases pool; restart preserves actual Android data and installed app)",flush=True)
            before=workers(home);agent.process.kill();agent.process.wait(timeout=10);agent.log.close()
            wait(lambda:not workers(home),"Agent crash closes worker/QEMU/ADB namespace",40)
            def gone(pid):
                try:return (Path("/proc")/str(pid)/"stat").read_text().rsplit(')',1)[1].split()[0]=='Z'
                except FileNotFoundError:return True
            wait(lambda:all(gone(pid) for pid in before),"Exited worker reaped or zombie without live namespace resources",10)
            agent.start();state(a,"needs_recovery",20)
            agent.call("devices.start",dict(id=a["id"],revision=row(a)["revision"]),error=True)
            pool_row=agent.call("proxyPools.list")[0]
            lease=next(m["lease_id"] for m in pool_row["members"] if m["lease_device_id"]==a["id"])
            agent.call("proxyPools.recoverLease",dict(id=lease,confirm_closed=True),error=True)
            operate(a,"recover",confirmed=True);state(a,"stopped",60)
            assert all(not m["lease_id"] for m in agent.call("proxyPools.list")[0]["members"])
            interrupted=task("device_start",c,"Interrupted scheduled device")
            wait(lambda:any(r["phase"]=="device_wait" for r in task_row(interrupted)["history"]),"Persisted scheduled device submission before crash",180)
            agent.process.kill();agent.process.wait(timeout=10);agent.log.close()
            wait(lambda:not workers(home),"Scheduled worker closes after Agent crash",45)
            agent.start();state(c,"needs_recovery",20)
            assert task_row(interrupted)["review_required"] and task_row(interrupted)["history"][-1]["state"]=="interrupted"
            time.sleep(2);assert not workers(home) and row(c)["state"]=="needs_recovery","Restart never replays a device start"
            operate(c,"recover",confirmed=True);state(c,"stopped",60)
            retry=failed["id"]
            agent.call("farm.retry",dict(id=exhausted,run_ids=[retry],ack=True))
            wait(lambda:len(task_row(exhausted)["history"])==3,"Explicit failed-only retry is scheduled",20)
            def retried():
                result=task_row(exhausted)["history"][-1]
                assert result["state"]!="failed",result.get("code")
                return result["state"]=="done"
            wait(retried,"Failed-only retry reaches actual running guest",280)
            assert next(r for r in task_row(exhausted)["history"] if r["id"]==failed["id"])["code"]=="pool.exhausted"
            assert len([r for r in task_row(exhausted)["history"] if r["profile_id"]==a["id"]])==1,"No-op/successful target was not replayed";state(c,"running")
            operate(c,"stop",confirmed=True);state(c,"stopped",60)
            print("DEVICE_TASK_RESTART_RETRY: PASS (actual in-flight claim interrupted, no replay, explicit recovery and failed-only retry; immutable original failure)",flush=True)
            print("DEVICE_CRASH_RECOVERY: PASS (Agent kill tears down guests; restart is needs_recovery, no blind restart; OS-lease recovery before release)",flush=True)
            with contextlib.closing(sqlite3.connect(home/"fury.db")) as db:
                assert db.execute("PRAGMA integrity_check").fetchone()[0]=="ok"
                records=[r[0] for r in db.execute("SELECT record FROM android_devices")]
                assert all("fury:v1:" in r and "Device A" not in r and "dns-query" not in r for r in records)
            for device in devices:
                operate(device,"delete",confirmed=True);wait(lambda:row(device) is None,"Confirmed node data deletion",60)
            assert not list((home/"devices").glob("*/avds"))
            assert not rows() and not workers(home)
            print("DEVICE_DELETE_CLEANUP: PASS (confirmed stopped-only deletion, encrypted SQLite integrity, zero guest/ADB/worker leftovers)",flush=True)
        finally:
            for device_log in (home/"devices").glob("*/last-run.log"):
                (evidence/(device_log.parent.name+"-emulator.log")).write_bytes(device_log.read_bytes())
            with contextlib.suppress(Exception):reap_workers(home)
            agent.stop()
            wait(lambda:not workers(home),"Fixture device workers exited",45)
            if (home/"runtime.log").is_file():(evidence/"agent.log").write_bytes((home/"runtime.log").read_bytes())


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent",required=True,type=Path);parser.add_argument("--sdk",required=True,type=Path)
    parser.add_argument("--apk",required=True,type=Path);parser.add_argument("--session-root",type=Path,help=argparse.SUPPRESS)
    args=parser.parse_args();args.agent=args.agent.resolve();args.sdk=args.sdk.resolve();args.apk=args.apk.resolve()
    assert sys.platform.startswith("linux"),"Run inside the prepared Linux node"
    if args.session_root:session(args);return
    with support["fixture_home"]("fury-devices-") as path:
        root=Path(path);env=os.environ.copy()
        for name,value in dict(HOME="user",XDG_DATA_HOME="data",XDG_CONFIG_HOME="config",XDG_CACHE_HOME="cache",XDG_RUNTIME_DIR="runtime",TMPDIR="tmp").items():
            directory=root/value;directory.mkdir(mode=0o700);env[name]=str(directory)
        subprocess.run(["dbus-run-session","--",sys.executable,str(Path(__file__).resolve()),"--agent",str(args.agent),
            "--sdk",str(args.sdk),"--apk",str(args.apk),"--session-root",str(root)],env=env,check=True,timeout=1100)
    assert not root.exists();print("DEVICE_SCRATCH: PASS (private data/keyring/log scratch removed after process exit)",flush=True)


if __name__=="__main__":main()
