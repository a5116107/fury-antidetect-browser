#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real process-owned native activation; all browser data is disposable."""

import argparse
import contextlib
import ctypes
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / "verify-front-proxy.py"))
sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")
wait = runpy.run_path(str(HERE / "verify-backup.py"))["wait"]


@contextlib.contextmanager
def windows():
    user = ctypes.WinDLL("user32", use_last_error=True)
    user.GetForegroundWindow.restype = ctypes.c_void_p
    user.GetWindowThreadProcessId.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ctypes.c_ulong),
    ]
    user.IsWindowVisible.argtypes = [ctypes.c_void_p]
    user.ShowWindow.argtypes = [ctypes.c_void_p, ctypes.c_int]

    def owned(root_pid):
        # OS process parentage, independently queried by the acceptance client.
        text = subprocess.check_output(
            [
                "powershell",
                "-NoProfile",
                "-Command",
                f"Get-CimInstance Win32_Process | Where-Object {{$_.ProcessId -eq {root_pid} -or $_.ParentProcessId -eq {root_pid}}} | Select-Object ProcessId | ConvertTo-Json -Compress",
            ],
            text=True,
            creationflags=subprocess.CREATE_NO_WINDOW,
        )
        entries = json.loads(text)
        pids = (
            {row["ProcessId"] for row in entries}
            if isinstance(entries, list)
            else {entries["ProcessId"]}
        )
        result = []
        callback = ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_ssize_t)

        def visit(hwnd, _):
            pid = ctypes.c_ulong()
            user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            if pid.value in pids and user.IsWindowVisible(hwnd):
                result.append(hwnd)
            return 1

        user.EnumWindows(callback(visit), 0)
        return result

    def active():
        return user.GetForegroundWindow()

    import tkinter

    manager = tkinter.Tk()
    manager.title("Fury native activation acceptance")
    manager.geometry("480x160+50+50")
    tkinter.Label(manager, text="Task-owned management window").pack(pady=25)
    manager.update()

    def grant(pid):
        # Actual pointer input only in this task-owned management window.
        # Production uses AllowSetForegroundWindow, never input simulation.
        manager.update()
        x = manager.winfo_rootx() + 90
        y = manager.winfo_rooty() + 35
        user.SetCursorPos(x, y)
        user.mouse_event(2, 0, 0, 0, 0)
        user.mouse_event(4, 0, 0, 0, 0)
        manager.update()
        time.sleep(0.06)
        assert user.AllowSetForegroundWindow(pid), (
            "The clicked manager delegates its real OS permission"
        )

    def minimize(hwnd):
        user.ShowWindow(hwnd, 6)

    try:
        yield owned, active, grant, minimize
    finally:
        manager.destroy()


def run(args):
    before = helpers["desktop_config_digest"]() if os.name == "nt" else None
    with (
        helpers["fixture_home"]("fury-profile-focus-") as name,
        contextlib.ExitStack() as stack,
    ):
        home = Path(name)
        link = None
        origin = stack.enter_context(
            helpers["serve"](helpers["origin"]("203.0.113.42"))
        )
        front = stack.enter_context(
            helpers["serve"](
                helpers["proxy"](
                    "focus-user",
                    "fixture-secret",
                    {"check.invalid:80": origin.server_address},
                )
            )
        )
        agent = helpers["Agent"](args.agent.resolve(), args.core.resolve(), home)
        started = []
        try:
            agent.start()
            agent.call(
                "network.front_proxy.set",
                dict(
                    enabled=True,
                    kind="http",
                    host="127.0.0.1",
                    port=front.server_address[1],
                    username="focus-user",
                    password="fixture-secret",
                ),
            )
            if args.gecko_archive:
                agent.call(
                    "core.installVersion",
                    dict(
                        path=str(args.gecko_archive.resolve()),
                        version="camoufox-159.0-beta.43",
                    ),
                )
                wait(
                    lambda: not agent.call("core.downloadStatus")["running"],
                    "Official managed Gecko extraction",
                    300,
                )
                assert any(
                    row["valid"] and row["version"] == "camoufox-159.0-beta.43"
                    for row in agent.call("core.versions")["installed"]
                )
            persona = next(
                p["id"]
                for p in agent.call("personas.list")
                if p["os"].startswith("Windows ")
            )
            engines = [("CHROMIUM", {})]
            if args.gecko_root:
                root = args.gecko_root.resolve()
                manifest = json.loads((root / "manifest.json").read_text())
                link = home / "core-versions" / manifest["version"]
                link.parent.mkdir()
                if os.name == "nt":
                    subprocess.run(
                        ["cmd", "/c", "mklink", "/J", str(link), str(root)],
                        capture_output=True,
                        check=True,
                    )
                else:
                    link.symlink_to(root, target_is_directory=True)
                engines.append(("GECKO", {"core_version": manifest["version"]}))
            elif args.gecko_archive:
                engines.append(("GECKO", {"core_version": "camoufox-159.0-beta.43"}))
            owner, active, grant, minimize = stack.enter_context(
                windows() if os.name == "nt" else x11()
            )
            if getattr(args,'workspace_api',False):
                transport=runpy.run_path(str(HERE/'verify-local-api.py'))
                api_port=transport['free_port']()
                agent.call('localApi.settings.save',dict(enabled=True,port=api_port))
                api_token=agent.call('localApi.tokens.create',dict(name='OS focus verifier',scopes=['profiles:focus']))['token']
                wait(lambda:agent.call('localApi.settings.get')['listener']['state']=='listening','Actual focus API listener',8)
            for engine, overrides in engines:
                spec = dict(
                    id="",
                    project_id=None,
                    name=engine + " native activation",
                    notes="preserved focus note",
                    tags=[],
                    status="",
                    persona_id=persona,
                    fp_seed=76,
                    allow_no_proxy=True,
                    proxy_id=None,
                    timezone="Etc/UTC",
                    languages=["en-US", "en"],
                    start_urls=["about:blank"],
                    overrides=overrides,
                    last_opened_at=None,
                )
                profile = agent.call("profiles.upsert", spec)["id"]
                other = agent.call(
                    "profiles.upsert",
                    {**spec, "id": "", "name": engine + " peer", "fp_seed": 77},
                )["id"]
                opened = agent.call("profile.launch", {"id": profile, "cdp": True})
                started.append(profile)
                peer = agent.call("profile.launch", {"id": other, "cdp": True})
                started.append(other)
                win = wait(
                    lambda: owner(opened["pid"]),
                    engine + " visible owned browser window",
                    20,
                )
                peer_windows = wait(
                    lambda: owner(peer["pid"]), engine + " independent peer window", 20
                )
                time.sleep(0.5)

                def focus(expected=opened["run_id"]):
                    if getattr(args,'workspace_api',False):
                        code,_,result=transport['api'](api_port,api_token,'POST',f'/profiles/{profile}/focus',dict(expected_run_id=expected),**{'Idempotency-Key':'focus-'+str(time.monotonic_ns())})
                        assert code==200,'HTTP focus uses the actual running owner'
                        return result['data']
                    return agent.call(
                        "profile.focus", {"id": profile, "expected_run_id": expected}
                    )

                grant(agent.process.pid)
                out = focus()
                assert out == dict(
                    run_id=opened["run_id"], state="activated", running=True
                ), out
                assert active() in win and active() not in peer_windows, dict(
                    reason="Independent OS foreground",
                    active=active(),
                    selected=win,
                    peer=peer_windows,
                    receipt=out,
                )
                assert not any(
                    key in out for key in ("pid", "ws_endpoint", "port", "url", "hwnd")
                ), "Focus never returns raw process/window/automation handles"
                previous = active()
                agent.call(
                    "profile.focus",
                    {"id": profile, "expected_run_id": "old-run"},
                    error=True,
                    code="focus.changed",
                )
                assert active() == previous
                agent.call(
                    "profile.focus",
                    {
                        "id": profile,
                        "server": dict(
                            url="https://foreign.invalid", token="not-a-session"
                        ),
                    },
                    error=True,
                    code="focus.denied",
                )
                assert active() == previous
                minimize(active())
                grant(agent.process.pid)
                assert focus()["state"] == "activated"
                assert active() in win
                # Open a second actual browser window, then close only that
                # window. The most recently active surviving window wins.
                WS = runpy.run_path(str(HERE.parent / "core/verify/cdp.py"))["WS"]
                with contextlib.closing(WS(opened["ws_endpoint"])) as channel:
                    if engine == "GECKO":
                        channel.call("session.new", dict(capabilities={}))
                        new = channel.call(
                            "browsingContext.create", dict(type="window")
                        )["context"]
                    else:
                        new = channel.call(
                            "Target.createTarget",
                            dict(url="about:blank", newWindow=True),
                        )["targetId"]
                    extra = wait(
                        lambda: [w for w in owner(opened["pid"]) if w not in win],
                        engine + " second native window",
                        12,
                    )
                    grant(agent.process.pid)
                    assert focus()["state"] == "activated"
                    assert active() in extra
                    if engine == "GECKO":
                        channel.call("browsingContext.close", dict(context=new))
                    else:
                        channel.call("Target.closeTarget", dict(targetId=new))
                    wait(
                        lambda: not any(w in owner(opened["pid"]) for w in extra),
                        engine + " second window closes",
                        12,
                    )
                    if engine == "GECKO":
                        channel.call("session.end", {})
                grant(agent.process.pid)
                assert focus()["state"] == "activated"
                assert active() in win
                # Repeated activation never restarts or reorders the browser's pages.
                cookie = dict(
                    name="focus_identity",
                    value="fixture-value",
                    domain="check.invalid",
                    path="/",
                    expires=int(time.time()) + 3600,
                )
                agent.call(
                    "profile.cookies.import", {"id": profile, "cookies": [cookie]}
                )
                original = agent.call("profiles.get", {"id": profile})
                for _ in range(3):
                    grant(agent.process.pid)
                    assert focus()["state"] == "activated"
                assert agent.call("profiles.get", {"id": profile}) == original
                assert any(
                    c["name"] == "focus_identity" and c["value"] == "fixture-value"
                    for c in agent.call("profile.cookies.export", {"id": profile})[
                        "cookies"
                    ]
                )
                assert set(agent.call("status")["running"]) == {profile, other}
                agent.call("profile.stop", {"id": profile})
                started.remove(profile)
                agent.call(
                    "profile.focus",
                    {"id": profile},
                    error=True,
                    code="focus.notRunning",
                )
                again = agent.call(
                    "profile.launch", {"id": profile, "headless": True, "cdp": True}
                )
                started.append(profile)
                assert again["run_id"] != opened["run_id"]
                agent.call(
                    "profile.focus",
                    {"id": profile, "expected_run_id": opened["run_id"]},
                    error=True,
                    code="focus.changed",
                )
                assert (
                    agent.call(
                        "profile.focus",
                        {"id": profile, "expected_run_id": again["run_id"]},
                    )["state"]
                    == "headless"
                )
                agent.call("profile.stop", {"id": profile})
                started.remove(profile)
                private = agent.call("profile.launch", {"id": profile})
                started.append(profile)
                assert "ws_endpoint" not in private
                wait(
                    lambda: owner(private["pid"]),
                    engine + " ordinary no-debug-port window",
                    20,
                )
                grant(agent.process.pid)
                assert (
                    agent.call(
                        "profile.focus",
                        {"id": profile, "expected_run_id": private["run_id"]},
                    )["state"]
                    == "activated"
                )
                stopped = agent.call("profile.stop", {"id": profile})
                started.remove(profile)
                assert not stopped['forced'], 'Normal non-debug Stop must flush, not kill'
                assert set(agent.call('status')['running']) == {other}
                assert agent.call('page.read', {'id': other})['url'], 'Another real browser remains responsive after native close'
                reopened = agent.call('profile.launch', {'id': profile, 'cdp': True, 'headless': True})
                started.append(profile)
                assert reopened['run_id'] != private['run_id']
                assert any(row['name'] == 'focus_identity' and row['value'] == 'fixture-value'
                    for row in agent.call('profile.cookies.export', {'id': profile})['cookies']), 'The non-debug native close retains the original Cookie'
                for id in [profile, other]:
                    agent.call('profile.stop', {'id': id})
                    started.remove(id)
                print(
                    f"FOCUS_{engine}_NATIVE: PASS (real OS foreground; independent peer retained; minimized restore; exact run fence; scope denial; repeated focus preserves seed/config/Cookie; headless and restart)",
                    flush=True,
                )
            if args.desktop and os.name != "nt":
                with contextlib.ExitStack() as native_stack:
                    native_linux_switch(args, agent, home, native_stack)
            print(
                "FOCUS_RUNTIME: PASS (only disposable profiles/processes; unchanged original desktop settings)",
                flush=True,
            )
        finally:
            for id in started:
                with contextlib.suppress(Exception):
                    agent.call("profile.stop", {"id": id})
            agent.stop()
            evidence = HERE.parent / "dist-win"
            evidence.mkdir(exist_ok=True)
            (evidence / f"environment-focus-{os.name}-agent.log").write_bytes(
                (home / "runtime.log").read_bytes()
            )
            if link is not None and link.exists():
                if os.name == "nt":
                    os.rmdir(link)
                else:
                    link.unlink()
    if os.name == "nt":
        assert helpers["desktop_config_digest"]() == before


def native_linux_client(args, agent, home, stack):
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    Atspi.init()
    Atspi.set_timeout(1000, 1000)
    log = (home / "desktop.log").open("wb")
    stack.callback(log.close)
    env = {
        **agent.env,
        "FURY_AGENT": str(args.agent.resolve()),
        "GDK_BACKEND": "x11",
        "WEBKIT_DISABLE_DMABUF_RENDERER": "1",
        "GTK_IM_MODULE": "gtk-im-context-simple",
        "XMODIFIERS": "@im=none",
    }
    env.pop("WAYLAND_DISPLAY", None)
    desktop = subprocess.Popen(
        [str(args.desktop.resolve())], env=env, stdout=log, stderr=log
    )

    def close():
        if desktop.poll() is None:
            desktop.terminate()
            try:
                desktop.wait(timeout=10)
            except subprocess.TimeoutExpired:
                desktop.kill()
                desktop.wait(timeout=4)
        log.flush()
        evidence = getattr(args, "native_log_name", "environment-switch-linux-native-desktop.log")
        if evidence:
            (HERE.parent / "dist-win" / evidence).write_bytes((home / "desktop.log").read_bytes())

    stack.callback(close)

    def nodes():
        root = Atspi.get_desktop(0)
        queue = [root.get_child_at_index(i) for i in range(root.get_child_count())]
        queue = [n for n in queue if n and n.get_process_id() == desktop.pid]
        out = []
        while queue and len(out) < 3000:
            n = queue.pop(0)
            if n is None:
                continue
            out.append(n)
            queue.extend(
                n.get_child_at_index(i)
                for i in range(min(n.get_child_count(), 3000 - len(out)))
            )
        return out

    def button(label, profile=None):
        def locate():
            assert desktop.poll() is None, "Native Linux manager remains open"
            try:
                for n in nodes():
                    if n.get_role() != Atspi.Role.PUSH_BUTTON or n.get_name() != label:
                        continue
                    if profile:
                        row = n
                        while row and row.get_role() != Atspi.Role.TABLE_ROW:
                            row = row.get_parent()
                        if not row:
                            continue
                        queue = [row]
                        names = []
                        while queue:
                            item = queue.pop()
                            names.append(item.get_name())
                            content = item.get_text_iface()
                            if content:
                                names.append(Atspi.Text.get_text(content, 0, min(Atspi.Text.get_character_count(content), 512)))
                            queue.extend(
                                item.get_child_at_index(i)
                                for i in range(item.get_child_count())
                            )
                        if not any(profile in (name or "") for name in names):
                            continue
                    state = n.get_state_set()
                    if not state.contains(Atspi.StateType.SHOWING) and state.contains(Atspi.StateType.VISIBLE):
                        n.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                        n.clear_cache()
                    if n.get_state_set().contains(Atspi.StateType.SHOWING):
                        return n
            except GLib.GError as error:
                if error.domain != "atspi_error":
                    raise

        return wait(locate, "Linux normal control " + label, 30)

    button("New profile")
    return nodes, button, desktop


def native_linux_switch(args, agent, home, stack):
    _, button, _ = native_linux_client(args, agent, home, stack)
    owner, active, _, _ = stack.enter_context(x11())
    profiles = []
    for i in range(2):
        persona = next(
            p["id"]
            for p in agent.call("personas.list")
            if p["os"].startswith("Windows ")
        )
        profiles.append(
            agent.call(
                "profiles.upsert",
                dict(
                    id="",
                    project_id=None,
                    name=f"Linux switch {i}",
                    notes="Retained native switch note",
                    tags=[],
                    status="",
                    persona_id=persona,
                    fp_seed=170 + i,
                    proxy_id=None,
                    timezone="Etc/UTC",
                    languages=["en"],
                    start_urls=["about:blank"],
                    overrides={},
                    allow_no_proxy=True,
                    last_opened_at=None,
                ),
            )["id"]
        )
    original = [agent.call("profiles.get", {"id": id}) for id in profiles]
    for i, id in enumerate(profiles):
        assert (
            button("Start and switch", f"Linux switch {i}")
            .get_action_iface()
            .do_action(0)
        )
        button("Switch", f"Linux switch {i}")
        wait(
            lambda: active()
            in owner(next(p["pid"] for p in process_rows(home) if id in p["command"])),
            "Native Linux start obtains actual OS focus",
            20,
        )
    assert button("Switch", "Linux switch 0").get_action_iface().do_action(0)
    wait(
        lambda: active()
        in owner(
            next(p["pid"] for p in process_rows(home) if profiles[0] in p["command"])
        ),
        "Native Linux running switch obtains actual OS focus",
        20,
    )
    assert len(agent.call("status")["running"]) == 2
    for i, id in enumerate(profiles):
        assert button("Stop", f"Linux switch {i}").get_action_iface().do_action(0)
        button("Start and switch", f"Linux switch {i}")
        assert (
            agent.call("profiles.get", {"id": id})["fp_seed"] == original[i]["fp_seed"]
        )
    print(
        "PROFILE_SWITCH_LINUX_NATIVE: PASS (actual GTK/WebKit AT-SPI normal start/switch/stop controls; independent X11 focus; two environments; fingerprints preserved)",
        flush=True,
    )


def process_rows(home):
    rows = []
    for p in Path("/proc").iterdir():
        if not p.name.isdigit():
            continue
        with contextlib.suppress(OSError):
            command = (
                (p / "cmdline")
                .read_bytes()
                .replace(b"\0", b" ")
                .decode(errors="replace")
            )
            if (
                str(home) in command
                and "--type=" not in command
                and "-contentproc" not in command
                and ("--user-data-dir" in command or "-profile" in command)
            ):
                rows.append(dict(pid=int(p.name), command=command))
    return rows


def linux(args):
    preview_timing = getattr(args, "cookie_preview_timing", False)
    if args.session_root:
        root = args.session_root
        wm_root = args.window_manager.parent.parent
        env = {
            **os.environ,
            "LD_LIBRARY_PATH": str(wm_root / "lib/x86_64-linux-gnu"),
            "XDG_DATA_DIRS": str(wm_root / "share") + ":/usr/local/share:/usr/share",
        }
        processes = []
        try:
            with (root / "keyring.log").open("wb") as log:
                keyring = subprocess.Popen(
                    [
                        "gnome-keyring-daemon",
                        "--foreground",
                        "--unlock",
                        "--components=secrets",
                    ],
                    stdin=subprocess.PIPE,
                    stdout=log,
                    stderr=log,
                )
                processes.append(keyring)
                keyring.stdin.write(b"focus-fixture-passphrase")
                keyring.stdin.close()

                def secret_ready():
                    reply = subprocess.run(
                        [
                            "gdbus",
                            "call",
                            "--session",
                            "--dest",
                            "org.freedesktop.DBus",
                            "--object-path",
                            "/org/freedesktop/DBus",
                            "--method",
                            "org.freedesktop.DBus.NameHasOwner",
                            "org.freedesktop.secrets",
                        ],
                        capture_output=True,
                        timeout=3,
                    )
                    return reply.returncode == 0 and b"true" in reply.stdout

                wait(secret_ready, "Private Secret Service", 12)
                with (root / "wm.log").open("wb") as wm_log:
                    wm = subprocess.Popen(
                        [str(args.window_manager), "--sm-disable"],
                        env={
                            **env,
                            "DISPLAY": os.environ["DISPLAY"],
                            "XAUTHORITY": os.environ["XAUTHORITY"],
                        },
                        stdout=wm_log,
                        stderr=wm_log,
                    )
                    processes.append(wm)
                    time.sleep(0.8)
                    assert wm.poll() is None, (root / "wm.log").read_text(
                        errors="replace"
                    )
                    if getattr(args,"compatibility_api",False):
                        api_test=runpy.run_path(str(HERE / "verify-local-api.py"))
                        api_test["backend_only"](args)
                    elif getattr(args,"extension_install",False):
                        extensions=runpy.run_path(str(HERE / "verify-extension-install.py"))
                        extensions["qualify_signed_gecko" if getattr(args,"manage_gecko_xpi",None) else "run"](args)
                    elif getattr(args,"gecko_team_extensions",False):
                        args.gecko_extension_xpi=args.manage_gecko_xpi
                        args.gecko_team_only=not args.native_only
                        args.cookie_pending_gtk=args.native_only
                        args.gecko_headed=True
                        runpy.run_path(str(HERE / "verify-profile-metadata-team.py"))["run"](args)
                    elif args.csv_proxies or args.xlsx or args.vendor_proxies or (args.activity and args.native_only):
                        runpy.run_path(str(HERE / "verify-profile-workspace.py"))["run_workspace_linux"](args)
                    elif args.site_data or args.http_cache_qualify or getattr(args,'http_cache_helper',False):
                        args.qualify_only = getattr(args,"qualify_only",False)
                        args.compact_only = False
                        runpy.run_path(str(HERE / "verify-site-data.py"))["run"](args)
                    elif args.cookie_import or args.cookie_pending:
                        args.pending=args.cookie_pending
                        runpy.run_path(str(HERE / "verify-cookie-import.py"))["run"](
                            args
                        )
                    elif args.team_cookies or getattr(args, "team_credentials", False):
                        args.cookie_pending_gtk = args.native_only
                        args.cookie_lifecycle = not args.native_only
                        args.gecko_team_only = bool(args.gecko_root) and not args.native_only
                        args.identity_only = args.pending_only = args.handoff = args.tasks = args.proxy_source = False
                        runpy.run_path(str(HERE / "verify-profile-metadata-team.py"))["run"](args)
                    elif args.gecko_bridge:
                        runpy.run_path(str(HERE / "verify-cookie-lifecycle.py"))["run"](args)
                    elif args.activity:
                        runpy.run_path(str(HERE / "verify-activity.py"))["run"](args)
                    elif args.identity:
                        runpy.run_path(str(HERE / "verify-identity.py"))["run"](args)
                    else:
                        run(args)
        finally:
            for p in reversed(processes):
                if p.poll() is None:
                    p.terminate()
                    try:
                        p.wait(timeout=6)
                    except subprocess.TimeoutExpired:
                        p.kill()
                        p.wait(timeout=3)
        return
    if getattr(args, "build_ui", False):
        runpy.run_path(str(HERE / "verify-group-tree.py"))["build_embedded_ui"](
            args.desktop, args.activity,
            observer="cookie-preview-timing.mjs" if preview_timing else None,
        )
    # DBus-activated accessibility services inherit the bus daemon's display.
    # Start X11 before the bus, so late activation never reaches the shared X0.
    native = runpy.run_path(str(HERE / "verify-linux.py"))
    with native["native_display"](True), helpers["fixture_home"]("fury-focus-session-") as name:
        root = Path(name)
        env = dict(os.environ)
        for key in (
            "DBUS_SESSION_BUS_ADDRESS", "DBUS_STARTER_ADDRESS", "DBUS_STARTER_BUS_TYPE",
            "AT_SPI_BUS_ADDRESS", "FURY_HOME", "FURY_SOCKET", "GNOME_KEYRING_CONTROL", "SSH_AUTH_SOCK",
        ):
            env.pop(key, None)
        for key, part in dict(
            HOME="user",
            XDG_DATA_HOME="data",
            XDG_CONFIG_HOME="config",
            XDG_CACHE_HOME="cache",
            XDG_RUNTIME_DIR="runtime",
            TMPDIR="tmp",
        ).items():
            path = root / part
            path.mkdir(mode=0o700)
            env[key] = str(path)
        env.pop("WAYLAND_DISPLAY", None)
        env["XDG_SESSION_TYPE"] = "x11"
        command = [
            "dbus-run-session",
            "--",
            sys.executable,
            str(HERE / "verify-focus.py"),
            "--agent",
            str(args.agent.resolve()),
            "--core",
            str(args.core.resolve()),
            "--window-manager",
            str(args.window_manager.resolve()),
            "--session-root",
            str(root),
        ]
        if getattr(args,"compatibility_api",False):
            command.append("--compatibility-api")
        if getattr(args,"extension_install",False):
            command.append("--extension-install")
        elif getattr(args,"gecko_team_extensions",False):
            command.extend(["--gecko-team-extensions","--server",str(args.server.resolve())])
        elif getattr(args,"csv_proxies",False):
            command.append("--csv-proxies")
        elif getattr(args,"xlsx",False):
            command.append("--xlsx")
        elif getattr(args,"vendor_proxies",False):
            command.append("--vendor-proxies")
        elif getattr(args,"http_cache_helper",False):
            command.append("--http-cache-helper")
            if args.expect_http_cache:command.append("--expect-http-cache")
        elif args.http_cache_qualify:
            command.append("--http-cache-qualify")
        elif args.site_data:
            command.append("--site-data")
        elif args.cookie_import:
            command.append("--cookie-import")
        elif args.cookie_pending:
            command.append("--cookie-pending")
        elif getattr(args, "team_credentials", False):
            command.extend(["--team-credentials", "--server", str(args.server.resolve())])
        elif args.team_cookies:
            command.extend(["--team-cookies","--server",str(args.server.resolve())])
        elif args.gecko_bridge:
            command.append("--gecko-bridge")
        elif args.activity:
            command.append("--activity")
        elif args.identity:
            command.append("--identity")
            if getattr(args, "reset", False): command.append("--reset")
        if args.desktop:
            command.extend(["--desktop", str(args.desktop.resolve())])
        if args.native_only:
            command.append("--native-only")
        if getattr(args, "isolated", False):
            command.append("--isolated")
        if getattr(args, "build_ui", False):
            command.append("--build-ui")
        if preview_timing:
            command.append("--cookie-preview-timing")
        if args.workspace_api:
            command.append("--workspace-api")
        if getattr(args,"qualify_only",False):
            command.append("--qualify-only")
        if args.gecko_root:
            command.extend(["--gecko-root", str(args.gecko_root.resolve())])
        if args.gecko_archive:
            command.extend(["--gecko-archive", str(args.gecko_archive.resolve())])
        if getattr(args,"manage_gecko_xpi",None):
            command.extend(["--manage-gecko-xpi",str(args.manage_gecko_xpi.resolve()),
                "--gecko-xpi-sha256",args.gecko_xpi_sha256])
        if getattr(args,"gecko_store_addon",None):
            command.extend(["--gecko-store-addon",args.gecko_store_addon])
        if getattr(args,"gecko_headed",False):
            command.append("--gecko-headed")
        try:
            extended = getattr(args, "build_ui", False) or preview_timing or ((getattr(args, "team_cookies", False) or getattr(args, "team_credentials", False)) and args.native_only)
            extensions = getattr(args,"manage_gecko_xpi",None) is not None
            gecko_team = args.team_cookies and args.gecko_root
            subprocess.run(command, env=env, check=True, timeout=1200 if extensions else 720 if gecko_team else 360 if extended else 260)
        finally:
            native["stop_fixture_processes"](root)
    print(
        "FOCUS_LINUX_SCRATCH: PASS (private X11/WM/DBus/keyring/browser processes and writable data reclaimed)",
        flush=True,
    )


@contextlib.contextmanager
def x11():
    from ctypes.util import find_library

    x = ctypes.CDLL(find_library("X11"))
    ulong = ctypes.c_ulong
    ptr = ctypes.c_void_p
    x.XOpenDisplay.restype = ptr
    x.XDefaultRootWindow.argtypes = [ptr]
    x.XDefaultRootWindow.restype = ulong
    x.XInternAtom.argtypes = [ptr, ctypes.c_char_p, ctypes.c_int]
    x.XInternAtom.restype = ulong
    x.XGetWindowProperty.argtypes = [
        ptr,
        ulong,
        ulong,
        ctypes.c_long,
        ctypes.c_long,
        ctypes.c_int,
        ulong,
        ctypes.POINTER(ulong),
        ctypes.POINTER(ctypes.c_int),
        ctypes.POINTER(ulong),
        ctypes.POINTER(ulong),
        ctypes.POINTER(ptr),
    ]
    x.XFree.argtypes = [ptr]
    x.XCloseDisplay.argtypes = [ptr]
    x.XIconifyWindow.argtypes = [ptr, ulong, ctypes.c_int]
    x.XFlush.argtypes = [ptr]
    display = x.XOpenDisplay(None)
    assert display, "Private X11 display is available"
    root = x.XDefaultRootWindow(display)

    def prop(window, name, kind=33):
        typ = ulong()
        fmt = ctypes.c_int()
        count = ulong()
        after = ulong()
        data = ptr()
        x.XGetWindowProperty(
            display,
            window,
            x.XInternAtom(display, name.encode(), 0),
            0,
            8192,
            0,
            kind,
            ctypes.byref(typ),
            ctypes.byref(fmt),
            ctypes.byref(count),
            ctypes.byref(after),
            ctypes.byref(data),
        )
        try:
            return (
                list((ulong * count.value).from_address(data.value))
                if data.value and fmt.value == 32
                else []
            )
        finally:
            if data.value:
                x.XFree(data)

    def owned(pid):
        children = {pid}
        for path in Path("/proc").iterdir():
            if not path.name.isdigit():
                continue
            with contextlib.suppress(OSError, ValueError, IndexError):
                text = (path / "stat").read_text()
                ppid = int(text[text.rfind(")") + 2 :].split()[1])
                if (
                    ppid == pid
                    and (path / "exe").resolve() == Path(f"/proc/{pid}/exe").resolve()
                ):
                    children.add(int(path.name))
        return [
            w
            for w in prop(root, "_NET_CLIENT_LIST_STACKING")
            if any(p in children for p in prop(w, "_NET_WM_PID", 6))
        ]

    try:
        yield (
            owned,
            lambda: next(iter(prop(root, "_NET_ACTIVE_WINDOW")), None),
            lambda _: None,
            lambda w: (x.XIconifyWindow(display, w, 0), x.XFlush(display)),
        )
    finally:
        x.XCloseDisplay(display)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--agent", type=Path, required=True)
    p.add_argument("--core", type=Path, required=True)
    p.add_argument("--gecko-root", type=Path)
    p.add_argument("--gecko-archive", type=Path)
    p.add_argument("--desktop", type=Path)
    p.add_argument("--server", type=Path)
    p.add_argument("--window-manager", type=Path)
    p.add_argument("--session-root", type=Path)
    modes = p.add_mutually_exclusive_group()
    modes.add_argument("--compatibility-api", action="store_true")
    modes.add_argument("--identity", action="store_true")
    p.add_argument("--reset", action="store_true", help="Add owned data-reset acceptance to --identity")
    modes.add_argument("--activity", action="store_true")
    modes.add_argument("--cookie-import", action="store_true")
    modes.add_argument("--cookie-pending", action="store_true")
    modes.add_argument("--team-cookies", action="store_true")
    modes.add_argument("--team-credentials", action="store_true", help="Real team-key handoff and native metadata-only password confirmation on private Linux X11")
    modes.add_argument("--gecko-bridge", action="store_true")
    modes.add_argument("--site-data", action="store_true")
    modes.add_argument("--http-cache-qualify", action="store_true")
    modes.add_argument("--extension-install", action="store_true")
    modes.add_argument("--gecko-team-extensions", action="store_true", help="Real Linux Firefox team signed extension and encrypted handoff qualification")
    p.add_argument("--manage-gecko-xpi", type=Path)
    p.add_argument("--gecko-xpi-sha256", default="1594dd69f74fb8d0ae29744353fd59ae3871f93fa0ac1523ad5442448e072f50")
    p.add_argument("--gecko-store-addon")
    p.add_argument("--gecko-headed", action="store_true")
    modes.add_argument("--csv-proxies", action="store_true")
    modes.add_argument("--xlsx", action="store_true")
    modes.add_argument("--vendor-proxies", action="store_true")
    modes.add_argument("--http-cache-helper", action="store_true")
    p.add_argument("--expect-http-cache", action="store_true")
    p.add_argument("--native-only", action="store_true")
    p.add_argument("--isolated", action="store_true", help="Keep Linux Cookie import test output in the disposable fixture")
    p.add_argument("--cookie-preview-timing", action="store_true", help="Measure the isolated GTK 10,000-row/10 MiB Cookie preview")
    p.add_argument("--workspace-api", action="store_true")
    p.add_argument("--qualify-only", action="store_true", help="Run the Gecko site-data qualification in the private Linux session")
    p.add_argument("--build-ui", action="store_true", help="Build the isolated GTK workspace before the native fixture")
    args = p.parse_args()
    if args.team_credentials and (os.name == "nt" or not args.server or not args.desktop or not args.native_only):
        p.error("Linux --team-credentials requires --server --desktop --native-only")
    if args.gecko_team_extensions and (os.name == "nt" or not args.server or args.native_only != bool(args.desktop)):
        p.error("Linux --gecko-team-extensions requires --server; add both --native-only and --desktop for GTK")
    if args.manage_gecko_xpi and not ((args.extension_install or args.gecko_team_extensions) and args.gecko_root):
        p.error("--manage-gecko-xpi requires --gecko-root and an extension qualification mode")
    if args.gecko_team_extensions and not args.manage_gecko_xpi:
        p.error("--gecko-team-extensions requires --manage-gecko-xpi")
    if (args.gecko_store_addon or args.gecko_headed) and not args.manage_gecko_xpi:
        p.error("Gecko store and headed qualification require --manage-gecko-xpi")
    if args.qualify_only and (os.name == "nt" or not (args.site_data and args.gecko_root) or args.desktop):
        p.error("--qualify-only requires Linux --site-data --gecko-root without --desktop")
    if args.isolated and not (os.name != "nt" and (args.cookie_import or args.cookie_pending)):
        p.error("--isolated requires Linux --cookie-import or --cookie-pending")
    if args.cookie_preview_timing and (os.name == "nt" or not (args.cookie_import and args.native_only and args.desktop and args.isolated)):
        p.error("--cookie-preview-timing requires Linux --cookie-import --native-only --desktop --isolated")
    if args.build_ui and not (os.name != "nt" and (args.activity or args.team_cookies or args.cookie_import or args.cookie_pending or args.site_data) and args.native_only and args.desktop):
        p.error("--build-ui requires Linux --native-only --desktop with --activity, --team-cookies, --cookie-import, --cookie-pending or --site-data")
    if args.activity and args.native_only and not args.desktop:
        p.error("--activity --native-only requires --desktop for the isolated retained history test")
    if args.team_cookies:
        if os.name == "nt" or not args.server or args.native_only != bool(args.desktop):
            p.error("Linux --team-cookies requires --server; add both --native-only and --desktop for the GTK fixture")
        if args.gecko_archive:
            p.error("Team Cookie qualification reuses --gecko-root instead of installing an archive")
    if os.name != "nt":
        if not args.window_manager:
            p.error("--window-manager must name a verified fixture EWMH manager")
        linux(args)
    elif args.gecko_bridge:
        runpy.run_path(str(HERE / "verify-cookie-lifecycle.py"))["run"](args)
    else:
        run(args)
