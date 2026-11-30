#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Windows native cloud-device workspace against real local Agent/WSL.

The test owns every record it creates. It preserves the user's running desktop,
browser environments, proxy settings and the node's other Android devices.
"""
import argparse
import concurrent.futures
import contextlib
import json
import http.server
import os
from pathlib import Path
import runpy
import socket
import ssl
import subprocess
import time
import urllib.request
import uuid

HERE=Path(__file__).resolve().parent
helpers=runpy.run_path(str(HERE/"verify-front-proxy.py"))
support=runpy.run_path(str(HERE/"test-mobile.py"))
wait=runpy.run_path(str(HERE/"verify-backup.py"))["wait"]
devices=runpy.run_path(str(HERE/"verify-devices.py"))
Dns=devices["Dns"]


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent",required=True,type=Path);parser.add_argument("--desktop",required=True,type=Path)
    parser.add_argument("--apk",required=True,type=Path);parser.add_argument("--distribution",default="Ubuntu")
    parser.add_argument("--empty-only",action="store_true")
    args=parser.parse_args();assert os.name=="nt"
    evidence=HERE.parent/"dist-win/devices";evidence.mkdir(exist_ok=True)
    before=helpers["desktop_config_digest"]()
    with helpers["fixture_home"]("fury-device-native-") as path,contextlib.ExitStack() as stack:
        home=Path(path);agent=helpers["Agent"](args.agent.resolve(),home/"missing-core.exe",home,native_endpoint=True)
        app=None
        node=subprocess.Popen(["wsl.exe","--distribution",args.distribution,"--exec","cat"],stdin=subprocess.PIPE,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            agent.start()
            with socket.socket() as reservation:reservation.bind(("127.0.0.1",0));port=reservation.getsockname()[1]
            with (home/"desktop.log").open("wb") as log:
                env={**agent.env,"FURY_AGENT":str(args.agent.resolve()),"WEBVIEW2_USER_DATA_FOLDER":str(home/"webview"),"WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS":f"--remote-debugging-port={port}"}
                app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
                endpoint=f"http://127.0.0.1:{port}";opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
                def ready():
                    assert app.poll() is None,"Owned desktop stays open"
                    try:
                        with opener.open(endpoint+"/json/version",timeout=1):return True
                    except OSError:return False
                wait(ready,"Native device workspace",30)
                def ui(stage,*data):
                    subprocess.run(["node",str(HERE/"verify-devices.mjs"),endpoint,stage,str(app.pid),str(args.apk.resolve()),*data],check=True,timeout=600)
                ui("empty")
                if not args.empty_only:
                    cert,key,_=support["certificate"](home)
                    doh=http.server.ThreadingHTTPServer(("127.0.0.1",0),Dns);doh.hits=0
                    context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);context.load_cert_chain(cert,key)
                    doh.socket=context.wrap_socket(doh.socket,server_side=True);stack.enter_context(support["serving"](doh))
                    exit_proxy=stack.enter_context(helpers["serve"](helpers["proxy"]("device-exit","exit-pass",{f"127.0.0.1:{doh.server_port}":doh.server_address})))
                    target=f"exit.invalid:{exit_proxy.server_address[1]}"
                    front=stack.enter_context(helpers["serve"](helpers["proxy"]("device-front","front-pass",{target:exit_proxy.server_address})))
                    wait(lambda:args.distribution in agent.call("deviceHost.nodes")["items"],"Fixture WSL node readiness",15)
                    report=agent.call("deviceHost.save",dict(distribution=args.distribution,sdk_root=""))["report"]
                    agent.call("network.front_proxy.set",dict(enabled=True,kind="http",host="127.0.0.1",port=front.server_address[1],username="device-front",password="front-pass",clear_auth=False))
                    proxy=agent.call("proxies.upsert",dict(id="",name="Native exit",kind="http",host="exit.invalid",port=exit_proxy.server_address[1],username="device-exit",password="exit-pass",
                        last_country=None,last_ip=None,last_timezone=None,last_location=None,checker_url=None,rotate_url=None))["id"]
                    agent.call("proxyPools.save",dict(name="Native exclusive pool",members=[dict(proxy_id=proxy,resource_kind="fixed")]))
                    def network_observation():
                        device=wait(lambda:next((d for d in agent.call("devices.list")["items"] if d["state"]=="running"),None),
                            "Ordinary native start reaches the real guest",300)
                        devices["observe_guest_dns"](report,device,doh,front,exit_proxy)
                        wait(lambda:b"package:org.furybrowser.inputtest" in devices["guest_adb"](report,device,"shell","pm","list","packages","org.furybrowser.inputtest"),
                            "Native APK picker installs the real Unicode fixture",180)
                        sync.write_text(json.dumps(devices["open_input_fixture"](report,device)),encoding="utf-8")
                        wait(lambda:sync.with_suffix(".sent").exists(),"Ordinary desktop input was submitted",80)
                        devices["verify_input_readback"](report,device)
                        sync.with_suffix(".verified").write_text("verified",encoding="utf-8")
                    sync=home/"input-ready.json"
                    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as observers:
                        observation=observers.submit(network_observation)
                        ui("flow",f"https://127.0.0.1:{doh.server_port}/dns-query",cert.read_text(),str(sync))
                        observation.result(timeout=60)
                    assert not agent.call("devices.list")["items"],"Ordinary native delete removed the actual record"
                    assert not any(m["lease_id"] for m in agent.call("proxyPools.list")[0]["members"])
                    assert doh.hits>0 and target in front.targets and f"127.0.0.1:{doh.server_port}" in exit_proxy.targets,"Windows front/exit carry real WSL Android DNS"
                    print("DEVICE_NATIVE_WINDOWS_ROUTE: PASS (host-side authenticated front/exit; namespace Android DNS; no hidden WSL localhost substitution)",flush=True)
                if not args.empty_only:
                    batch=[]
                    for name in ("Native batch ready","Native batch removed"):
                        batch.append(agent.call("devices.create",dict(name=name,ram_mib=2048,cores=1,width=720,height=1280,density=320,
                            proxy_id=proxy,pool_id=None,dns_url=f"https://127.0.0.1:{doh.server_port}/dns-query",dns_ca_pem=cert.read_text())))
                    wait(lambda:len(agent.call("devices.list")["items"])==2 and all(d["state"]=="stopped" for d in agent.call("devices.list")["items"]),"Mixed task fixtures initialized",70)
                    spec=dict(request_id=str(uuid.uuid4()),name="Native mixed device task",action="device_stop",once_at_ms=int(time.time()*1000)+12000,
                        close_after=False,urls=[],days=1,sites_per_day=[1,1],hours=[0,24],dwell_seconds=[1,1],follow_link=False,set_stage=False,at_once=2)
                    agent.call("farm.create",dict(spec=spec,targets=[dict(id=d["id"],name=d["name"],origin="local",resource="device") for d in batch]))
                    removed=next(d for d in agent.call("devices.list")["items"] if d["id"]==batch[1]["id"])
                    agent.call("devices.delete",dict(id=removed["id"],revision=removed["revision"],confirmed=True))
                    wait(lambda:len(agent.call("devices.list")["items"])==1,"One scheduled target removed before dispatch",60)
                    ui("task-batch")
                    remaining=agent.call("devices.list")["items"][0]
                    agent.call("devices.delete",dict(id=remaining["id"],revision=remaining["revision"],confirmed=True))
                    wait(lambda:not agent.call("devices.list")["items"],"Mixed task owned device reclaimed",60)
                subprocess.run(["pwsh","-NoProfile","-Command",f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null"],capture_output=True,check=True,timeout=8)
                app.wait(timeout=15);agent.stop();agent.start();assert not agent.call("devices.list")["items"]
                print("DEVICE_NATIVE_READBACK: PASS (independent IPC/Agent restart; no remaining device or pool lease)",flush=True)
        finally:
            if app and app.poll() is None:
                subprocess.run(["pwsh","-NoProfile","-Command",f"(Get-Process -Id {app.pid} -ErrorAction SilentlyContinue).CloseMainWindow() | Out-Null"],capture_output=True,timeout=8)
                try:app.wait(timeout=12)
                except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=10)
            if app:
                helpers["wait_windows_webview_exit"](home/"webview",app.pid)
            # Only records in this private fixture, and only through product
            # confirmations. A cleanup failure stays explicit, not discarded.
            with contextlib.suppress(Exception):
                for device in agent.call("devices.list")["items"]:
                    if device["state"] in ("running","starting"):
                        agent.call("devices.stop",dict(id=device["id"],revision=device["revision"],confirmed=True))
                        wait(lambda:all(d["state"] not in ("running","starting","stopping") for d in agent.call("devices.list")["items"]),"Owned native guest stops",50)
                    device=next(d for d in agent.call("devices.list")["items"] if d["id"]==device["id"])
                    agent.call("devices.delete",dict(id=device["id"],revision=device["revision"],confirmed=True))
                    wait(lambda:not agent.call("devices.list")["items"],"Owned node storage removed",60)
            agent.stop();node.stdin.close();node.wait(timeout=10)
            for name in ("desktop.log","runtime.log"):
                if (home/name).is_file():(evidence/("native-"+name)).write_bytes((home/name).read_bytes())
            time.sleep(1)
    assert not home.exists();assert helpers["desktop_config_digest"]()==before
    print("DEVICE_NATIVE_SCRATCH: PASS (fixture native/Agent/WSL handle and private data reclaimed; original user preferences retained)",flush=True)


if __name__=="__main__":main()
