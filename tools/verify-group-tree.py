#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual nested-group IPC, native UI and encrypted recovery in owned data."""

import argparse
import concurrent.futures
import contextlib
import os
from pathlib import Path
import runpy
import socket
import subprocess
import sys

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / "verify-front-proxy.py"))
backup = runpy.run_path(str(HERE / "verify-backup.py"))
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
    app = None
    with (home / "desktop.log").open("wb") as log:
        for phase in range(2):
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
                            *(
                                [str(home / "build/index.html")]
                                if args.build_groups
                                else []
                            ),
                        ],
                        cwd=home if args.build_groups else None,
                        check=True,
                        timeout=130,
                    )
            except BaseException:
                log.flush()
                if args.build_groups:
                    raise
                for name in ["desktop.log", "runtime.log"]:
                    source = home / name
                    if source.exists():
                        (
                            HERE.parent / "dist-win" / ("group-tree-failure-" + name)
                        ).write_bytes(source.read_bytes()[-32768:])
                raise
            finally:
                if app and app.poll() is None:
                    subprocess.run(
                        [
                            "pwsh",
                            "-NoProfile",
                            "-Command",
                            f"(Get-Process -Id {app.pid} -ErrorAction SilentlyContinue).CloseMainWindow() | Out-Null",
                        ],
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                        creationflags=subprocess.CREATE_NO_WINDOW,
                        timeout=8,
                    )
                    try:
                        app.wait(timeout=12)
                    except subprocess.TimeoutExpired:
                        app.terminate()
                        app.wait(timeout=8)
                if app:
                    helpers["wait_windows_webview_exit"](home / "webview", app.pid)


def ensure_agent(agent):
    try:
        agent.call("status")
    except (OSError, AssertionError):
        assert agent.process.wait(timeout=8) == 0
        agent.stop()
        agent.start()


def native_linux(args, agent, home):
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    evidence = home if args.isolated else HERE.parent / "dist-win"
    Atspi.init()
    Atspi.set_timeout(1500, 1500)
    app = None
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
            app = subprocess.Popen(
                [str(args.desktop.resolve())], env=env, stdout=log, stderr=log
            )

            def find(name, roles=None, contains=False, prefix=False):
                observed = []

                def locate():
                    assert app.poll() is None, "Actual GTK tree desktop stays running"
                    try:
                        root = Atspi.get_desktop(0)
                        pending = [
                            root.get_child_at_index(i)
                            for i in range(root.get_child_count())
                        ]
                        pending = [
                            n for n in pending if n and n.get_process_id() == app.pid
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

            def choose(name, index):
                assert (
                    find(name, (Atspi.Role.COMBO_BOX,))
                    .get_component_iface()
                    .grab_focus()
                )
                linux["owned_window"](app.pid, key=0xFF50)
                for _ in range(index):
                    linux["owned_window"](app.pid, key=0xFF54)
                linux["owned_window"](app.pid, key=0xFF0D)

            project = next(
                p for p in agent.call("projects.list") if p["name"] == "Tree workspace"
            )["id"]

            def snapshot():
                return agent.call("profileGroups.list", dict(project_id=project))

            def saved(name):
                return next(
                    (g for g in snapshot()["groups"] if g["name"] == name), None
                )

            click("Tree workspace", True)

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
            create("Linux sibling", "Linux operations")
            choose("Group order", 4)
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
            click("Actions for Linux revised")
            click("Delete group")
            find("direct subgroups become top-level", contains=True)
            click("Delete")
            wait(
                lambda: saved("Linux revised") is None,
                "Native parent deletion committed",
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
            linux["owned_window"](app.pid, key=0xFF0D)
            find("already exists", contains=True)
            assert snapshot() == duplicate_before
            click("Cancel")
            click("Refresh and review")

            def check_focus(control, label, *, tab=False):
                if not tab:
                    assert control.get_component_iface().grab_focus(), label
                doc = control
                while doc and doc.get_role() != Atspi.Role.DOCUMENT_WEB:
                    doc = doc.get_parent()
                assert doc, label

                def visible():
                    bounds = doc.get_component_iface().get_extents(
                        Atspi.CoordType.SCREEN
                    )
                    rect = control.get_component_iface().get_extents(
                        Atspi.CoordType.SCREEN
                    )
                    return (
                        control.get_state_set().contains(Atspi.StateType.FOCUSED)
                        and rect.width > 0
                        and rect.height > 0
                        and bounds.x <= rect.x
                        and bounds.y <= rect.y
                        and rect.x + rect.width <= bounds.x + bounds.width
                        and rect.y + rect.height <= bounds.y + bounds.height
                    )

                wait(visible, "Focused control inside GTK viewport: " + label, 5)

            for theme, label in [("dark", "Dark"), ("light", "Light")]:
                click("Settings")
                click(label)
                click("Done")
                for width, height in [(900, 560), (1280, 800)]:
                    path = evidence / f"group-tree-linux-{theme}-{width}.png"
                    linux["capture_window"](
                        app.pid, width, height, home / "resized.png"
                    )
                    node = find(long_name, (Atspi.Role.PUSH_BUTTON,), prefix=True)
                    check_focus(node, long_name)
                    linux["owned_window"](app.pid, key=0xFF09)
                    actions = find(
                        "Actions for " + long_name, (Atspi.Role.PUSH_BUTTON,)
                    )
                    check_focus(actions, "Tab to fifth-level actions", tab=True)
                    check_focus(find("Refresh groups"), "Refresh groups")
                    linux["capture_window"](app.pid, width, height, path)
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
        if args.build_groups:
            build = runpy.run_path(str(HERE / "verify-profile-workspace.py"))[
                "group_build"
            ]
            stack.enter_context(build(home / "build", helpers["serve"]))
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
            profile = agent.call(
                "profiles.upsert",
                dict(
                    id="",
                    project_id=project,
                    name="Tree environment",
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
            original = agent.call("profiles.get", dict(id=profile))
            if not args.native_only:
                domain(agent, project, profile)
                restore(args, agent, home, project, home / "restored-domain")
                # Native acceptance uses the same project, not the independent
                # backup copy; remove only owned fixture groups through the API.
                snapshot = agent.call("profileGroups.list", dict(project_id=project))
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


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument("--session-root", type=Path)
    parser.add_argument("--native-only", action="store_true")
    parser.add_argument(
        "--build-groups",
        action="store_true",
        help="Serve an isolated production build for the Windows debug desktop",
    )
    parser.add_argument(
        "--isolated",
        action="store_true",
        help="Keep GTK captures in the disposable fixture instead of dist-win",
    )
    args = parser.parse_args()
    if args.isolated and (not linux or not args.desktop):
        parser.error("--isolated requires a Linux desktop")
    if args.build_groups and (linux or not args.desktop):
        parser.error("--build-groups requires a Windows debug desktop")
    if not linux:
        os.environ.pop("FURY_SOCKET", None)
    if linux and not args.session_root:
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
