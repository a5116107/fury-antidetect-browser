#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Pinned, shared Android build/runtime dependencies; no Google APIs or Play image.

This is an operator/build helper, not a cloud-device management API.
SDK binary distribution terms are distinct from the AOSP component licenses.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile
import urllib.request
import zipfile

PACKAGES = {
    "platform": ("platforms/android-35", "android-35", "repository/platform-35_r02.zip", 64273788,
                 "0bb560a90a7a2cbd0dd8348224d518b638fe7949"),
    "emulator-linux": ("emulator", "emulator", "repository/emulator-linux_x64-16970787.zip", 350068887,
                       "5f7314368fc6c05c937f6991bb4106214dc389e7"),
    "adb-linux": ("platform-tools", "platform-tools", "repository/platform-tools_r37.0.3-linux.zip", 9571024,
                  "e1579b288a7ae4e9bc28dedec6a154d78b3c04ed"),
    "aosp35": ("system-images/android-35/default/x86_64", "x86_64", "repository/sys-img/android/x86_64-35_r02.zip", 782404023,
               "2d857d170c0d1b827149565da34b3383e5306f7f"),
}


def digest(path, algorithm):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, algorithm).hexdigest()


def install(root, name, download_only=False, cache_root=None):
    destination, top, suffix, size, sha1 = PACKAGES[name]
    destination = root / destination
    receipt = destination / "fury-package.json"
    cache = cache_root or root / ".fury-downloads"
    archive = cache / Path(suffix).name
    if receipt.is_file():
        record = json.loads(receipt.read_text())
        expected = record.get("required_sha256", {})
        if not expected and archive.is_file() and archive.stat().st_size == size and digest(archive, "sha1") == sha1:
            with zipfile.ZipFile(archive) as package:
                for path in record["required"]:
                    with package.open(top + "/" + path) as stream:
                        expected[path] = hashlib.file_digest(stream, "sha256").hexdigest()
            record["required_sha256"] = expected
        if record.get("sha1") == sha1 and expected and all((destination / p).is_file()
                and digest(destination / p, "sha256") == expected.get(p) for p in record["required"]):
            serialized = json.dumps(record, indent=2) + "\n"
            if receipt.read_text() != serialized:
                receipt.write_text(serialized)
            print(f"ANDROID_CACHE: {name} already installed", flush=True)
            return record
    if destination.exists() and not download_only:
        raise RuntimeError(f"Existing unverified SDK directory preserved: {destination}")
    cache.mkdir(parents=True, exist_ok=True)
    if not archive.is_file() or archive.stat().st_size != size or digest(archive, "sha1") != sha1:
        partial = archive.with_suffix(".partial")
        try:
            print(f"ANDROID_DOWNLOAD: {name} {size} bytes", flush=True)
            # Bounded ranges survive transparent proxies that truncate a long
            # response without raising an exception. Reuse every verified range.
            with partial.open("wb") as output:
                offset = 0
                while offset < size:
                    end = min(size - 1, offset + 2 * 1024 * 1024 - 1)
                    for attempt in range(3):
                        try:
                            request = urllib.request.Request("https://dl.google.com/android/" + suffix,
                                headers={"Range": f"bytes={offset}-{end}"})
                            with urllib.request.urlopen(request, timeout=30) as source:
                                expected_range = f"bytes {offset}-{end}/{size}"
                                if source.status != 206 or source.headers.get("Content-Range") != expected_range:
                                    raise RuntimeError("Archive server returned an unexpected byte range")
                                chunk = source.read(end - offset + 2)
                                if len(chunk) != end - offset + 1:
                                    raise OSError(f"Incomplete range {offset}-{end}: {len(chunk)} bytes")
                            output.write(chunk)
                            offset = end + 1
                            break
                        except (OSError, TimeoutError):
                            if attempt == 2:
                                raise
            actual_sha1 = digest(partial, "sha1")
            if partial.stat().st_size != size or actual_sha1 != sha1:
                raise RuntimeError(f"Archive mismatch: {partial.stat().st_size}/{size} bytes SHA1 {actual_sha1} expected {sha1}")
            os.replace(partial, archive)
        finally:
            partial.unlink(missing_ok=True)
    record = {"package": name, "source": "https://dl.google.com/android/" + suffix,
              "bytes": size, "sha1": sha1, "sha256": digest(archive, "sha256")}
    if download_only:
        print("ANDROID_ARCHIVE: " + json.dumps(record), flush=True)
        return record
    required = {"platform": ["android.jar"], "emulator-linux": ["emulator", "NOTICE.csv"],
                "adb-linux": ["adb"], "aosp35": ["system.img", "kernel-ranchu", "ramdisk.img"]}[name]
    # Validate every ZIP entry before extraction, including symlink/traversal cases.
    with tempfile.TemporaryDirectory(prefix=".fury-sdk-stage-", dir=root) as stage:
        stage = Path(stage)
        with zipfile.ZipFile(archive) as package:
            if shutil.disk_usage(root).free < sum(entry.file_size for entry in package.infolist()) + 512 * 1024 * 1024:
                raise RuntimeError("Insufficient disk space for atomic SDK extraction; existing packages preserved")
            for entry in package.infolist():
                path = Path(entry.filename)
                if path.is_absolute() or ".." in path.parts or "\\" in entry.filename or ":" in entry.filename:
                    raise RuntimeError("Archive path is outside the SDK package")
                if (entry.external_attr >> 16) & 0o170000 == 0o120000:
                    raise RuntimeError("SDK ZIP symlink entry is not accepted")
            package.extractall(stage)
            if os.name != "nt":
                for entry in package.infolist():
                    target = stage / entry.filename
                    if target.is_file() and (mode := (entry.external_attr >> 16) & 0o777):
                        target.chmod(mode)
        extracted = stage / top
        if not all((extracted / p).is_file() for p in required):
            raise RuntimeError(f"Required files missing from {name}")
        record["required"] = required
        record["required_sha256"] = {p: digest(extracted / p, "sha256") for p in required}
        record["notices"] = [str(p.relative_to(extracted)) for p in extracted.rglob("*")
                             if p.is_file() and any(term in p.name.lower() for term in ("notice", "license"))]
        (extracted / "fury-package.json").write_text(json.dumps(record, indent=2) + "\n")
        destination.parent.mkdir(parents=True, exist_ok=True)
        extracted.rename(destination)
    print("ANDROID_INSTALLED: " + json.dumps(record), flush=True)
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk-root", type=Path, required=True)
    parser.add_argument("--direct", action="store_true", help="Use direct TLS for official downloads only")
    parser.add_argument("--download-only", action="store_true")
    parser.add_argument("--cache-root", type=Path)
    parser.add_argument("packages", choices=list(PACKAGES), nargs="+")
    args = parser.parse_args()
    if args.direct:
        urllib.request.install_opener(urllib.request.build_opener(urllib.request.ProxyHandler({})))
    args.sdk_root.mkdir(parents=True, exist_ok=True)
    for package in args.packages:
        install(args.sdk_root.resolve(), package, args.download_only, args.cache_root)


if __name__ == "__main__":
    main()
