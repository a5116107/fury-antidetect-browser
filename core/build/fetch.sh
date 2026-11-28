#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Bogdan Shapovalov and the Fury authors

# Fetch or update the Chromium source tree at a pinned tag.
#
# Usage: core/build/fetch.sh 151.0.7842.60
#
# Disk: expect ~100 GB after sync, ~200 GB after a build. An external drive will
# not do — the build is IOPS-bound.
set -euo pipefail

CHROMIUM_VERSION="${1:?usage: fetch.sh <chromium-tag>}"
if ! [[ "$CHROMIUM_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "!! Expected a full numeric Chromium version." >&2; exit 2
fi
CORE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEPOT_TOOLS="$CORE_DIR/depot_tools"
SRC="$CORE_DIR/src"

echo "==> Chromium $CHROMIUM_VERSION into $SRC"

# CIPD atomically renames its gclient staging files into the checkout. A source
# mount with staging on the parent volume fails after downloading every package.
# Follow links: builders may intentionally keep .cipd inside the source mount.
case "$(uname -s)" in
  Linux*)
    if [ -d "$SRC" ]; then
      cipd_volume="$CORE_DIR"
      if [ -d "$CORE_DIR/.cipd" ]; then cipd_volume="$CORE_DIR/.cipd"; fi
      if [ "$(stat -Lc %d "$SRC")" != "$(stat -Lc %d "$cipd_volume")" ]; then
        echo "!! gclient .cipd staging and src must be on the same filesystem." >&2
        echo "!! Preserve existing caches; place .cipd on the source volume before resuming." >&2
        exit 2
      fi
    fi
    ;;
esac

# --- free space check -------------------------------------------------------
# -Pk and the division, rather than the -Pg that stood here until 15.08.2026.
#
# -g is a BSD flag. macOS has it, GNU coreutils does not, and Git Bash on
# Windows ships GNU — so this line printed "df: unknown option -- g" and, under
# `set -e`, took the whole script down before a single byte was fetched. Found
# by the first person to run fetch.sh on Windows, thirty seconds in.
#
# -Pk is POSIX: 1024-byte blocks, portable everywhere, same answer on both.
#
# 150 is for a first fetch. Moving an existing tree between milestones needs a
# fraction of it -- 153 -> 155 on the Windows box fetched a few GB -- so
# FURY_MIN_FREE_GB lowers the bar for that case (used 29.09.2026 on a laptop
# with 109 GB free and a 70 GB tree already in place).
space_dir="$CORE_DIR"
if [ -d "$SRC" ]; then space_dir="$SRC"; fi
avail_gb=$(df -Pk "$space_dir" | awk 'NR==2 {print int($4/1048576)}')
if [ "$avail_gb" -lt "${FURY_MIN_FREE_GB:-150}" ]; then
  echo "!! Only ${avail_gb} GB free. Syncing needs ~100 GB and building ~200 GB." >&2
  echo "!! Free up space or point CORE_DIR at another volume." >&2
  exit 1
fi

# Refuse edits before any fetch/tool update. An interrupted dependency sync does
# not authorize resetting source files or deleting gclient-owned directories.
if [ -e "$SRC/.git" ]; then
  if [ -n "$(git -C "$SRC" status --porcelain --untracked-files=no --ignore-submodules=all)" ]; then
    echo "!! $SRC has local source changes. Preserve/review them before changing versions." >&2
    exit 1
  fi
elif [ -d "$SRC" ] && [ -n "$(find "$SRC" -mindepth 1 -maxdepth 1 -print -quit)" ]; then
  echo "!! Source directory has unrecognized data; leaving it unchanged: $SRC" >&2
  exit 1
fi

# --- depot_tools ------------------------------------------------------------
if [ ! -e "$DEPOT_TOOLS/.git" ]; then
  if [ -d "$DEPOT_TOOLS" ] && [ -n "$(find "$DEPOT_TOOLS" -mindepth 1 -maxdepth 1 -print -quit)" ]; then
    echo "!! depot_tools has unrecognized contents; leaving it unchanged." >&2
    exit 1
  fi
  echo "==> Cloning depot_tools"
  git clone --depth 1 \
    https://chromium.googlesource.com/chromium/tools/depot_tools.git "$DEPOT_TOOLS"
fi
export PATH="$DEPOT_TOOLS:$PATH"
export DEPOT_TOOLS_UPDATE=0

# depot_tools ships each entry point twice: a POSIX script with no extension and
# a .bat beside it. Under Git Bash the extensionless one wins, and it is the
# wrong one — it takes the POSIX path through a toolchain that only the .bat
# half sets up. Choose explicitly rather than letting PATH resolution decide.
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) GCLIENT="gclient.bat" ;;
  *)                    GCLIENT="gclient"     ;;
esac

# --- one-time depot_tools bootstrap -----------------------------------------
# gn and friends need python3_bin_reldir.txt, which only appears after a
# bootstrap. DEPOT_TOOLS_UPDATE=0 (kept, for reproducible builds) suppresses the
# implicit one, so run it explicitly — and run it with cwd INSIDE depot_tools,
# because its scripts resolve relative paths from the working directory, not
# from their own location. Invoking it as ./depot_tools/ensure_bootstrap fails
# with a confusing "cipd_client_version.digests: No such file" instead.
#
# On Windows this is a different program, and running the POSIX one there is not
# a degraded bootstrap but no bootstrap at all. Measured 15.08.2026 on the first
# Windows run: `./ensure_bootstrap` printed "Python was not found; run without
# arguments to install from the Microsoft Store" — the App Execution Alias stub
# answering, because the POSIX path expects a system python that Windows does
# not have — and then returned 0, so `set -e` let the script continue as though
# it had worked.
#
# It had not. The Windows bootstrap lives in bootstrap/win_tools.bat and is
# triggered by running gclient.bat once; among other things it CREATES git.bat,
# which is not in the depot_tools repository. gclient sync then died with a bare
# FileNotFoundError out of git_cache.py:218, where `git_exe` is 'git.bat' on
# Windows and the surrounding except clause catches only CalledProcessError.
#
# Nothing in that traceback names the bootstrap.
if [ ! -f "$DEPOT_TOOLS/python3_bin_reldir.txt" ]; then
  echo "==> Bootstrapping depot_tools (one time)"
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) (cd "$DEPOT_TOOLS" && cmd //c gclient.bat >/dev/null) ;;
    *)                    (cd "$DEPOT_TOOLS" && ./ensure_bootstrap)             ;;
  esac
fi

# --- initial fetch ----------------------------------------------------------
if [ ! -e "$SRC/.git" ]; then
  echo "==> Initializing the single Chromium dependency checkout"
  mkdir -p "$SRC"
  git -C "$SRC" init -q
  git -C "$SRC" remote add origin https://chromium.googlesource.com/chromium/src.git
fi
if [ ! -f "$CORE_DIR/.gclient" ]; then
  cat > "$CORE_DIR/.gclient" <<EOF
solutions = [
  {
    "name": "src",
    "url": "https://chromium.googlesource.com/chromium/src.git",
    "managed": False,
    "custom_deps": {},
    "custom_vars": {
      "checkout_pgo_profiles": True,
    },
  },
]
EOF
fi

# --- checkout the tag -------------------------------------------------------
echo "==> Fetching tag $CHROMIUM_VERSION"
git -C "$SRC" fetch --depth 1 origin "refs/tags/$CHROMIUM_VERSION"

# A non-forcing checkout preserves unexpected untracked files. Report concrete
# blockers; never turn a failed checkout into recursive dependency deletion.
if ! git -C "$SRC" checkout -q --detach FETCH_HEAD; then
  echo "!! Checkout did not complete; source and dependency files were preserved." >&2
  exit 1
fi

echo "==> gclient sync (this is the slow part)"

# Retried, because the common failure here is not ours and not permanent.
# chromium.googlesource.com rate-limits anonymous fetches, and a sync that pulls
# a few hundred dependencies trips it:
#
#   remote: RESOURCE_EXHAUSTED ... "Short term server-time rate limit exceeded"
#   fatal: ... libphonenumber.git ...: The requested URL returned error: 429
#
# Measured 10.09.2026 on the macOS 153 sync, fourteen minutes in. gclient sync
# is resumable -- what it already has it keeps -- so the answer is to wait and
# ask again rather than to start over. Backs off 60s, 120s, 240s, 480s.
sync_attempt=1
delay=60
until (cd "$CORE_DIR" && "$GCLIENT" sync --no-history); do
  if [ "$sync_attempt" -ge 5 ]; then
    echo "!! gclient sync failed after 5 resumptions; source and caches are preserved." >&2
    echo "!! Inspect the error above. Retry throttling after it clears; fix layout," >&2
    echo "!! permissions or dependency errors before another sync." >&2
    exit 1
  fi
  echo "==> sync attempt $sync_attempt failed; waiting ${delay}s and resuming"
  sleep "$delay"
  sync_attempt=$((sync_attempt + 1))
  delay=$((delay * 2))
done

# Record what we are pinned to, so apply.sh and CI agree.
echo "$CHROMIUM_VERSION" > "$CORE_DIR/CHROMIUM_VERSION"

echo "==> Done. Next: core/build/apply.sh"
