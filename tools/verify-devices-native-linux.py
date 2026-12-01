#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""GTK/WebKit cloud-device controls, private X11/DBus/keyring and real AOSP."""
import argparse
import contextlib
import ctypes
import http.server
import os
from pathlib import Path
import runpy
import signal
import ssl
import subprocess
import sys

HERE=Path(__file__).resolve().parent
helpers=runpy.run_path(str(HERE/"verify-front-proxy.py"))
backup=runpy.run_path(str(HERE/"verify-backup.py"))
linux=runpy.run_path(str(HERE/"verify-linux.py"))
mobile=runpy.run_path(str(HERE/"test-mobile.py"))
devices=runpy.run_path(str(HERE/"verify-devices.py"))
wait=backup["wait"]


def read_accessibility(app, read, label, timeout=30):
    from gi.repository import GLib

    def check():
        assert app.poll() is None,"Owned native Linux device workspace stays open"
        try:
            return read()
        except GLib.GError as error:
            # WebKit replaces accessible subtrees when a modal is closed or
            # result navigation settles. Re-read, never replay a UI action.
            if error.domain!="atspi_error":raise
            return None
    return wait(check,label,timeout)


def accessible_title(node):
    from gi.repository import Atspi
    title=node.get_name()
    if not title and node.get_text_iface():title=Atspi.Text.get_text(node,0,-1)
    return title or ""


def device_task_details(nodes):
    titles=[accessible_title(node) for node in nodes()]
    assert not any(title in ("URLs (one per line)","访问网址（每行一个）") for title in titles),"Device task has no browser URL fields"
    return titles if any(any(label in title for label in ("Results reflect the confirmed device state.","结果以设备实际状态为准。")) for title in titles) else None


def session(args):
    import gi
    gi.require_version("Atspi","2.0")
    from gi.repository import Atspi,GLib
    Atspi.init();Atspi.set_timeout(1500,1500)
    root=args.session_root;home=root/"agent";home.mkdir()
    agent=helpers["Agent"](args.agent,home/"missing-core",home,native_endpoint=True)
    evidence=HERE.parent/"dist-win/devices";evidence.mkdir(exist_ok=True)
    app=wm=None
    with backup["secret_service"](root),contextlib.ExitStack() as stack,(home/"desktop.log").open("wb") as log:
        cert,key,_=mobile["certificate"](root)
        doh=http.server.ThreadingHTTPServer(("127.0.0.1",0),devices["Dns"]);doh.hits=0
        context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);context.load_cert_chain(cert,key)
        doh.socket=context.wrap_socket(doh.socket,server_side=True);stack.enter_context(mobile["serving"](doh))
        exit_proxy=stack.enter_context(helpers["serve"](helpers["proxy"]("linux-exit","exit-pass",{f"127.0.0.1:{doh.server_port}":doh.server_address})))
        target=f"exit.invalid:{exit_proxy.server_address[1]}"
        front=stack.enter_context(helpers["serve"](helpers["proxy"]("linux-front","front-pass",{target:exit_proxy.server_address})))
        def nodes():
            desktop=Atspi.get_desktop(0);queue=[desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
            queue=[n for n in queue if n and n.get_process_id()==app.pid];found=[]
            while queue and len(found)<2500:
                node=queue.pop(0)
                if node is None:continue
                found.append(node);queue.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(),2500-len(found))))
            return found
        def find(name,roles=None,contains=False):
            names=(name,) if isinstance(name,str) else name
            def locate():
                for node in nodes():
                    title=accessible_title(node)
                    if (title in names or contains and any(value in title for value in names)) and (roles is None or node.get_role() in roles):
                        if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                        if node.get_state_set().contains(Atspi.StateType.SHOWING):return node
                return None
            try:return read_accessibility(app,locate,"Native Linux control "+repr(names),100)
            except Exception:
                print("DEVICE_LINUX_CONTROLS:",[(n.get_role_name(),n.get_name()) for n in nodes() if n.get_name()][-60:],flush=True);raise
        def click(name,roles=(Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON),contains=False):
            def enabled():
                node=find(name,roles,contains)
                return node if node.get_state_set().contains(Atspi.StateType.SENSITIVE) else None
            node=wait(enabled,"Native Linux enabled action "+repr(name),30);action=node.get_action_iface()
            if action and action.get_n_actions():assert action.do_action(0)
            else:
                box=node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
                linux["click_pointer"](app.pid,box.x+box.width//2,box.y+box.height//2)
        def fill(name,value):linux["type_input"](app.pid,find(name,(Atspi.Role.ENTRY,Atspi.Role.PASSWORD_TEXT),True),value)
        def schedule_device(name,action):
            click(("Tasks","任务中心"));click(("New task","新建任务"))
            fill(("Task name","任务名称"),name)
            combo=find(("Action","执行内容"),(Atspi.Role.COMBO_BOX,),True)
            assert combo.get_component_iface().grab_focus()
            linux["owned_window"](app.pid,key=0xff50)
            for _ in range(3 if action=="device_start" else 4):linux["owned_window"](app.pid,key=0xff54)
            linux["owned_window"](app.pid,key=0xff0d)
            click("Linux native device",(Atspi.Role.CHECK_BOX,))
            save=find(("Save task","保存任务"),(Atspi.Role.PUSH_BUTTON,))
            assert not save.get_state_set().contains(Atspi.StateType.SENSITIVE)
            click(("Allow this task to start or stop","允许任务在计划时间启动或停止"),(Atspi.Role.CHECK_BOX,),True)
            click(("Save task","保存任务"))
            def completed():
                task=next((f for f in agent.call("farm.list")["farms"] if f["spec"]["name"]==name),None)
                if task and task["history"]:
                    latest=task["history"][-1]
                    assert latest["state"]!="failed",latest.get("code")
                    return task if latest["state"] in ("done","skipped") else None
                # Closing a native WebKit modal replaces its accessible subtree.
                try:
                    for control in nodes():
                        if control.get_role()==Atspi.Role.PARAGRAPH and control.get_text_iface():
                            message=Atspi.Text.get_text(control,0,-1)
                            assert not message.startswith("plan:"),message
                except GLib.GError as error:
                    if error.domain!="atspi_error":raise
                return None
            task=wait(completed,"Native Linux real device task "+name,300)
            click(name)
            read_accessibility(app,lambda:device_task_details(nodes),"Native device task details without browser URL fields")
            click("Linux native device")
            return task
        def row():return next(iter(agent.call("devices.list")["items"]),None)
        def state(expected):
            def check():
                device=row()
                if device and device["state"]=="needs_recovery" and expected!="needs_recovery":raise AssertionError(device["last_error"])
                return device if device and device["state"]==expected else None
            return wait(check,"Native Linux device "+expected,240)
        try:
            agent.start();report=agent.call("deviceHost.save",dict(distribution="",sdk_root=str(args.sdk)))["report"]
            agent.call("network.front_proxy.set",dict(enabled=True,kind="http",host="127.0.0.1",port=front.server_address[1],username="linux-front",password="front-pass",clear_auth=False))
            proxy=agent.call("proxies.upsert",dict(id="",name="Linux native exit",kind="http",host="exit.invalid",port=exit_proxy.server_address[1],username="linux-exit",password="exit-pass",
                last_country=None,last_ip=None,last_timezone=None,last_location=None,rotate_url=None,checker_url=None))["id"]
            pool=agent.call("proxyPools.save",dict(name="Linux native pool",members=[dict(proxy_id=proxy,resource_kind="fixed")]))["id"]
            # Source independent runtime evidence already covers the creation
            # form. This observer verifies the actual Linux shell's controls.
            device=agent.call("devices.create",dict(name="Linux native device",ram_mib=2048,cores=2,width=720,height=1280,density=320,proxy_id=None,pool_id=pool,
                dns_url=f"https://127.0.0.1:{doh.server_port}/dns-query",dns_ca_pem=cert.read_text()))
            state("stopped")
            env={**agent.env,"FURY_AGENT":str(args.agent),"GDK_BACKEND":"x11","GTK_A11Y":"always","NO_AT_BRIDGE":"0",
                "WEBKIT_DISABLE_DMABUF_RENDERER":"1","GTK_IM_MODULE":"gtk-im-context-simple","XMODIFIERS":"@im=none"}
            env.pop("WAYLAND_DISPLAY",None)
            config=home/"twmrc";config.write_text('RandomPlacement\nNoGrabServer\nTitleFont "fixed"\nResizeFont "fixed"\n')
            wm=subprocess.Popen(["twm","-f",str(config)],env=env,stdout=log,stderr=log)
            app=subprocess.Popen([str(args.desktop)],env=env,stdout=log,stderr=log)
            click(("Cloud devices","云设备"));find("Linux native device")
            fill(("Search devices","搜索设备"),"no-matching-device");find(("No matching devices","没有匹配的设备"));click(("Clear search","清空搜索"))
            schedule_device("Linux scheduled start","device_start");state("running")
            noop=schedule_device("Linux running no-op","device_start");assert noop["history"][-1]["code"]=="task.deviceAlready"
            devices["observe_guest_dns"](report,row(),doh,front,exit_proxy)
            click(("Open screen","打开画面"));find(("Device screen: click or swipe to interact","设备画面：点击或滑动进行操作"),None,True)
            devices["install_fixture"](agent,row(),args.apk)
            point=devices["open_input_fixture"](report,row())
            # WebKit exposes an image inside a button as the button itself.
            # Preserve native pointer input and account for CSS letterboxing.
            control=find(("Device screen: click or swipe to interact","设备画面：点击或滑动进行操作"),(Atspi.Role.PUSH_BUTTON,),True)
            box=control.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
            document=next(n for n in nodes() if n.get_role()==Atspi.Role.DOCUMENT_WEB)
            viewport=document.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
            height=min(box.height,viewport.height*(.43 if viewport.width<=720 else .68),box.width*1280/720)
            width=height*720/1280
            x=int(box.x+(box.width-width)/2+point["x"]*width/720);y=int(box.y+(box.height-height)/2+point["y"]*height/1280)
            native=ctypes.CDLL("libX11.so.6");native.XOpenDisplay.argtypes=[ctypes.c_char_p];native.XOpenDisplay.restype=ctypes.c_void_p
            native.XDefaultRootWindow.argtypes=[ctypes.c_void_p];native.XDefaultRootWindow.restype=ctypes.c_ulong
            native.XTranslateCoordinates.argtypes=[ctypes.c_void_p,ctypes.c_ulong,ctypes.c_ulong,ctypes.c_int,ctypes.c_int,ctypes.POINTER(ctypes.c_int),ctypes.POINTER(ctypes.c_int),ctypes.POINTER(ctypes.c_ulong)]
            native.XCloseDisplay.argtypes=[ctypes.c_void_p]
            display=native.XOpenDisplay(None);assert display
            try:
                origin_x=ctypes.c_int();origin_y=ctypes.c_int();child=ctypes.c_ulong()
                assert native.XTranslateCoordinates(display,linux["owned_window"](app.pid),native.XDefaultRootWindow(display),0,0,ctypes.byref(origin_x),ctypes.byref(origin_y),ctypes.byref(child))
                x+=origin_x.value-viewport.x;y+=origin_y.value-viewport.y
            finally:native.XCloseDisplay(display)
            print("NATIVE_GUEST_FOCUS_COORDINATES:",dict(viewport=(viewport.x,viewport.y,viewport.width,viewport.height),native_origin=(origin_x.value,origin_y.value),button=(box.x,box.y,box.width,box.height),guest=(point["x"],point["y"]),pointer=(x,y)),flush=True)
            linux["click_pointer"](app.pid,x,y)
            wait(lambda:any(n.get("content-desc")=="Fury input fixture" and n.get("focused")=="true" for n in devices["guest_nodes"](report,row())),"Native pointer focuses the actual Android editor",15)
            fill(("Text to enter","要输入的文字"),point["text"]);click(("Enter text","输入文字"))
            find(("Text accepted by the device input field.","文字已由设备输入框接受。"),None,True)
            devices["verify_input_readback"](report,row())
            entry=find(("Text to enter","要输入的文字"),(Atspi.Role.ENTRY,))
            assert Atspi.Text.get_text(entry,0,-1)=="","Confirmed input clears the native desktop field"
            click(("Home","主页"))
            wait(lambda:not any(n.get("package")=="org.furybrowser.inputtest" for n in devices["guest_nodes"](report,row())),"Native Home transition removes editable guest surface",20)
            fill(("Text to enter","要输入的文字"),"not-sent");click(("Enter text","输入文字"))
            find(("Focus an editable field on the device","请先在设备画面中点选可编辑的输入框"),None,True)
            assert Atspi.Text.get_text(entry,0,-1)=="not-sent"
            print("DEVICE_NATIVE_LINUX_UNICODE: PASS (native clipboard/controls; actual Android Unicode readback; ordinary UID rejected; ACK/clear and no-editor retention)",flush=True)
            click(("Home","主页"));click(("Close device screen","关闭设备画面"))
            schedule_device("Linux scheduled stop","device_stop");state("stopped")
            print("DEVICE_NATIVE_LINUX_TASKS: PASS (ordinary typed task editor/consent/keyboard/real start/no-op/stop/result navigation; persisted scheduler readback)",flush=True)
            for theme,labels in (("dark",("Dark","深色")),("light",("Light","浅色"))):
                click(("Settings","设置"));click(("General","常规"),(Atspi.Role.PAGE_TAB,));click(labels);click(("Done","完成"))
                for width,height in ((900,560),(1280,800)):
                    linux["capture_window"](app.pid,width,height,evidence/f"linux-{theme}-{width}.png")
                    find(("Start device","启动设备"));find(("Delete device","删除设备"))
            click(("Delete device","删除设备"));click(("Delete device","删除设备"));wait(lambda:row() is None,"Native Linux delete confirmed in real store",60)
            find(("Your first Android device","创建第一台 Android 设备"))
            linux["owned_window"](app.pid,close=True);app.wait(timeout=15);agent.stop();agent.start();assert not agent.call("devices.list")["items"]
            assert doh.hits>0 and target in front.targets
            print("DEVICE_NATIVE_LINUX: PASS (actual GTK controls: search/start/real AOSP screen/home/stop/delete, 2 themes/2 widths, Agent restart, same two-hop DNS)",flush=True)
        finally:
            if app and app.poll() is None:
                with contextlib.suppress(Exception):linux["capture_window"](app.pid,1280,800,evidence/"linux-native-last.png")
            if app and app.poll() is None:app.terminate();app.wait(timeout=8)
            devices["reap_workers"](home);agent.stop()
            if wm and wm.poll() is None:wm.terminate();wm.wait(timeout=5)
            log.flush();(evidence/"linux-native.log").write_bytes((home/"desktop.log").read_bytes())


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent",required=True,type=Path);parser.add_argument("--desktop",required=True,type=Path);parser.add_argument("--sdk",required=True,type=Path)
    parser.add_argument("--apk",required=True,type=Path)
    parser.add_argument("--session-root",type=Path,help=argparse.SUPPRESS)
    args=parser.parse_args();args.agent=args.agent.resolve();args.desktop=args.desktop.resolve();args.sdk=args.sdk.resolve()
    if args.session_root:session(args);return
    with linux["native_display"](True),helpers["fixture_home"]("fury-devices-gtk-") as name:
        root=Path(name);env=dict(os.environ)
        for key in ("DBUS_SESSION_BUS_ADDRESS","FURY_HOME","FURY_SOCKET","GNOME_KEYRING_CONTROL","SSH_AUTH_SOCK"):env.pop(key,None)
        for key,folder in dict(HOME="user",XDG_DATA_HOME="data",XDG_CONFIG_HOME="config",XDG_CACHE_HOME="cache",XDG_RUNTIME_DIR="runtime",TMPDIR="tmp").items():
            path=root/folder;path.mkdir(mode=0o700);env[key]=str(path)
        process=subprocess.Popen(["dbus-run-session","--",sys.executable,str(Path(__file__).resolve()),"--agent",str(args.agent),"--desktop",str(args.desktop),"--sdk",str(args.sdk),"--apk",str(args.apk.resolve()),"--session-root",str(root)],env=env,start_new_session=True)
        try:assert process.wait(timeout=700)==0,"Native GTK cloud-device flow"
        finally:
            if process.poll() is None:os.killpg(process.pid,signal.SIGTERM);process.wait(timeout=10)
            linux["stop_fixture_processes"](root)
    assert not root.exists();print("DEVICE_NATIVE_LINUX_SCRATCH: PASS (private native/guest/Agent/X11/DBus/keyring/data reclaimed)",flush=True)


if __name__=="__main__":main()
