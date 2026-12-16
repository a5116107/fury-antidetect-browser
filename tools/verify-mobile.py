#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Native AOSP/KVM and Fury manager acceptance. All devices/data are task-owned.

Runs only on Linux, under a private DBus/Secret Service session. SDK/image caches
are shared; writable Android data, ADB server and host credentials are disposable.
"""
import argparse
import contextlib
import os
from pathlib import Path
import http.server
import ssl
import re
import runpy
import signal
import socket
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / "verify-front-proxy.py"))
support = runpy.run_path(str(HERE / "test-mobile.py"))
gateway = support["gateway"]


def wait(check, label, seconds=45):
    deadline = time.monotonic() + seconds
    while True:
        result = check()
        if isinstance(result,ET.Element) or result: return result
        if time.monotonic() >= deadline: raise AssertionError(label)
        time.sleep(.3)


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0));return sock.getsockname()[1]


def run(args, root, guest_check=None):
    avds = root / "avds";avds.mkdir();avd=avds / "FuryAcceptance.avd";avd.mkdir()
    image = args.sdk / "system-images/android-35/default/x86_64"
    assert (image / "system.img").is_file(), "Pinned AOSP image installed"
    (avds / "FuryAcceptance.ini").write_text(f"avd.ini.encoding=UTF-8\npath={avd}\ntarget=android-35\n")
    (avd / "config.ini").write_text(f"""avd.ini.encoding=UTF-8
AvdId=FuryAcceptance
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=4
hw.ramSize=3072
hw.gpu.enabled=yes
hw.gpu.mode=swiftshader
hw.lcd.width=720
hw.lcd.height=1280
hw.lcd.density=320
hw.keyboard=yes
hw.keyboard.lid=no
hw.mainKeys=no
hw.sdCard=no
hw.camera.back=none
hw.camera.front=none
disk.dataPartition.size=2048M
image.sysdir.1={image}/
tag.id=default
target=android-35
showDeviceFrame=no
""")
    adb_port = port()
    # Emulator console must use a free even port in the documented range.
    for console in range(5580,5682,2):
        try:
            with socket.socket() as a, socket.socket() as b:
                a.bind(("127.0.0.1",console));b.bind(("127.0.0.1",console+1))
            break
        except OSError: continue
    else:
        raise RuntimeError("No free emulator console/ADB port pair in the acceptance range")
    env={**{k:v for k,v in os.environ.items() if k.lower() not in ("http_proxy","https_proxy","all_proxy")},
         "ANDROID_AVD_HOME":str(avds),"ANDROID_SDK_ROOT":str(args.sdk),
         "ANDROID_USER_HOME":str(root/"android-user"),"ANDROID_EMULATOR_HOME":str(root/"emulator-home"),
         "XDG_CONFIG_HOME":str(root/"config"),
         "ANDROID_HOME":str(args.sdk),"ANDROID_ADB_SERVER_PORT":str(adb_port),
         "ADB_SERVER_SOCKET":f"tcp:127.0.0.1:{adb_port}"}
    adb=args.sdk / "platform-tools/adb"
    serial=f"emulator-{console}"
    def command(*parts, timeout=20, check=True):
        result=subprocess.run([str(adb),"-P",str(adb_port),"-s",serial,*parts],env=env,
            capture_output=True,timeout=timeout)
        if check and result.returncode:raise AssertionError(f"ADB {parts[0]} failed: {result.stderr.decode(errors='replace')[:240]}")
        return result.stdout
    processes=[]
    with contextlib.ExitStack() as stack:
        log=stack.enter_context((root / "emulator.log").open("wb"))
        adb_log=stack.enter_context((root / "adb.log").open("wb"))
        server=subprocess.Popen([str(adb),"-L",f"tcp:{adb_port}","nodaemon","server"],env=env,stdout=adb_log,stderr=adb_log)
        processes.append(server)
        emulator=None
        try:
            def adb_ready():
                if server.poll() is not None:raise AssertionError("Owned ADB server exited before readiness")
                try:
                    with socket.create_connection(("127.0.0.1",adb_port),timeout=.3):return True
                except OSError:return False
            # An early ADB client can fork another server before nodaemon binds,
            # escaping the process handle and leaking a daemon on every run.
            wait(adb_ready,"Owned ADB server readiness",10)
            emulator=subprocess.Popen([str(args.sdk / "emulator/emulator"),"-avd","FuryAcceptance","-port",str(console),
                "-no-window","-no-audio","-no-boot-anim","-no-snapshot","-gpu","swiftshader","-accel","on",
                "-no-metrics","-no-snapshot-save",*getattr(args,"extra_emulator_args",[])],env=env,stdout=log,stderr=log,
                pass_fds=getattr(args,"emulator_fds",()),start_new_session=True)
            processes.append(emulator)
            def booted():
                if emulator.poll() is not None:
                    raise AssertionError("AOSP exited before boot: "+(root/"emulator.log").read_text(errors="replace")[-3000:])
                return command("shell","getprop","sys.boot_completed",check=False,timeout=3).strip()==b"1"
            wait(booted,"Actual Android boot_completed",180)
            version=command("shell","getprop","ro.build.version.release").decode().strip()
            packages=command("shell","pm","list","packages").decode()
            assert "com.google.android.gms" not in packages and "com.android.vending" not in packages,"AOSP without Play/GMS"
            command("shell","settings","put","global","window_animation_scale","0")
            command("shell","settings","put","global","transition_animation_scale","0")
            command("shell","settings","put","global","animator_duration_scale","0")
            command("shell","input","keyevent","82")
            command("install","-r",str(args.apk),timeout=45)
            command("shell","am","start","-n","org.furybrowser.manager/.MainActivity")
            def tree():
                command("shell","uiautomator","dump","/data/local/tmp/fury-ui.xml",timeout=15)
                # A fresh Activity may not be idle yet; uiautomator can exit0
                # without publishing a hierarchy. Keep the bounded readiness
                # check pending rather than failing before the form exists.
                content=command("shell","cat","/data/local/tmp/fury-ui.xml",check=False)
                return ET.fromstring(content) if content.strip() else ET.Element("hierarchy")
            wait(lambda:any(n.attrib.get("text")=="验证并连接" for n in tree().iter("node")),"Actual native manager form",30)
            # Capture only after leaving the credential form (FLAG_SECURE).
            print(f"AOSP_NATIVE_BOOT: PASS (Android {version}, KVM, no GMS/Play, APK installed, actual native pairing form)",flush=True)
            if guest_check is not None:
                guest_check(command)
            if not args.boot_only:
                manager_flow(args,root,command,tree,stack)
            command("emu","kill")
            assert emulator.wait(timeout=20)==0,"Emulator confirms clean exit"
            print("AOSP_NORMAL_STOP: PASS (owned emulator exited before releasing data/port resources)",flush=True)
        finally:
            for process in reversed(processes):
                if process.poll() is None:
                    if process is emulator:os.killpg(process.pid,signal.SIGTERM)
                    else:process.terminate()
                    try:process.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        if process is emulator:os.killpg(process.pid,signal.SIGKILL)
                        else:process.kill()
                        process.wait(timeout=10)
            for name in ("emulator.log","adb.log"):
                if (root/name).is_file():
                    (args.evidence/name).write_bytes((root/name).read_bytes())


def manager_flow(args,root,command,tree,stack):
    assert args.agent and args.core, "Actual Agent and Chromium paths are required"
    stack.enter_context(runpy.run_path(str(HERE/"verify-backup.py"))["secret_service"](root))
    home=root/"agent";home.mkdir()
    agent=helpers["Agent"](args.agent,args.core,home)
    health=runpy.run_path(str(HERE/"verify-health.py"))
    devices_runtime=runpy.run_path(str(HERE/"verify-devices.py"))
    cert,key,pin=support["certificate"](root)
    dns_server=http.server.ThreadingHTTPServer(("127.0.0.1",0),devices_runtime["Dns"]);dns_server.hits=0
    tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);tls.load_cert_chain(cert,key)
    dns_server.socket=tls.wrap_socket(dns_server.socket,server_side=True);stack.enter_context(support["serving"](dns_server))
    origin=stack.enter_context(helpers["serve"](helpers["Server"](("127.0.0.1",0),health["Origin"])))
    class Routes(health["Routes"]):
        def __contains__(self,target):return target==f"127.0.0.1:{dns_server.server_port}" or super().__contains__(target)
        def __getitem__(self,target):return dns_server.server_address if target==f"127.0.0.1:{dns_server.server_port}" else super().__getitem__(target)
    exit_proxy=stack.enter_context(helpers["serve"](helpers["proxy"]("exit-user","exit-pass",Routes(origin.server_address))))
    target=f"exit.invalid:{exit_proxy.server_address[1]}"
    front=stack.enter_context(helpers["serve"](helpers["proxy"]("front-user","front-pass",{target:exit_proxy.server_address})))
    agent.env["FURY_IP_CHECK"]="http://check.invalid/ip"
    agent.start();stack.callback(agent.stop)
    api_port=port()
    agent.call("localApi.settings.save",dict(enabled=True,port=api_port))
    wait(lambda: agent.call("localApi.settings.get")["listener"]["state"]=="listening","Actual loopback API readiness")
    agent.call("network.front_proxy.set",dict(enabled=True,kind="http",host="127.0.0.1",port=front.server_address[1],username="front-user",password="front-pass",clear_auth=False))
    proxy=agent.call("proxies.upsert",dict(id="",name="Mobile exit",kind="http",host="exit.invalid",port=exit_proxy.server_address[1],username="exit-user",password="exit-pass"))["id"]
    persona=next(p for p in agent.call("personas.list") if p["os"].startswith("Windows "))
    profile=agent.call("profiles.upsert",dict(id="",project_id=None,name="Mobile acceptance",notes="",tags=[],status="",persona_id=persona["id"],fp_seed=91,
        proxy_id=proxy,timezone="Etc/UTC",languages=["en-US","en"],overrides={},start_urls=["http://check.invalid/business"],allow_no_proxy=False,last_opened_at=None))["id"]
    task=agent.call("farm.create",dict(spec=dict(name="Mobile pending task",action="health",urls=[],days=1,sites_per_day=[1,1],once_at_ms=int(time.time()*1000)+3600000),
        targets=[dict(id=profile,name="Mobile acceptance",origin="local")]))["id"]
    # Prepare the saved, stopped task target before the slow native pairing
    # journey. It allocates no second guest and fails early with real node evidence.
    agent.call("deviceHost.save",dict(distribution="",sdk_root=str(args.sdk)))
    device=agent.call("devices.create",dict(name="Mobile scheduled device",ram_mib=2048,cores=1,width=720,height=1280,density=320,
        proxy_id=proxy,pool_id=None,dns_url=f"https://127.0.0.1:{dns_server.server_port}/dns-query",dns_ca_pem=cert.read_text()))
    def device_row():return next(d for d in agent.call("devices.list")["items"] if d["id"]==device["id"])
    def prepared_device():
        row=device_row()
        if row["state"] in ("needs_recovery","error"):
            print("MOBILE_PREPARE_DEVICE_ERROR:",row.get("last_error"),flush=True)
            log=home/"runtime.log"
            if log.exists():(args.evidence/"device-task-agent-failure.log").write_bytes(log.read_bytes())
            raise AssertionError("Saved mobile task device: "+str(row.get("last_error")))
        return row["state"]=="stopped"
    wait(prepared_device,"Saved mobile task device readiness",60)
    scopes=["status:read","profiles:read","tasks:read","health:read"]
    credential=agent.call("localApi.tokens.create",dict(name="Mobile reader",scopes=scopes))
    tls_port=port()
    ingress=gateway["Gateway"](("127.0.0.1",tls_port),gateway["tls_context"](cert,key),f"10.0.2.2:{tls_port}",api_port)
    stack.enter_context(support["serving"](ingress))

    def nodes():return list(tree().iter("node"))
    density=int(re.findall(r"\d+",command("shell","wm","density").decode())[-1])
    minimum_button_height=round(48*density/160)
    def find(label):
        visible=[]
        for node in nodes():
            bounds=list(map(int,re.findall(r"\d+",node.attrib.get("bounds",""))))
            if len(bounds)!=4 or bounds[2]<=bounds[0] or bounds[3]<=bounds[1]:continue
            # UIAutomator also exposes a button's clipped sliver beneath the
            # navigation inset. Scroll the ordinary control fully into view
            # instead of tapping a tiny visible rectangle/system navigation.
            if node.attrib.get("class")=="android.widget.Button" and (bounds[3]-bounds[1]<minimum_button_height or node.attrib.get("enabled")=="false"):continue
            visible.append(node)
        labeled=next((n for n in visible if n.attrib.get("content-desc")==label),None)
        return labeled if labeled is not None else next((n for n in visible if n.attrib.get("text")==label),None)
    def deny_keyboard_contacts():
        visible=nodes()
        if any("Android Keyboard (AOSP)" in n.attrib.get("text","") for n in visible):
            denied=next(n for n in visible if n.attrib.get("text") in ("DON’T ALLOW","DON'T ALLOW"))
            bounds=list(map(int,re.findall(r"\d+",denied.attrib["bounds"])))
            command("shell","input","tap",str((bounds[0]+bounds[2])//2),str((bounds[1]+bounds[3])//2))
    def swipe(top):
        bounds=list(map(int,re.findall(r"\d+",tree().find("node").attrib["bounds"])))
        width=bounds[2];height=bounds[3]
        command("shell","input","swipe",str(width//2),str(int(height*(.35 if top else .8))),
            str(width//2),str(int(height*(.8 if top else .35))),"300")
    def click(label):
        deny_keyboard_contacts()
        # UIAutomator includes fields covered by the IME. Tapping those bounds
        # would type an unrelated keyboard character instead of focusing them.
        if b"mInputShown=true" in command("shell","dumpsys","input_method"):
            command("shell","input","keyevent","4")
        node=find(label)
        for direction in ("top","bottom","bottom","top","top"):
            if node is not None:break
            swipe(direction=="top")
            node=find(label)
        if node is None:
            labels=[n.attrib.get("content-desc") or n.attrib.get("text") for n in nodes() if n.attrib.get("class")!="android.widget.EditText"]
            raise AssertionError("Native control "+label+"; visible labels="+str(labels))
        bounds=list(map(int,re.findall(r"\d+",node.attrib["bounds"])))
        x=(bounds[0]+bounds[2])//2;y=(bounds[1]+bounds[3])//2
        command("shell","input","tap",str(x),str(y))
    def fill(label,value):
        click(label)
        deny_keyboard_contacts()
        focus=next((n for n in nodes() if n.attrib.get("focused")=="true" and n.attrib.get("class")=="android.widget.EditText"),None)
        for _ in range(10):
            if focus is not None and focus.attrib.get("content-desc")==label:break
            # Native focus traversal also scrolls a field clear of the IME.
            command("shell","input","keyevent","61")
            focus=next((n for n in nodes() if n.attrib.get("focused")=="true" and n.attrib.get("class")=="android.widget.EditText"),None)
        assert focus is not None and focus.attrib.get("content-desc")==label,"Actual focus belongs to "+label
        command("shell","input","keycombination","113","29")
        command("shell","input","keyevent","67")
        # All supplied values are fixture-only ASCII, never printed to evidence.
        # adb shell joins argv: input's %s token preserves literal spaces.
        # Empty input is already cleared; do not invoke input with no text arg.
        if value:command("shell","input","text",value.replace(" ","%s"))
        if not label.startswith("访问令牌"):
            observed=next(n for n in nodes() if n.attrib.get("content-desc")==label)
            actual=observed.attrib.get("text","")
            assert actual==value,f"Native field readback {label}: expected length {len(value)}, actual length {len(actual)}"
    def launch():command("shell","am","start","-n","org.furybrowser.manager/.MainActivity")
    def screenshot(name):
        data=command("exec-out","screencap","-p")
        assert data.startswith(b"\x89PNG")
        (args.evidence/name).write_bytes(data)
    def pair(token,expected_resource="Mobile acceptance"):
        fill("节点名称","Acceptance")
        fill("HTTPS 节点地址",f"https://10.0.2.2:{tls_port}")
        fill("证书 SHA256 指纹",pin)
        fill("访问令牌（仅此次显示）",token)
        command("shell","input","keyevent","4")
        # A later focus transition must not alter earlier fields.
        for label,expected in [("HTTPS 节点地址",f"https://10.0.2.2:{tls_port}"),("证书 SHA256 指纹",pin)]:
            click(label)
            observed=next(n for n in nodes() if n.attrib.get("content-desc")==label)
            actual=observed.attrib.get("text","")
            assert actual==expected,f"Final native field readback {label}: expected length {len(expected)}, actual length {len(actual)}; differing codepoints="+str([(i,ord(c)) for i,c in enumerate(actual) if i>=len(expected) or c!=expected[i]])
            command("shell","input","keyevent","4")
        click("验证并连接")
        try:
            wait(lambda:find("环境随行"),"Actual pinned TLS pairing",30)
        except AssertionError:
            labels=[n.attrib.get("text") for n in nodes() if n.attrib.get("class") in ("android.widget.TextView","android.widget.Button")]
            print("MOBILE_PAIR_DIAGNOSTIC: "+str(labels),flush=True)
            crash=command("logcat","-d","-s","AndroidRuntime:E",check=False).decode(errors="replace")
            if crash.strip():print("MOBILE_CRASH: "+crash[-3500:],flush=True)
            raise
        wait(lambda:find(expected_resource),"Native resource list from actual host",30)
    if args.devices_only:
        reader=agent.call("localApi.tokens.create",dict(name="Phone device reader",scopes=["status:read","devices:read"]))
        pair(reader["token"],"Mobile scheduled device")
        assert find("环境") is None and find("任务") is None,"Device-only pairing requires no browser/task authority"
        assert find("启动设备") is None and find("停止设备") is None,"Reader hides device write controls"
        prefs=command("shell","su","0","cat","/data/data/org.furybrowser.manager/shared_prefs/connection.xml").decode()
        for private in (reader["token"],"exit.invalid","front-pass","exit-pass","sdk_root","dns_url","generation"):
            assert private not in prefs,"Device cache is minimal and token is encrypted"
        screenshot("devices-reader-light.png")
        command("shell","am","force-stop","org.furybrowser.manager");launch()
        wait(lambda:find("Mobile scheduled device"),"Device-only process recreation selects an authorized section",35)
        agent.call("localApi.tokens.revoke",dict(id=reader["id"]));click("刷新")
        wait(lambda:find("验证并连接"),"Device-only revoke clears local secret",25)
        operator=agent.call("localApi.tokens.create",dict(name="Phone device operator",scopes=["status:read","devices:read","devices:start","devices:stop"]))
        pair(operator["token"],"Mobile scheduled device")
        for closed in ("环境","任务","打开画面","输入文字","安装 APK","删除设备","恢复设备"):
            assert find(closed) is None,"Desktop-only device operation is absent on the phone"
        fill("搜索设备","no-device-match");click("搜索")
        wait(lambda:find("没有匹配的设备，请在主机创建并准备设备"),"Native device filtered empty state")
        fill("搜索设备","");click("搜索");wait(lambda:find("Mobile scheduled device"),"Native device search restores actual record")
        click("启动设备");wait(lambda:find("启动这台设备？"),"Start requires explicit confirmation")
        submitted_at=time.monotonic()
        click("确认")
        acknowledged={"设备启停请求已提交，正在读取实际状态；不会重复发送操作","主机已确认操作，状态已更新","设备实际状态已确认"}
        wait(lambda:any(n.attrib.get("text") in acknowledged for n in nodes()),"Native phone receives the device submission acknowledgement",100)
        print("MOBILE_CLOUD_ACK: PASS (native acknowledgement after pinned SDK preflight; %.3fs; no automatic write replay)"%(time.monotonic()-submitted_at),flush=True)
        wait(lambda:device_row()["state"]=="running","Actual phone command starts independent AOSP cloud device",300)
        try:
            wait(lambda:find("设备实际状态已确认"),"Phone follows the submitted action to confirmed running state",55)
        except BaseException:
            screenshot("devices-state-failed.png")
            (args.evidence/"devices-state-failed.xml").write_bytes(ET.tostring(tree()))
            raise
        if find("停止设备") is None:
            screenshot("devices-running-before-scroll.png")
            (args.evidence/"devices-running-before-scroll.xml").write_bytes(ET.tostring(tree()))
            swipe(False)
        wait(lambda:find("停止设备"),"Phone follows submitted action to confirmed running state",55)
        assert not agent.call("status")["running"],"A cloud device start is not a browser profile"
        print("MOBILE_CLOUD_START: PASS (device-only pair/read/write scopes, revoke/recreate, ordinary native confirm → actual AOSP running; no hidden browser/ADB UI)",flush=True)
        for mode in ("yes","no"):
            command("shell","cmd","uimode","night",mode)
            wait(lambda:find("环境随行"),"Native device theme recreation")
            screenshot("devices-"+("dark" if mode=="yes" else "light")+".png")
        command("shell","settings","put","system","accelerometer_rotation","0");command("shell","settings","put","system","user_rotation","1")
        wait(lambda:find("环境随行"),"Native device landscape");screenshot("devices-landscape.png")
        command("shell","settings","put","system","user_rotation","0");command("shell","settings","put","system","font_scale","1.3")
        wait(lambda:find("环境随行"),"Native device large font");screenshot("devices-large-text.png")
        command("shell","settings","put","system","font_scale","1.0")
        click("停止设备");wait(lambda:find("停止这台设备？"),"Phone stop is separately confirmed");click("确认")
        wait(lambda:device_row()["state"]=="stopped","Actual device exit confirmed after phone stop",80)
        wait(lambda:find("启动设备"),"Phone follows actual exit to stopped state",40)
        assert not devices_runtime["workers"](home),"No cloud worker after confirmed stop"
        agent.call("localApi.settings.save",dict(enabled=False,port=api_port));click("刷新")
        wait(lambda:any("离线" in n.attrib.get("text","") for n in nodes()),"Device-only offline cache")
        assert find("Mobile scheduled device") is not None
        assert not any(n.attrib.get("text")=="启动设备" and n.attrib.get("enabled")=="true" for n in nodes()),"Offline device cache stays read-only"
        screenshot("devices-offline.png")
        agent.call("localApi.settings.save",dict(enabled=True,port=api_port));wait(lambda:agent.call("localApi.settings.get")["listener"]["state"]=="listening","Device API recovery")
        click("刷新")
        try:
            wait(lambda:any("已连接 · TLS 已验证" in n.attrib.get("text","") for n in nodes()),"Device manual reconnect")
            # A successful refresh can leave the action below the viewport.
            # Require an ordinary scroll to an enabled full-size control.
            for _ in range(3):
                if find("启动设备") is not None:break
                swipe(False)
            assert find("启动设备") is not None,"Recovered device start control is enabled and reachable"
            assert device_row()["state"]=="stopped","Reconnection never replays a device action"
            screenshot("devices-reconnected.png")
        except AssertionError:
            screenshot("devices-reconnect-failure.png")
            labels=[(n.attrib.get("text"),n.attrib.get("enabled"),n.attrib.get("bounds")) for n in nodes() if n.attrib.get("class")!="android.widget.EditText"]
            print("MOBILE_DEVICE_RECONNECT_DIAGNOSTIC:",labels,flush=True)
            raise
        click("断开此节点");click("断开连接");wait(lambda:find("验证并连接"),"Device logout clears phone secrets")
        current=device_row();agent.call("devices.delete",dict(id=current["id"],revision=current["revision"],confirmed=True))
        wait(lambda:not agent.call("devices.list")["items"],"Fixture device data removed",70)
        print("MOBILE_CLOUD_STOP_RECOVERY: PASS (actual stop/exit, 2 themes/rotation/large font, search/empty/offline read-only/manual recovery/logout, desktop-only deletion and zero cloud worker)",flush=True)
        return
    pair(credential["token"])
    assert find("加载更多") is None,"A null API cursor means the last page, not another request"
    assert find("启动环境") is None and find("停止环境") is None,"Reader has no lifecycle controls"
    prefs=command("shell","su","0","cat","/data/data/org.furybrowser.manager/shared_prefs/connection.xml").decode()
    assert credential["token"] not in prefs and "secret" in prefs and "iv" in prefs,"Actual Keystore ciphertext, no plaintext token"
    assert "exit-pass" not in prefs and "front-pass" not in prefs and "exit.invalid" not in prefs,"Cache contains only mobile summaries"
    screenshot("manager-reader-light.png")
    command("shell","am","force-stop","org.furybrowser.manager");launch()
    wait(lambda:find("Mobile acceptance"),"Actual process recreation restores Keystore connection",30)
    click("查看体检记录")
    wait(lambda:any("尚无体检记录" in n.attrib.get("text","") for n in nodes()),"Untested health never becomes passed")
    print("MOBILE_PAIRING: PASS (actual pinned TLS, scoped host identity, native list, Keystore ciphertext and process recreation; reader hides execution controls)",flush=True)

    # Revoke from the host, then verify the phone actually erases its secret.
    agent.call("localApi.tokens.revoke",dict(id=credential["id"]))
    click("刷新")
    wait(lambda:find("验证并连接"),"Immediate token revocation leaves connection form",30)
    prefs=command("shell","su","0","cat","/data/data/org.furybrowser.manager/shared_prefs/connection.xml").decode()
    assert 'name="secret"' not in prefs and 'name="iv"' not in prefs,"Revocation clears local encrypted token"
    print("MOBILE_REVOCATION: PASS (host revoke → actual 401 → secret erased; non-secret node metadata retained)",flush=True)
    # Clear only this owned test package's local data before the operator scope case.
    command("shell","pm","clear","org.furybrowser.manager");launch()
    operator=agent.call("localApi.tokens.create",dict(name="Mobile operator",scopes=scopes+["profiles:start","profiles:stop","tasks:cancel"]))
    pair(operator["token"])
    click("启动环境");click("确认")
    wait(lambda:profile in agent.call("status")["running"],"Native mobile command actually starts Chromium",45)
    wait(lambda:any("主机已确认操作" in n.attrib.get("text","") for n in nodes()),"Actual start acknowledgement")
    click("刷新");wait(lambda:find("停止环境"),"Actual host running readback")
    screenshot("manager-running-light.png")
    click("停止环境");click("确认")
    wait(lambda:profile not in agent.call("status")["running"],"Native mobile command actually stops Chromium",30)
    click("刷新");wait(lambda:find("启动环境"),"Stopped readback")
    print("MOBILE_LIFECYCLE: PASS (ordinary native buttons, explicit confirmation, real Chromium start/stop and host readback through existing two-hop configuration)",flush=True)
    click("任务")
    wait(lambda:find("Mobile pending task"),"Native local task list")
    click("取消任务");click("确认")
    wait(lambda:next(f for f in agent.call("farm.list")["farms"] if f["id"]==task)["cancelled"],"Native cancellation persists")
    click("刷新");wait(lambda:find("已取消"),"Native cancelled readback")
    print("MOBILE_TASKS: PASS (native task summary/cancel → sole scheduler → persisted cancellation and readback)",flush=True)
    def device_task(name,action,at):
        return agent.call("farm.create",dict(spec=dict(name=name,action=action,urls=[],days=1,sites_per_day=[1,1],once_at_ms=at,
            close_after=False,follow_link=False,set_stage=False),targets=[dict(id=device["id"],name=device["name"],origin="local",resource="device")]))["id"]
    future=device_task("Mobile device future","device_start",int(time.time()*1000)+3600000)
    click("刷新");wait(lambda:find("Mobile device future"),"Phone reads actual typed device task")
    click("取消任务")
    try:
        wait(lambda:find("停止后续派发；已提交的设备动作仍会核对结果，取消不会撤回已生效的动作。"),"Device-specific cancellation confirmation")
    except AssertionError:
        screenshot("manager-device-task-failure.png")
        labels=[(n.attrib.get("class"),n.attrib.get("text"),n.attrib.get("bounds")) for n in nodes() if n.attrib.get("class")!="android.widget.EditText"]
        print("MOBILE_DEVICE_TASK_CONTROLS:",labels,flush=True)
        raise
    click("确认");wait(lambda:next(f for f in agent.call("farm.list")["farms"] if f["id"]==future)["cancelled"],"Phone cancellation persists for device task")
    print("MOBILE_DEVICE_CANCEL: PASS (actual device-specific confirmation, ordinary phone control and persisted cancel; no opposite action)",flush=True)
    noop=device_task("Mobile device no-op","device_stop",1)
    def noop_finished():
        record=next(f for f in agent.call("farm.list")["farms"] if f["id"]==noop)
        return record["history"] and record["history"][-1]["code"]=="task.deviceAlready"
    wait(noop_finished,"Actual stopped-device task finishes")
    fill("搜索任务","Mobile device no-op");click("搜索")
    wait(lambda:find("Mobile device no-op"),"Phone reads the actual device no-op task")
    for _ in range(4):
        if find("设备已处于目标状态，本次无需变更。") is not None:break
        swipe(False)
    assert find("设备已处于目标状态，本次无需变更。") is not None,"Phone displays the actual no-op result instead of unknown"
    fill("搜索任务","");click("搜索");wait(lambda:find("Mobile pending task"),"Original task list restored after search")
    assert device_row()["state"]=="stopped","Phone task management did not launch any cloud guest"
    current=device_row();agent.call("devices.delete",dict(id=current["id"],revision=current["revision"],confirmed=True))
    wait(lambda:not agent.call("devices.list")["items"],"Saved test device removed",60)
    print("MOBILE_DEVICE_TASKS: PASS (actual APK device task read/cancel/explicit device confirmation/no-op result; least scope unchanged, no cloud guest launched)",flush=True)
    for mode in ("yes","no"):
        command("shell","cmd","uimode","night",mode)
        wait(lambda:find("环境随行"),"Native theme recreation")
        screenshot("manager-"+("dark" if mode=="yes" else "light")+".png")
    command("shell","settings","put","system","accelerometer_rotation","0")
    command("shell","settings","put","system","user_rotation","1")
    wait(lambda:find("环境随行"),"Native landscape recreation")
    screenshot("manager-landscape.png")
    command("shell","settings","put","system","font_scale","1.3")
    wait(lambda:find("环境随行"),"Native large text recreation")
    screenshot("manager-large-text.png")
    command("shell","settings","put","system","font_scale","1.0")
    command("shell","settings","put","system","user_rotation","0")
    # Switch off only the owned upstream. Phone must retain prior records,
    # disable writes and recover on a manual refresh, never queue a replay.
    agent.call("localApi.settings.save",dict(enabled=False,port=api_port))
    click("刷新")
    wait(lambda:any("离线" in n.attrib.get("text","") or "未确认" in n.attrib.get("text","") for n in nodes()),"Native offline error state",30)
    assert find("Mobile pending task") is not None,"Offline cache retained"
    screenshot("manager-offline.png")
    agent.call("localApi.settings.save",dict(enabled=True,port=api_port))
    wait(lambda:agent.call("localApi.settings.get")["listener"]["state"]=="listening","Upstream recovery")
    click("刷新");wait(lambda:any("已连接" in n.attrib.get("text","") for n in nodes()),"Manual reconnection")
    # Logout is below content; scroll using actual touch before selecting it.
    swipe(False)
    click("断开此节点");click("断开连接")
    wait(lambda:find("验证并连接"),"Actual logout")
    prefs=command("shell","su","0","cat","/data/data/org.furybrowser.manager/shared_prefs/connection.xml").decode()
    assert 'name="secret"' not in prefs,"Logout erases secret"
    assert len(agent.call("profiles.list"))==1,"Logout never deletes host profiles"
    print("MOBILE_RECOVERY_VISUAL: PASS (actual light/dark, landscape, large text, offline cached read, manual reconnection and logout; host data retained)",flush=True)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk",type=Path,required=True)
    parser.add_argument("--apk",type=Path,required=True)
    parser.add_argument("--agent",type=Path)
    parser.add_argument("--core",type=Path)
    parser.add_argument("--boot-only",action="store_true")
    parser.add_argument("--devices-only",action="store_true",help="Verify native device-only pairing and real cloud-device lifecycle")
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--session-root",type=Path)
    args=parser.parse_args();args.evidence.mkdir(parents=True,exist_ok=True)
    if args.session_root:
        run(args,args.session_root);return
    with tempfile.TemporaryDirectory(prefix="fury-mobile-") as temporary:
        root=Path(temporary)
        env={**os.environ,"XDG_DATA_HOME":str(root/"keyring-data"),"XDG_RUNTIME_DIR":str(root/"runtime")}
        Path(env["XDG_RUNTIME_DIR"]).mkdir(mode=0o700)
        subprocess.run(["dbus-run-session","--",sys.executable,str(Path(__file__).resolve()),*sys.argv[1:],"--session-root",str(root)],env=env,check=True,timeout=1000 if args.devices_only else 600)
    assert not root.exists()
    print("MOBILE_SCRATCH: PASS (all owned device/keyring/TLS data reclaimed; caches retained)",flush=True)


if __name__=="__main__":main()
