#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Build the native APK using the existing SDK/JDK, with no Gradle/Maven downloads.

python mobile/build.py --sdk-root ANDROID_SDK_ROOT
Local acceptance uses a persistent, private test key, never a release identity.
"""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import shutil
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parent


def run(args, **kwargs):
    print("ANDROID_BUILD: " + Path(str(args[0])).name, flush=True)
    subprocess.run([str(a) for a in args], check=True, cwd=ROOT, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk-root", type=Path, default=os.environ.get("ANDROID_HOME"))
    parser.add_argument("--target", choices=("manager","input","input-test"), default="manager")
    args = parser.parse_args()
    if args.sdk_root is None:
        parser.error("Set ANDROID_HOME or provide --sdk-root")
    sdk = args.sdk_root.resolve()
    build = sdk / "build-tools" / "37.0.0"
    jar = sdk / "platforms" / "android-35" / "android.jar"
    java = Path(os.environ["JAVA_HOME"]) / "bin"
    exe = ".exe" if os.name == "nt" else ""
    for path in [build / ("aapt2" + exe), build / "lib" / "d8.jar", jar, java / ("javac" + exe)]:
        if not path.is_file():
            raise SystemExit(f"Missing Android build prerequisite: {path}")
    source = ROOT if args.target=="manager" else ROOT/args.target
    output = REPO / ("assets/android-input.apk" if args.target=="input" else
                    "dist-win/fury-input-test-android.apk" if args.target=="input-test" else
                    "dist-win/fury-manager-0.7.3-android.apk")
    key_dir = Path(os.environ.get("LOCALAPPDATA", Path.home() / ".local/share")) / "Fury" / "android-signing"
    key_dir.mkdir(parents=True, exist_ok=True)
    key = key_dir / "acceptance.p12"
    if not key.exists():
        run([java / ("keytool" + exe), "-genkeypair", "-keystore", key, "-storepass", "android", "-alias", "fury-local",
             "-keyalg", "RSA", "-keysize", "3072", "-validity", "3650", "-dname", "CN=Fury Local Acceptance"])
        if os.name == "nt":
            import getpass
            run(["icacls", key, "/inheritance:r", "/grant:r", getpass.getuser()+":F"])
        else:
            key.chmod(0o600)
    with tempfile.TemporaryDirectory(prefix="fury-android-build-") as temporary:
        scratch = Path(temporary)
        resources=scratch/"res"
        if (source/"res").is_dir():shutil.copytree(source/"res",resources)
        else:resources.mkdir()
        if args.target=="manager":
            (resources/"drawable").mkdir()
            shutil.copyfile(REPO/"desktop/src-tauri/icons/128x128.png",resources/"drawable/fury_icon.png")
        compiled = scratch / "resources.zip"
        run([build / ("aapt2" + exe), "compile", "--dir", resources, "-o", compiled])
        run([build / ("aapt2" + exe), "link", "--manifest", source/"AndroidManifest.xml", "-I", jar,
             "--version-code", "703", "--version-name", "0.7.3", "-o", scratch / "unsigned.apk", compiled])
        classes = scratch / "classes"; classes.mkdir()
        run([java / ("javac" + exe), "-encoding", "UTF-8", "-source", "17", "-target", "17", "-Xlint:all,-options",
             "-classpath", jar, "-d", classes, *sorted((source / "src").rglob("*.java"))])
        dex = scratch / "dex"; dex.mkdir()
        run([java / ("java" + exe), "-cp", build / "lib" / "d8.jar", "com.android.tools.r8.D8", "--min-api", "26",
             "--lib", jar, "--output", dex, *sorted(classes.rglob("*.class"))])
        with zipfile.ZipFile(scratch / "unsigned.apk", "a", zipfile.ZIP_DEFLATED) as archive:
            for path in sorted(dex.glob("*.dex")): archive.write(path, path.name)
        run([build / ("zipalign" + exe), "-f", "-p", "4", scratch / "unsigned.apk", scratch / "aligned.apk"])
        run([java / ("java" + exe), "-jar", build / "lib" / "apksigner.jar", "sign", "--ks", key,
             "--ks-pass", "pass:android", "--ks-key-alias", "fury-local", "--out", scratch / "signed.apk", scratch / "aligned.apk"])
        run([java / ("java" + exe), "-jar", build / "lib" / "apksigner.jar", "verify", "--verbose", scratch / "signed.apk"])
        shutil.copyfile(scratch / "signed.apk", output)
    print(f"ANDROID_APK: {output.name} {output.stat().st_size} bytes SHA256={hashlib.sha256(output.read_bytes()).hexdigest()}")


if __name__ == "__main__":
    main()
