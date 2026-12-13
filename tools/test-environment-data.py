#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Focused verifier regressions; no browser, Fury data or network required."""
import contextlib
import gc
import json
from pathlib import Path
import runpy
import sqlite3
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

scope = runpy.run_path(str(Path(__file__).with_name("verify-environment-data.py")))


class HistoryLifecycleTests(unittest.TestCase):
    def test_readonly_connection_closes_before_fixture_reclamation(self):
        fixture_home = scope["helpers"]["fixture_home"]
        for engine, relative, table in (
            ("chromium", "Default/History", "urls"),
            ("gecko", "places.sqlite", "moz_places"),
        ):
            with self.subTest(engine=engine):
                with fixture_home("fury-ew-history-unit-") as name:
                    root = Path(name)
                    path = root / relative
                    path.parent.mkdir(parents=True, exist_ok=True)
                    with contextlib.closing(sqlite3.connect(path)) as db:
                        db.execute(f"CREATE TABLE {table}(url TEXT)")
                        db.executemany(f"INSERT INTO {table}(url) VALUES (?)",
                                       [("http://localhost/visit",), ("http://127.0.0.1/visit",)])
                        db.commit()
                    opened = []
                    original = sqlite3.connect
                    def connect(*args, **kwargs):
                        connection = original(*args, **kwargs)
                        opened.append(connection)
                        return connection
                    with patch.object(sqlite3, "connect", side_effect=connect):
                        result = scope["history_probe"](engine, root)
                    self.assertEqual(result["observed_origin_rows"], 2)
                    # Retain the object and disable GC: closing cannot rely on refcount/GC.
                    gc.disable()
                    try:
                        with self.assertRaises(sqlite3.ProgrammingError):
                            opened[0].execute("SELECT 1")
                    finally:
                        gc.enable()
                self.assertFalse(root.exists())


class ProtocolTests(unittest.TestCase):
    def make_wire(self, messages):
        socket = Mock()
        socket.recv.side_effect = [json.dumps(m) for m in messages]
        with patch.object(scope["websocket"], "create_connection", return_value=socket):
            wire = scope["Wire"]("ws://127.0.0.1:1/fixture")
        self.addCleanup(wire.close)
        return wire, socket

    def test_events_do_not_replace_correlated_reply_and_session_is_explicit(self):
        wire, socket = self.make_wire([{"method": "event"}, {"id": 1, "result": {"ok": True}}])
        self.assertEqual(wire.call("Network.deleteCookies", {"name": "fixture"}, "owned-page"),
                         {"ok": True})
        request = json.loads(socket.send.call_args.args[0])
        self.assertEqual(request["sessionId"], "owned-page")
        self.assertEqual(request["params"], {"name": "fixture"})

    def test_bidi_and_cdp_errors_remain_errors(self):
        for error in ({"id": 1, "error": {"code": -32601, "message": "Unknown method"}},
                      {"id": 1, "type": "error", "error": "unknown command"}):
            with self.subTest(error=error["error"]):
                wire, _ = self.make_wire([error])
                with self.assertRaises(scope["ProtocolError"]):
                    wire.call("unknown.fixture")


class CookieQualificationLifecycleTests(unittest.TestCase):
    def test_failed_setup_releases_owned_profile_server_and_thread(self):
        # Run the actual qualifier owner boundary. No browser is started, but
        # socket/thread creation and finally cleanup are real, not mocks.
        namespace = scope["qualify_cookie_extension"].__globals__
        real_fixture = namespace["helpers"]["fixture_home"]
        roots = []

        @contextlib.contextmanager
        def capture(prefix):
            with real_fixture(prefix) as name:
                roots.append(Path(name))
                yield name

        with real_fixture("fury-cookie-qualification-unit-") as directory:
            base = Path(directory)
            output = base / "evidence.json"
            args = SimpleNamespace(gecko=base / "missing-core", output=output)
            with patch.dict(namespace["helpers"], fixture_home=capture):
                with self.assertRaises(FileNotFoundError):
                    scope["qualify_cookie_extension"](args)
            report = json.loads(output.read_text(encoding="utf-8"))
            self.assertEqual(report["status"], "not_qualified")
            self.assertTrue(report["scratch_reclaimed"])
            self.assertEqual(report["failure"]["type"], "FileNotFoundError")
            self.assertTrue(roots)
            self.assertTrue(all(not root.exists() for root in roots))
            self.assertNotIn("token_urlsafe", output.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
