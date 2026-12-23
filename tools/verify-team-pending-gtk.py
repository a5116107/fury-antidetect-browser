# SPDX-License-Identifier: AGPL-3.0-or-later
"""Normal GTK controls against the team verifier's disposable Server and Agents."""

import contextlib
from http.cookies import SimpleCookie
import json
import os
from pathlib import Path
import re
import runpy
import time
from types import SimpleNamespace
from uuid import UUID, uuid4

HERE = Path(__file__).resolve().parent
RIGHTS = ["view", "launch", "export_cookies", "manage_site_data"]
PROJECT = "Independent GTK team project"
PROFILE = "Team next-start GTK fixture"
OWNER = "gtk-cookie-owner@example.test"
MEMBER = "gtk-cookie-member@example.test"


def verify_credentials(home, api, owner, member, profile, member_agent, owner_ui, member_ui, grant, witness):
    """Use native-owned organisation keys and the original Logins controls."""
    from gi.repository import Atspi, Gdk

    verifier = runpy.run_path(str(HERE / "verify-mcp.py"))
    wait = verifier["wait"]
    url = "http://mcp.forms.invalid"
    engine = "firefox" if witness["gecko"] else "chromium"
    password = verifier["CREDENTIAL_PASSWORD"]
    events = witness["events"]
    owner_ui.click("Profiles")
    owner_ui.find(PROFILE, (Atspi.Role.CHECK_BOX,))
    owner_ui.click("Edit")
    owner_ui.click("Logins", (Atspi.Role.PAGE_TAB,))
    owner_ui.click("Add a login")
    for label, value in (("Name", "Synthetic GTK team account"), ("Site", url),
                         ("Username", "synthetic-gtk-team-user"), ("Password", password)):
        owner_ui.fill(label, value)
    form = owner_ui.find("Password", (Atspi.Role.ENTRY, Atspi.Role.TEXT), prefix=True).get_parent()
    while form is not None:
        pending = [form]
        has_save = False
        while pending:
            node = pending.pop()
            if node.get_role() == Atspi.Role.PUSH_BUTTON and node.get_name() == "Save":
                has_save = True
                break
            pending.extend(node.get_child_at_index(i) for i in range(node.get_child_count()) if node.get_child_at_index(i))
        if has_save:
            break
        form = form.get_parent()
    assert form is not None, "The password form owns its own Save, not the environment footer"
    owner_ui.click("Save", within=lambda node: node == form, key=Gdk.KEY_Return)
    owner_ui.find("Fill password", (Atspi.Role.PUSH_BUTTON,), enabled=True)
    sealed = api("GET", f"/v1/profiles/{profile}/credentials", owner)
    assert len(sealed) == 1 and sealed[0]["payload_enc"] and sealed[0]["wrapped_dek"]
    assert password not in json.dumps(sealed), "The server receives sealed native form data"
    member_ui.checked(PROFILE)
    member_ui.click("Websites & data")
    member_ui.click("Open", within=member_ui.dialog, key=Gdk.KEY_Return)
    wait(lambda: profile in member_agent.call("status")["running"], "Native team automation launch", 40)
    member_ui.click("Close")
    grant(["view", "launch"])
    metadata = api("GET", f"/v1/profiles/{profile}/credentials", member["token"])
    assert len(metadata) == 1 and metadata[0]["autofill_only"]
    assert not {"payload_enc", "wrapped_dek", "password", "username", "totp"}.intersection(metadata[0])
    member_ui.find("Logins", (Atspi.Role.PUSH_BUTTON,), enabled=True)

    def page():
        return member_agent.call("page.read", dict(id=profile))

    def click(label):
        snapshot = page()
        element = next(e["n"] for e in snapshot["elements"] if e["label"] == label)
        member_agent.call("page.click", dict(id=profile, element=element))

    def reset():
        member_agent.call("page.navigate", dict(id=profile, url=url+"/credential-product"))
        wait(lambda: any(e["label"] == "Focus password" for e in page()["elements"]), "GTK password witness loaded", 15)
        click("Focus password")

    def inspect():
        before = len(events)
        click("Inspect credential state")
        result = wait(lambda: next((e for e in events[before:] if e["kind"] == "inspect"), None), "Independent native team password witness", 12)
        assert result["submits"] == result["messages"] == result["setterCalls"] == 0
        assert result["isolated"] and result["otherEmpty"]
        return result

    def review():
        member_ui.find("Team permissions hide this password.", prefix=True)
        member_ui.find("Save", (Atspi.Role.PUSH_BUTTON,), enabled=False, within=member_ui.dialog)
        for label in ("General", "Proxy", "Device", "Machine settings", "Extensions", "Advanced"):
            member_ui.find(label, (Atspi.Role.PAGE_TAB,), enabled=False)
        for label in ("Add a login", "Show", "Edit", "Delete"):
            assert not member_ui.match(label, (Atspi.Role.PUSH_BUTTON,), within=member_ui.dialog), "Metadata-only credentials have no secret/management action"
        assert not any(password in text or "synthetic-gtk-team-user" in text for text in member_ui.visible_text(""))

    reset()
    tabs = member_agent.call("credentials.fill", dict(id=profile, command=dict(action="tabs")))
    target = next(i for i, t in enumerate(tabs["tabs"]) if t["url"] == url+"/credential-product")
    verifier["native_credential_linux"](member_ui.desktop, dict(
        engine=engine, profile_name=PROFILE, entry_label="Logins", team=True, review=review,
        reset=reset, inspect=inspect, tab_count=len(tabs["tabs"]), tab_index=target,
        edit=lambda: grant(["view"]), restore=lambda: grant(["view", "launch"]),
    ), member_ui.find, member_ui.click)
    grant([*RIGHTS, "reveal_secrets", "edit_profile"])
    member_ui.click("Stop")
    wait(lambda: not member_agent.call("status")["running"], "Native team password browser stopped", 40)
    member_ui.find("Start and switch", (Atspi.Role.PUSH_BUTTON,), enabled=True)
    assert not member_agent.call("credentials.list", dict(profile_id=profile)), "Native team fill never copies credentials into the local inventory"
    for log in home.glob("*/runtime.log"):
        assert password not in log.read_text(encoding="utf-8", errors="replace")
    print("CREDENTIAL_TEAM_GTK_"+engine.upper()+": PASS (native owner save/key handoff/member metadata-only entry; unchecked confirmation/HTTP warning/cancel/keyboard one-shot; revoke/regrant/fresh consent; independent exact-one write/zero submit; no local credential copy)", flush=True)


def verify_extensions(args, home, base, api, owner, member, profile, project,
                      owner_agent, member_agent, owner_ui, member_ui, grant, full, restored):
    """Use real team keys from the normal GTK enrollment above, never inline keys."""
    import gi
    gi.require_version('Atspi', '2.0')
    gi.require_version('Gdk', '3.0')
    from gi.repository import Atspi, Gdk
    import hashlib
    import zipfile

    verifier = runpy.run_path(str(HERE / 'verify-extension-install.py'))
    wait = verifier['WAIT']
    linux = runpy.run_path(str(HERE / 'verify-linux.py'))
    payload = args.gecko_extension_xpi.read_bytes()
    assert hashlib.sha256(payload).hexdigest() == args.gecko_xpi_sha256
    with zipfile.ZipFile(args.gecko_extension_xpi) as package:
        manifest = json.loads(package.read('manifest.json'))
    addon = manifest['browser_specific_settings']['gecko']['id']
    owner_controls = verifier['gtk_package_controls'](owner_ui.desktop, owner_ui.nodes, addon)
    member_controls = verifier['gtk_package_controls'](member_ui.desktop, member_ui.nodes, addon)
    local_path = lambda agent: agent.home / 'profiles' / profile / 'extensions' / f'{addon}.xpi'
    actor = lambda token: dict(url=base, token=token)

    def version():
        return next(p['current_version'] for p in api('GET', f'/v1/projects/{project}/profiles', owner) if p['id'] == profile)

    def stop(ui):
        ui.click('Stop')
        wait(lambda: not api('GET', f'/v1/profiles/{profile}/pending-cookies', owner)['open'], 'GTK normal team close releases the real lease', 40)
        ui.find('Start and switch', (Atspi.Role.PUSH_BUTTON,), enabled=True)

    def launch(agent, token):
        # The native window owns the organisation key. Reuse its existing
        # launch contract through a normal UI action, without key extraction.
        ui = owner_ui if agent is owner_agent else member_ui
        previous_requests = len(restored)
        ui.click('Start and switch', key=Gdk.KEY_Return)
        wait(lambda: profile in agent.call('status')['running'], 'GTK normal team launch', 40)
        ui.find('Stop', (Atspi.Role.PUSH_BUTTON,), enabled=True)
        wait(lambda: len(restored) > previous_requests, 'Actual GTK team business-page request', 20)
        assert all(restored[previous_requests:]), 'The loaded native document sends the original Cookie before Stop'
        agent.call('profile.cookies.export', dict(id=profile, server=actor(token)), error=True, code='ck.debugRequired')

    # Both ordinary non-debug windows prove the original Cookie is sent to the
    # fixture site. Native Stop and encrypted snapshots retain it during XPI work.
    def retained(agent):
        import sqlite3
        db = agent.home / 'profiles' / profile / 'cookies.sqlite'
        with contextlib.closing(sqlite3.connect(f'file:{db.as_posix()}?mode=ro', uri=True)) as connection:
            rows = connection.execute("SELECT value FROM moz_cookies WHERE name='gtk_extension_keep'").fetchall()
            assert rows == [('FIXTURE_GTK_EXTENSION_KEEP',)], 'Normal Quit Cookie retention: ' + str(connection.execute('SELECT host,name,expiry,originAttributes FROM moz_cookies').fetchall())

    owner_ui.click('Profiles'); owner_ui.find(PROFILE, (Atspi.Role.CHECK_BOX,))
    launch(owner_agent, owner); stop(owner_ui)
    retained(owner_agent)
    launch(member_agent, member['token']); stop(member_ui); retained(member_agent)

    for width, height, theme in ((1280, 800, 'Light'), (900, 560, 'Dark')):
        owner_ui.settings(lambda: owner_ui.click(theme))
        owner_ui.resize(width, height, theme)
        baseline = version()
        if width == 1280:
            owner_ui.click('Extensions & disk')
        else:
            owner_ui.click('Edit'); owner_ui.click('Extensions', (Atspi.Role.PAGE_TAB,))
        review = owner_controls.review_file(args.gecko_extension_xpi.resolve())
        owner_controls.click('Cancel', review, key=Gdk.KEY_Escape)
        assert version() == baseline and not local_path(owner_agent).exists(), 'Cancelled GTK team review has zero writes'
        review = owner_controls.review_file(args.gecko_extension_xpi.resolve())
        owner_controls.click('Add', review, key=Gdk.KEY_Return)
        wait(lambda: version() == baseline + 1, 'GTK signed extension publishes one encrypted version', 50)
        owner_controls.find('Remove', (Atspi.Role.PUSH_BUTTON,))
        assert hashlib.sha256(local_path(owner_agent).read_bytes()).hexdigest() == args.gecko_xpi_sha256
        retained(owner_agent)
        owner_controls.click('Close' if width == 1280 else 'Cancel')
        member_ui.click('Extensions & disk')
        member_controls.find(manifest['name'])
        assert hashlib.sha256(local_path(member_agent).read_bytes()).hexdigest() == args.gecko_xpi_sha256
        retained(member_agent)
        member_agent.call('extensions.list', dict(profile_id=profile), error=True, code='ck.accessChanged')
        # Revoke after native review. The stale enabled button must still go
        # through the shell's real key/context and fail at current authority.
        grant([right for right in full if right != 'edit_profile'])
        before = version()
        member_controls.click('Remove')
        wait(lambda: member_controls.visible('Team access or the environment lease changed.'), 'GTK current edit revocation explanation', 25)
        assert version() == before and hashlib.sha256(local_path(member_agent).read_bytes()).hexdigest() == args.gecko_xpi_sha256
        grant(full)
        member_controls.click('Close')
        member_ui.click('Extensions & disk')
        member_controls.find(manifest['name'])
        member_controls.click('Remove')
        wait(lambda: not local_path(member_agent).exists(), 'Independent GTK member native uninstall', 50)
        member_controls.find('Add a signed .xpi…', (Atspi.Role.PUSH_BUTTON,))
        linux['capture_window'](member_ui.pid, width, height, HERE.parent / f'dist-win/gecko-team-extensions-linux-{width}.png')
        member_controls.click('Close')
        owner_ui.click('Extensions & disk')
        wait(lambda: owner_controls.visible('None installed.'), 'Owner native encrypted pull has no removed addon', 30)
        assert not local_path(owner_agent).exists(), 'Owner encrypted pull does not resurrect the removed XPI'
        owner_controls.click('Close')
        launch(owner_agent, owner); stop(owner_ui); retained(owner_agent)
        print(f'GECKO_TEAM_EXTENSIONS_GTK_{width}: PASS (two actual GTK clients and native org keys; signed file review/Escape/keyboard install; encrypted member pull/native uninstall; current revoke/regrant/local-cache fence; normal relaunch without resurrection; Cookie retained)', flush=True)

    assert not owner_agent.call('status')['running'] and not member_agent.call('status')['running']
    assert not owner_agent.call('profiles.list') and not member_agent.call('profiles.list')


def run(args, home, base, api, sql, helpers):
    import gi

    gi.require_version("Atspi", "2.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import Atspi, Gdk, GLib

    assert os.name != "nt" and home.is_relative_to(args.session_root)
    assert os.environ.get("DISPLAY", "").startswith("127.0.0.1:") and os.environ.get("XAUTHORITY")
    assert base.startswith("http://127.0.0.1:")
    linux = runpy.run_path(str(HERE / "verify-linux.py"))
    client = runpy.run_path(str(HERE / "verify-focus.py"))
    wait = client["wait"]
    extensions = getattr(args, 'gecko_team_extensions', False)
    gecko = bool(args.gecko_root)
    credentials = getattr(args, "team_credentials", False)

    def controls(desktop, nodes):
        button_roles = (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON)
        entry_roles = (Atspi.Role.ENTRY, Atspi.Role.TEXT, Atspi.Role.PASSWORD_TEXT)

        def match(label, roles, *, prefix=False, contains=False, enabled=None, within=None, actionable=False):
            try:
                for node in nodes():
                    if roles and node.get_role() not in roles:
                        continue
                    name = node.get_name().strip()
                    if not name and not roles and (interface := node.get_text_iface()):
                        name = Atspi.Text.get_text(interface, 0, -1).strip()
                    if not (name == label or (prefix and name.startswith(label)) or (contains and label in name)):
                        continue
                    if actionable:
                        action = node.get_action_iface()
                        if action is None or action.get_n_actions() < 1:
                            continue
                    if enabled is not None:
                        state = node.get_state_set()
                        if state.contains(Atspi.StateType.ENABLED) != enabled:
                            continue
                    if within is not None:
                        parent = node.get_parent()
                        while parent is not None and not within(parent):
                            parent = parent.get_parent()
                        if parent is None:
                            continue
                    return node
            except GLib.GError as error:
                if error.domain != "atspi_error":
                    raise
            return None

        def find(label, roles=(), *, timeout=18, **options):
            def locate():
                assert desktop.poll() is None, "The owned GTK client exited"
                return match(label, roles, **options)
            try:
                return wait(locate, f"Native team control: {label}", timeout)
            except AssertionError:
                if desktop.poll() is None:
                    prefix = 'ag15-team-fill' if credentials else 'gecko-team-extensions' if extensions else 'gecko-team-pending' if gecko else 'cookie-pending'
                    linux['capture_window'](desktop.pid, 1280, 800, HERE.parent / f'dist-win/{prefix}-linux-native-failed.png')
                    summary = [(str(node.get_role()), node.get_name()) for node in nodes()]
                    (HERE.parent / f'dist-win/{prefix}-linux-native-failed-controls.json').write_text(json.dumps(summary), encoding='utf-8')
                raise

        def click(label, roles=button_roles, *, key=None, **options):
            node = find(label, roles, enabled=True, actionable=key is None, **options)
            component = node.get_component_iface()
            if not node.get_state_set().contains(Atspi.StateType.SHOWING):
                component.scroll_to(Atspi.ScrollType.ANYWHERE)
            if key is None:
                assert node.get_action_iface().do_action(0), label
            else:
                assert component.grab_focus(), label
                wait(lambda: node.get_state_set().contains(Atspi.StateType.FOCUSED),
                     f"Keyboard focus: {label}", 4)
                linux["owned_window"](desktop.pid, key=key)
            return node

        def fill(label, value):
            field = find(label, entry_roles, prefix=True, enabled=True)
            linux["type_input"](desktop.pid, field, value)
            if field.get_role() != Atspi.Role.PASSWORD_TEXT:
                wait(lambda: Atspi.Text.get_text(field.get_text_iface(), 0, -1) == str(value),
                     f'Native input committed: {label}', 4)

        def settings(action):
            click("Settings")
            action()
            click("Done")

        def team_option(label):
            click("Settings")
            click("Team server", (Atspi.Role.PAGE_TAB, *button_roles))
            click(label)

        def checked(label):
            field = find(label, (Atspi.Role.CHECK_BOX,))
            if not field.get_state_set().contains(Atspi.StateType.CHECKED):
                click(label, (Atspi.Role.CHECK_BOX,), key=Gdk.KEY_space)
                wait(lambda: field.get_state_set().contains(Atspi.StateType.CHECKED),
                     f"Native checkbox: {label}", 4)

        def visible_text(prefix):
            out = []
            try:
                for node in nodes():
                    name = node.get_name()
                    if name.startswith(prefix):
                        out.append(name)
                    if interface := node.get_text_iface():
                        body = Atspi.Text.get_text(interface, 0, -1)
                        if body != name and body.startswith(prefix):
                            out.append(body)
            except GLib.GError as error:
                if error.domain != "atspi_error":
                    raise
                assert desktop.poll() is None, "The owned GTK client exited during text lookup"
                return []
            return out

        def resize(width, height, theme):
            image = linux["capture_window"](desktop.pid, width, height, home / "gtk-team-window.png")
            pixels, stride, channels = image.get_pixels(), image.get_rowstride(), image.get_n_channels()
            sampled = light = dark = 0
            for y in range(24, height - 24, 24):
                for x in range(24, width - 24, 24):
                    i = y*stride+x*channels
                    rgb = pixels[i:i+3]
                    light += min(rgb) > 200
                    dark += max(rgb) < 70
                    sampled += 1
            assert (light if theme == "Light" else dark) / sampled > 0.6, "The requested palette must be painted in the native window"

        def dialog(node):
            return node.get_role() == Atspi.Role.DIALOG

        def open_import():
            checked(PROFILE)
            click("Websites & data")
            click("Import / export", (Atspi.Role.PAGE_TAB,))

        return SimpleNamespace(
            click=click, match=match, find=find, fill=fill, settings=settings, team_option=team_option,
            checked=checked, visible_text=visible_text, resize=resize, open_import=open_import,
            dialog=dialog, pid=desktop.pid,
            desktop=desktop, nodes=nodes,
        )

    def stop_agent(agent):
        try:
            if agent.process and agent.process.poll() is None:
                for active in agent.call("status")["running"]:
                    agent.call("profile.stop", dict(id=active))
        finally:
            agent.stop()

    with contextlib.ExitStack() as stack:
        origin = helpers["origin"]("203.0.113.42")
        restored = []

        class CookieOrigin(origin.RequestHandlerClass):
            def do_GET(self):
                if extensions and self.path == '/browse':
                    # Observe a credentialed request made after the document
                    # loaded, not the navigation before Set-Cookie was received.
                    body = b'<!doctype html><title>GTK team extensions</title><script>addEventListener("load",()=>fetch("/gtk-extension-ready",{cache:"no-store"}))</script>'
                    self.send_response(200)
                    self.send_header('Content-Type', 'text/html')
                    self.send_header('Content-Length', str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                    return
                if self.path == ("/gtk-extension-ready" if extensions else "/browse"):
                    jar = SimpleCookie(self.headers.get("Cookie", ""))
                    # Keep only the outcome, not even fixture cookie headers.
                    restored.append(
                        'gtk_extension_keep' in jar and jar['gtk_extension_keep'].value == 'FIXTURE_GTK_EXTENSION_KEEP'
                        if extensions else jar.get('gtk_gecko_peer') is not None and jar['gtk_gecko_peer'].value == 'FIXTURE_GECKO_MEMBER_LOGIN'
                        if gecko else set(jar) == {"gtk_dark"} and jar["gtk_dark"].value == "FIXTURE_AFTER_APPLY")
                super().do_GET()

            def end_headers(self):
                if self.path == "/browse":
                    self.send_header("Cache-Control", "no-store")
                    if extensions and not getattr(self.server, 'extension_cookie_seeded', False):
                        self.send_header('Set-Cookie', 'gtk_extension_keep=FIXTURE_GTK_EXTENSION_KEEP; Path=/; Max-Age=3600; SameSite=Lax')
                        self.server.extension_cookie_seeded = True
                super().end_headers()

        origin.RequestHandlerClass = CookieOrigin
        stack.enter_context(helpers["serve"](origin))
        routes = {"check.invalid:80": origin.server_address}
        credential_witness = None
        if credentials:
            from urllib.parse import urlsplit
            credential_witness = runpy.run_path(str(HERE / "verify-mcp.py"))
            endpoint = urlsplit(stack.enter_context(credential_witness["origin"]()))
            routes["mcp.forms.invalid:80"] = (endpoint.hostname, endpoint.port)
        exit_proxy = stack.enter_context(helpers["serve"](helpers["proxy"](
            "gtk-exit", "gtk-exit-fixture", routes,
        )))
        exit_host, exit_port = exit_proxy.server_address
        front = stack.enter_context(helpers["serve"](helpers["proxy"](
            "gtk-front", "gtk-front-fixture", {f"{exit_host}:{exit_port}": exit_proxy.server_address},
        )))

        def start(name):
            local = home / name
            local.mkdir()
            if gecko:
                stack.enter_context(helpers['fixture_core'](local, args.gecko_root))
            agent = helpers["Agent"](args.agent.resolve(), args.core.resolve(), local)
            stack.callback(stop_agent, agent)
            agent.start()
            agent.call("network.front_proxy.set", dict(
                enabled=True, kind="http", host="127.0.0.1", port=front.server_address[1],
                username="gtk-front", password="gtk-front-fixture",
            ))
            launch = SimpleNamespace(agent=args.agent, desktop=args.desktop,
                native_log_name=f"ag15-team-fill-gtk-{name}-desktop.log" if credentials else None)
            nodes, _, desktop = client["native_linux_client"](launch, agent, local, stack)
            ui = controls(desktop, nodes)

            def close():
                if desktop.poll() is None:
                    linux["owned_window"](desktop.pid, close=True)
                    assert desktop.wait(timeout=12) == 0
                assert (local / "desktop" / "settings.json").is_file()
                assert (local / "desktop" / ".window-state.json").is_file()

            ui.close = close
            return agent, ui

        owner_agent, owner_ui = start("owner")
        member_agent, member_ui = start("member")
        owner_pw, member_pw = "fixture-owner-cookie-gtk", "fixture-member-cookie-gtk"

        def enter_password(ui, password):
            ui.fill("Choose a password (12 characters or more)", password)
            ui.fill("Type it again", password)
            ui.click("Create the account")

        def login(email, password):
            return api("POST", "/v1/auth/login", body=dict(email=email, password=password))

        owner_ui.team_option("Create an account")
        owner_ui.fill("fury.example.com", base)
        owner_ui.click("Continue")
        owner_ui.fill("you@example.com", OWNER)
        owner_ui.fill("Name your team", "GTK team Cookie acceptance")
        enter_password(owner_ui, owner_pw)
        owner_ui.find("New profile", (Atspi.Role.PUSH_BUTTON,), enabled=True)
        owner = login(OWNER, owner_pw)["token"]
        project = api("POST", "/v1/projects", owner, dict(name=PROJECT))["id"]
        invitation = api("POST", "/v1/org/invitations", owner, dict(email=MEMBER, role="member"))
        owner_ui.click("Proxies")
        owner_ui.click("New proxy")
        owner_ui.click("http")
        owner_ui.fill("Address", exit_host)
        owner_ui.fill("Port", exit_port)
        owner_ui.fill("Credentials", "gtk-exit")
        owner_ui.fill("Proxy password", "gtk-exit-fixture")
        owner_ui.fill("Label", "GTK encrypted exit")
        owner_ui.click("Add", within=owner_ui.dialog)

        def saved_proxy():
            rows = api("GET", "/v1/proxies", owner)
            return next((p for p in rows if p["name"] == "GTK encrypted exit"), None)

        proxy = wait(saved_proxy, "The fixture server observes the native encrypted proxy", 12)
        sealed = api("GET", f"/v1/proxies/{proxy['id']}/credentials", owner)
        assert sealed["kind"] == "http" and (sealed["host"], sealed["port"]) == (exit_host, exit_port)
        assert sealed["credentials_enc"] and sealed["wrapped_dek"] and "gtk-exit-fixture" not in json.dumps(sealed)
        print("COOKIE_PENDING_GTK_SETUP: PASS (real owner and native sealed fixture proxy)", flush=True)
        profile = api("POST", f"/v1/projects/{project}/profiles", owner, dict(
            name=PROFILE, persona_id="win11-rtx4060-1920x1080", fp_seed="0123456789abcdef",
            timezone="Etc/UTC", languages=["en"], proxy_id=proxy["id"], start_urls=["http://check.invalid/browse"],
            **({'overrides': {'core_version': 'camoufox-159.0-beta.43'}} if gecko else {}),
        ))["id"]
        assert str(UUID(profile)) == profile
        path = f"/v1/profiles/{profile}/pending-cookies"

        member_ui.team_option("I have an invitation")
        member_ui.fill("fury.example.com", base)
        member_ui.fill("xxxx-xxxx-xxxx-xxxx-xxxx-xxxx-xxxx-xxxx", invitation["code"])
        member_ui.click("Continue")
        enter_password(member_ui, member_pw)
        member_ui.find("Your verification code:", prefix=True)
        member = login(MEMBER, member_pw)

        def code(ui):
            codes = {text for text in ui.visible_text("") if re.fullmatch(r"[0-9]{4}-[0-9]{4}", text)}
            return next(iter(codes)) if len(codes) == 1 else None

        member_code = wait(lambda: code(member_ui), "Member displays the native verification code", 8)
        owner_ui.click("Users")
        owner_ui.click("Let them in")
        assert wait(lambda: code(owner_ui), "Owner displays the same verification code", 8) == member_code
        owner_ui.checked("They told me this code")
        owner_ui.click("Give them the key", within=owner_ui.dialog, key=Gdk.KEY_Return)

        def grant(permissions):
            api("POST", f"/v1/projects/{project}/grants", owner,
                dict(user_id=member["user_id"], permissions=permissions, expires_at=None))

        def has_key():
            rows = api("GET", "/v1/org/members", owner)["members"]
            return any(row["user_id"] == member["user_id"] and row["has_key"] for row in rows)

        wait(has_key, "The server observes the native team-key handoff", 15)
        full = [*RIGHTS, 'reveal_secrets', 'edit_profile'] if gecko or credentials else RIGHTS
        grant(full)
        available = api("GET", f"/v1/projects/{project}/profiles", member["token"])
        assert [row["id"] for row in available] == [profile]
        if member_ui.match("Check again", (Atspi.Role.PUSH_BUTTON,), enabled=True):
            member_ui.click("Check again")
        member_ui.fill("Password", member_pw)
        member_ui.click("Unlock", key=Gdk.KEY_Return)
        member_ui.find('New profile', (Atspi.Role.PUSH_BUTTON,), enabled=True, timeout=60)
        member_ui.click("Profiles")
        member_ui.find(PROFILE, (Atspi.Role.CHECK_BOX,))
        print("COOKIE_PENDING_GTK_ADMISSION: PASS (independent GTK clients, matching code, key handoff and current grant)", flush=True)

        if credentials:
            verify_credentials(home, api, owner, member, profile, member_agent, owner_ui, member_ui, grant,
                               dict(gecko=gecko, events=credential_witness["CREDENTIAL_EVENTS"]))
            owner_ui.close(); member_ui.close()
            return

        if extensions:
            verify_extensions(args, home, base, api, owner, member, profile, project,
                              owner_agent, member_agent, owner_ui, member_ui, grant, full, restored)
            owner_ui.close(); member_ui.close()
            return

        def current(token=owner):
            return api("GET", path, token)

        def pending(token=owner):
            return current(token)["pending"]

        def open_import(ui):
            ui.open_import()
            ui.find("Next-start Cookie import")

        def apply_theme(ui, width, height, theme):
            ui.settings(lambda: ui.click(theme))
            ui.resize(width, height, theme)

        def no_browser():
            assert not owner_agent.call("status")["running"] and not member_agent.call("status")["running"]
            assert not current()["open"]
            assert sql(f"SELECT count(*) FROM profile_locks WHERE profile_id='{profile}';") == "0"

        def saved_payload_exists():
            return sql(f"SELECT payload IS NOT NULL FROM profile_cookie_pending WHERE profile_id='{profile}';") == "t"

        def stage(ui, name, value, token, *, cookies=None, selected=None):
            prior = pending()
            traffic = (len(front.targets), len(exit_proxy.targets))
            open_import(ui)
            ui.click("Apply on next start")
            cookies = cookies if cookies is not None else [
                dict(name=name, value=value, domain="check.invalid", path="/", expires=int(time.time())+3600),
                dict(name="gtk_unselected", value="FIXTURE_UNSELECTED", domain="check.invalid", path="/"),
            ]
            selected = selected if selected is not None else [1]
            ui.fill("Paste Cookie data", json.dumps(cookies))
            ui.click("Preview import", key=Gdk.KEY_Return)
            ui.find(f"{len(cookies)} records recognized", prefix=True)
            for index in range(1, len(cookies) + 1):
                if index not in selected:
                    ui.click(f"Select record {index}", (Atspi.Role.CHECK_BOX,), key=Gdk.KEY_space)
            confirmation = f"Save {len(selected)} selected records for the next normal start, updating matching keys then."
            ui.find(f"Save {len(selected)} for next start", (Atspi.Role.PUSH_BUTTON,), enabled=False)
            ui.checked(confirmation)
            ui.click(f"Save {len(selected)} for next start", key=Gdk.KEY_Return)
            ui.find("Waiting for normal start", prefix=True)
            receipt = pending(token)
            assert receipt["state"] == "queued" and receipt["count"] == len(selected) and "payload" not in receipt
            assert prior is None or receipt["version"] != prior["version"]
            assert saved_payload_exists() and not any(cookie['value'] in json.dumps(receipt) for cookie in cookies)
            assert sql(
                "SELECT position(convert_to('FIXTURE_', 'UTF8') in payload) = 0 "
                "AND position(convert_to('FIXTURE_', 'UTF8') in summary) = 0 "
                f"FROM profile_cookie_pending WHERE profile_id='{profile}';"
            ) == "t", "Neither persisted field contains the fixture value markers"
            no_browser()
            assert traffic == (len(front.targets), len(exit_proxy.targets))
            draft = ui.find("Paste Cookie data", (Atspi.Role.TEXT, Atspi.Role.ENTRY), prefix=True)
            assert not Atspi.Text.get_text(draft.get_text_iface(), 0, -1), "Saving releases the draft from the input"
            ui.click("Close")
            return receipt["version"]

        def masked_scope(ui, name, value):
            open_import(ui)
            ui.find("Waiting for normal start", prefix=True)
            ui.click("Review selected scope and row results (1)", ())
            wait(lambda: ui.visible_text(f"1 · {name} · check.invalid"), "Decoded masked row is visible", 8)
            assert not any(value in text or "FIXTURE_UNSELECTED" in text for text in ui.visible_text(""))
            assert not ui.visible_text("2 · gtk_unselected")

        def stop(ui):
            ui.click("Stop")
            wait(lambda: not current()["open"], "The normal stop releases the fixture lease", 35)
            ui.find("Start and switch", (Atspi.Role.PUSH_BUTTON,), enabled=True)
            no_browser()

        def launch(ui, agent, token, version, expected=None):
            previous_requests = len(restored)
            ui.click("Start and switch", key=Gdk.KEY_Return)
            wait(lambda: profile in agent.call("status")["running"], "The normal launch runs the owned browser", 35)
            ui.find("Stop", (Atspi.Role.PUSH_BUTTON,), enabled=True)
            assert pending()["version"] == version and pending()["state"] == "applied"
            assert not saved_payload_exists()
            actor = dict(url=base, token=token)
            request = dict(id=profile, server=actor)
            if expected is None:
                agent.call("profile.cookies.export", request, error=True, code="ck.debugRequired")
                wait(lambda: any(restored[previous_requests:]),
                     "Ordinary member launch sends the updated Cookie to the private origin without a debugger", 15)
            else:
                jar = agent.call("profile.cookies.export", request)["cookies"]
                assert {c["name"]: c["value"] for c in jar} == expected, "Cookie jar differs from the selected and preserved rows"
            open_import(ui)
            ui.find("Applied and verified — will not repeat", prefix=True)
            ui.click("Close")

        if gecko:
            verifier = runpy.run_path(str(HERE / 'verify-gecko-team.py'))
            exact = verifier['assert_cookie_records']
            WS = verifier['WS']

            def manage(agent, token, operation):
                return agent.call('profile.cookies.manage', dict(id=profile,
                    server=dict(url=base, token=token), request_id=str(uuid4()), operation=operation))

            def records(agent, token):
                result = manage(agent, token, dict(action='list', reveal=True))
                assert result['complete'] and result['engine'] == 'gecko'
                return [row['cookie'] for row in result['records']]

            def edit(agent, token, cookies):
                source = dict(text=json.dumps(cookies), target='')
                review = manage(agent, token, dict(action='import_preview', input=source))
                selected = list(range(1, len(cookies) + 1))
                assert review['ready'] == selected
                result = manage(agent, token, dict(action='import_apply', input=source,
                    token=review['token'], selected=selected))
                assert result['state'] == 'applied' and result['applied'] == len(cookies)

            def open_management(ui, agent):
                ui.checked(PROFILE)
                ui.click('Websites & data')
                ui.click('Open', within=ui.dialog)
                wait(lambda: profile in agent.call('status')['running'], 'Native explicit team data-management launch', 40)
                ui.find('Refresh', (Atspi.Role.PUSH_BUTTON,), enabled=True)
                ui.click('Close')

            @contextlib.contextmanager
            def wire(agent):
                with contextlib.closing(WS(verifier['native_bidi_endpoint'](agent.home, profile), timeout=15)) as client:
                    client.call('session.new', dict(capabilities={}))
                    try:
                        yield client
                    finally:
                        client.call('session.end')

            def business_data(agent, *, seed=False):
                with wire(agent) as client:
                    def loaded():
                        pages = client.call('browsingContext.getTree')['contexts']
                        # Configured start URLs intentionally open on every launch,
                        # alongside restored tabs (the existing start_urls_for contract).
                        return pages if pages and all(page['url'] == 'http://check.invalid/browse' for page in pages) else None
                    try:
                        pages = wait(loaded, 'The actual restored business tabs finish navigating', 20)
                    except AssertionError:
                        print('GECKO_TEAM_PENDING_GTK_TAB_EVIDENCE', json.dumps(client.call('browsingContext.getTree')), flush=True)
                        raise
                    page = pages[0]['context']
                    client.call('browsingContext.activate', dict(context=page))
                    def document_ready():
                        result = client.call('script.evaluate', dict(
                            expression="document.readyState === 'complete' && location.href === 'http://check.invalid/browse'",
                            target=dict(context=page), awaitPromise=True))
                        return result['type'] == 'success' and result['result'].get('value') is True
                    wait(document_ready, 'Restored lazy tab has a loaded business document and principal', 20)
                    expression = '''(async()=>{const seed=SEED,v='FIXTURE_GECKO_MEMBER_DATA';
if(seed)localStorage.setItem('gtk-team-state',v);
const db=await new Promise((ok,no)=>{const r=indexedDB.open('gtk-team-state',1);r.onupgradeneeded=()=>r.result.createObjectStore('state');r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)});
if(seed)await new Promise((ok,no)=>{const t=db.transaction('state','readwrite');t.objectStore('state').put(v,'login');t.oncomplete=ok;t.onerror=()=>no(t.error)});
const saved=await new Promise((ok,no)=>{const r=db.transaction('state').objectStore('state').get('login');r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)});db.close();return JSON.stringify([localStorage.getItem('gtk-team-state'),saved])})()'''.replace('SEED', 'true' if seed else 'false')
                    result = client.call('script.evaluate', dict(expression=expression,
                        target=dict(context=page), awaitPromise=True))
                    assert result['type'] == 'success', str(result.get('exceptionDetails', {}).get('text', 'No native script exception detail'))
                    assert json.loads(result['result']['value']) == ['FIXTURE_GECKO_MEMBER_DATA'] * 2

            def normal_start(ui, agent, version):
                previous = len(restored)
                ui.click('Start and switch', key=Gdk.KEY_Return)
                wait(lambda: profile in agent.call('status')['running'], 'GTK ordinary Firefox launch', 40)
                ui.find('Stop', (Atspi.Role.PUSH_BUTTON,), enabled=True)
                receipt = pending()
                assert receipt['version'] == version and receipt['state'] == 'applied'
                assert not saved_payload_exists()
                wait(lambda: any(restored[previous:]), 'Ordinary Firefox sends the retained member login', 15)
                open_import(ui)
                ui.find('Applied and verified — will not repeat', prefix=True)
                ui.find(f'Verified {receipt["count"]} · Failed/unconfirmed 0 · Not sent 0', prefix=True)
                ui.click('Close')

            def scope(ui, cookies, selected, *, size=None):
                open_import(ui)
                ui.find('Waiting for normal start', prefix=True)
                ui.click(f'Review selected scope and row results ({len(selected)})', ())
                for index in selected:
                    cookie = cookies[index - 1]
                    wait(lambda: ui.visible_text(f'{index} · {cookie["name"]} · {cookie["domain"]}'), 'GTK exact selected scope row', 8)
                    native = cookie.get('partition', {})
                    for value in (native.get('storeId'), native.get('firstPartyDomain'), cookie.get('partitionKey', {}).get('topLevelSite')):
                        if value:
                            assert any(value in text for text in ui.visible_text('')), 'Native partition scope is visible'
                assert not any('FIXTURE_' in text for text in ui.visible_text('')), 'Saved native scope never reveals values'
                if size:
                    width, height = size
                    linux['capture_window'](ui.pid, width, height, HERE.parent / f'dist-win/gecko-team-pending-linux-{width}.png')
                ui.click('Close')

            owner_ui.click('Profiles')
            open_management(owner_ui, owner_agent)
            with wire(owner_agent) as client:
                container = client.call('browser.createUserContext')['userContext']
                for context in ('default', container):
                    for index, top in enumerate((None, 'https://top-a.invalid', 'https://top-b.invalid')):
                        partition = dict(type='storageKey', userContext=context)
                        if top:
                            partition['sourceOrigin'] = top
                        cookie = dict(name='gtk_partition', value=dict(type='string', value=f'FIXTURE_PARTITION_{context}_{index}'),
                            domain='cookie.fixture.invalid', path='/', secure=True)
                        if index == 1:
                            cookie['expiry'] = int(time.time()) + 3600
                        client.call('storage.setCookie', dict(cookie=cookie, partition=partition))
            originals = [row for row in records(owner_agent, owner) if row['name'] == 'gtk_partition']
            assert len(originals) == 6 and len({row['partition']['storeId'] for row in originals}) == 2
            assert sum('partitionKey' in row for row in originals) == 4
            stop(owner_ui)
            open_management(member_ui, member_agent)
            exact([row for row in records(member_agent, member['token']) if row['name'] == 'gtk_partition'], originals)
            peer = dict(name='gtk_gecko_peer', value='FIXTURE_GECKO_MEMBER_LOGIN', domain='check.invalid', path='/',
                httpOnly=True, expires=int(time.time()) + 3600)
            edit(member_agent, member['token'], [peer])
            peer = next(row for row in records(member_agent, member['token']) if row['name'] == peer['name'])
            business_data(member_agent, seed=True)
            stop(member_ui)
            print('GECKO_TEAM_PENDING_GTK_HANDOFF: PASS (two native org keys; actual encrypted six-key pull and member Cookie/LocalStorage/IndexedDB)', flush=True)

            for width, height, theme in ((1280, 800, 'Dark'), (900, 560, 'Light')):
                for ui in (owner_ui, member_ui):
                    apply_theme(ui, width, height, theme)
                updates = [{**row, 'value': f'FIXTURE_PARTITION_EDIT_{width}_{index}'} for index, row in enumerate(originals)]
                selected = [index + 1 for index, row in enumerate(originals)
                    if (row['partition']['storeId'] == 'firefox-default' and row.get('partitionKey', {}).get('topLevelSite') == 'https://top-a.invalid')
                    or (row['partition']['storeId'] != 'firefox-default' and row.get('partitionKey', {}).get('topLevelSite') in (None, 'https://top-b.invalid'))]
                assert len(selected) == 3
                expected = [updates[index] if index + 1 in selected else row for index, row in enumerate(originals)]
                version = stage(owner_ui, '', '', owner, cookies=updates, selected=selected)
                scope(member_ui, updates, selected, size=(width, height))
                normal_start(owner_ui, owner_agent, version)
                stop(owner_ui)
                open_management(member_ui, member_agent)
                exact([row for row in records(member_agent, member['token']) if row['name'] == 'gtk_partition'], expected)
                business_data(member_agent)
                stop(member_ui)
                originals = expected
                print(f'GECKO_TEAM_PENDING_GTK_{width}: PASS (native keyboard sparse selection; masked exact scope; ordinary once-start; independent encrypted six-key/security/lifetime readback and business data)', flush=True)

            rotation = dict(name='gtk_gecko_rotation', value='FIXTURE_ROTATION_PENDING', domain='check.invalid', path='/', secure=True,
                partition=dict(type='gecko', storeId='firefox-default', firstPartyDomain='first.invalid'))
            version = stage(owner_ui, '', '', owner, cookies=[rotation], selected=[1])
            scope(member_ui, [rotation], [1])
            generation = current()['key_generation']
            owner_ui.click('Users')
            owner_ui.click('Remove')
            owner_ui.click('Remove from team', within=owner_ui.dialog, key=Gdk.KEY_Return)
            wait(lambda: current()['key_generation'] > generation, 'GTK member removal advances real org generation', 25)
            context = current()
            assert context['pending']['version'] == version and context['pending']['state'] == 'queued'
            assert context['pending']['key_generation'] == context['key_generation'] and saved_payload_exists()
            assert not any(row['user_id'] == member['user_id'] for row in api('GET', '/v1/org/members', owner)['members'])
            api('GET', path, member['token'], expected=(401, 403, 404))
            owner_ui.click('Profiles')
            scope(owner_ui, [rotation], [1])
            normal_start(owner_ui, owner_agent, version)
            assert pending()['count'] == 1
            stop(owner_ui)
            open_management(owner_ui, owner_agent)
            actual = records(owner_agent, owner)
            applied = next(row for row in actual if row['name'] == rotation['name'])
            assert applied['value'] == rotation['value'] and applied['secure'] and applied.get('expires') is None
            assert applied['partition'] == rotation['partition']
            exact([row for row in actual if row['name'] == 'gtk_partition'], originals)
            exact([row for row in actual if row['name'] == peer['name']], [peer])
            business_data(owner_agent)
            edited = {**applied, 'value': 'FIXTURE_ROTATION_LATER_EDIT'}
            edit(owner_agent, owner, [edited])
            stop(owner_ui)
            normal_start(owner_ui, owner_agent, version)
            stop(owner_ui)
            open_management(owner_ui, owner_agent)
            actual = records(owner_agent, owner)
            exact([row for row in actual if row['name'] == edited['name']], [edited])
            exact([row for row in actual if row['name'] == 'gtk_partition'], originals)
            exact([row for row in actual if row['name'] == peer['name']], [peer])
            business_data(owner_agent)
            stop(owner_ui)
            assert not owner_agent.call('profiles.list') and not member_agent.call('profiles.list')
            assert not owner_agent.call('proxies.list') and not member_agent.call('proxies.list')
            for ui in (member_ui, owner_ui):
                ui.close()
            print('GECKO_TEAM_PENDING_ROTATION_GTK: PASS (native member removal; increased generation/same queued version; ordinary Secure FPI session apply; signed later edit retained after normal Stop/reopen; six exact keys and member Cookie/LS/IDB retained)', flush=True)
            return

        apply_theme(owner_ui, 1280, 800, "Dark")
        apply_theme(member_ui, 1280, 800, "Dark")
        owner_ui.click("Profiles")
        rejected = stage(owner_ui, "gtk_cancelled", "FIXTURE_CANCELLED", owner)
        print("COOKIE_PENDING_GTK_OFFLINE: PASS (native preview, selected-only encrypted save, zero browser/lease/proxy activity)", flush=True)
        masked_scope(member_ui, "gtk_cancelled", "FIXTURE_CANCELLED")
        member_ui.click("Clear saved import")
        member_ui.find("Clear this saved Cookie import?", prefix=True)
        member_ui.click("Cancel", within=member_ui.dialog, key=Gdk.KEY_Return)
        assert pending(member["token"])["version"] == rejected and saved_payload_exists()
        member_ui.click("Clear saved import")
        member_ui.click("Clear saved import", within=member_ui.dialog, key=Gdk.KEY_Return)
        member_ui.find("Saved import cleared — will not run", prefix=True)
        assert pending()["state"] == "cancelled" and not saved_payload_exists()
        member_ui.click("Close")
        first = stage(member_ui, "gtk_dark", "FIXTURE_DARK", member["token"])
        launch(owner_ui, owner_agent, owner, first, {"gtk_dark": "FIXTURE_DARK"})
        owner_agent.call("profile.cookies.import", dict(
            id=profile, server=dict(url=base, token=owner),
            cookies=[dict(name="gtk_dark", value="FIXTURE_AFTER_APPLY", domain="check.invalid", path="/", expires=int(time.time())+3600)],
        ))
        stop(owner_ui)
        launch(member_ui, member_agent, member["token"], first)
        stop(member_ui)
        print("COOKIE_PENDING_GTK_1280: PASS (dark; real keyboard consent and version cancel, member-to-owner stage, encrypted readback and no replay)", flush=True)

        cleanup_rights = ["view", "launch", "manage_site_data"]
        cleanup_consent = "I confirm this scope and irreversible deletion, keeping all pages open."
        request = dict(id=profile, server=dict(url=base, token=member["token"]))

        def read_cleanup_cookies():
            def read():
                try:
                    return member_agent.call("profile.cookies.export", request)["cookies"]
                except AssertionError as error:
                    if str(error) != "profile.operationBusy":
                        raise
                    return None
            return wait(read, "Replay-safe Cookie read waits for native panel operations", 8)

        def open_cleanup():
            member_ui.checked(PROFILE)
            member_ui.click("Websites & data")
            member_ui.click("Clear site data", (Atspi.Role.PAGE_TAB,))

        def preview_cleanup():
            member_ui.fill("Website origin", "http://cleanup-native.invalid")
            member_ui.click("Preview cleanup", key=Gdk.KEY_Return)
            member_ui.find("Clear confirmed data", (Atspi.Role.PUSH_BUTTON,), enabled=False)
            member_ui.checked(cleanup_consent)
            member_ui.find("Clear confirmed data", (Atspi.Role.PUSH_BUTTON,), enabled=True)

        def cleanup_reset():
            assert not member_ui.match("Clear confirmed data", (Atspi.Role.PUSH_BUTTON,))
            field = member_ui.find("Website origin", (Atspi.Role.ENTRY, Atspi.Role.TEXT))
            assert not Atspi.Text.get_text(field.get_text_iface(), 0, -1), "Old cleanup address was cleared"

        for width, height, theme in [(1280, 800, "Dark"), (900, 560, "Light")]:
            apply_theme(member_ui, width, height, theme)
            grant(RIGHTS)
            open_cleanup()
            member_ui.find("Website origin", (Atspi.Role.ENTRY, Atspi.Role.TEXT), enabled=False)
            member_ui.click("Open", within=member_ui.dialog)
            member_ui.find("Website origin", (Atspi.Role.ENTRY, Atspi.Role.TEXT), enabled=True)
            original = {c["name"]: c["value"] for c in read_cleanup_cookies()}
            member_agent.call("profile.cookies.import", {**request, "cookies": [dict(
                name="gtk_cleanup", value="FIXTURE_CLEANUP_SECRET", domain="cleanup-native.invalid",
                path="/", expires=int(time.time())+3600,
            )]})
            grant(cleanup_rights)
            preview_cleanup()
            grant(["view", "launch"])
            member_ui.find("Website origin", (Atspi.Role.ENTRY, Atspi.Role.TEXT), enabled=False)
            cleanup_reset()
            grant(cleanup_rights)
            member_ui.find("Website origin", (Atspi.Role.ENTRY, Atspi.Role.TEXT), enabled=True)
            cleanup_reset()
            grant(RIGHTS)
            kept = {c["name"]: c["value"] for c in read_cleanup_cookies()}
            assert kept == {**original, "gtk_cleanup": "FIXTURE_CLEANUP_SECRET"}, "Actual grant revoke never dispatched deletion"
            grant(cleanup_rights)
            preview_cleanup()
            member_ui.click("Clear confirmed data", key=Gdk.KEY_Return)
            member_ui.find("Cleanup read back and verified", prefix=True)
            member_ui.click("Check current data", key=Gdk.KEY_Return)
            def zero_count():
                values = member_ui.visible_text("")
                return any(re.search(r"Cookies:\s*0(?![0-9])", text) for text in values)
            try:
                wait(zero_count, "Native GTK fresh cleanup reads zero cookies", 15)
            except AssertionError:
                values = member_ui.visible_text("")
                diagnostic = [value for value in values if any(word in value for word in ("Cookie", "cookie", "Cleanup", "cleanup", "Website", "site data", "Checking"))]
                print("SITE_CLEANUP_GTK_RECHECK_TEXT", repr(diagnostic), flush=True)
                linux["capture_window"](member_ui.pid, width, height, HERE.parent / "dist-win/site-cleanup-team-linux-failed.png")
                raise
            member_ui.checked(cleanup_consent)
            member_agent.call("profile.stop", dict(id=profile))
            member_ui.find("Website origin", (Atspi.Role.ENTRY, Atspi.Role.TEXT), enabled=False)
            cleanup_reset()
            grant(RIGHTS)
            member_ui.click("Open", within=member_ui.dialog)
            member_ui.find("Website origin", (Atspi.Role.ENTRY, Atspi.Role.TEXT), enabled=True)
            cleanup_reset()
            observed = {c["name"]: c["value"] for c in read_cleanup_cookies()}
            assert observed == original, "Selected cleanup persists and every original cookie survives normal restart"
            member_ui.click("Close")
            stop(member_ui)
            print(f"SITE_CLEANUP_TEAM_GTK_{width}: PASS (real PG, manage-only preview/consent, live grant revoke/regrant, native normal start and stop, independent readback and original cookies retained)", flush=True)

        apply_theme(owner_ui, 900, 560, "Light")
        apply_theme(member_ui, 900, 560, "Light")
        second = stage(owner_ui, "gtk_light", "FIXTURE_LIGHT", owner)
        masked_scope(member_ui, "gtk_light", "FIXTURE_LIGHT")
        member_ui.click("Close")
        generation = current()["key_generation"]
        grant(["view", "launch", "export_cookies"])
        api("GET", path, member["token"], expected=403)
        assert pending()["version"] == second and pending()["state"] == "queued"
        member_ui.open_import()
        member_ui.find("Preview import", (Atspi.Role.PUSH_BUTTON,), enabled=False)
        wait(lambda: not member_ui.match("Apply on next start", (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON)),
             "Revoked GTK member no longer has the save action", 12)
        member_ui.click("Close")
        owner_ui.click("Users")
        owner_ui.click("Remove")
        owner_ui.click("Remove from team", within=owner_ui.dialog, key=Gdk.KEY_Return)
        wait(lambda: current()["key_generation"] > generation, "Native member removal rotates the workspace key", 20)
        remaining = api("GET", "/v1/org/members", owner)["members"]
        assert not any(row["user_id"] == member["user_id"] for row in remaining)
        api("GET", path, member["token"], expected=(401, 403, 404))
        assert pending()["version"] == second and pending()["state"] == "queued" and saved_payload_exists()
        owner_ui.click("Profiles")
        assert "check.invalid:80" in exit_proxy.targets
        launch(owner_ui, owner_agent, owner, second,
               {"gtk_dark": "FIXTURE_AFTER_APPLY", "gtk_light": "FIXTURE_LIGHT"})
        stop(owner_ui)
        assert not owner_agent.call("proxies.list") and not member_agent.call("proxies.list")
        print("COOKIE_PENDING_GTK_900: PASS (light; revoked controls, GTK member removal/key rotation, queued version and peer cookie preserved, native normal start)", flush=True)
        for ui in (member_ui, owner_ui):
            ui.close()
    print("COOKIE_PENDING_GTK: PASS (two actual Tauri/GTK/Agent clients, private profile roots, real PostgreSQL, encrypted queue and Chromium readback)", flush=True)
