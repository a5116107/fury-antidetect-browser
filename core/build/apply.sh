#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Bogdan Shapovalov and the Fury authors

# Apply the engine's maintained patch series to its prepared source tree.
#
# Usage:
#   core/build/apply.sh                   apply all
#   core/build/apply.sh --check           dry run, report which patches would fail
#   core/build/apply.sh --allow-missing   proceed even if a listed patch is absent
#   core/build/apply.sh --gecko-source PATH [--check]  prepared Camoufox archive
#
# On the first failure it stops and tells you exactly which patch to fix.
# That is the point of a series over a merge branch.
set -euo pipefail

CORE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$CORE_DIR/src"
PATCHES="$CORE_DIR/patches"
CHECK_ONLY=0
ALLOW_MISSING=0
GECKO_SOURCE=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --check) CHECK_ONLY=1 ;;
    --allow-missing) ALLOW_MISSING=1 ;;
    --gecko-source)
      if [ "$GECKO_SOURCE" -ne 0 ] || [ "$#" -lt 2 ] || [[ "$2" == --* ]] || [ -z "$2" ]; then
        echo "!! --gecko-source requires one explicit source directory" >&2; exit 2
      fi
      GECKO_SOURCE=1
      SRC="$2"
      PATCHES="$CORE_DIR/patches/gecko"
      shift ;;
    *) echo "!! unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

source_git() {
  if [ "$GECKO_SOURCE" -eq 1 ]; then
    (
      unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_PREFIX
      unset GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES
      # An archive inside another checkout must not discover its parent's Git.
      export GIT_CEILING_DIRECTORIES="$(dirname "$SRC")"
      git -C "$SRC" "$@"
    )
  else
    git -C "$SRC" "$@"
  fi
}

if [ "$GECKO_SOURCE" -eq 1 ]; then
  [ -d "$SRC" ] || { echo "!! Gecko source directory does not exist: $SRC" >&2; exit 1; }
  SRC="$(cd "$SRC" && pwd -P)"
  if [ -e "$SRC/.git" ] || [ -L "$SRC/.git" ]; then
    echo "!! Gecko source must be the prepared source archive, not a Git checkout" >&2; exit 1
  fi
  for required in mach moz.configure browser/config/version.txt browser/config/version_display.txt camoucfg/MaskConfig.hpp dom/base/ChromeUtils.cpp; do
    [ -f "$SRC/$required" ] || { echo "!! Gecko source is not prepared: missing $required" >&2; exit 1; }
  done
  for version in version.txt version_display.txt; do
    [ "$(cat "$SRC/browser/config/$version")" = '159.0-beta.43' ] || {
      echo "!! Gecko source requires Camoufox 159.0-beta.43: $version differs" >&2; exit 1
    }
  done
  if [ "$(source_git hash-object --no-filters "$SRC/camoucfg/MaskConfig.hpp")" != '47cb17cd521948ee8b8bfe4644ed12e235cd7427' ] ||
     ! grep -Fq '#include "MaskConfig.hpp"' "$SRC/dom/base/ChromeUtils.cpp" ||
     ! grep -Fq 'ChromeUtils::CamouGetBool' "$SRC/dom/base/ChromeUtils.cpp"; then
    echo "!! Gecko source requires the prepared f24d59ce Camoufox public patches" >&2; exit 1
  fi
else
  [ -d "$SRC" ] || { echo "!! No source tree. Run fetch.sh first." >&2; exit 1; }
fi
[ -f "$PATCHES/series" ] || { echo "!! Missing patch series: $PATCHES/series" >&2; exit 1; }

# Read the series file: strip comments, blank lines and the '!' hot-file marker.
# while-read, not mapfile: macOS ships bash 3.2 and has no mapfile/readarray.
#
# Order matters and used not to be right. Stripping '!' before the trailing
# whitespace left a name like "0001-fp-config-plumbing.patch!" for every entry
# that carried both a marker and a comment, no such file existed, and those five
# — 0001 among them, the one every other patch depends on — were reported as
# "not written yet, skipping" before the script announced success.
series=()
while IFS= read -r line; do
  [ -n "$line" ] && series+=("$line")
done < <(
  sed -e 's/#.*$//' -e 's/[[:space:]]*$//' -e 's/!$//' "$PATCHES/series" \
    | grep -v '^$'
)

echo "==> ${#series[@]} patches in series"

failed=()
missing=()
for patch in "${series[@]}"; do
  file="$PATCHES/$patch"
  if [ ! -f "$file" ]; then
    echo "   -- $patch LISTED BUT NOT WRITTEN"
    missing+=("$patch")
    continue
  fi

  # Already there in full. A tree reset with `git -C src reset --hard` does not
  # reach a nested gclient checkout -- third_party/webrtc has its own .git --
  # so a patch into one (0071) is still applied on the next run, and would
  # otherwise stop the series as "does not apply". Only a patch whose every
  # hunk reverses cleanly counts; half-applied still fails below.
  if source_git apply --reverse --check "$file" 2>/dev/null; then
    echo "   == $patch (already applied)"
    continue
  fi

  if source_git apply --check "$file" 2>/dev/null; then
    if [ "$CHECK_ONLY" -eq 0 ]; then
      source_git apply "$file"
      echo "   ok $patch"
    else
      echo "   ok $patch (dry run)"
    fi
  else
    echo "   !! $patch DOES NOT APPLY"
    failed+=("$patch")
    if [ "$CHECK_ONLY" -eq 0 ]; then
      echo
      if [ "$GECKO_SOURCE" -eq 1 ]; then
        echo "Inspect the source/version and rebase $file against the prepared archive."
        echo "No merge base exists here; do not run Chromium refresh.sh on Gecko."
      else
        echo "Fix it with:"
        echo "  cd $SRC"
        echo "  git apply --3way $file      # leaves conflict markers"
        echo "  # ...resolve, then:"
        echo "  $CORE_DIR/build/refresh.sh ${patch%.patch}"
      fi
      exit 1
    fi
  fi
done

if [ ${#failed[@]} -gt 0 ]; then
  echo
  echo "==> ${#failed[@]} patches need rebasing: ${failed[*]}"
  exit 1
fi

# A patch named in the series and not on disk is a vector the built browser does
# not have. Skipping it and then reporting success is how a build shipped
# without branding, without the de-Googling, and without the DevTools lock while
# this script said the series was clean.
#
# The series file already has a convention for work that is planned and not
# written: comment the line out, with the reason. An uncommented name is a
# promise, so a broken one stops the build. --allow-missing exists for the one
# case that is not a mistake — checking whether the patches that DO exist still
# apply after a Chromium bump.
if [ ${#missing[@]} -gt 0 ]; then
  echo
  echo "==> ${#missing[@]} patches are listed in the series and do not exist:"
  for patch in "${missing[@]}"; do echo "      $patch"; done
  echo
  echo "The browser this produces is missing those vectors. Either write them,"
  echo "or comment the lines out in $PATCHES/series with the reason — the file"
  echo "already does that for 0013 and 0100."
  if [ "$ALLOW_MISSING" -eq 0 ]; then
    exit 1
  fi
  echo "Continuing anyway: --allow-missing was passed."
fi

echo "==> Series applied cleanly (${#series[@]} patches, ${#missing[@]} missing)"
