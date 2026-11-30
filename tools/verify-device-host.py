#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Native device-node settings and actual WSL/KVM readiness, isolated user data."""
import argparse
import concurrent.futures
import contextlib
import os
from pathlib import Path
import runpy
import subprocess
import sys
import threading
import time
import urllib.request

HERE=Path(__file__).resolve().parent
helpers=runpy.run_path(str(HERE/"verify-front-proxy.py"))
wait=runpy.run_path(str(HERE/"verify-backup.py"))["wait"]
port=runpy.run_path(str(HERE/"verify-health.py"))["free_port"]


@contextlib.contextmanager
def live_test_node(distribution):
    # Keep only this fixture's WSL session alive. Product discovery remains
    # read-only and does not start distributions behind the user's back.
    process=subprocess.Popen(["wsl.exe","--distribution",distribution,"--exec","cat"],
        stdin=subprocess.PIPE,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
    try:yield
    finally:
        process.stdin.close()
        try:process.wait(timeout=10)
        except subprocess.TimeoutExpired:process.terminate();process.wait(timeout=5)


def native_linux(args):
    import gi
    gi.require_version("Atspi","2.0")
    from gi.repository import Atspi,GLib
    support=runpy.run_path(str(HERE/"verify-linux.py"))
    Atspi.init();Atspi.set_timeout(1500,1500)
    home=args.session_root/"agent";home.mkdir()
    agent=helpers["Agent"](args.agent.resolve(),home/"no-core",home,native_endpoint=True)
    evidence=HERE.parent/"dist-win/device-host";evidence.mkdir(exist_ok=True)
    app=wm=None
    with (home/"desktop.log").open("wb") as log:
        try:
            agent.start()
            env={**agent.env,"FURY_AGENT":str(args.agent.resolve()),"GDK_BACKEND":"x11","GTK_A11Y":"always",
                "NO_AT_BRIDGE":"0","WEBKIT_DISABLE_DMABUF_RENDERER":"1","GTK_IM_MODULE":"gtk-im-context-simple","XMODIFIERS":"@im=none"}
            env.pop("WAYLAND_DISPLAY",None)
            config=home/"twmrc";config.write_text('RandomPlacement\nNoGrabServer\nTitleFont "fixed"\nResizeFont "fixed"\n')
            wm=subprocess.Popen(["twm","-f",str(config)],env=env,stdout=log,stderr=log)
            app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log)
            def nodes():
                root=Atspi.get_desktop(0);queue=[root.get_child_at_index(i) for i in range(root.get_child_count())]
                queue=[n for n in queue if n and n.get_process_id()==app.pid];result=[]
                while queue and len(result)<2000:
                    node=queue.pop(0)
                    if node is None:continue
                    result.append(node);queue.extend(node.get_child_at_index(i) for i in range(min(node.get_child_count(),2000-len(result))))
                return result
            def find(names,roles=None,contains=False):
                if isinstance(names,str):names=(names,)
                def locate():
                    assert app.poll() is None,"Actual Linux native settings stays open"
                    try:
                        for node in nodes():
                            title=node.get_name()
                            if not title and node.get_text_iface():title=Atspi.Text.get_text(node,0,-1)
                            if (title in names or contains and any(s in title for s in names)) and (not roles or node.get_role() in roles):
                                if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                                if node.get_state_set().contains(Atspi.StateType.SHOWING):return node
                    except GLib.GError as error:
                        if error.domain!="atspi_error":raise
                    return None
                return wait(locate,"Actual Linux control "+repr(names),100)
            def click(names,roles=(Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON)):
                node=find(names,roles);assert node.get_action_iface().do_action(0)
            def fill(value):
                support["type_input"](app.pid,find(("Android runtime folder","Android 运行目录"),(Atspi.Role.ENTRY,),True),value)
            def check():
                click(("Check node","检查节点"))
                find(("Node checks passed","节点检查通过"))
                wait(lambda:find(("Save verified node","保存已验证节点")).get_state_set().contains(Atspi.StateType.ENABLED),"Native save enabled",10)
            click(("Settings","设置"));click(("Device node","设备节点"),(Atspi.Role.PAGE_TAB,))
            fill(str(args.sdk));check();click(("Save verified node","保存已验证节点"))
            find(("Node saved.","节点已保存"),contains=True)
            saved=agent.call("deviceHost.get")["config"]
            assert saved=={"distribution":"","sdk_root":str(args.sdk)}
            click(("Done","完成"));click(("Settings","设置"));click(("Device node","设备节点"),(Atspi.Role.PAGE_TAB,))
            entry=find(("Android runtime folder","Android 运行目录"),(Atspi.Role.ENTRY,),True)
            assert Atspi.Text.get_text(entry,0,-1)==str(args.sdk),"Actual editable runtime folder readback"
            fill("relative");click(("Check node","检查节点"));find(("absolute Linux folder","Linux 绝对路径"),contains=True)
            assert agent.call("deviceHost.get")["config"]==saved
            fill(str(args.sdk));check()
            for theme,labels in (("dark",("Dark","深色")),("light",("Light","浅色"))):
                click(("General","常规"),(Atspi.Role.PAGE_TAB,));click(labels);click(("Device node","设备节点"),(Atspi.Role.PAGE_TAB,))
                check()
                for width,height in ((900,560),(1280,800)):
                    support["capture_window"](app.pid,width,height,evidence/f"linux-{theme}-{width}.png")
                    find(("Check node","检查节点"))
            click(("Done","完成"));support["owned_window"](app.pid,close=True);app.wait(timeout=15)
            agent.stop();agent.start();assert agent.call("deviceHost.get")["config"]==saved
            print("DEVICE_HOST_LINUX_NATIVE: PASS (installed GTK/WebKit controls; actual KVM/all434 pins; check/save/reopen; invalid save preserved; restart; 2 themes/2 sizes)",flush=True)
        finally:
            if app and app.poll() is None:app.terminate();app.wait(timeout=8)
            agent.stop()
            if wm and wm.poll() is None:wm.terminate();wm.wait(timeout=5)
            (evidence/"linux-desktop.log").write_bytes((home/"desktop.log").read_bytes())


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent",type=Path,required=True)
    parser.add_argument("--desktop",type=Path,required=True)
    parser.add_argument("--distribution",default="Ubuntu")
    parser.add_argument("--sdk",type=Path)
    parser.add_argument("--session-root",type=Path,help=argparse.SUPPRESS)
    args=parser.parse_args()
    if os.name!="nt":
        assert args.sdk,"Linux native check needs the existing SDK root"
        if args.session_root:
            with runpy.run_path(str(HERE/"verify-backup.py"))["secret_service"](args.session_root):native_linux(args)
        else:
            support=runpy.run_path(str(HERE/"verify-linux.py"))
            with support["native_display"](True),helpers["fixture_home"]("fury-device-host-linux-") as name:
                realm=Path(name);env=dict(os.environ)
                for key in ("DBUS_SESSION_BUS_ADDRESS","FURY_HOME","FURY_SOCKET","GNOME_KEYRING_CONTROL","SSH_AUTH_SOCK"):env.pop(key,None)
                for key,folder in {"HOME":"user","XDG_DATA_HOME":"data","XDG_CONFIG_HOME":"config","XDG_CACHE_HOME":"cache","XDG_RUNTIME_DIR":"runtime","TMPDIR":"tmp"}.items():
                    path=realm/folder;path.mkdir(mode=0o700);env[key]=str(path)
                process=subprocess.Popen(["dbus-run-session","--",sys.executable,str(Path(__file__).resolve()),"--agent",str(args.agent.resolve()),
                    "--desktop",str(args.desktop.resolve()),"--sdk",str(args.sdk.resolve()),"--session-root",str(realm)],env=env,start_new_session=True)
                try:assert process.wait(timeout=420)==0,"Linux native device-node acceptance"
                finally:
                    if process.poll() is None:
                        import signal
                        os.killpg(process.pid,signal.SIGTERM);process.wait(timeout=8)
                    support["stop_fixture_processes"](realm)
            assert not realm.exists();print("DEVICE_HOST_LINUX_SCRATCH: PASS (native/Agent/X11/keyring and owned data reclaimed)",flush=True)
        return
    evidence=HERE.parent/"dist-win/device-host";evidence.mkdir(exist_ok=True)
    before=helpers["desktop_config_digest"]()
    with live_test_node(args.distribution), helpers["fixture_home"]("fury-device-host-") as temporary:
        home=Path(temporary)
        agent=helpers["Agent"](args.agent.resolve(),home/"no-core.exe",home)
        app=None
        with (home/"desktop.log").open("wb") as log:
            try:
                agent.start()
                wait(lambda:args.distribution in agent.call("deviceHost.nodes")["items"],"Owned Linux test session readiness",15)
                nodes=agent.call("deviceHost.nodes")["items"]
                assert args.distribution in nodes,"Actual running WSL node discovered"
                assert "docker-desktop" not in nodes
                config={"distribution":args.distribution,"sdk_root":""}
                # A read-only check and rejected save must not alter saved settings.
                assert agent.call("deviceHost.get")["config"]=={"distribution":"","sdk_root":""}
                invalid={**config,"sdk_root":"/fury-owned-missing-runtime"}
                report=agent.call("deviceHost.check",invalid)["report"]
                assert not report["verified"] and any(c["detail"]=="missing" for c in report["checks"])
                agent.call("deviceHost.save",invalid,error=True,code="deviceHost.needsAction")
                assert agent.call("deviceHost.get")["config"]["sdk_root"]==""
                agent.call("deviceHost.check",{**config,"sdk_root":"relative"},error=True,code="deviceHost.invalid")
                barrier=threading.Barrier(2)
                def concurrent_check():
                    barrier.wait(timeout=5)
                    try:return agent.call("deviceHost.check",config)["report"]["verified"]
                    except AssertionError as error:
                        assert str(error)=="deviceHost.busy"
                        return False
                with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                    assert sorted(pool.map(lambda _:concurrent_check(),range(2)))==[False,True],"Only one disk-intensive node check owns the lease"
                debug=port()
                env={**agent.env,"FURY_AGENT":str(args.agent.resolve()),"WEBVIEW2_USER_DATA_FOLDER":str(home/"webview"),
                    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS":f"--remote-debugging-port={debug}"}
                app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
                opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
                def ready():
                    assert app.poll() is None,"Native desktop stays open"
                    try:
                        with opener.open(f"http://127.0.0.1:{debug}/json/version",timeout=1):return True
                    except OSError:return False
                wait(ready,"Actual native device-node settings",30)
                subprocess.run(["node",str(Path(__file__).with_suffix(".mjs")),f"http://127.0.0.1:{debug}",args.distribution],check=True,timeout=300)
                saved=agent.call("deviceHost.get")["config"]
                assert saved["distribution"]==args.distribution and saved["sdk_root"].startswith("/")
                agent.call("deviceHost.save",invalid,error=True,code="deviceHost.needsAction")
                assert agent.call("deviceHost.get")["config"]==saved,"Failed save preserves actual persisted node"
                print("DEVICE_HOST_BACKEND: PASS (real WSL/KVM; concurrent check lease; missing/invalid rejection; no overwrite; actual native save readback)",flush=True)
                subprocess.run(["pwsh","-NoProfile","-Command",f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null"],capture_output=True,check=True,timeout=8)
                app.wait(timeout=12)
                agent.stop();agent.start()
                assert agent.call("deviceHost.get")["config"]==saved,"Saved node survives Agent restart"
                print("DEVICE_HOST_PERSISTENCE: PASS (independent IPC read and actual Agent restart)",flush=True)
            finally:
                if app and app.poll() is None:
                    subprocess.run(["pwsh","-NoProfile","-Command",f"(Get-Process -Id {app.pid} -ErrorAction SilentlyContinue).CloseMainWindow() | Out-Null"],capture_output=True,timeout=8)
                    try:app.wait(timeout=10)
                    except subprocess.TimeoutExpired:app.terminate();app.wait(timeout=5)
                agent.stop()
                for name in ("desktop.log","runtime.log"):
                    if (home/name).is_file():(evidence/name).write_bytes((home/name).read_bytes())
                time.sleep(1)
    assert not home.exists(),"All owned native/Agent fixture data reclaimed"
    assert helpers["desktop_config_digest"]()==before,"Original user's desktop preferences preserved"
    print("DEVICE_HOST_SCRATCH: PASS (native and Agent exited; fixture removed; original user preferences preserved)",flush=True)


if __name__=="__main__":main()
