# Gecko native policy patches

These patches modify Mozilla/Camoufox files under MPL-2.0; they are not part of
the BSD-licensed Chromium series in the parent directory. Preserve Mozilla's
source notices, Camoufox attribution and the original distribution's license
bundle. See [LICENSE](LICENSE) and the accepted scope in
[PRODUCT_MATURITY.md](../../../docs/project/PRODUCT_MATURITY.md), §§38.15.17–19.

## Prepared source

- Camoufox snapshot: `f24d59ce091bb6a8abdb69a9a1943cba501020e9`.
- Official Firefox `159.0` source, verified against Mozilla's release checksums.
- All 69 public snapshot patches applied in their original basename order, plus
  the original additions; release version stamped as `159.0-beta.43`.
- `camoucfg/MaskConfig.hpp` Git blob `47cb17cd521948ee8b8bfe4644ed12e235cd7427`
  is the immutable upstream-config sentinel, not a new policy file.

Use the existing applier on that prepared archive (not a Git checkout):

```sh
core/build/apply.sh --gecko-source /path/to/camoufox-159.0-beta.43 --check
core/build/apply.sh --gecko-source /path/to/camoufox-159.0-beta.43
```

`--check` does not write source or create a Git index. Reapplying a complete
patch is idempotent; conflicting/partial changes fail rather than being merged
or reset. Parent repository discovery and inherited Git worktree/index overrides
are excluded. Source sentinels reject an unprepared/wrong-version tree before
writes; they do not replace the full archive/snapshot provenance verification.
The default invocation still applies only the original Chromium series to
`core/src`. Chromium `refresh.sh` and `rebase.sh` do not maintain Gecko patches.

## Qualification boundary

`0302` adds the system-only `ChromeUtils.furyDevToolsLocked()` reader and native
DevTools entry guards. Absent/false configuration permits normal behavior; true
or an explicitly malformed value denies. This is not writable profile policy.

The patch and `core/verify/verify-gecko-policy.py` are maintained source, not
proof of a qualified product core. The verifier's Marionette system opt-in is
diagnostic-only. Agent launches continue rejecting all four sensitive Gecko
restrictions until their complete native capability/integration qualification.
No installed browser, core pin, real profile or deployment is changed by adding
this series. Do not apply it while a build is consuming the source.

`0303` adds `ChromeUtils.furyDataExportLocked()` with the same immutable,
fail-closed configuration rules for `fury:lockDataExport`. It rejects password
CSV export before reading logins, every about:logins parent message before
subscription/plaintext delivery, bookmark HTML export and user-directed JSON
backup. Library commands are both disabled and guarded against direct replay.
Automatic profile recovery backups retain the existing internal JSON path;
ordinary bookmark use, login storage and autofill are not removed. These guards
do not claim to restrict a host filesystem owner or arbitrary system code.
The Firefox 159 sidebar password data source is guarded before asynchronous
loading/reveal/copy, and portable whole-profile archive creation has an
immutable status and actual-entry guard, independent of writable backup prefs.
Whole-profile archives are distinct from internal Places recovery snapshots.

`0304` adds the chrome-only `FuryCredentialTargets.sys.mjs` system module for
short-lived, one-shot password-field targets. Prepare binds the actual top-level
HTTP(S) document, origin, current focused node, form and descriptors. Consume
uses a native Xray value setter with a distinct request UUID, keeps only a
status receipt and never submits the form. Navigation, focus/target changes,
pending same-turn mutations, expiry and revocation invalidate authority. OTP,
new-password and payment tokens are checked against the raw `autocomplete`
attribute: Firefox may sanitize an inapplicable token to an empty DOM property.
There is no page API, generic script evaluator, credential store or new port.
The qualification-only system sandbox is not product authorization; team
credential issuance/consumption and the final restrictions matrix remain open.

`0305` adds immutable `fury:blockImages` and `fury:blockVideo` launch flags.
Absent/false permits normal behavior; malformed explicit flags block. Native
content policy covers image and image-set requests (including srcset/picture)
and the internal video request type, without blocking independent audio.
Video resource selection also rejects blob, MSE and srcObject consumption,
including manual playback. It does not classify arbitrary fetch/XHR bytes or
decrypt HTTPS traffic. A script can still fetch media bytes for its own use.

`fury:mediaAllowedOrigins` accepts up to 100 exact HTTP(S) document origins,
including scheme and port, not CDN resource domains or inherited top-frame
permission. Cross-origin frames use their own principal; opaque principals
receive no exception. Invalid list shapes/member types or oversized values
grant no exception; strings must exactly match the canonical document origin.
These are resource-saving controls, not a page-invisibility or host-owner
security boundary. The dual-core product configuration/UI and team restrictions
remain separate acceptance, specified in PRODUCT_MATURITY.md §38.25.3.

Run native qualification against the exact compiled or staged executable:

~~~sh
python3 -B core/verify/verify-gecko-policy.py --binary /path/to/camoufox --graphical
~~~

The graphical verifier exercises real F12, Ctrl+Shift+I and requested RDP
startup. Linux owns an authenticated X11 display. Windows reuses the exact-PID
activation helper, checks foreground ownership and held keys before OS input,
and admits fixture descendants to an owned kill-on-close job before they can
spawn. Both paths require normal native Quit, page-script isolation and unchanged
executable/native-library/packed-module digests; a passing Linux run does not
qualify a Windows build.

The default verifies credentials, resource policy, DevTools and data-export
controls. `--policy media`, `--policy credential`, `--policy devtools` or
`--policy data-export` selects a focused diagnostic run.
Resource checks use owned loopback origins with real request counts, image
pixels, decoded media, a manual-play click, MSE and a generated canvas stream.
They cover independent flags, exact-origin exceptions, cross-origin/opaque
frames, malformed/bounded inputs, a concurrent unrestricted peer and normal
Quit/reopen of the same profile and warmed resource URLs. No OS input ownership
is needed for this headless resource matrix; fixture listeners and writable
data are reclaimed after their consumers exit.
Credential checks use only an owned loopback page, with a live unrestricted
peer before/after a combined locked browser. They assert page/content-sandbox
isolation, native setter/event counts, scope and mutation negatives, bounded
grants/TTL, request collision/replay, revocation and event-handler replacement.
This headless check does not need keyboard/mouse ownership. Export checks cover absent/false/true and
malformed values, permissive writable prefs, same-profile reopening and a live
unrestricted peer; actual CSV/HTML/manual JSON exports, existing-file
preservation, absence of temporary output, about:logins data delivery/replayed
messages, Library commands and automatic backup contents are independently
asserted. No fixture password is printed.

For existing Agent integration checks, an explicit FURY_CORE may name a local
Gecko bundle with the exact supported application identity and required files.
It uses the original default-core lease and named Gecko pin, not the official
managed-package manifest. Keep a local qualification manifest honest about its
source/patch/artifact digests; never label it as the official release archive.
Ordinary managed installs and sensitive-launch restrictions retain their checks.

## Agent resource-policy integration

A qualified local source candidate can consume the existing profile JSON field:

```json
{
  "overrides": {
    "core_version": "camoufox-159.0-beta.43",
    "resource_policy": {
      "block_images": true,
      "block_video": true,
      "allowed_origins": ["https://example.test:8443"]
    }
  }
}
```

This is a fragment of the original `profiles.upsert` request, not a second
configuration file. Other required profile fields remain unchanged. Origins
must already be canonical HTTP(S) origins, with no path, wildcard, user info or
trailing slash. At most 100 entries of 2048 bytes each are accepted. The public
API rejects malformed policy objects; `netinfo.saveData` remains independent.
A missing/null resource policy on an edit preserves the existing value for
older callers; an explicit `{}` disables both flags. Close a running environment
before changing its immutable launch policy. Team edits retain the existing
fingerprint-edit permission and serialize with launch/identity operations.

To grant capability version 1 to an existing eight-file local-source manifest,
run the actual native media verifier before using the candidate through Agent:

```sh
python3 -B core/verify/verify-gecko-policy.py --binary /path/to/camoufox --policy media --qualify-resource-manifest
python3 -B core/verify/verify-gecko-policy.py --binary /path/to/camoufox --policy media --agent /path/to/fury-agent
```

The first command atomically updates only the existing manifest after native
acceptance and unchanged file digests. A failed check/write leaves the manifest
intact and removes its pending file. The second command exercises the original
profile save/list/launch/stop APIs, authenticated fixture proxy, read-back,
old-client preservation, active-edit denial, cache/reopen, clone/restart and
unqualified-core preflight. Linux Agent acceptance additionally needs the
existing isolated Secret Service setup used by the project verifiers.

Enabled policies require current capability metadata and all eight file digests
at preflight and launch. Missing/stale qualification or Chromium selection
returns `core.mediaPolicyUnsupported` before browser startup rather than silently
ignoring the policy. Ordinary disabled-policy launches retain their existing
selection behavior. These checks are not a security boundary against a host
filesystem owner. Official managed-core release, Chromium qualification, the
team credential restrictions remain separate work. The original environment
editor's Advanced tab provides image/video loading controls and one exact
exception origin per line. Changes apply on the next launch; running/shared
environments are read-only and team changes require the original profile and
fingerprint permissions. Machine-default reset keeps resource settings; use
Allow and clear exceptions to disable them explicitly. Native local editor
save/reopen/off/clear and actual consumption are qualified on both platforms
(PRODUCT_MATURITY.md §38.25.5); the complete team-editor matrix stays open.
This integration does not replace installed cores or enable the four sensitive
Gecko restrictions.
