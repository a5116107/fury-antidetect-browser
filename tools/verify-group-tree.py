#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual nested-group IPC, native UI and encrypted recovery in owned data."""

import argparse
import concurrent.futures
import contextlib
import math
import json
import time
import os
from pathlib import Path
import runpy
import socket
import subprocess
import sys

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / "verify-front-proxy.py"))
backup = runpy.run_path(str(HERE / "verify-backup.py"))
workspace = runpy.run_path(str(HERE / "verify-profile-workspace.py"))
wait = backup["wait"]
linux = runpy.run_path(str(HERE / "verify-linux.py")) if os.name != "nt" else None


def domain(agent, project, profile):
    def current():
        return agent.call("profileGroups.list", dict(project_id=project))

    def edit(change, revision=None, error=False):
        return agent.call(
            "profileGroups.edit",
            dict(
                project_id=project,
                edit=dict(
                    expected_revision=current()["revision"]
                    if revision is None
                    else revision,
                    change=change,
                ),
            ),
            error=error,
        )

    path = []
    for level in range(5):
        data = edit(
            dict(
                action="create",
                name="Domain level " + str(level),
                parent_id=path[-1] if path else None,
            )
        )
        path.append(
            next(
                g["id"]
                for g in data["groups"]
                if g["name"] == "Domain level " + str(level)
            )
        )
    edit(dict(action="assign", profile_ids=[profile], group_id=path[-1]))
    before = current()
    for change in [
        dict(action="create", name="Beyond limit", parent_id=path[-1]),
        dict(action="move_group", id=path[0], parent_id=path[-1]),
    ]:
        edit(change, error=True)
        assert current() == before
    version = current()["revision"]
    with concurrent.futures.ThreadPoolExecutor(2) as pool:

        def attempt(name):
            try:
                return edit(dict(action="rename", id=path[-1], name=name), version)
            except AssertionError:
                return None

        results = list(
            pool.map(attempt, ["First concurrent editor", "Second concurrent editor"])
        )
    assert sum(value is not None for value in results) == 1
    edit(dict(action="move_group", id=path[3], parent_id=None))
    edit(dict(action="rename", id=path[4], name="Legacy child rename"))
    assert (
        next(g for g in current()["groups"] if g["id"] == path[4])["parent_id"]
        == path[3]
    )
    edit(dict(action="delete", id=path[3]))
    assert (
        next(g for g in current()["groups"] if g["id"] == path[4])["parent_id"] is None
    )
    assert current()["members"][0]["group_id"] == path[4]
    print(
        "GROUP_TREE_IPC: PASS actual five levels, depth/cycle rejection unchanged snapshot, independent client CAS, subtree move, legacy rename, parent delete/member retained",
        flush=True,
    )


def restore(args, agent, home, project, target):
    source = agent.call("profileGroups.list", dict(project_id=project))
    made = backup["job"](
        agent, dict(operation="create", directory=str(home / "backups"), ui={})
    )
    assert made["state"] == "complete", made
    result = backup["job"](
        agent,
        dict(operation="restore", path=made["result"]["path"], target=str(target)),
    )
    assert result["state"] == "complete", result
    copy = helpers["Agent"](args.agent.resolve(), args.core.resolve(), target)
    try:
        copy.start()
        assert copy.call("profileGroups.list", dict(project_id=project)) == source
        assert copy.call("status")["running"] == []
    finally:
        copy.stop()
    print(
        "GROUP_TREE_BACKUP: PASS actual full encrypted backup/independent restore exact parents/ranks/revisions/members; original workspace intact; no browser launched",
        flush=True,
    )


def native_windows(args, agent, home):
    port = 0
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    endpoint = f"http://127.0.0.1:{port}"
    env = {
        **agent.env,
        "FURY_AGENT": str(args.agent.resolve()),
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={port}",
        "WEBVIEW2_USER_DATA_FOLDER": str(home / "webview"),
    }
    with (home / "desktop.log").open("wb") as log:
        for phase in range(2):
            app = None
            try:
                ensure_agent(agent)
                app = subprocess.Popen(
                    [str(args.desktop.resolve())],
                    env=env,
                    stdout=log,
                    stderr=log,
                    creationflags=subprocess.CREATE_NO_WINDOW,
                )

                def ready():
                    import urllib.request

                    assert app.poll() is None, "Owned tree desktop stays running"
                    try:
                        with urllib.request.urlopen(
                            endpoint + "/json/version", timeout=1
                        ):
                            return True
                    except OSError:
                        return False

                wait(ready, "Group tree native WebView", 30)
                resize = runpy.run_path(str(HERE / "verify-proxy-session.py"))[
                    "window_size"
                ]
                modes = (
                    [("tree-reopen", 1280, 800)]
                    if phase
                    else [
                        ("tree-main", 1280, 800),
                        ("tree-dark-900", 900, 560),
                        ("tree-dark-1280", 1280, 800),
                        ("tree-light-900", 900, 560),
                        ("tree-light-1280", 1280, 800),
                    ]
                )
                for mode, width, height in modes:
                    resize(app.pid, width, height)
                    subprocess.run(
                        [
                            "node",
                            str(HERE / "verify-profile-workspace-ui.mjs"),
                            endpoint,
                            mode,
                        ],
                        cwd=home if args.build_ui else None,
                        env={
                            **env,
                            "FURY_WORKSPACE_INDEX": str(home / "build/index.html"),
                        }
                        if args.build_ui
                        else None,
                        check=True,
                        timeout=130,
                    )
            except BaseException:
                log.flush()
                if args.build_ui:
                    raise
                for name in ["desktop.log", "runtime.log"]:
                    source = home / name
                    if source.exists():
                        (
                            HERE.parent / "dist-win" / ("group-tree-failure-" + name)
                        ).write_bytes(source.read_bytes()[-32768:])
                raise
            finally:
                if app is not None:
                    helpers["close_windows_desktop"](app, home / "webview")


def ensure_agent(agent):
    try:
        agent.call("status")
    except (OSError, AssertionError):
        assert agent.process.wait(timeout=8) == 0
        agent.stop()
        agent.start()


def build_embedded_ui(desktop, instrument, *, observer=None):
    """Embed a fresh Vite build and retain just its index for the native check."""
    windows = desktop.name == "fury-desktop.exe"
    binary = "fury-desktop.exe" if windows else "fury-desktop"
    default = HERE.parent / "target" if windows else Path.home() / ".cache/fury-cargo-target"
    target = Path(os.environ.get("CARGO_TARGET_DIR", default)).resolve()
    profile = desktop.resolve().parent.name
    if profile not in ("debug", "release") or desktop.resolve() != target / profile / binary:
        raise ValueError(f"Set --desktop to $CARGO_TARGET_DIR/{{debug,release}}/{binary}")
    # A drive prefix can be parsed as a URL by Tauri. Keep Windows assets on
    # the project drive and point the build at them relative to src-tauri.
    parent = workspace["DESKTOP"] if windows else None
    with helpers["fixture_home"]("fury-tree-build-", parent=parent) as name:
        output = Path(name) / "build"
        node = os.environ.get("FURY_UI_NODE", "node")
        # WSL can use the checkout's Windows Vite dependencies. Cargo and the
        # optional timing modules always use the native Linux path.
        destination = output
        if not windows and Path(node).name.lower() == "node.exe":
            output.mkdir()
            destination = subprocess.check_output(
                ["wslpath", "-w", str(output)], text=True
            ).strip()
            if not destination:
                raise ValueError("Missing WSL build directory")
        workspace["build_workspace_ui"](destination, node)
        if instrument or observer is not None:
            subprocess.run(
                [
                    "node",
                    HERE / "group-interaction-timing.mjs",
                    "--instrument-build",
                    output,
                    *([observer] if observer is not None else []),
                ],
                check=True,
            )
        index = (output / "index.html").read_text(encoding="utf-8")
        frontend = Path(os.path.relpath(output, parent / "src-tauri")) if parent else output
        config = json.dumps({"build": {"frontendDist": frontend.as_posix()}})
        subprocess.run(
            [
                "cargo",
                "build",
                *(["--release"] if profile == "release" else []),
                "--locked",
                "--offline",
                "-p",
                "fury-desktop",
                "--features",
                "tauri/custom-protocol",
                "--bin",
                "fury-desktop",
            ],
            cwd=HERE.parent,
            env={**os.environ, "CARGO_TARGET_DIR": str(target), "TAURI_CONFIG": config},
            check=True,
        )
        if not desktop.is_file():
            raise FileNotFoundError(desktop)
    print(
        f"EMBEDDED_UI_BUILD: PASS {profile} embedded UI and released build directory",
        flush=True,
    )
    return index


def native_linux(args, agent, home):
    import gi

    gi.require_version("Atspi", "2.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import Atspi, Gdk, GLib

    evidence = home if args.isolated else HERE.parent / "dist-win"
    Atspi.init()
    Atspi.set_timeout(1500, 1500)
    app = trace = None
    with (home / "desktop.log").open("wb") as log:
        try:
            env = {
                **agent.env,
                "FURY_AGENT": str(args.agent.resolve()),
                "GDK_BACKEND": "x11",
                "GTK_IM_MODULE": "gtk-im-context-simple",
                "XMODIFIERS": "@im=none",
                "WEBKIT_DISABLE_DMABUF_RENDERER": "1",
            }
            env.pop("WAYLAND_DISPLAY", None)
            if args.group_trace:
                import socket

                with socket.socket() as listener:
                    listener.bind(("127.0.0.1", 0))
                    trace_endpoint = f"127.0.0.1:{listener.getsockname()[1]}"
                env["WEBKIT_INSPECTOR_HTTP_SERVER"] = trace_endpoint
            app = subprocess.Popen(
                [str(args.desktop.resolve())], env=env, stdout=log, stderr=log
            )

            def find(name, roles=None, contains=False, prefix=False, root=None):
                observed = []

                def locate():
                    assert app.poll() is None, "Actual GTK tree desktop stays running"
                    try:
                        desktop = Atspi.get_desktop(0)
                        pending = (
                            [root]
                            if root
                            else [
                                desktop.get_child_at_index(i)
                                for i in range(desktop.get_child_count())
                            ]
                        )
                        pending = [
                            n
                            for n in pending
                            if n and (root is not None or n.get_process_id() == app.pid)
                        ]
                        seen = 0
                        observed.clear()
                        while pending and seen < 2500:
                            node = pending.pop(0)
                            if node is None:
                                continue
                            seen += 1
                            title = node.get_name()
                            role = node.get_role()
                            states = node.get_state_set()
                            if not title and (text := node.get_text_iface()):
                                title = Atspi.Text.get_text(text, 0, -1)
                            if title:
                                observed.append((title, node.get_role_name()))
                            matches = (
                                title == name
                                or (contains and name in title)
                                or (prefix and title.startswith(name))
                            )
                            if matches and (not roles or role in roles):
                                if roles and not states.contains(
                                    Atspi.StateType.ENABLED
                                ):
                                    continue
                                if not states.contains(Atspi.StateType.SHOWING):
                                    node.get_component_iface().scroll_to(
                                        Atspi.ScrollType.ANYWHERE
                                    )
                                if node.get_state_set().contains(
                                    Atspi.StateType.SHOWING
                                ):
                                    return node
                            pending.extend(
                                node.get_child_at_index(i)
                                for i in range(min(node.get_child_count(), 2500 - seen))
                            )
                    except GLib.GError as error:
                        if error.domain != "atspi_error":
                            raise

                try:
                    return wait(locate, "Native tree control " + name, 25)
                except AssertionError:
                    print(
                        "TREE_GTK_CONTROLS",
                        [
                            row
                            for row in observed
                            if any(
                                word in row[0].lower()
                                for word in (
                                    "exist",
                                    "group",
                                    "error",
                                    "save",
                                    "child",
                                    "name",
                                )
                            )
                        ][-85:],
                        flush=True,
                    )
                    raise

            def click(name, contains=False):
                assert (
                    find(
                        name,
                        (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON),
                        contains,
                    )
                    .get_action_iface()
                    .do_action(0)
                )

            def fill(name, value):
                control = find(name, (Atspi.Role.ENTRY, Atspi.Role.TEXT))
                linux["type_input"](app.pid, control, value)
                wait(
                    lambda: Atspi.Text.get_text(control, 0, -1) == value,
                    "Actual native field value " + name,
                )

            def key(symbol):
                linux["owned_window"](app.pid, key=symbol)

            def choose(name, index):
                assert (
                    find(name, (Atspi.Role.COMBO_BOX,))
                    .get_component_iface()
                    .grab_focus()
                )
                key(Gdk.KEY_Home)
                for _ in range(index):
                    key(Gdk.KEY_Down)
                key(Gdk.KEY_Return)

            project = next(
                p for p in agent.call("projects.list") if p["name"] == "Tree workspace"
            )["id"]

            def snapshot():
                return agent.call("profileGroups.list", dict(project_id=project))

            def saved(name):
                return next(
                    (g for g in snapshot()["groups"] if g["name"] == name), None
                )

            visual_seq = 0

            def inspect_visual(doc, zoom, target=None):
                nonlocal visual_seq
                visual_seq += 1
                # F8 cycles zoom, F9 inspects the actual focused control. Only
                # the instrumented build exposes the result through AT-SPI.
                key(Gdk.KEY_F9 if target else Gdk.KEY_F8)

                def sample():
                    doc.clear_cache()
                    title = doc.get_name()
                    if title.startswith("Fury visual "):
                        result = json.loads(title.removeprefix("Fury visual "))
                        if result["seq"] == visual_seq:
                            return result

                result = wait(sample, f"GTK visual sample {visual_seq} at {zoom}", 6)
                assert result.get("zoom") == zoom and result.get("target") == target, (
                    result
                )
                return result.get("minimum")

            def fits(control, container):
                bounds = container.get_component_iface().get_extents(
                    Atspi.CoordType.SCREEN
                )
                rect = control.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
                return (
                    rect.width > 0
                    and rect.height > 0
                    and bounds.x <= rect.x
                    and bounds.y <= rect.y
                    and rect.x + rect.width <= bounds.x + bounds.width
                    and rect.y + rect.height <= bounds.y + bounds.height
                )

            click("Tree workspace", True)
            if args.group_scale or args.preview_zoom:
                total = find("Showing 10000 / 10000", contains=True)
                document = total
                while document and document.get_role() != Atspi.Role.DOCUMENT_WEB:
                    document = document.get_parent()
                assert document, "Native WebKit document"

                def sample():
                    document.clear_cache()
                    title = document.get_name()
                    assert title.startswith("Fury group "), (
                        "Embed the isolated group-interaction-timing.mjs observer before --group-scale"
                    )
                    return (
                        json.loads(title.removeprefix("Fury group sample "))
                        if title.startswith("Fury group sample ")
                        else {"seq": 0}
                    )

                sample()
                if args.group_trace:
                    import select

                    trace = subprocess.Popen(
                        [
                            "node",
                            str(HERE / "group-interaction-timing.mjs"),
                            "--trace-webkit",
                            f"http://{trace_endpoint}",
                        ],
                        stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE,
                        stderr=log,
                        text=True,
                    )
                    assert select.select([trace.stdout], [], [], 15)[0], (
                        "WebKit trace ready timeout"
                    )
                    assert (
                        trace.stdout.readline().strip() == "WEBKIT_GROUP_TRACE_READY"
                    ), "WebKit trace initialized"
                fill("Search by name, tag or proxy", "Scale 0")

                def shown(n):
                    return Atspi.Text.get_text(total, 0, -1).startswith(
                        f"Showing {n} / 10000 "
                    )

                results = {}
                samples = {}

                def measure(label, step, count=20):
                    values = []
                    for i in range(count):
                        action, expected = step(i)
                        before = sample()["seq"]
                        action()
                        deadline = time.monotonic() + 7
                        while True:
                            current = sample()
                            if current["seq"] > before and current["label"] == label:
                                break
                            assert time.monotonic() < deadline, (label, i, current)
                            time.sleep(0.005)
                        assert current["elapsed"] and current["elapsed"] > 0, (
                            label,
                            i,
                            current,
                        )
                        assert 0 <= current["readyAt"] <= current["elapsed"], current
                        values.append(current)
                        assert expected(), (label, i)
                    samples.setdefault(label, []).extend(values)
                    values = samples[label]
                    ordered = sorted(math.ceil(v["elapsed"]) for v in values)
                    slowest = max(values, key=lambda v: v["elapsed"])
                    stats = dict(
                        n=len(values),
                        first=math.ceil(values[0]["elapsed"]),
                        p50=ordered[math.ceil(0.5 * len(values)) - 1],
                        p95=ordered[math.ceil(0.95 * len(values)) - 1],
                        maximum=ordered[-1],
                        slowestReady=round(slowest["readyAt"], 2),
                        slowestFrame=round(slowest["elapsed"] - slowest["readyAt"], 2),
                    )
                    results[label] = stats
                    print("GTK_GROUP_MS", label, stats, flush=True)

                def filtering(i):
                    def updated():
                        wait(
                            lambda: shown(10000 if i % 2 else 1000),
                            "Native filtered count",
                            5,
                        )
                        return True

                    return lambda: key(
                        Gdk.KEY_BackSpace if i % 2 else ord("9")
                    ), updated

                def folding(i):
                    toggle = find(
                        ("Expand" if i % 2 else "Collapse") + " Scale group 000",
                        (Atspi.Role.PUSH_BUTTON,),
                    )

                    def activate():
                        assert toggle.get_action_iface().do_action(0)

                    def updated():
                        wait(
                            lambda: shown(10000 if i % 2 else 9000),
                            "Native collapsed count",
                            5,
                        )
                        return True

                    return activate, updated

                if args.group_scale:
                    measure("filter", filtering)
                    measure("collapse", folding)
                group = find("Scale group 000", (Atspi.Role.PUSH_BUTTON,), prefix=True)
                assert group.get_action_iface().do_action(0)
                wait(lambda: shown(1000), "First group only", 10)
                choose("Environment order", 1)
                first = find("Scale 00999", (Atspi.Role.CHECK_BOX,))
                first_index = first.get_parent().get_parent().get_index_in_parent()

                def sorting(i):
                    control = find("Environment order", (Atspi.Role.COMBO_BOX,))
                    assert control.get_component_iface().grab_focus()
                    expected = "Scale 00999" if i % 2 else "Scale 00000"

                    def ordered():
                        node = find(expected, (Atspi.Role.CHECK_BOX,))
                        assert (
                            node.get_parent().get_parent().get_index_in_parent()
                            == first_index
                        )
                        return True

                    return lambda: key(Gdk.KEY_Up if i % 2 else Gdk.KEY_Down), ordered

                if args.group_scale:
                    measure("sort", sorting)

                initial = snapshot()
                groups = {g["name"]: g["id"] for g in initial["groups"]}
                origin = groups["Scale group 000"]
                destination = groups["Scale group 010"]

                def member_ids(data, group):
                    return sorted(
                        m["profile_id"]
                        for m in data["members"]
                        if m["group_id"] == group
                    )

                selected = member_ids(initial, origin)
                assert len(selected) == 1000

                def preview_controls():
                    find("Confirm move", (Atspi.Role.PUSH_BUTTON,))
                    dialog = find("Move selected to group…", (Atspi.Role.DIALOG,))
                    table = find("", (Atspi.Role.TABLE,), root=dialog)
                    return dialog, table.get_parent()

                def check_edges(dialog, scroller, zoom=None):
                    focused = Atspi.StateType.FOCUSED
                    assert scroller.get_component_iface().grab_focus(), (
                        "Keyboard scrollable preview"
                    )
                    wait(
                        lambda: scroller.get_state_set().contains(focused),
                        "Focus move rows",
                        5,
                    )
                    for symbol, name, edge in [
                        (Gdk.KEY_End, "Scale 00999", "last"),
                        (Gdk.KEY_Home, "Scale 00000", "first"),
                    ]:
                        key(symbol)
                        if zoom:
                            # Inspect the result before any accessibility lookup can scroll it.
                            inspect_visual(document, zoom, edge)
                        find(name, contains=True, root=dialog)
                        assert scroller.get_state_set().contains(focused), (zoom, name)
                        assert fits(dialog, document), (zoom, "dialog clipped")
                    return True

                def moving(i):
                    all_rows = find("Select all valid rows", (Atspi.Role.CHECK_BOX,))
                    if not all_rows.get_state_set().contains(Atspi.StateType.CHECKED):
                        assert all_rows.get_action_iface().do_action(0)
                    picker = find("Move selected to group…", (Atspi.Role.COMBO_BOX,))
                    menu = picker.get_child_at_index(0)
                    option = next(
                        menu.get_child_at_index(j)
                        for j in range(menu.get_child_count())
                        if menu.get_child_at_index(j).get_name() == "Scale group 010"
                    )

                    def activate():
                        action = option.get_action_iface()
                        assert action and action.do_action(0), (
                            "Native group option",
                            option.get_interfaces(),
                        )

                    return activate, lambda: check_edges(*preview_controls())

                def commit(i):
                    confirm = find("Confirm move", (Atspi.Role.PUSH_BUTTON,))

                    def activate():
                        assert confirm.get_action_iface().do_action(0)

                    def saved_and_restored():
                        find("The move was saved and read back.", contains=True)
                        assert member_ids(snapshot(), destination) == selected
                        click("Restore original groups")
                        find(
                            "Return the moved environments to their original groups.",
                            contains=True,
                        )
                        key(Gdk.KEY_Return)
                        find(
                            "The original groups were restored and read back.",
                            contains=True,
                        )
                        assert member_ids(snapshot(), origin) == selected
                        click("Close")
                        return True

                    return activate, saved_and_restored

                if args.group_scale:
                    for i in range(3):
                        measure("movePreview", moving, 1)
                        measure("moveFeedback", commit, 1)
                    print(
                        "GTK_GROUP_FUNCTIONAL PASS 100 groups/10k; 20 filters/folds/sorts; 3 actual 1000-row move/restore cycles",
                        flush=True,
                    )
                    if trace:
                        output, _ = trace.communicate("stop\n", timeout=15)
                        assert trace.returncode == 0, "WebKit timeline completed"
                        results["mainThread"] = json.loads(output)
                        print(
                            "GTK_GROUP_MAIN_THREAD", results["mainThread"], flush=True
                        )
                    else:
                        print(
                            "GTK_GROUP_LONGTASK unmeasured: run --group-trace for native WebKit timeline",
                            flush=True,
                        )
                if args.preview_zoom:
                    # Keep the extra keyboard checks out of the timing samples.
                    before = snapshot()
                    for theme in ("Dark", "Light"):
                        click("Settings")
                        click(theme)
                        click("Done")
                        activate, _ = moving(0)
                        activate()
                        dialog, scroller = preview_controls()
                        for width, height in [(900, 560), (1280, 800)]:
                            linux["capture_window"](
                                app.pid, width, height, home / "resized.png"
                            )
                            for zoom in (1, 1.5, 2):
                                check_edges(dialog, scroller, zoom)
                                key(Gdk.KEY_Tab)
                                close = find(
                                    "Close", (Atspi.Role.PUSH_BUTTON,), root=dialog
                                )
                                wait(
                                    lambda: close.get_state_set().contains(
                                        Atspi.StateType.FOCUSED
                                    )
                                    and fits(close, dialog),
                                    "Tab to Close within preview",
                                    5,
                                )
                                print(
                                    "GROUP_PREVIEW_GTK_ZOOM: PASS",
                                    theme,
                                    width,
                                    height,
                                    zoom,
                                    flush=True,
                                )
                                inspect_visual(document, {1: 1.5, 1.5: 2, 2: 1}[zoom])
                        key(Gdk.KEY_Return)
                        find("Move selected to group…", (Atspi.Role.COMBO_BOX,))
                        assert snapshot() == before, (
                            "Closing the preview changed group data"
                        )
                    print(
                        "GROUP_PREVIEW_GTK_READBACK: PASS unchanged revision, groups and memberships",
                        flush=True,
                    )
                return results

            def expect_focus(control, label):
                doc = control
                while doc and doc.get_role() != Atspi.Role.DOCUMENT_WEB:
                    doc = doc.get_parent()
                assert doc, label

                def focused():
                    control.clear_cache()
                    return control.get_state_set().contains(
                        Atspi.StateType.FOCUSED
                    ) and fits(control, doc)

                wait(focused, "Focused control inside GTK viewport: " + label, 5)
                return doc

            def dismiss_menu(name, item, role, while_focused=None):
                trigger = find(name)
                assert trigger.get_component_iface().grab_focus(), name
                key(Gdk.KEY_Return)
                key(Gdk.KEY_Tab)
                option = find(item, (role,))
                expect_focus(option, item)
                if while_focused:
                    while_focused()
                    expect_focus(option, item + " after background refresh")
                checked = option.get_state_set().contains(Atspi.StateType.CHECKED)
                key(Gdk.KEY_Escape)
                expect_focus(trigger, name)
                assert not trigger.get_state_set().contains(Atspi.StateType.EXPANDED)
                return checked

            before = snapshot()
            # Reopen to verify dismissal preserved the checked column.
            for _ in range(2):
                assert dismiss_menu("Display columns", "Project", Atspi.Role.CHECK_BOX)
            print(
                "WORKSPACE_COLUMN_GTK_KEYBOARD: PASS Escape and checked column",
                flush=True,
            )

            click("Save view")
            fill("View name", "Keyboard view")
            key(Gdk.KEY_Return)
            remove = find("Delete view", (Atspi.Role.PUSH_BUTTON,))
            assert remove.get_component_iface().grab_focus()
            for action in (Gdk.KEY_Escape, Gdk.KEY_Return):
                key(Gdk.KEY_Return)
                expect_focus(
                    find("Delete", (Atspi.Role.PUSH_BUTTON,)), "Confirm deletion"
                )
                key(action)
                if action == Gdk.KEY_Escape:
                    expect_focus(remove, "Delete view after cancellation")
            expect_focus(find("Saved views", (Atspi.Role.COMBO_BOX,)), "Saved views")
            assert snapshot() == before
            print(
                "WORKSPACE_VIEW_GTK_KEYBOARD: PASS cancellation and deletion focus",
                flush=True,
            )

            def create(name, parent=None):
                if parent:
                    click("Actions for " + parent)
                    click("New subgroup")
                else:
                    click("New group")
                fill("Group name", name)
                click("Save")
                wait(lambda: saved(name), "Native group saved " + name)
                find(name, contains=True)

            create("Linux operations")
            create("Linux child", "Linux operations")
            create("Linux leaf", "Linux child")
            create("Before refresh", "Linux operations")

            def rename_sibling():
                agent.call(
                    "profileGroups.edit",
                    dict(
                        project_id=project,
                        edit=dict(
                            expected_revision=snapshot()["revision"],
                            change=dict(
                                action="rename",
                                id=saved("Before refresh")["id"],
                                name="Linux sibling",
                            ),
                        ),
                    ),
                )
                find("Actions for Linux sibling")

            child_actions = "Actions for Linux child"
            dismiss_menu(
                child_actions, "New subgroup", Atspi.Role.PUSH_BUTTON, rename_sibling
            )
            before = snapshot()
            key(Gdk.KEY_space)
            key(Gdk.KEY_Tab)
            key(Gdk.KEY_Return)
            expect_focus(
                find("Group name", (Atspi.Role.ENTRY, Atspi.Role.TEXT)), "Subgroup name"
            )
            click("Cancel")
            expect_focus(find(child_actions), "Subgroup cancelled")
            key(Gdk.KEY_Return)
            delete = find("Delete group", (Atspi.Role.PUSH_BUTTON,))
            assert delete.get_component_iface().grab_focus()
            key(Gdk.KEY_Return)
            expect_focus(find("Delete", (Atspi.Role.PUSH_BUTTON,)), "Group deletion")
            key(Gdk.KEY_Escape)
            expect_focus(delete, "Deletion cancelled")
            key(Gdk.KEY_Escape)
            expect_focus(find(child_actions), "Close nested group actions")
            assert snapshot() == before
            print(
                "GROUP_TREE_GTK_KEYBOARD: PASS external rename during focus, nested Escape, subgroup and delete cancellation, unchanged snapshot",
                flush=True,
            )
            choose("Group order", 4)
            before = snapshot()
            dismiss_menu(
                "Adjust order of Linux sibling",
                "Move Linux sibling to top",
                Atspi.Role.PUSH_BUTTON,
            )
            assert snapshot() == before
            print(
                "GROUP_ORDER_MENU_GTK_KEYBOARD: PASS Escape and unchanged ranks",
                flush=True,
            )
            click("Move Linux sibling up")
            wait(
                lambda: saved("Linux sibling")["rank"] < saved("Linux child")["rank"],
                "Actual native sibling reorder",
            )
            click("Hide subgroups of Linux operations")
            click("Show subgroups of Linux operations")
            click("Actions for Linux leaf")
            click("Move business group")
            choose("Parent group", 0)
            click("Review move")
            click("Cancel")
            assert saved("Linux leaf")["parent_id"] == saved("Linux child")["id"]
            click("Review move")
            click("Confirm group move")
            wait(
                lambda: saved("Linux leaf")["parent_id"] is None,
                "Actual native confirmed subtree move",
            )
            expect_focus(find("Actions for Linux leaf"), "Moved group")
            click("Actions for Linux operations")
            click("Rename group")
            fill("Group name", "Linux revised")
            data = snapshot()
            agent.call(
                "profileGroups.edit",
                dict(
                    project_id=project,
                    edit=dict(
                        expected_revision=data["revision"],
                        change=dict(
                            action="rename",
                            id=saved("Linux leaf")["id"],
                            name="Linux leaf changed elsewhere",
                        ),
                    ),
                ),
            )
            click("Refresh groups")
            wait(
                lambda: not find("Save")
                .get_state_set()
                .contains(Atspi.StateType.ENABLED),
                "Native stale draft disabled",
            )
            click("Read latest groups and review")
            click("Save")
            wait(lambda: saved("Linux revised"), "Reviewed native rename saved")
            expect_focus(find("Actions for Linux revised"), "Renamed group")
            click("Actions for Linux revised")
            click("Delete group")
            find("direct subgroups become top-level", contains=True)
            click("Delete")
            wait(
                lambda: saved("Linux revised") is None,
                "Native parent deletion committed",
            )
            expect_focus(
                find("All groups", (Atspi.Role.PUSH_BUTTON,), prefix=True),
                "Group deleted",
            )
            assert saved("Linux child")["parent_id"] is None
            create("Linux retained branch")
            create("Linux level 2", "Linux retained branch")
            create("Linux level 3", "Linux level 2")
            create("Linux level 4", "Linux level 3")
            long_name = "Linux long group name for the fifth level and complete path"
            create(long_name, "Linux level 4")
            click("New group")
            fill("Group name", "Linux child")
            duplicate_before = snapshot()
            assert (
                find("Save", (Atspi.Role.PUSH_BUTTON,))
                .get_component_iface()
                .grab_focus()
            )
            key(Gdk.KEY_Return)
            find("already exists", contains=True)
            assert snapshot() == duplicate_before
            click("Cancel")
            click("Refresh and review")

            def check_focus(control, label, zoom):
                if label != "actions":
                    assert control.get_component_iface().grab_focus(), label
                doc = expect_focus(control, label)
                minimum = inspect_visual(doc, zoom, label) if args.group_zoom else None
                return doc, minimum

            for theme, label in [("dark", "Dark"), ("light", "Light")]:
                click("Settings")
                click(label)
                click("Done")
                for width, height in [(900, 560), (1280, 800)]:
                    path = evidence / f"group-tree-linux-{theme}-{width}.png"
                    linux["capture_window"](
                        app.pid, width, height, home / "resized.png"
                    )
                    for zoom in [1, 1.5, 2] if args.group_zoom else [1]:
                        node = find(long_name, (Atspi.Role.PUSH_BUTTON,), prefix=True)
                        check_focus(node, "leaf", zoom)
                        key(Gdk.KEY_Tab)
                        actions = find(
                            "Actions for " + long_name, (Atspi.Role.PUSH_BUTTON,)
                        )
                        check_focus(actions, "actions", zoom)
                        doc, minimum = check_focus(
                            find("Refresh groups"), "refresh", zoom
                        )
                        if zoom == 1:
                            linux["capture_window"](app.pid, width, height, path)
                        if args.group_zoom:
                            assert minimum >= 4.5
                            print(
                                "GROUP_TREE_GTK_VISUAL: PASS",
                                theme,
                                width,
                                height,
                                zoom,
                                round(minimum, 2),
                                flush=True,
                            )
                            inspect_visual(doc, {1: 1.5, 1.5: 2, 2: 1}[zoom])
                    print(
                        "GROUP_TREE_GTK_FOCUS: PASS", theme, width, height, flush=True
                    )
            click("Hide subgroups of Linux retained branch")
            before = snapshot()
            linux["owned_window"](app.pid, close=True)
            assert app.wait(timeout=12) == 0
            ensure_agent(agent)
            app = subprocess.Popen(
                [str(args.desktop.resolve())], env=env, stdout=log, stderr=log
            )
            click("Tree workspace", True)
            find("Show subgroups of Linux retained branch")
            assert snapshot() == before
            click("Show subgroups of Linux retained branch")
            find(long_name, contains=True)
            assert saved("Linux sibling")["rank"] < saved("Linux child")["rank"]
            print(
                "GROUP_TREE_LINUX_NATIVE: PASS actual GTK five-level create/long paths/duplicate recovery; branch collapse; move cancel/confirm; sibling sort; stale draft review; delete promotion; desktop exit/reopen exact tree/ranks/preferences; independent IPC; dark/light900/1280/keyboard",
                flush=True,
            )
        except BaseException:
            log.flush()
            (evidence / "group-tree-linux-failure-desktop.log").write_bytes(
                (home / "desktop.log").read_bytes()[-32768:]
            )
            with contextlib.suppress(Exception):
                linux["capture_window"](
                    app.pid,
                    1280,
                    800,
                    evidence / "group-tree-linux-failure.png",
                )
            raise
        finally:
            if trace:
                if trace.poll() is None:
                    trace.terminate()
                    try:
                        trace.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        trace.kill()
                        trace.wait(timeout=5)
                if trace.stdin and not trace.stdin.closed:
                    trace.stdin.close()
                if trace.stdout:
                    trace.stdout.close()
            if app and app.poll() is None:
                with contextlib.suppress(Exception):
                    linux["owned_window"](app.pid, close=True)
                try:
                    app.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=8)


def run(args):
    with helpers["fixture_home"]("fury-tree-") as name, contextlib.ExitStack() as stack:
        home = Path(name)
        if args.build_ui:
            stack.enter_context(
                workspace["serve_workspace_ui"](home / "build", helpers["serve"])
            )
        source = home / "source"
        source.mkdir()
        agent = helpers["Agent"](args.agent.resolve(), args.core.resolve(), source)
        try:
            agent.start()
            project = agent.call(
                "projects.create",
                dict(name="Tree workspace", notes="Preserved project"),
            )["id"]
            persona = agent.call("personas.list")[0]["id"]
            scaled = args.group_scale or args.preview_zoom
            profile = agent.call(
                "profiles.upsert",
                dict(
                    id="",
                    project_id=project,
                    name="Scale 00000" if scaled else "Tree environment",
                    notes="Keep tree notes",
                    tags=["kept"],
                    status="ready",
                    persona_id=persona,
                    fp_seed=1741,
                    proxy_id=None,
                    proxy=None,
                    timezone="Etc/UTC",
                    languages=["en"],
                    overrides={},
                    start_urls=[],
                    allow_no_proxy=True,
                    last_opened_at=None,
                ),
            )["id"]
            if scaled:
                with workspace["group_scale"](agent, source, project, profile):
                    timings = native_linux(args, agent, home)
                print("GTK_SQLITE PASS 10000 original memberships retained", flush=True)
            else:
                original = agent.call("profiles.get", dict(id=profile))
                if not args.native_only:
                    domain(agent, project, profile)
                    restore(args, agent, home, project, home / "restored-domain")
                    # Native acceptance uses the same project, not the independent
                    # backup copy; remove only owned fixture groups through the API.
                    snapshot = agent.call(
                        "profileGroups.list", dict(project_id=project)
                    )
                    for group in list(snapshot["groups"]):
                        snapshot = agent.call(
                            "profileGroups.edit",
                            dict(
                                project_id=project,
                                edit=dict(
                                    expected_revision=snapshot["revision"],
                                    change=dict(action="delete", id=group["id"]),
                                ),
                            ),
                        )
                if args.desktop:
                    (native_linux if linux else native_windows)(args, agent, home)
                    # The last native client may request the idle Agent to exit.
                    ensure_agent(agent)
                    kept = agent.call("profiles.get", dict(id=profile))
                    assert kept == original
                    restore(args, agent, home, project, home / "restored-native")
        finally:
            agent.stop()
    assert not home.exists()
    print(
        "GROUP_TREE_CLEANUP: PASS native/agent/backup handles exited and exact owned scratch reclaimed",
        flush=True,
    )
    if args.group_scale:
        if args.group_trace:
            assert timings["mainThread"]["maximum"] <= 200, timings["mainThread"]
        assert timings["filter"]["p95"] <= 300 and timings["sort"]["p95"] <= 300, (
            timings
        )
        assert (
            max(
                timings[label]["maximum"]
                for label in ("collapse", "movePreview", "moveFeedback")
            )
            <= 150
        ), timings


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument("--session-root", type=Path)
    parser.add_argument("--native-only", action="store_true")
    parser.add_argument(
        "--build-ui",
        action="store_true",
        help="Serve an isolated UI on Windows or embed it in the GTK Cargo debug desktop",
    )
    parser.add_argument(
        "--isolated",
        action="store_true",
        help="Keep GTK captures in the disposable fixture instead of dist-win",
    )
    parser.add_argument(
        "--group-scale",
        action="store_true",
        help="Run native GTK interactions with 100 groups and 10k profiles",
    )
    parser.add_argument(
        "--group-trace",
        action="store_true",
        help="Record the native WebKit main-thread timeline during --group-scale",
    )
    parser.add_argument(
        "--group-zoom",
        action="store_true",
        help="Check zoom, focus and contrast on the instrumented GTK group tree",
    )
    parser.add_argument(
        "--preview-zoom",
        action="store_true",
        help="Check the GTK thousand-row move preview alone or after --group-scale",
    )
    args = parser.parse_args()
    if args.group_zoom:
        if args.group_scale or args.preview_zoom:
            parser.error(
                "--group-zoom uses the tree fixture. Use --preview-zoom for the scale fixture"
            )
        args.isolated = True
    if args.group_trace and not args.group_scale:
        parser.error("--group-trace requires --group-scale")
    if args.group_scale or args.preview_zoom:
        if args.native_only:
            parser.error("The scale fixture runs separately from --native-only")
        args.isolated = True
    if args.isolated and (not linux or not args.desktop):
        parser.error("--isolated requires a Linux desktop")
    if args.build_ui and (not args.desktop or args.session_root):
        parser.error("--build-ui requires --desktop outside the private session")
    if not linux:
        os.environ.pop("FURY_SOCKET", None)
    if linux and not args.session_root:
        if args.build_ui:
            build_embedded_ui(
                args.desktop, args.group_zoom or args.group_scale or args.preview_zoom
            )
            args.isolated = True
        with (
            linux["native_display"](True),
            helpers["fixture_home"]("fury-tree-session-") as name,
        ):
            root = Path(name)
            env = dict(os.environ)
            for key in (
                "DBUS_SESSION_BUS_ADDRESS",
                "FURY_HOME",
                "FURY_SOCKET",
                "GNOME_KEYRING_CONTROL",
                "SSH_AUTH_SOCK",
            ):
                env.pop(key, None)
            for key, folder in dict(
                HOME="user",
                XDG_DATA_HOME="data",
                XDG_CONFIG_HOME="config",
                XDG_CACHE_HOME="cache",
                XDG_RUNTIME_DIR="runtime",
                TMPDIR="tmp",
            ).items():
                path = root / folder
                path.mkdir(mode=0o700)
                env[key] = str(path)
            command = [
                "dbus-run-session",
                "--",
                sys.executable,
                str(Path(__file__).resolve()),
                "--agent",
                str(args.agent.resolve()),
                "--core",
                str(args.core.resolve()),
                "--session-root",
                str(root),
            ]
            if args.desktop:
                command.extend(["--desktop", str(args.desktop.resolve())])
            if args.native_only:
                command.append("--native-only")
            if args.isolated:
                command.append("--isolated")
            if args.group_scale:
                command.append("--group-scale")
            if args.group_zoom:
                command.append("--group-zoom")
            if args.preview_zoom:
                command.append("--preview-zoom")
            if args.group_trace:
                command.append("--group-trace")
            process = subprocess.Popen(command, env=env, start_new_session=True)
            try:
                assert process.wait(timeout=360) == 0, (
                    "Actual group tree Linux acceptance"
                )
            finally:
                if process.poll() is None:
                    import signal

                    os.killpg(process.pid, signal.SIGTERM)
                    process.wait(timeout=8)
                linux["stop_fixture_processes"](root)
    elif linux:
        with backup["secret_service"](args.session_root):
            run(args)
    else:
        run(args)
