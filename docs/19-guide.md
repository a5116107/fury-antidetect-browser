# Using Fury

For the people who work in the application: making profiles, giving access to
colleagues, updating. Installing it is in [15](15-install.md); running your own
team server is in [14](14-team-server.md) (Russian). Everything else is here.

Русский: [19-guide.ru.md](19-guide.ru.md).

## 1. First start

After installing, Fury offers **Download the browser**. That is the browser
your profiles open in, 100 to 150 MB, once. Profiles do not open without it.

Then the profile list opens straight away. This is working **without an
account**: everything stays on this computer, no sign-up, no server, nothing
leaves. One person needs nothing more.

### A team: sign in, create an account or accept an invitation

All three are in one place. On the left choose **Users** and press **Connect
a server**. Settings open on the **Team server** tab. The gear at the bottom
left, next to the computer's name, leads there too.

| What to press there | When | Then |
|---|---|---|
| **Connect** (`srv.furybrowser.dev` is filled in) | You already have an account | Email and password |
| **Create an account**, under the field after "No account yet?" | You are starting a team on our server | Email, password and a team name. You become its owner |
| **I have an invitation**, next to it | A colleague invited you and sent a code | The code and your own password. Then wait for an owner or admin to let you in |

If your team runs its own server, type its address in the field instead of ours.

All of it is free, alone or as a team.

**Save your team account's recovery key.** Make one in Settings while signed in,
and store it separately from your password. **Forgot password?** on the sign-in
screen uses that key to restore access and set a new password; the server then
requests the configured second factor or waiting period. Keep the replacement
key shown after recovery. See [Account recovery](25-account-recovery.md).

Profiles made before connecting stay on the computer, under **On this machine**
on the left. After signing out of a team account Fury opens on the sign-in
screen, with the same buttons and **Work without an account**.

## 2. Profiles

### Saving a filtered view

Choose **Save view** to keep the current filters, project, columns and sorting.
Select a saved view and choose **Update view** to replace its settings.
**Rename view** changes just the name. You can keep up to 30 views, each
with a unique name of up to 80 UTF-8 bytes.

Changing or clearing a filter clears the selected rows. Applying a saved view
also clears the selection. Select the rows again before a bulk edit.

Press **Esc** in **Display columns** or a row’s order menu to close it and
return focus to the button that opened it. Canceling a deletion returns focus
to **Delete view**. After you delete a view, focus moves to **Saved views**.

If a view’s project is unavailable, Fury keeps your current project and filters.
You can still rename or delete the view. To update it after access returns,
select it again first.

Saved searches allow 500 UTF-8 bytes. The tag and stage each allow 160.
Some characters take several bytes. If a filter is too long, shorten it
and save again. Your existing view and favorites stay in place. If a previous
change is still waiting to be saved, use **Retry saving preferences** before
closing the window.

### One profile

**New profile** on the left. Its tabs:

- **General**: name, tags, stage (for example "warming", "ready"), notes and
  the pages it opens with.
- **Proxy**: pick one or add a new one right there.
- **Device**: which device the profile presents. Fury picks it from a
  catalogue of real machines; no need to change it.
- **Machine settings**: languages, timezone, geolocation, screen, CPU, memory,
  GPU. Languages, timezone and geolocation follow the country the proxy exits
  in, the rest the chosen machine. Usually nothing to touch.
- **Logins**: the accounts' logins, passwords and second-factor codes for this
  profile, instead of a separate spreadsheet.
- **Advanced**: canvas noise and other fine fingerprint settings, and a summary
  of what a site sees.

In **Logins**, **Delete** removes only the selected saved login in this profile;
it does not clear browser sessions or another profile's logins. A failed deletion
shows a message and keeps the row available for retry. After a successful
deletion, keyboard focus returns to **Add a login**; **Escape** closes the profile
dialog normally.

For a local or same-team login, **Fill password** fills one explicitly confirmed
field; it does not submit the login. First start that environment in automation
mode, open its saved website and focus the intended password field. Return to
**Logins → Fill password**, select the exact website tab and press **Read focused
password field**. Check the account, complete origin (scheme, host and port) and
field, then select the separate confirmation and press **Confirm and fill once**.
The website can read the password immediately; an HTTP site also exposes it to
network observers. The confirmation expires after 30 seconds and changes to the
document, field, focus or saved login invalidate it. Cancel revokes it.

Team filling requires current **View** and **Launch** permissions, the running
profile's lease and this client's organisation key. Without **Reveal secrets**,
the account name and site are visible, but password display, adding, editing and
deleting logins are not. If you also lack profile and fingerprint editing rights,
the environment row offers **Logins** instead of the full editor. Filling
rechecks current rights immediately before writing;
revocation, a replaced lease or an edited login invalidates the old confirmation.
It does not create a copy of the login in the local vault. The profile must
already be running with automation available; filling does not relax browser
startup restrictions or enable cross-organisation key sharing.

Only visible top-level current-password fields are supported by this flow.
Embedded frames, new-password fields and verification/payment codes are not
filled. A password containing a line
break is rejected before writing because browser password fields remove line
breaks. A changed or unknown result is not automatically retried: inspect the
exact browser tab first, then read and explicitly confirm again. Two-factor
codes remain manual; no password is returned in the fill receipt or sent through
ordinary MCP form/type arguments.

**Where** decides where the profile lives:

- **On this computer**: only you have it. A proxy can be added later.
- **In the team**: kept on the server and can be given to colleagues. It needs
  a proxy from the start.

With a project open, the profile goes into it and Where is not asked.

### Many at once

**Several profiles…** above the list: how many and how to name them, and
optionally a list of proxies to share out. Each profile gets its own device and
fingerprint.

### From another anti-detect browser

Two buttons above the list:

- **From another anti-detect…**: GoLogin, Dolphin, AdsPower, Undetectable,
  Kameleo, Vision and Octo Browser. The dialog says what each needs: an API
  token from its settings, or the app running (Octo needs both: the token for
  the profiles, the app for the cookies). Names, notes, tags, start pages, your own
  proxies with login and password, and cookies come over. The fingerprint does
  not: each profile gets a device from Fury's catalogue with the same OS.
- **Import CSV…**: a table of names, proxies, tags and so on.

Imports file profiles on this computer, so the buttons show with a project on
this computer open or with none. Import first, then give profiles to the team.

### The list

- **Open** / **Close** on a profile's row; it opens in its own browser window.
- **Edit**: its settings. Close an open profile first.
- **Delete** moves it to the **Trash**, not for good; it can come back.
- Tick several and the bar above acts on all of them: **Open**, **Close**,
  **Proxy →** (one each or one for all), **Warm up…** (visit a list of sites
  so cookies build up), **Move to project…**, **Delete**.
- **Warm up…** runs now, once, or **on a schedule**: for a number of days,
  each profile reads a few of the sites every day at random times within the
  hours you set, in its own timezone (its proxy's if it has none), and closes
  again. Fury has to be running and the computer awake; a day it slept
  through is skipped, not made up. A profile you have open is left alone, and
  team profiles run only while the Fury window is open. Review plans in
  **Tasks**, with dispatch pause, cancellation, execution history and retries.
  Interrupted work pauses for review instead of replaying automatically.
- Search matches names, notes, tags, device IDs, proxies and proxy pool names.
  Combine it with the tag, stage, open and favorites filters. **Clear filters**
  resets all five without changing your saved views.
- Open **Cookies** on a profile's row — no checkbox selection is needed.
  Scroll the table horizontally to the row actions in a narrow window.
  It opens the existing **Websites & data** panel for that exact environment.
  Alternatively, tick one profile and press **Websites & data** in the bar.
  **Cookie manager** provides search, add, edit and delete. Values stay
  masked until explicitly revealed or edited. **Import / export** contains
  the import preview/confirmation and export preview/file-save controls.
  Team operations still require the relevant permissions and a current run
  where indicated; this shortcut does not start an environment by itself.
  A profile's **cookies** can be exported and imported as JSON.
  The Cookie manager shows native container and partition identities in the
  list, editor and delete confirmation, so same-name records can be checked
  separately. Cancelling deletion keeps every record.
  When the profile list refreshes, the panel closes if the profile has been
  removed. Losing access clears displayed values and pending confirmations.
  Reopening the profile or getting access back requires a fresh confirmation.
  In **Websites & data → Import / export**, closed Chromium and local Firefox
  profiles, plus qualified Windows team Firefox profiles, offer **Apply on next start**.
  Preview the file or pasted Cookie data, choose records and confirm **Save for next start**.
  Saving keeps the selected values
  encrypted on this machine for local profiles. For team profiles, the selected
  values and masked scope are separately encrypted and saved on the team server,
  so another authorized client can review, clear or apply the current version.
  Team preparation needs a reachable updated server and the unlocked team key;
  neither mode opens a browser or tests its proxy.
  Wait for **Reading saved import…** to finish before preparing another import.
  The saved version, time, exact names/domains/paths and results remain available
  in that panel; **Clear saved import** cancels unsent work without undoing any
  Cookie already written. Existing pending versions are never silently replaced.
  A normal start applies the selection once after its browser connection is ready.
  Restored tabs and startup pages may already be loading; Fury does not refresh
  them automatically. Temporary Cookie inspection and immediate imports do not
  consume a saved next-start import. A change to fingerprint settings invalidates
  it. Interrupted or partial imports stop automatic retries: inspect the per-row
  result and clear the saved version to release normal startup. Clearing retains
  that result and never rolls back browser writes. Start normally to check the
  actual Cookies before preparing another import. Team preparation and startup recheck the current view, launch, Cookie
  export and site-data-management rights of the caller and submitter. Revocation,
  an expired/replaced launch lease or an interrupted claim stops further writes;
  ordinary organisation-key rotation carries the saved selection forward. A
  queued selection is not a browser backup, and clearing it does not undo written
  Cookies. Cross-organisation shared profiles do not offer this team queue.
  Local Firefox profiles support next-start import with the managed native
  Cookie helper. The preview and saved scope retain the exact container,
  first-party domain and supported CHIPS partition. A missing container stops
  startup with a result to review; Fury never moves its Cookies to the default
  store. Combined FPI and CHIPS records remain unsupported. Windows team Firefox
  also supports this queue for verified default-store, container, FPI and
  supported CHIPS identities:
  another authorised client can inspect or clear the encrypted selection, then
  a normal opening applies it once. The team queue checks the rights described
  above; opening Firefox additionally requires secret-reveal permission. A
  missing container stops startup with a result to review and never redirects
  its Cookies to the default store. Ordinary organisation-key rotation preserves
  the saved Firefox selection and its exact partition; later Cookie edits survive
  another normal start. Linux team qualification remains separate.
  After a normal Stop, Firefox also retains session Cookies through its native
  session restore, including Secure and first-party-domain identities. A session
  Cookie keeps its original lifetime; Fury does not turn it into a persistent
  Cookie by inventing an expiry date.

### Reusable browser workflows

Open **Tasks → Workflows**. Start with **Read a page title**, **Fill in a form**,
**Visit a list of pages**, or a blank workflow. Select a step to edit it; drag
sibling steps or use **Alt + ↑ / ↓** to reorder them. Conditions and loops own
the steps shown inside their branch. **Undo** and **Redo** preserve your edits.

Declare named inputs and returned outputs in **Inputs & outputs**. Insert an
input into an action with `{{name}}`. Renaming an input or result updates its
references and selected outputs. Keep passwords in **Credentials** and select
the saved name when starting a task. Credential values remain on this device,
are entered through **Enter text**, and stay masked in execution records.

Use **Check workflow** to locate an incomplete step. **Save draft** keeps work
in progress. **Try in one environment** opens a single environment and pauses
before the first action; **Step** executes one action, **Continue** runs on,
and **Cancel task** stops further actions. The execution details show each
completed or failed step, returned values and any screenshots you explicitly
added. Review page changes before retrying an interrupted run.

**Publish version** creates a fixed version. **Create workflow task** chooses
that version, its inputs, environments, schedule and concurrency. Later edits
or removal of a library version do not change an already saved task. Complete
manual backups include the workflow library, credentials and task definitions;
restored tasks start paused. Screenshots and detailed records can be cleared
without removing the task summary.

#### Recovering unsaved edits and older versions

The editor keeps unsaved changes in encrypted local **recovery points**, separate
from **Save draft** and published versions. Look for **Recovery point kept at…**:
that timestamp identifies the latest persisted content. A pause in typing saves
after about 600 ms, or about every two seconds during continuous editing. Edits
not yet written at an abrupt exit are not included in that recovery point.

After reopening **Tasks → Workflows**, use **Review and recover** in the unsaved
edits list. Review the recovered content and save explicitly; recovery never runs
code or overwrites a workflow automatically. If the original workflow changed in
another window or was deleted, saving creates a separate, untrusted copy. During
a concurrent-save conflict, your input remains in the editor; **Save as new
workflow** preserves it independently without replacing the other window's work.

Up to 20 recovery points are retained, with 64 KiB per graph and the existing
8 MiB total library limit. They are not silently deleted by age. **Save draft**
consumes its recovery point; **Discard changes** discards that editor's recovery
point, not saved versions. If storage is full, open **Manage recovery points**
from the editor's error message, discard only unwanted entries, and choose
**Done**. Your current editor stays open and its own recovery point is protected;
keeping the current input is retried when this panel closes.

In **Published versions**, **Use as draft** asks before replacing editor content.
You can undo the replacement. Saving a recovered script requires a new trust
review, including when its code matches an older trusted version. Published
history and accepted task snapshots are preserved; the original trust-revocation
rules still apply to those tasks. A recovered point is not an automatic approval
to run a previously accepted script again.

#### Repeating workflows and running when an environment opens

Create a task from a **published workflow** and select local Chromium environments.
Under **Schedule**, choose **At regular intervals** (every 1–1,440 minutes, with
1–100 planned slots per environment) or **When an environment opens** (up to
1–100 new opening events per environment). Review the frequency, start time,
targets and event limit before consenting and saving. Code and selected inputs
stay pinned to the task's accepted version; later library edits do not replace it.

Interval tasks keep a fixed schedule. If a time passes while the Agent is offline
or the task is paused, that slot is skipped rather than replayed. A browser already
open or occupied by another task is left alone and its slot is recorded as skipped.
The task table counts **processed slots**, not successful runs; details show the
actual success, failure or skip reason. Global concurrency remains six.

An open-trigger task runs inside the **same browser you explicitly open**. It does
not apply to an environment already open when the task was saved, nor to browsers
started internally by other tasks. Success, timeout and cancellation leave your
browser open. Paused and busy opening events are not queued for later. Only new
local Chromium openings are supported; team and Firefox access is not granted.
Internal automation access is enabled only for a matching task; an ordinary launch
response does not acquire debugger URLs it did not request.

**Pause dispatch** lets current work finish and stops future dispatch. **Cancel
task** also stops active task actions; it closes only browsers the task itself
started, not browsers borrowed by an open trigger. An Agent crash marks an active
run interrupted and pauses it for review. Open-trigger tasks do not replay an old
opening: review and resume, then explicitly open the environment again.

A trust, interpreter or credential-reference change stops subsequent recurring
runs for review. Re-trusting code does not revive an old task's accepted trust
snapshot. Create a new task from the reviewed version when that authorization
has changed. Schedules restored from a full backup start paused.

#### Importing and exporting workflow files

In **Workflows**, **Import file** opens the OS file chooser for UTF-8 `.js`,
`.py` or Fury workflow `.json` files (up to 96 KiB, source up to 48 KiB).
Review the language, source, inputs, outputs and source filename/SHA256 before
**Import as new draft**. Discarding that preview creates no formal library record
and removes its unsaved recovery point.
Imports always create a new draft, even when a name already exists. File source
names are descriptions, not a publisher identity or proof of trust. Imported
scripts start untrusted and credential use is reset to off. Re-enable it explicitly
and review trust after import when it is genuinely needed.

Each saved row has **Export file**. Choose **Fury JSON** to retain code, input
contracts and output names, or **JavaScript/Python** to save only the source.
The export is the saved draft, not unpublished editor changes or run history.
Local document IDs, credentials/bindings, versions, source-machine paths and trust
are excluded. Code and ordinary defaults may contain information you wrote
yourself: review those before sharing. The OS save dialog asks before replacing a
file. Cancel, stale revision or failed writes preserve the previous good file.
Importing the exported JSON on this or another machine creates an independent,
untrusted draft; no script executes merely because a file was selected.

#### Trusted JavaScript and Python scripts

The **Workflows** page also has **JavaScript script** and **Python script**
starters. Edit the code, input definitions and returned field names in the same
editor, then choose **Review and trust**. Read the entire source and confirm the
interpreter identity before publishing or trying it. Cancelling this confirmation
leaves the script untrusted. **Revoke trust** stops active script work at the next
permission check and prevents later claims from starting. Changing code, input
contracts, credential capability or execution limits invalidates trust; metadata
renames do not. Re-trusting does not silently revive previously accepted claims.

Scripts execute with the current OS user's file and network permissions: this is
**not an OS sandbox**. Only `context.browser` page actions use the selected
environment's browser proxy chain; a script's own Node/Python HTTP clients use the
host network and are not automatically routed through that environment. Only
local Chromium environments are selectable. Firefox
and team code execution remain separate, unfinished protocol/permission work.
A supported installed Node.js 18+ or Python 3.10+ interpreter is discovered and
verified by real path, version and SHA256; no packages, environments or models
are automatically installed. Python runs in isolated standard-library mode;
JavaScript supports Node built-ins. There is no per-run clone or virtualenv.

JavaScript defines `async function main(context)`, Python defines
`def main(context)` (an async main is also supported). Inputs are in
`context.inputs` / `context["inputs"]`. The profile object contains only the
selected environment ID. `browser.navigate({url})`, `browser.click({selector})`,
`browser.type({selector, text, clear, submit})`, and `browser.read({selector})`
use the original browser driver through a private pipe, not an Agent token.
Python uses `context["browser"].navigate({"url": ...})` and the same method names.
Return an object/dict containing the declared output names. Use `console.log`
or `print` for task logs. Do not write protocol frames to raw stdout.

Credential inputs use the existing **Local credentials** selector. A script must
explicitly enable credential use first; no account passwords or Cookies are
injected automatically. For every credential-enabled run, all log text and
returned values are hidden, including fragmented stdout/stderr. Status and fixed
error codes remain visible. Credentials are not placed in argv, environment or
script files. Ordinary logs are limited to 64 KiB, pipe frames to 64 KiB and total
wire output to 256 KiB; browser calls are limited to 1,000. The execution time
limit is 1–1,800 seconds and includes interpreter startup. A local pipe that
stays blocked for three seconds is treated as a timeout, not left running.

Try/published runs use the same task center, fixed encrypted snapshot and
history as visual workflows. Script trials pause once before running the whole
source; visual single-step debugging is not offered for arbitrary source lines.
Cancellation, timeout, revoked trust and interpreter failure reclaim the owned
interpreter and its descendants before the run finishes. Agent crashes close the
worker's ownership pipe; restart marks the run interrupted and never replays it
automatically. A script can deliberately act on local files or remote services,
so review those side effects before retrying. Existing manual encrypted backups
include the shared library/trust metadata; interpreter changes require trust again.


## 3. Proxies

**Proxies → Bulk import and check proxies** accepts a mixed list or TXT/CSV
file. Each row is parsed automatically; no format selector is required:

```text
HOST:PORT
HOST:PORT:USER:PASSWORD
USER:PASSWORD@HOST:PORT
HOST:PORT@USER:PASSWORD
socks5://USER:PASSWORD@HOST:PORT
https://USER:PASSWORD@HOST:PORT
HOST,PORT,USER,PASSWORD
HOST PORT USER PASSWORD
```

Tab, semicolon and pipe-separated fields, quoted CSV fields, unambiguous
`USER:PASSWORD:HOST:PORT`, bracketed IPv6 and optional trailing
`[https://HOST/rotation-link]` are supported too. URI credentials are percent
decoded once; literal supplier fields are kept as typed. CSV headers are marked,
blank/comment lines skipped. Limits: 100 proxy rows plus one CSV header, 512 KiB
input and 4096 bytes per line. Ambiguous/invalid lines stay visible with a reason.

Preview parsing is offline and does not save. Explicit line protocols take
precedence. In automatic mode, **Check selected** / **Check all valid rows** or
**Import selected** probes HTTP/SOCKS5/HTTPS through the configured global front
hop; a mixed listener prefers SOCKS5. Authentication stays hidden in the preview.
Import skips identical local records without merging different session usernames
or changing existing saved protocols. Passwords and rotation links remain in the
existing encrypted vault. HTTP/HTTPS/SOCKS5 are the supported TCP exit types;
parsing does not add an SSH or SOCKS4 tunnel.

If a host has several addresses, connection attempts keep the resolver's first
address and alternate IPv6/IPv4 candidates, starting the next after 250 ms rather
than letting one unresponsive address hide the others. A proxy's DNS lookup and
TCP connection still share the same 10-second limit. In proxy mode, only the
proxy addresses are tried: a failed proxy never becomes a direct connection, and SOCKS5 keeps
destination-name resolution at the proxy. No network settings need changing.

The new default **Fast: IP + local city database** requests only the exit IP
through the actual proxy, then uses the installed DB-IP City Lite database for
country, region, city and timezone. Its source is labelled; it is not the
commercial IP2Location service and individual city assignments may differ.
You can still explicitly choose ipapi, ipify, default ipinfo or a custom HTTP(S)
checker. An explicit channel is never silently switched, and custom HTTP
checkers can also use the installed city database. If that database is absent,
missing location fields stay absent rather than invented. HTTP 429 appears as
**Proxy connected · IP checker rate-limited**, not a dead-proxy verdict.

Automatic checks use real authenticated requests (SOCKS5 first), not repeated
unauthenticated guesses. Same-gateway protocol hints are single-flight, bound to
the front route, expire after 60 seconds and never cache an exit IP, password or
session identity. Authentication/front/checker failures are reported from the
original request without diagnostic redials. A row has a 15-second total network
deadline; an individual attempt is bounded to six seconds. Both the preview and saved inventory check at most
three rows concurrently, with progress and cancellation. Cancelling stops new
checks and waits for already-started requests; checking does not save or rotate.

The path is **browser/check → global front → profile exit → site**. No failed hop
falls back to direct. Without an exit, a local profile may use the enabled front
alone. With the front disabled, direct browsing still needs the profile's
explicit **Let this profile open without a proxy** permission.

In a team, proxies can be added by the owner, admins, and anyone who has
**Attach or detach a proxy, add new ones** in at least one project. Such a
person can change and delete the proxies they added, not a colleague's: other
people's profiles may be going out through those.

## 4. Team

The owner or an admin runs the team from **Users**.

### Inviting someone

1. **Users → Team → Invite**: email and role, then **Create invitation**.
2. A code appears. It is shown once, lasts 48 hours and works for one sign-up.
   Pass it on any way you like.
3. They install Fury and press **I have an invitation** on the first screen
   (or, if Fury is already running, **Settings → Team server → I have an
   invitation**), enter the code and choose their own password. You never see it.
4. In **Users** they are marked **waiting to be let in**. Press **Let them in** and
   tick the projects they need.
5. Before letting them in, check the **verification code**. Their Fury shows eight
   digits on the waiting screen; the **Let them in** dialog shows the digits it
   expects. Ask the person for theirs privately and tick **They told me this
   code** only if they match.

Step 4 is the easy one to miss. Until then they can sign in and see the team,
and open nothing.

Step 5 is what tells you who signed up. An invitation code works for whoever
types it first, so if it leaked, somebody else may be waiting under your
colleague's address. Then your colleague has no code at all ("the invitation
has already been used"). Do not let that person in: press **Remove** and send a
new invitation.

### Roles

| Role | Can |
|---|---|
| Owner | everything; one per team |
| Admin | invite, let in, create projects, give access; sees every project |
| Manager | work in the projects given, and give access inside them |
| Member | work only in what was given |

### Project access

A project is a folder of profiles and the unit of access: whoever has the
project has every profile in it. In **Users → Project access** pick the project, **Add from the
team**, tick the rights and **Grant access**. **Revoke** ends it at once.

### Project roles

When the same boxes have to be ticked for many people, make a role:
**Users → Roles → New role…**, a name and the rights. A role is picked
in the **Role:** field beside a person in a project, in **Add from the team**,
in the **Let them in** dialog, and when creating the invitation.

A role is linked: change its boxes and everybody on it changes at once. While
someone is on a role their boxes are locked; pick **by hand** to tick them
yourself. Deleting a role takes nothing from anybody: they keep the same
rights, just without the role.

The team role stays the ceiling: a member never gets "give access to others",
even if their project role has it. Owners and admins create and change roles.

### Giving one profile

**Access** on a profile's row (or tick several and **Give access…**). Your team
is listed under the address field; pick someone and tick:

- **Open it**
- **Change its settings**
- **See passwords and proxy credentials in the clear**. Without it the proxy still works for
  them; the password is just not shown.

A profile that lived only on your computer goes to the server on the way.
**Take back** in the same dialog revokes it. What others gave you is under
**Shared with me**.

Revoking closes access from then on. Cookies the person already opened on their
machine stay there; give live accounts only to people you would trust with the
accounts themselves.

Team Chromium startup checks the current rights and the exact launch lock again
before opening the browser. Without Cookie export permission, automation and
diagnostics are denied; ordinary startup passes the existing DevTools and data
export restrictions to the core and opens no debugging listener. If access or
the lock changes while startup is waiting, launch stops and keeps any existing
local recovery data. An updated reachable team server is required for this
check; an older or unavailable server does not grant full local permissions.
This does not erase data already cached on the member's machine. Firefox team
opening uses the same current-rights and exact-lock checks and requires both
Cookie export and secret-reveal permissions. Windows handoff between independent
clients preserves the business tab, authentication Cookies, LocalStorage and
IndexedDB. Firefox rejects launches requiring DevTools lock, data-export lock,
autofill-only secrets or erase-on-exit before downloading or replacing local
profile data. Those restrictions and Linux qualification remain open.

### One profile, one person at a time

A profile open on a colleague's machine shows who has it and where. Ask them to
close it; with the right permission there is also **Take over**, for when
somebody left it open and went home.

### Someone leaves

**Users → Team → Remove**. Their access ends at once and the team key is replaced, so
nothing new opens with their old copy. If a laptop with access is lost, use
**Replace the organisation key**.

### Sign-in security

The owner can require a second factor (an authenticator app code), allow
sign-in only from given addresses, and see the sign-in log and live sessions.
Details in [14, section 5a](14-team-server.md).

### Your own server

To keep the team's data off our server, run your own: one server and a
PostgreSQL database, step by step in [14](14-team-server.md). Profile data is
encrypted on your machines; the server, ours or yours, cannot read it.

## 5. Updating

This maintained build does not use upstream releases to replace its custom
features. **Settings → About** shows **Locally maintained build** until its
publisher configures a signed update channel; that state is not a claim of
being up to date. Use the maintainer's installer for manual updates and retain
your previous installer and a manual data backup.

With a signed channel, **Settings → About** lets you turn automatic checks on
or off immediately. When enabled, Fury checks at startup, when you switch it
on, and every six hours while it stays open. If saving fails, the choice lasts
in this window. Select **Retry saving preferences** before closing Fury.

**Check for updates** works even with automatic checks off. It also brings back
a release you postponed with **Later**. Close Settings to see the update bar.
Only **Update** starts installation.
Fury downloads the release, checks its signature, installs it and restarts. Profiles,
proxies and settings stay. Close open browser environments and cloud devices
first. Failed signature or signed-version verification keeps the current
application; it never opens an unverified installer link. Publisher setup is
documented in [the installation guide](15-install.md#publisher-configuration).

Sometimes the browser itself updates; Fury then shows **Update the browser**, a
separate download that leaves profiles alone.

### Choose a Chromium or Firefox engine

Open **Settings → Browser engines**. Each entry names its actual engine,
version, download size and archive SHA-256. Download it explicitly, or import
the matching official `.tar.xz` (Chromium) or `.zip` (Camoufox) archive. Installing
an engine does not change existing profiles or the current Chromium default.

For Firefox, create a **new local profile**, choose a desktop machine, and select
**Firefox · Camoufox 159.0-beta.43** under **General → Browser engine**. Save its
proxy as usual, then open, close and reopen it from the profile list. The profile
keeps its own Firefox cookies and web storage and uses the same proxy and front
proxy rules as other local profiles. Chromium and Firefox profile directories
are different formats; keep the original profile rather than changing its
engine family or pointing the other browser at its directory.

Each Firefox opening uses the profile's current proxy, language and managed
startup settings, including after receiving older team browser data. Other
custom browser preferences are retained. An incomplete Fury settings block
stops opening and keeps the original file. On Windows, a read-only or locked
preference file also stops opening. Release the file lock or restore write
access before retrying; an incomplete block needs correction in that existing
file.

Close Firefox with the environment's normal **Stop** action to retain its open
tabs with cookies and web storage. Reopening restores that environment's own
tabs; Fury's proof page opens only on its first launch. Explicit startup URLs
still open on every launch. Forced process termination or a machine crash is
separate from a normal close and does not promise automatic tab recovery.

For either engine, **Stop** first asks the browser to close and then checks its
process for up to ten seconds. A browser that exits during the final wait is
still a normal close. If the process remains alive and must be terminated,
Fury reports a cleanup failure rather than promising that its latest writes
were saved; do not blindly repeat the preceding import or data change.

Camoufox is optional, MPL-2.0-licensed, and downloaded separately from the desktop
installer. Its official x64 archives are about 1.3 GB. No Python, Node runtime,
subscription or paid feature unlock is required to use the installed engine.
The selected fixed version must also be installed on another machine before
that profile opens there. A missing or damaged engine blocks opening and shows
the repair action; it does not silently substitute Chromium or another version.

Firefox page actions, Cookie import/export, workflows and diagnostics use
**WebDriver BiDi**, not CDP. Automation launch results identify `engine: gecko`
and `automation_protocol: webdriver-bidi`; `bidi_endpoint` is the loopback
BiDi endpoint. `ws_endpoint` names the same protocol-specific socket and is not
a Chromium/Puppeteer CDP URL. Chromium keeps its existing CDP response.
Before opening Firefox for automation or a managed Cookie read, Fury clears
that profile's previous endpoint file. If another process holds it or the path
is invalid, the operation stops before starting Firefox. Close the tool holding
that profile's file and retry the action; **Websites & data → Refresh** retries a
Cookie read. Other running profiles keep their pages and Cookies. A normal
opening without automation does not need that endpoint file. Endpoint discovery
accepts only ordinary, unlinked files: at most 1,024 bytes for BiDi and five
bytes for the private native Quit port. A malformed, oversized or linked marker
does not become a usable endpoint; Fury does not follow it into another profile.

Chromium extensions and the Chromium window synchronizer retain their engine
boundary. Firefox encrypted team handoff uses the existing organisation keys and
launch lock with the permissions described above. Chromium package/folder
installation, Web Store installation and extension copies
exclude Firefox targets before writing. Mixed batches still process supported
Chromium targets independently. If an older version assigned a Chromium
extension to Firefox, open **Extensions & disk** or the editor's **Extensions**
tab and remove that assignment before reopening the environment.

For a stopped **local or team Firefox** environment, open **Extensions & disk** or the
editor's **Extensions** tab and choose **Add a signed .xpi…**. Review its native
ID, version, SHA256, declared licence, required/optional permissions, data
collection declarations and content script sites. An undeclared licence or
permission is shown explicitly. Cancel
to leave browser data untouched. Confirming briefly opens only the target
environment through its saved route, asks Firefox to verify and permanently
install the original archive, then closes it normally. The list is refreshed
from the native inventory; the package is never rewritten or given a Chromium
key. A package with signature metadata is still a candidate until Firefox
accepts it. A tampered update is rejected while the original extension stays.

Close an open target yourself before changing its extensions. **Remove** uses
Firefox's native uninstaller and verifies the saved result after normal close.
Other open environments keep running. A changed environment or installed
extension invalidates the preview; review it again. If an operation or normal
close is unconfirmed, inspect the actual environment before retrying. The
global Extensions section also lists these native installations; Chromium
login-state copying stays disabled for native Firefox IDs.

In the environment editor, **Mozilla Add-ons link, slug or native ID** accepts
an official Firefox Add-ons link, its slug, or its native extension ID. The
metadata and original XPI download use this environment's fixed proxy and
configured front proxy. Without a proxy, allow direct access first; a profile
using an unassigned proxy pool needs a fixed exit for this download. Fury checks
the public Mozilla metadata against the package ID, version, size and SHA256.
The existing review shows the official source and all declared permissions.
Confirmation installs those exact bytes without downloading again; cancellation
does not open the browser.

Team Firefox profiles use these same controls. The current server must confirm
View and Launch plus the existing unrestricted Firefox launch rights; installing
or removing also requires Edit environment. Requests for a stopped profile take
their own lease and release it when finished; a running profile's inventory uses
its existing lease and checks the current account again. Preview binds the reviewed bytes to the current actor,
profile configuration, encrypted session version and key generation, so another
client's saved session or a permission/key change requires fresh review. The
browser closes normally and Fury verifies the native result before uploading the
encrypted session. A colleague then receives the installation on their next pull.
The global Extensions page uses these same current server checks, not a cached
team Firefox inventory. Choosing local origin never grants access to team data.
A rejected update retains the original XPI and remote version. An unsent session
stays on this machine: open and close normally to complete the existing recovery
flow before another extension change. If Fury reports an unreadable or damaged
recovery marker (`core.sessionRecoveryInvalid`), opening and stopped-profile
extension changes are blocked without replacing the local session. Restore the
original marker from a trusted copy or repair its file access, then retry. Do not
delete the marker or guess its version. The same protection checks a team
Chromium destination before copying extension login state; other batch targets
can still succeed. Other running environments continue working.
Firefox copying and Linux qualification retain their separate acceptance.

For Chromium, **Extensions → Copy with login…** replaces the chosen extension
and its storage in each selected destination. Close the source and destination
environments first. Fury prepares the full copy before replacing existing files;
a read or publication error restores that destination's previous installation
and storage, and the batch names the failed environment. Other destinations can
still succeed. A copy without login data, available in the profile editor,
updates the extension while preserving any storage already in the destination.
If restoring files also fails, the error identifies the retained recovery
directory; keep it and resolve the file lock before manual recovery. This
rollback covers a reported copy failure, not an interrupted operating system.

Firefox uses native GPU capabilities and does not expose Chromium's
device-memory or NetworkInformation overrides. Machine-default reset preserves
the selected engine.
Firefox also respects system location access. When Windows location access is
disabled, a website can receive a denied result despite its own granted
permission and configured coordinates; that is not a passing location check.

## 6. AI assistants

**AI assistants**: Claude, Cursor and other assistants with MCP support can work
with your profiles, for example "open every profile tagged warm and check the
login held". **Connect** adds Fury to the assistant's settings. The assistant
and its account are yours; the local MCP connection itself sends no model request.

Use **AI assistants → External assistants → Local MCP connection → Test local connection** before
connecting a client. The check starts the local stdio MCP process and verifies
its handshake, protocol, tool catalog, ping and read-only Agent status. A passing
result displays Fury's version and the actual tool count. It opens no browser,
changes no assistant settings and sends no model request. A failed check leaves
the current workspace intact; fix the installation and retry.

For **Codex**, copy the command shown in the same screen and run it once in
PowerShell on Windows or a terminal on Linux, then reopen Codex. The command uses
`codex mcp add fury -- '<agent path>' mcp`; other configured servers are preserved.
Claude Desktop and Cursor retain their existing Connect / Disconnect buttons.
Removing a client configuration takes effect after restarting that client; it
is not an immediate permission revocation for a process already connected.

The local catalog keeps its 19 existing tools and adds four workflow tools:
`fury_list_workflows`, `fury_schedule_workflow`, `fury_task_status` and
`fury_task_control`, plus four website-tab tools, ordinary form fields, one-use
file authorizations and short network observations described below. Existing clients
keep the same tool names. Parameters are checked against
the advertised schema before an action: negative counts, wrong types, out-of-range
indices and unlisted fields produce a tool error, not an implicit default write.
Page element labels omit password, password-autofill and one-time-code values.
Visible page text and screenshots still contain what is on the website; review
the model client's data handling before using it on sensitive pages. No arbitrary
IPC, shell, saved-password or Cookie-export tool is exposed by this catalog.

### Bring your own model

Open **AI assistants → Model workspace → Add connection**. Enter a connection
name, Chat Completions compatible base URL, model name and optional API key.
Save, then use **Test model** to review and send only “Reply with OK.” to that
service. No model, endpoint or account is selected automatically. Plain HTTP
requires a literal loopback IP; other destinations require HTTPS and a separate
confirmation before saving. The service ignores inherited HTTP proxies and
refuses redirects. Browser routes and external MCP client settings stay separate.

Select the saved connection, write a message and choose any tools needed for
this request. Tools start unselected. **Review and send** shows the exact
destination, model, complete message and tool names before sending. Enter adds a
line; Ctrl+Enter or Cmd+Enter opens the same review. Cancelling keeps the input.
No page, screenshot, script or log is attached automatically. Responses are
displayed as text. Each tool call has its own review of the exact arguments and
sharing of its bounded result; cancelling makes no tool write.

**Stop task** prevents further model requests and tool dispatch; an already
issued action keeps its result. Editing or removing a connection revokes its
pending work. **Check this receipt** reads the same request after a lost reply or
window restart, without sending it again. A read error stops automatic polling.
Check partial or unknown results and actual application state before confirming
**New task**. An uncertain start can retry only the same confirmed request ID.
The local window retains only connection and request IDs between openings;
prompts and full conversation text are not saved to disk. After an Agent restart
the durable receipt remains available, with an explanation that conversation
text has left memory.

Keys use the system vault and encrypted configuration. The key editor clears
after save or cancel; reopening shows only whether a key exists. Leave a key
blank to keep it, or choose **Remove the saved key** when editing. Changing the
base URL clears the old key unless you supply a replacement. **Remove
connection** asks separately and leaves browser profiles and data in place.

For a script, open **Tasks → Workflows**, edit it and expand **Script repair**.
The panel uses your saved model connections. **Prepare script message** puts
the complete current language and source into an editable message; add the
problem to fix, then review the destination and full message before sending.
Collapsing the panel keeps its input while the editor remains open. No tools,
logs or credentials are attached to a repair request.

The model must return only a JSON object with a complete `source` string.
**Preview script changes** shows removed and added lines, including carriage
returns and final-newline changes. Malformed, truncated, oversized or unchanged
results do not replace code. Editing the language or source requires a matching
request before a replacement can be applied.

**Keep version and apply draft** asks separately, saves and retains the current
script in **Published versions**, then keeps the replacement as an untrusted
recovery draft. This does not execute it. After a restart use **Review and
recover** to reopen that draft; use **Published versions → Use as draft** to
restore the previous source. Save and review script trust separately before
running. If the 20-version limit or another save error stops application, the
original stays saved and the candidate diff remains in the open panel. Resolve
the reported error and review it before retrying.

The integration uses the desktop's existing protected local IPC, with these
methods; there are no new public HTTP routes or MCP tools:

| Method | Required input / result |
| --- | --- |
| `ai.connections.list` | `{}` → connection metadata and `has_key`; never the key |
| `ai.connections.save` | `id` UUID, `expected_revision` (0 for new), `name`, `base_url`, `model`; optional `key`, `clear_key`, `ack_remote`, `timeout_secs` (5–120, default 60). Returns a new revision. Changing the address clears the old key unless a replacement is supplied. |
| `ai.connections.remove` | `id`, `expected_revision`, `ack:true`; stops further requests and tool calls for that connection |
| `ai.connections.test` | Fresh UUIDv7 `request_id`, `connection_id`, `expected_revision`, `ack_send:true`; sends only “Reply with OK.” and returns a turn receipt |
| `ai.tools` | `{}` → the available, existing MCP schemas; no arbitrary IPC, shell, Cookie export, saved password, upload grant or diagnostic body tool |
| `ai.turn.start` | Fresh UUIDv7 `request_id`, `connection_id`, `expected_revision`, explicit `prompt`, `tools` name array (empty by default at the caller), `ack_send:true`; optional `max_tokens` (1–4096, default 1024) and `max_steps` (1–8, default 4) |
| `ai.turn.status` / `ai.turn.stop` | `request_id`; poll actual text/state or stop future work |
| `ai.turn.confirm` | `request_id`, exact `confirmation_id` from `pending`, `ack:true`; confirms the displayed tool and sharing its bounded result with this model |

Every tool waits for its own confirmation, including read-only tools. Start
confirmation covers only the submitted prompt and named tool subset; page text
or model output cannot extend that permission. An omitted field or additional
field is rejected. Preserve request and confirmation IDs after uncertain replies:
repeating the same input reads the existing receipt and never dispatches it again.
A changed request with the same ID is rejected. New request IDs must be no older
than 24 hours; receipts remain for 48 hours. At capacity, finish existing turns
or wait for retention rather than discarding deduplication records.

Turn states are `connecting`, `streaming`, `awaiting_confirmation`, `executing`,
`stopping`, `completed`, `failed`, `cancelled` and `unknown`. Inspect `finish`
(`length` means the response reached its token limit), `code`, `retry_after_secs`
and each tool receipt. A tool error or interruption can leave its result unknown;
check actual application state before starting another action. There is no
automatic retry. A stop during a tool waits for that tool's result; it does not
undo an already issued action. Changing/removing a connection invalidates pending
confirmations and further model requests.

Connection keys use the OS vault and are never returned. Conversation content is
kept only in bounded process memory; the database stores encrypted state, hashes
and tool receipts, without the prompt or full page content. After an Agent
restart, unfinished work becomes `unknown` and is not resumed automatically.
Receipts can survive while text is no longer retained. The caller must preview
the destination and submitted data before setting either confirmation flag.

### Work in several website tabs

Ask the assistant to list this environment's tabs with `fury_list_tabs`. It
returns stable `tab_id` values for that browser run, its selected tab and a
`run_id`. `fury_select_tab` selects a page for later read/click/type/screenshot
actions. Those page tools also accept an explicit `tab_id` with the same
`expected_run_id`; targeting one read does not change the selected page.

`fury_open_tab` opens a website without replacing an existing page. Include the
current `expected_run_id` and a fresh UUID `request_id`. An uncertain response
must be retried with exactly that identifier and arguments. `ready` means its
page loaded; `load_failed`, `not_ready` or `creation_unconfirmed` require reading
the current list and inspecting the result, not issuing another creation request.
The run retains up to 200 creation receipts without silent eviction. A replay
returns the original receipt, not proof that the tab is still present or selected.

Closing uses `fury_close_tab` with the exact page, current run and explicit
`confirmed: true` after your confirmation. It keeps the last website tab. To
stop the whole environment, use the separate stop action. Other environments
remain open, and disconnecting an assistant never closes its browsers.

If you close the selected tab in the browser, automation reports it missing
instead of switching to another page. Read the list and select the intended tab.
Restarting an environment invalidates old run identifiers. These operations
require an already automation-enabled local browser and manage top-level website
tabs only; they do not add team, file-upload, browser-settings or Cookie access.
Firefox uses native BiDi here, not a Playwright endpoint. Tab-list URLs omit
userinfo, query strings and fragments; website titles and content remain visible.

### Understand a slow or failing website

Ask, for example, “Observe the network in this environment's orders tab for two
seconds; do not reload it or change the proxy.” The assistant uses
`fury_read_network` with the exact current environment, run and tab from
`fury_list_tabs`. It observes for 0.5–5 seconds (default two), without navigation,
cache clearing, proxy changes or opening another browser. An ordinary browser
without automation stays open; diagnostics do not silently restart it.

The result groups destination website **origins**, method/resource categories,
HTTP status and counts. These origins identify websites and are shared with the
assistant's model provider. URL paths, queries, fragments, request/response
headers, Cookie values, bodies and raw error messages are not returned.

- **Completed** includes HTTP errors such as 403 or 503: a response arrived,
  not proof that the page succeeded.
- **Failed** is the browser's fetch/transport error; it alone does not prove
  which proxy, provider, DNS, certificate or website caused the failure.
  Firefox's native errors may also include cancellation; Chromium lists
  cancellation separately.
- **In flight** means the request had not finished when observation ended,
  not that a timeout was diagnosed.
- **No activity** is no new request in this window, not a connectivity pass.
- **Limited** means the 1000-request limit stopped collection; counts are partial.

Only requests started during the observation in that top-level page are included.
Earlier requests, child frames, workers and other tabs/environments are excluded.
This sample covers HTTP(S) requests, not WebSocket frames, DNS records or a full
HAR capture.
Repeat explicitly for another observation, not to replay an old buffer. If the
tab closes, read the current list; diagnostics never switch to a different page.
Console contents and HAR each require a separate desktop authorization as
described below. Neither this network sample nor HAR is full browser tracing.

### Authorize a short console observation

Open **AI assistants → External assistants** and choose the exact running local
environment and top-level website tab. In the console section, review the risk
that website logs may contain account data and will go to your assistant's
model provider. Confirm and create a one-time authorization; copy only its UUID.
The assistant uses `fury_read_console` with that grant, the exact environment,
run and tab, a fresh UUID request identifier, and an optional 500–5000 ms duration
(default 2000 ms). A tool request does not create or renew your authorization.

Each grant lasts five minutes and is consumed once. Revoke unused grants from
the same panel. After an uncertain response, preserve the grant, request UUID,
target and duration to read the original receipt. Changing the duration under
the same UUID is rejected; omitting it and specifying 2000 ms are equivalent.
Revocation does not retrieve output already shared with the assistant.

Closing the assistant or cancelling its wait does not undo a consumed grant.
A Firefox observation that has started still finishes its bounded window and
removes its own subscription. Preserve the original request UUID and duration
to recover its receipt; an unknown receipt never starts another observation.

Known secret assignments, authentication schemes and credential-bearing URLs
are redacted; spaced headers or structured entries may be hidden in full.
Unrecognized secrets can remain, so only authorize a page whose output you are
willing to share. Text is limited to 4096 UTF-8 bytes per entry, 100000 bytes in
total and 200 entries. **Limited** means incomplete output; **No activity** means
no log was observed, not a healthy page. `text_bytes` measures UTF-8 bytes and
`count` measures characters. A result of **Unknown** requires inspecting the
exact tab before another grant, not blindly repeating a read with a new UUID.
Collection removes only its own listener and leaves the browser, selected tab
and other page/Cookie consumers running.

### Authorize one HAR capture

In the same **AI assistants → External assistants** panel, select the exact
environment and top-level tab. For each HAR authorization choose request
headers, response headers, request body and/or response body; all four start
unchecked and reset after authorization. The complete URL, including path and
query values, is always included. Review the warning that selected data can
contain secrets and goes to the assistant's model provider, then explicitly
confirm this capture and copy only its grant UUID.

The assistant consumes it with `fury_read_har`, the exact environment/run/tab and
a fresh UUID request identifier. It cannot add fields or extend your chosen
duration. Grants expire in five minutes and are single-use; revoke an unused
grant in the panel. Preserve all arguments and the request UUID after an
uncertain reply. A replay returns the same receipt, not another capture.

Closing a client does not cancel the server capture or revoke its grant.
A started Firefox capture also retains cleanup ownership if its server-side
waiter is cancelled. An interrupted request remains consumed even when its
receipt is unknown; inspect the exact tab before explicitly authorizing another
capture. Protocol failures can still leave cleanup unconfirmed.

Capture lasts 500–5000 ms, includes up to 1000 requests, up to 64 KiB per body,
32 requests with bodies and 2 MiB total. **Partial**, **truncated** or **omitted**
means data is missing; do not treat it as a complete archive. Fury keeps the
result only in run-local memory, not a HAR file. It watches only this top-level
tab without navigation, cache clearing, proxy changes or request interception.
Unsupported body collection reports a capability error. Unknown cleanup needs
inspection; an explicit environment restart releases run-local state when
cleanup remains uncertain. Do not restart an existing user browser implicitly.

### Fill an ordinary form accurately

Ask the assistant to read the intended tab, then use `fury_set_form_field` with
that read's exact tab, run, `snapshot_id` and element number. Each field lists
its supported `form.actions`: replace ordinary text (`fill`, empty text clears),
choose native dropdown values (`select`) or set a checkbox/radio state (`check`).
Multiple-choice dropdowns accept several enabled values or an empty array;
radio buttons are selected with `checked: true`. A repeated matching state is
`unchanged`, not another toggle or input event.

`applied` confirms immediate DOM readback, not that a form was submitted or a
server saved it. Site handlers that rewrite or replace the field report
`unverified`; inspect the current page before any further action. A changed
document, field structure or newer page read invalidates old snapshots instead
of applying a stale element number. Standard DOM input/change events are used,
not events claimed to be human-trusted. `fury_type` retains its existing append
and keyboard behavior for older integrations.

This tool never submits, reads back entered values or accesses files, password,
OTP or payment fields. Disabled/read-only fields, custom widgets, frames and
shadow-tree controls have no new authority. Complete sign-in and payment in the
browser; a consequential submit still requires your separate confirmation.

### Authorize one file for a website

Open **AI assistants → External assistants → One-time website file access**. Choose the running local
environment, its exact website tab and file field. Review the immediate upload
warning, tick the confirmation and choose one file in the operating system's
file chooser (up to 20 MiB). Cancelling creates no authorization. Copy only the
authorization code to your assistant; do not send it a local filesystem path.

The authorization lasts five minutes. The assistant consumes it once using
`fury_use_upload_grant` for that exact tab/run and keeps the same UUID request
identifier for any uncertain retry. A replay reads the original receipt without
selecting the file again. **File selected** is not proof that the website saved
it; check the actual website result. The website may read or upload the file as
soon as it is selected, before you press Submit.

**Revoke authorization** stops unused access. It does not retrieve content the
website already received. File changes, navigation, replaced fields and browser
restarts require a new explicit authorization. Each environment run retains up
to 20 receipts. An unused private file snapshot is removed on expiry or revoke;
a consumed snapshot remains until that environment run ends so a website can
finish reading the selected file. Original files remain unchanged. Closing Fury's
management window while browsers continue running does not end their lifecycle.

### Run an existing workflow from an MCP client

1. Publish a workflow in **Tasks → Workflows**. Review and trust script source and
   its interpreter there; MCP never grants trust or uploads code.
2. List its published version with `fury_list_workflows`. Source, notes, input
   defaults and stored credentials are not returned. Secret-input workflows and
   credential-using scripts stay in the desktop editor.
3. Confirm the exact version, environments and schedule. Pass a fresh UUID
   `request_id`, `confirmed: true`, and ordinary input values as an `inputs_json`
   JSON object to `fury_schedule_workflow`. Once and interval schedules need an
   explicit UTC `start_at_ms`; daily schedules follow the profile's timezone;
   on-open schedules wait for a new explicit local Chromium launch and preserve
   that user's browser. Busy environments are never taken over.
4. Read actual results with `fury_task_status`; acceptance alone is not completion.
   After an uncertain response, query the same request id or repeat the identical
   request. Changed arguments under that id are rejected instead of duplicated.
5. Pause, resume or cancel through `fury_task_control`, with confirmation and the
   latest displayed revision. A stale revision changes nothing. Cancellation is
   a request; read back the terminal run state. The same tasks appear in the
   desktop task center. Code trust is checked again by the original executor.

## 7. Common questions

### Back up or restore this workspace

In local mode, open **Settings → Data → Local backup & recovery**.

1. Close running environments, choose **Create backup** and a backup folder,
   then enter and confirm a recovery passphrase of at least 8 characters and
   at most 4096 UTF-8 bytes. Some characters use several bytes. Review the
   folder before starting. Fury fills it from the most recent backup when
   available and keeps your selection if you cancel the folder picker.
   **Start backup** creates and verifies one encrypted `.furybackup` file.
2. Keep the passphrase separately. **Verify backup** reads the whole file and
   checks its authentication and file inventory without changing workspace data.
3. **Restore a copy** asks for the backup, passphrase, parent folder and a new
   copy name. An existing destination is preserved. When recovery finishes,
   **Open independent copy** opens a separate Fury window for that workspace.

If the new copy reports that preference recovery is pending, check free space
and local storage permissions. Reopen the copy before changing settings. Closing
the warning leaves the retry pending, and a retry can replace later edits.

If Fury reports that it could not read local preferences, the backup has not
started. Once local storage is available again, select **Start backup** to retry.

If the file was verified but Fury could not add it to **Recent backups**, keep
its path. Choose that file directly in **Verify backup** or **Restore a copy**.
**Refresh status** reloads the saved list without adding missing entries.

If Fury says it could not save the task status, check free space and write
permissions. Select **Refresh status** before restarting Fury. This retries saving
the result without repeating the operation. If you restart while the warning is
visible, the task may appear interrupted. If Fury says the task never started,
start it again after fixing the storage problem.

The backup includes local projects, environments, proxy credentials, account
storage and portable Cookies. It also saves the theme, language, time display,
automatic check preference, proxy sort and local workspace views and columns.
Browser engines, caches and logs are excluded. Install matching engine versions
in the restored copy.
Team sign-ins and organisation keys are not transferred. Browser passwords
encrypted by the operating system need separate checking on another machine.

An older profile sort is imported only when local workspace preferences are
absent. Team views stay separate.

- If local storage is unavailable, select **Retry reading preferences** when
  access returns. Wait for your settings to load before making changes.
- If a write fails, keep the window open, free local storage and select
  **Retry saving preferences** to save your latest changes.
- If only a view’s group settings are damaged, choose
  **Save recovered group preferences**. Applying that view keeps the current
  group order and collapsed branches. Filters, columns and favorites are kept.
- For invalid workspace data, **Reset workspace preferences** clears saved
  views, favorites and display settings in this workspace. Profiles are kept.

Recovery preserves the current workspace. The new copy starts with API access
disabled, old API tokens revoked and scheduled tasks paused; review its routes,
engines and accounts before enabling them. A wrong passphrase or damaged file
leaves the source and existing destination unchanged.

The operation can continue after leaving Settings. If progress stops updating
and an error appears, select **Refresh status**. Fury checks the current job
and resumes progress updates without starting a second operation. The job can
finish even while the recent backup list is unavailable. **Cancel operation** stops
unfinished work and cleans up its staging files. Restart-interrupted work is
reported and never replayed automatically. Backups are manual; no schedule or
automatic file deletion is enabled.
The workspace recovery passphrase is separate from a team account's recovery key.

**A new profile will not save.** It is probably being made "In the team", which
needs a proxy. Pick one, or choose "On this computer".

**No import from GoLogin and others.** Open a project on this computer, or
none; team projects have no import. Before 0.3.1 the buttons were hidden on any
app connected to a server: update.

**Fury stays in the Dock "running in background" after quitting.** That was the
background service kept up for open profiles. From 0.3.3 Fury quits fully when
no profile is open; with profiles open, the service stays until the last one
closes.

**On a Mac, Fury takes gigabytes: each profile has its own 300 MB app.** That
size is on paper only. Each profile gets its own copy of the browser named after
it, because the Dock shows the app's name, and without it every profile would say
"Fury". The copy is an APFS clone: it shares the disk blocks of the installed
browser and writes nothing. Finder and `du` count every clone at full size, so
40 profiles show as 13 GB while the free space on the disk barely moves.
Measured: five clones of the 326 MB core took 0 MB of free space, one ordinary
copy took 325 MB. The clones live in
`~/Library/Application Support/Fury/dock.noindex`, are made on each launch and
deleted when the profile closes, so only open profiles have one. Since 0.6.5:
before that a copy stayed for every profile ever opened, and Finder's "Open With"
listed each of them as a separate Fury; the agent clears those out when it starts.
What really takes space is the `profiles` folder: cookies, cache, history.

**Forgot the team account password.** Choose **Forgot password?** and use your
saved recovery key. After the second verification step, set a new password and
save the new recovery key. Without a saved key, ask a current owner or admin to
invite another address and grant access again; retain the original account and
data while arranging the handoff.

**Windows says "Windows protected your PC".** The installer is not yet signed
with a Microsoft certificate. **More info → Run anyway**.

**Found a bug or have an idea.** Open an
[issue on GitHub](https://github.com/furyteamtop/fury-antidetect-browser/issues/new):
one problem per issue, with a screenshot and the Fury version
(**Settings → About**).

## Organizing environments in nested business groups

Open a project and use **Business groups → +** to create a top-level group.
A group's **··· → New subgroup** adds a child; the hierarchy can have up to five
levels. Group names remain unique within the project. New-environment and
**Move selected to group…** selectors show the full path, so identically named
projects or a truncated sidebar label do not select a different destination.

To use the keyboard, focus the group's **···** button, press Enter, then Tab
to the action you want. Esc closes the menu and returns focus to **···**. In
the delete confirmation, Esc cancels deletion. Press Esc again to close the
menu. After you save or cancel a group edit, focus returns to the button that
opened the form. If the group was deleted or its branch is hidden, focus moves
to **All groups**. You can keep using the menu while the list refreshes.

Selecting a parent shows its own environments and those in its subgroups,
without duplicates. The sidebar count includes that subtree; each table section
shows only its direct environments. Collapsing a branch hides its subgroups in
the sidebar. Collapsing a table section hides its rows and clears the selection.
The two settings are saved independently. To fold or reopen a section from the
keyboard, focus its collapse or expand button and press Enter. Focus stays on
that button. **Select all** includes every matching environment in expanded
sections, even those below the screen. Changing the filter clears the selection.
These display choices are personal.

To move environments, select up to 1,000 in one project. Choose
**Move selected to group…**, check the source and destination for each row, then choose
**Confirm move**. If the preview is out of date, choose **Refresh and review**
and check the new assignments before confirming again. For a large selection,
focus the preview table and press Home or End to reach the first or last row.
Ctrl+Home and Ctrl+End also work. Press Tab to reach **Close**, then Enter to
leave the preview without changing any assignments.

Keep the result open to **Restore original groups**. This appends moved rows to
the end of each original group's manual order. If a restore stops partway, check
which rows were restored. Later group edits block undo even after a refresh.
Closing the result ends this undo option.

**··· → Move business group** chooses a new parent or **Top level**. Review the
destination and confirm; cancel leaves the hierarchy unchanged. Subgroups move
with their parent. Moving into a descendant or beyond five levels is rejected.
Groups stay within their project; moving one never changes project permissions,
environment fingerprints, proxy assignments or browser data.

Choose ascending **Manual order** to reorder siblings using the table handles,
arrow buttons or ↑ / ↓ / Home / End. The saved order is shared. Cross-level
dragging is not a way to change a parent; use the reviewed move action instead.
If another editor changes the groups, your draft stays open. Read the latest
groups, review the destination and save again rather than overwriting their work.

Deleting a group deletes only that group: its direct environments become
ungrouped, and its direct subgroups become top-level groups with their own
descendants and environments intact. The confirmation explains this before
deletion. Full encrypted local backup and restore retain the hierarchy, member
assignments and order. A team service needs migration **0028** before using
nested groups; deploying that migration is separate from updating this source.

## Environment health and the fixed local baseline

Open **Environment health** from an environment row. When the environment is
closed, explicitly enable health access for that launch, start it, then choose
**Run health check**. The check uses a separate diagnostic tab and preserves
existing business tabs. Optional DNS, IPv6 and STUN services remain opt-in.

**Stable-field history** compares the already observed navigator, fixed
screen and timezone fields with a fixed local baseline. The first complete
observation that matches the launch configuration records a starting point;
it is not yet a historical match. A later match applies to the same identity,
configuration and browser version. Field changes list field names. Missing
evidence, version changes and configuration changes explain why a match is not
claimed. Regenerating the identity or changing engine family starts a new
generation only after a complete matching observation. These observations do
not guarantee how a website will identify the browser.

The baseline stores field digests, version and collection metadata in the
existing encrypted local history. It survives cancellation, failed checks,
browser or Agent restarts and the twenty-report history limit. Anomalies do not
replace it. A new computer without this local history starts with a first
observation; that alone does not verify a two-computer migration.

The same row action shows **Last:** with the latest stable-field observation
stored on this computer. Hover or focus the action for its collection time,
report state and explanation; open it to review the original report. First,
match, changed, version/settings changed and incomplete results are distinct.
Cancelled, interrupted, older reports without a stable-field check and missing
history never appear as a match. This is a historical observation, including
after editing an environment; explicitly run another check for fresh evidence.
Visible rows refresh every 30 seconds and immediately after closing the report.
Reading these summaries does not start browsers or collect new browser evidence.

In **History**, **Clear history** asks separately before clearing this
environment's local reports and fixed baseline. Cancel preserves both. After
confirmation the next manual check records a new first observation. Browser
data, login state and other environments are preserved. Copying a report
includes the displayed conclusions and field names, not raw probe data or
service credentials.

## Switching between environments

In the native manager, **Start and switch** opens an environment using its
existing proxy, core version and team permissions. For an environment already
running here, **Switch** brings its existing browser window forward; it does
not stop the previous environment, open another copy, change its fingerprint,
or replace its cookies and pages. Use the separate **Stop** button to close
only the selected environment normally.

Press **Ctrl+K** (or **Cmd+K** on macOS) to search the command palette. Profile
results use the same start/switch action and show favorites, recent use and
available project/group/proxy context. Recent use is recorded after confirmed
window activation, not after a failed launch or an unconfirmed focus request.
Workspace preferences remain separate for each server, organization and user.

The manager checks the operating system's actual active window. If Windows
keeps focus on another application, the environment remains running and the
message asks you to select its taskbar window. Linux activation is verified
under X11; a Wayland session without a supported activation token reports that
manual window selection is needed. Headless runs remain headless. A workspace
change, expired team lease or revoked launch permission rejects the switch
without closing another environment. Native activation never opens a CDP
port or grants cookie-export permission.

The browser-only development interface still obtains a server lease rather
than opening a local browser. Its message states that distinction. Generating
a new fingerprint remains a separate, explicitly confirmed advanced operation;
it is not an environment-switch action.

## Regenerating an identity

Open an existing environment's **Edit → Advanced → Regenerate fingerprint**.
The operation uses its **saved** configuration; save other editor changes first.
Choose **Create a new identity copy** to keep the original environment intact.
The copy retains the device model and core version, starts in the original
project's Ungrouped section, and has no cookies, website storage, browsing
history, saved login credentials or active proxy lease. Choose explicitly
whether to retain its proxy/pool binding, timezone/languages, startup URLs and
notes/tags. A copied pool binding obtains its own lease when launched.

For Chromium, **Replace this environment's fingerprint** previews the changed
noise streams separately from unchanged settings. It keeps the proxy, project,
group, cookies and website storage. Confirm the association warning before
applying: a new fingerprint is not a guarantee that a website will treat the
account as unrelated. Running environments must be stopped normally first;
the operation never closes them automatically or takes another user's lease.

Completed replacements have a configuration recovery point. The latest twenty
completed operations are retained. Open **Configuration recovery points** to
restore a replacement while its saved configuration still matches. Later edits
block restoration rather than being overwritten. Restoration does not undo a
website's observations or changes to cookies and website data.

**Firefox/Camoufox 159:** clean identity copies are supported. This core uses
native randomization rather than Fury's deterministic canvas/audio seeds;
restoring an old seed does not restore the original observed canvas. Replacement
and restoration of that original identity are therefore unavailable, with an
explanation in the panel. This remains a tracked engine capability gap.

For a local Chromium or Firefox environment, **Erase browser data and create a
new identity** is a separate irreversible action. Stop the browser normally,
preview the affected file count, bytes and pending Cookie state, then tick its
own confirmation and press **Permanently erase data and change identity**.
Leaving the preview preserves the data. This removes the entire browser data
directory, including Cookie/login state, history, browser bookmarks/passwords,
extensions and site storage/cache, plus that environment's core-recovery copies,
pending Cookies, old Cookie receipts and recovery Cookie key. It creates no data
recovery point. Separate exports, manual backups and team conflict copies remain.

The environment ID/name, project/group, device/core configuration, proxy/pool
binding, Fury credential vault, languages, startup URLs, tasks and managed bookmark
sets remain. Startup URLs and managed bookmarks may produce content again on the
next launch. A new seed is not a promise that a website accepts the new identity.
Team resets are not included. This action also works for Firefox's new random
identity; it does not enable deterministic replacement or restoration.

If deletion is interrupted, normal browser operations stay blocked across Agent
restarts. Reopen this panel, use **Check operation result** when offered, review
the interrupted operation, then give its separate confirmation again to
**Continue the confirmed reset**. A completed operation only returns its saved
receipt when repeated; it does not erase data created by a later browser run.

Previews expire after thirty minutes. Each confirmation has one saved receipt;
double-clicking does not apply a second change. If the connection is lost, use
**Check operation result** before preparing another change. Team operations
require current View and Edit fingerprint permissions; a copy also requires
Create profile. These permissions do not grant Cookie export or debugger access.


## Websites and retained activity

Select one environment, open **Websites & data → Visited websites**, choose
7/30/90 days or all retained records, and click **Read website records**.
Reading does not start/stop browsers, navigate sites or change their data.

**Visited websites**, **Retained visits** and **Currently open** are different
views of the same two-minute snapshot. Website totals count native retained
visits, not startup URLs or currently open tabs. Select an exact host for its
record pages, or search that host in the existing Cookie manager. Cookie search
is not a precise deletion/cleanup scope. The previous Cookie manager and
import/export actions remain in this same dialog.

Press **Tab** until the records table is focused, then use **Home** or **End**
to jump to the first or last record on that page. **Previous page** and
**Next page** start at the first record of the new page. When a pagination
button becomes unavailable, focus moves to the other direction.

Addresses hide query strings, fragments and embedded credentials by default.
**Show full addresses** reveals query strings and fragments on the current
page only. **Hide full addresses** restores the masked page immediately, even
when the service is offline. Moving to another page or view hides the details
as soon as you start the action. They stay hidden if the request fails.
When the snapshot expires, the addresses are masked again. Select **Read again**
to refresh the records. Embedded credentials and local or inline document
contents stay hidden throughout.

A history record shows that a navigation occurred. It does not prove a successful
load or login. Cleared, unrecorded and private browsing activity can be absent.

The reader observes committed native History/places.sqlite records, including
readable WAL data. A running browser may hold an exclusive history lock: its
history count is then **Not confirmed**, not zero. Current tabs are observed
separately when an existing managed connection is available. Stop the browser
normally in the environment list and read again for retained history; this
panel does not force-close it or open a debugger port.

Results are projected into bounded memory for two minutes (four views maximum,
64 MiB per projection, two concurrent scans); they do not create a permanent
history archive or database copy. Close the view to release it. Larger histories
need a shorter range rather than silent truncation. Team environments must be
running under the current local lease and require View, Launch and Read site
activity. Cookie export permission alone does not grant history access.
The opt-in local HTTP API also exposes the same activity snapshots with an
explicit `sites:read` grant. Its snapshots belong to that Token and browser
run, not to another Token or the desktop session. Team activity remains on
the existing authenticated desktop transport.


## Previewing and importing cookies

Select one environment and open **Websites & data → Import / export**.
Paste the input or choose a UTF-8 JSON/text file. The file extension does not
choose the parser. CDP/Puppeteer arrays, Cookie-Editor objects, a `cookies`
wrapper, Netscape cookies.txt (including `#HttpOnly_`) and Cookie headers are
recognized by one shared parser; CSV account imports use that same parser.

Click **Preview import**. Header pairs require an explicit HTTP(S) target.
They become session cookies for that exact host and `/` path. Fury does not
invent a one-year expiry, parent domain, HttpOnly flag or successful login.
Missing targets stay expanded so they can be completed. Valid input collapses
into a compact review; expand **Input and target website** to edit it.

The review shows ready, missing-target, incompatible, superseded and invalid
records, their source positions and whether a matching key will be updated.
Cookie values are not displayed in review rows. For repeated exact keys, only
the last valid record is selected; different paths and partitions stay distinct.
Input is bounded to 10 MiB / 10,000 records and review pages contain 100 rows.
Explicit exclusions persist when paging. A signed preview lasts ten minutes;
paging keeps its original observation while confirmation rechecks actual data.

Review the selection and tick its explicit confirmation, then click
**Import N records**. Writes use batches of 25 and read actual browser data
back after each batch and at completion. Cancel stops later batches, not writes
already sent. Results distinguish verified, not applied, unconfirmed and not
sent records, and offer **Check current cookies**. A changed input/browser jar,
permission or engine requires a new preview; uncertain outcomes are not
silently retried. Existing unrelated cookies are never cleared to make room.
The conservative safety limits are 150 records per registrable domain and
3,000 total; select a smaller subset when the preview warns about capacity.

Import and export now have separate controls within the same panel. Export
uses its own explicit scope preview and sensitive-data confirmation described
below; reading or importing never automatically copies login data.

**Engine and partition boundaries:** local Chromium and Camoufox 159 support
this review and verified import. Portable input uses Firefox's default store;
input carrying native Firefox provenance retains its container, first-party
domain and top-level partition. Unsupported or unknown provenance stays
incompatible. Combined first-party isolation and CHIPS records remain read-only;
they are not flattened into the default store. Firefox team opening also checks
the current export and secret-reveal rights. Windows team next-start import
preserves the selected default-store, container, FPI and supported CHIPS
identities; combined FPI+CHIPS and Linux team qualification retain their
separate requirements.


## Exporting a precise Cookie range

Select Cookie rows and use **Export N selected**, or open **Import / export →
Export cookies**. Choose the selected exact records, an explicit HTTP(S)
website origin, or the whole environment. A website includes applicable
host-only/shared parent-domain cookies and partitions owned by its schemeful
registrable site, including third-party domains. Partitions of other top-level
sites are excluded. A website is not a fuzzy text search or every subdomain.

Click **Review export**. The ten-minute preview shows counts, up to twenty
domain summaries, shared-parent records and third-party partitions without
revealing values. JSON preserves the browser fields. Netscape and Cookie
headers are blocked when the selected records have attributes the format would
lose, such as SameSite, partitions or source policies. Headers also require an
explicit site and unambiguous names/paths/session attributes. This conservative
check does not silently flatten data to make another format available.

Confirm the exact sensitive-data count and choose **Save file…**. The ordinary
path uses the system save dialog and its overwrite confirmation. Cancelling
writes no file. Cookie contents are re-read and the actor, scope, format,
expiry, current lease and collection revision are verified again before a
private same-directory temporary file is written, synced and atomically
replaces the selected destination. A failed write preserves the previous file;
no browser Cookie is changed. A changed environment requires a fresh preview,
not an automatic retry.

The normal save does not send Cookie contents back to the WebView. **Advanced:
show contents** is an explicit separate action, limited to 1 MiB; larger
exports use Save file. Copying is also explicit. Contents disappear when the
format/range changes, permission is revoked or this view is left. These are
plaintext login credentials, not an encrypted backup. Keep them private.

With the qualified native Cookie service, local Camoufox 159 JSON exports
preserve Firefox container, first-party and top-level partition identities.
Netscape and headers remain blocked when they would lose those fields. An
incomplete raw BiDi default-context observation does not enable an
entire-environment export. Windows and Linux native validation and outstanding
observations are recorded in the
[environment workspace plan](project/ENVIRONMENT_WORKSPACE.md), §§40.4–40.5.

## Local API: groups, cookies, visited sites and cleanup

Open **Settings → Local API**, enable the loopback listener, and create a
named Token with only the grants your script needs. The eight new workspace
grants start unchecked. Existing Tokens, including old wildcard Tokens, do
not gain them automatically. The complete request schemas and errors are in
[OpenAPI](api/openapi-v1.yaml); the service listens only on this computer,
rejects browser `Origin` headers and does not accept team-session credentials.

| What the script does | Grant | Endpoint under `/v1` |
| --- | --- | --- |
| Read business groups and stable order | `profile-groups:read` | `GET /profile-groups` |
| Create, rename, delete or reorder groups | `profile-groups:write` | `POST /profile-groups` |
| Move/reorder environments within groups | Above plus `profiles:write` | Same versioned group command |
| Switch to an already running environment | `profiles:focus` | `POST /profiles/{id}/focus` |
| Read Cookie names, flags and revision, not values | `cookies:read` | `GET /profiles/{id}/cookies` |
| Explicitly reveal values or preview/read an export | `cookies:export` | Cookie endpoint with `reveal=true` or typed POST command |
| Preview imports, import/edit/delete Cookies | `cookies:write` | `POST /profiles/{id}/cookies` |
| Read retained visited sites and current tabs | `sites:read` | `POST /profiles/{id}/sites` |
| Preview/confirm exact site-data removal | `sites:clear` | `POST /profiles/{id}/site-cleanups` |

Cookie POST bodies use `{"operation": {...}}`; optional `request_id` is a
client-generated UUID for progress/cancellation. Group changes use
`{"edit":{"expected_revision":REVISION,"change":{...}}}`. Keep the revision,
Cookie target/revision and preview Token exactly as received. A changed
snapshot means read a fresh preview, not retry with an invented version.

**Read without opening another browser.** GET never starts a closed environment.
Cookie POST also defaults to `start_if_closed:false`. Explicitly setting it to
true additionally requires `profiles:start`; normal proxy checks and launch
ownership apply, and the operation closes only the temporary browser it
actually opened. An existing browser stays open. Site history reads do not
start environments; current tabs require an already running managed connection.

**Preview, then confirm.** Send `site_plan` with the exact HTTP(S) origin and
selected data types. Review the counts and any unavailable type. Submit
`site_apply` with unchanged input, the returned Token and `ack:true`. Chromium
supports its verified scoped Cookie/LocalStorage/IndexedDB/CacheStorage types;
Firefox supports verified first-party LocalStorage/IndexedDB only. Offline
CacheStorage is not HTTP network cache. Unknown Firefox partitions and
auto-increment stores stay guarded rather than displaying a false success.
No command falls back to clearing the entire environment.

**HTTP network cache is a separate, optional type.** The cleanup surface accepts
`{"operation":{"action":"site_capabilities"}}` to check the running environment;
this read-only request never opens a closed environment, even when
`start_if_closed:true` is supplied. With `http_cache:true`, the same signed
`site_plan`/`site_apply` flow uses Fury's built-in, source-verified helper. An
unqualified core or missing helper keeps this type disabled; other supported
types remain available. Close normally and reopen only when the service asks
for it—no page is silently closed, navigated or restarted.

The network-cache result is `submitted`, meaning the exact first-party cleanup
request completed. Its `before` and `remaining` are `null`: no exact per-site
count/readback API exists, and a completed request is not a claim of an empty
cache. Other origins, ports and third-party partitions stay outside this scope.
The currently qualified Linux build is separate from the installed Windows
core; an unsupported Windows/Firefox build is not silently treated as qualified.

**Handle repeats and cancellation explicitly.** Group changes, focus and
irreversible Cookie/cleanup commands require `Idempotency-Key`. The same key
and payload read the known response; a different payload conflicts, and work
already in progress is not dispatched twice. The original native `request_id`
receipt also prevents a disconnected write from being blindly replayed.
`GET /profiles/{id}/cookies/operation?request_id=UUID` reports this Token's
progress; POST to that path with `{"request_id":"UUID"}` requests cancellation
only of work not yet dispatched. Other Tokens and desktop requests are not
controllable with the same UUID.

**Keep sensitive reads out of receipts.** Exported Cookie contents and activity
results are not written to durable HTTP replay storage, even when an
Idempotency-Key is supplied. Activity URLs remain query/fragment-masked unless
the page command explicitly uses `full_url:true`. Native Token permissions and
expiry/revocation are rechecked during work and before releasing sensitive
results. Cookie writes never return values; request a separate authorized read.
Revocation during a write stops unsubmitted steps; a write already dispatched
may remain applied even when its response is withheld. Inspect current state
before issuing a different request key.
The existing HTTP request limit is 1 MiB, smaller than the desktop file-import
limit. An unconfirmed/partial result calls for inspection, not an automatic
repeat. These endpoints do not include the AdsPower compatibility surface or
Firefox capabilities still under development.

## Local API: AdsPower-shaped compatibility

In **Settings → Local API**, enable the separate **AdsPower compatibility API**
(default `http://127.0.0.1:50325`, no `/v1` suffix). Both listeners start off;
changing one never enables the other or changes the system proxy. Set different
ports when both are enabled. A port already in use shows a listener error.
Create a named scoped Token, then use **Test a connection** to check either saved
listener. The test Token is cleared immediately afterward, never retained in
settings or sent off this computer. It needs `status:read`. Reopening settings
reads back the saved ports, switches and actual listener state.

All requests require `Authorization: Bearer TOKEN`. Keep Tokens out of query
strings. The same expiry/revocation controls apply on both listeners. Responses
use `{"code":0,"msg":"success","data":...,"request_id":"..."}`. Errors keep
meaningful HTTP status (400/401/403/404/409) and return `code:-1`, a stable `msg`
and `error_code`; they are not success-shaped HTTP 200 errors.

| Method and path | Required grant / input |
| --- | --- |
| `GET /status`, `GET /api/v1/status` | `status:read` |
| `GET /api/v1/user/list` | `profiles:read`; `page`, `page_size`, optional `project_id`, `group_id`, `user_sort` |
| `POST /api/v1/user/create` | `profiles:write`, `Idempotency-Key`; optional ordinary profile/account/proxy fields below |
| `POST /api/v1/user/update` | `profiles:write`, `Idempotency-Key`, current `If-Match`; JSON `user_id` plus the fields to change |
| `POST /api/v1/user/delete` | `profiles:write`, `Idempotency-Key`; JSON `user_ids` with 1–100 unique local IDs |
| `GET /api/v1/group/list` | Explicit `profile-groups:read`; `page`, `page_size`, optional `project_id` |
| `POST /api/v1/group/create` | Explicit `profile-groups:write`, `Idempotency-Key`; JSON `group_name`, `expected_revision`, optional `project_id` |
| `GET /api/v1/browser/start?user_id=PROFILE_ID` | `profiles:start` plus explicit `profiles:automation`, `Idempotency-Key` |
| `GET /api/v1/browser/start?user_id=PROFILE_ID&cdp=0` | `profiles:start`, `Idempotency-Key`; opens without an automation connection |
| `GET /api/v1/browser/stop?user_id=PROFILE_ID` | `profiles:stop`, `Idempotency-Key`; normal owned close/flush/lease release |
| `GET /api/v1/browser/active?user_id=PROFILE_ID` | `profiles:read`; control endpoints only with explicit `profiles:automation` |
| `GET /api/v1/browser/cookies?user_id=PROFILE_ID` | Explicit `cookies:export`; optional comma-separated `urls`; running local environment only |
| `POST /api/v2/browser-profile/new-identity` | Explicit `profiles:reset`; local profile, typed preview/confirm/status below; `Idempotency-Key` for preview/confirm |
| `POST /api/v2/browser-profile/delete-cache` | Explicit `sites:clear`; local profile(s), exact origin and types, preview/confirm below; `Idempotency-Key` for confirm |

Automation grants full control of that browser, so it starts unchecked and is
not part of any legacy wildcard grant. Chromium returns its actual CDP address
in `data.ws.puppeteer` and a string `debug_port`. Firefox reports `engine:firefox`,
`automation_protocol:webdriver-bidi` and `bidi_endpoint`; it does **not** claim
Playwright/CDP support. An already running environment is reused, not restarted
or upgraded to remote debugging silently. A start made without debugging may
therefore have no endpoint; close it normally before a new explicitly authorized
start. The compatibility listener never serves native `/v1` routes.

Start/stop GET requests are writes: use a unique `Idempotency-Key` per intended
operation. Retrying the same start key returns only the same still-running run.
After it closes, that old key returns 409 rather than launching a new browser.
A repeated stop receipt never stops a later new run. Browser-control URLs are
not persisted in the HTTP replay database. Conflicting payloads/queries under
one key return 409. Query parameter order is part of that request identity.

Replaying a compatibility receipt still requires a valid, unexpired Token with
the operation's current grants, including any extra automation or credential
grant. Revocation, expiry or a narrower grant takes effect before a pending
response or replay is returned. A denied replay keeps the original receipt and
does not repeat or undo its completed change.

Group IDs are Fury's stable IDs, **not group names**. Omitted `group_id` selects
all profiles; `group_id=0` or an empty string explicitly selects ungrouped ones.
`project_id` restricts the local project, never a team session. Group creation
uses `data.revision` from the group list; a changed revision requires a fresh
read/review. `page` starts at 1; `page_size` is 1–200, offset at most 100,000.
`user_sort` is URL-encoded JSON with one key (`created_time` or `last_open_time`)
and `asc`/`desc`. Malformed/duplicate/unknown parameters are errors, not silently
ignored. The stable profile ID is also the `serial_number` field; Fury has no
separate AdsPower numeric serial inventory. No unsupported fingerprint verdict
is invented.

This delivery exposes **14 method/path pairs**, including local identity rebuilding
and typed cache adapters with separate confirmation. Available cache types remain
limited by each core's qualified native capabilities. Cookie reads use the same native Cookie
service for Chromium and qualified local Camoufox 159 profiles, preserving
partition identity. Incomplete or unknown provenance remains guarded.
Use the native workspace APIs for their other available capabilities;
original two-core acceptance requirements remain open.

**Clear exact types through the compatibility listener.** Use a Token containing
`sites:clear`; legacy wildcard, profile write and Cookie write grants do not include
it. Supply an exact HTTP(S) origin, one local `profile_id` or an array of 1–100
unique IDs, and `type` as one value or an array of unique values from
`local_storage`, `indexed_db`, `cache_storage` and `http_cache`. The first two
name site stores; `cache_storage` means offline responses, while `http_cache`
means network cache. Omitted, unknown, `cookies`, `all` and `image_file` types are
errors. The adapter never substitutes a broader deletion. Each environment must
already be running with its normal managed debugging connection; it does not
start a browser or close existing pages.

```json
{"profile_id":["PROFILE_ID"],"origin":"https://shop.example","type":["local_storage","indexed_db"],"action":"preview"}
```

Review each `data.results` item. A successful preview contains `data.token` and
per-type counts; `can_apply:false` describes a missing capability or unreadable
store. Preview does not delete data, and is read afresh even if an idempotency
header was supplied. Cancel by discarding it. Local Firefox CacheStorage and
unqualified HTTP caches stay restricted; a ready different type does not unlock
them. After confirmation, use a new UUID for each environment's `request_id` and
copy its unchanged token into `plans`. All target IDs need exactly one plan:

```json
{
  "profile_id":["PROFILE_ID"],
  "origin":"https://shop.example",
  "type":["local_storage","indexed_db"],
  "action":"confirm",
  "ack":true,
  "plans":[{"profile_id":"PROFILE_ID","request_id":"REQUEST_UUID","token":{"expires_at":0,"version":"RETURNED_VERSION","signature":"RETURNED_SIGNATURE"}}]
}
```

Send `Idempotency-Key` on confirmation. Plans bind the exact types, origin,
Token owner, browser run and observed data. Changed input or content needs a fresh
preview. Cookie data, other origins, containers and partitions remain outside
this selection. The entire request is parsed before any environment is touched;
execution then reports each outcome separately. A batch may return `partial`,
`blocked`, `failed` or `needs_review` inside a successful HTTP envelope: inspect
every item's `state`, `status` and domain `data`/`code`. Never treat envelope
`code:0` alone as proof that deletion completed. HTTP cache submission retains
the native service's `submitted` result and still needs an explicit recheck.

Keep the confirmation body and HTTP key to retrieve its persisted receipt,
including after an Agent restart. Replay preserves browser data created later.
The native `GET /v1/profiles/PROFILE_ID/cookies/operation?request_id=REQUEST_UUID`
reads an interrupted item's status; its POST cancellation form uses the same
Token. Reusing a domain request UUID with a new HTTP key returns `needs_review`
rather than repeating a possibly completed deletion. Revocation stops further
dispatch; completed writes stay completed. Team profiles use their separate
authorized workflow and are not implicitly targeted by this local adapter.

**Reset one local identity with separate data-loss confirmation.** Issue a
dedicated Token containing `profiles:reset`; old wildcard and `profiles:write`
Tokens do not receive this permission. The same service is available on the
native listener at `POST /v1/profiles/PROFILE_ID/identity`, omitting `profile_id`
from its body. It preserves the settings and erases the data listed under
**Regenerating an identity** above. It does not stop or reopen a running browser.

First submit a preview with a new UUID and an `Idempotency-Key`:

```json
{"profile_id":"PROFILE_ID","action":"preview","request_id":"REQUEST_UUID"}
```

Review `data.plan` and `data.reset` (file/byte count and pending Cookie state).
The preview is read-only and expires after thirty minutes. After independent
confirmation, submit a different `Idempotency-Key` and the unchanged returned
versions:

```json
{
  "profile_id":"PROFILE_ID",
  "action":"confirm",
  "confirmation":{
    "operation_id":"data.plan.operation_id",
    "expected_version":"data.plan.expected_version",
    "data_version":"data.reset.version",
    "ack":true,
    "erase_data":true
  }
}
```

`{"profile_id":"PROFILE_ID","action":"status"}` reads the current operation
records without an idempotency header. Records belong to the Token that prepared
them; another Token cannot confirm them. The native desktop owner may inspect
and continue an interrupted reset. A bare `profile_id` request is rejected.
Configuration/data changes before confirmation require a fresh preview. An
`erasing` record is an incomplete deletion, not a successful reset: inspect it,
then explicitly confirm the same operation with a fresh HTTP request key to continue.
The old HTTP key retains its original receipt. Normal operations remain
blocked until its `applied` receipt exists. Revocation stops unsubmitted deletion
roots; it does not reverse roots already removed. Replaying an applied operation
returns its original receipt and preserves newly created browser data.

**Read cookies without visiting a website.** The optional `urls` query is a
comma-separated list of 1–50 absolute HTTP(S) resource URLs (2,048 bytes per
URL, 12 KiB for the decoded list). Encode the query
with your HTTP client; omitted `urls` keeps the reference defaults
`https://x.com,https://twitter.com`, not the whole jar. Selection follows the
cookie domain, path-segment and Secure rules; it does not navigate or fetch any
URL. Repeated URLs do not duplicate records. The response is
`data.cookies`, preserving HttpOnly, expiry, SameSite and native partition
metadata. This lists matching stored cookies, not a guarantee that a browser
would send every record in one top-level context.

An explicit `cookies:export` Token is required: `profiles:read`, Cookie metadata
rights and legacy wildcard Tokens do not expose cookie values. No automation
grant is needed. The local environment must already be running; closed ones
return 409 without opening, restarting or reseeding. Cookie GET responses do
not enter the persistent replay database, even with an `Idempotency-Key` header.
Another GET reads current data, and expired/revoked grants fail. Malformed,
credential-bearing, empty, duplicate-parameter or non-HTTP(S) URL input is a 400
error; unknown Firefox partitions return `ck.partitionUnknown` (409), not a
successful empty list. Keep returned cookie values out of logs and shared files.

**Create and edit an ordinary environment, not a second account inventory.**
Create accepts `name`, `project_id`, `group_id`, `engine` (`chromium` by default
or `firefox` for the supported Camoufox pin), and optional
`fingerprint_config: {"screen_resolution":"1920_1080"}`. An omitted resolution
uses the existing measured-persona defaults; each new environment has its own
random seed. A blank name becomes the generated environment ID. Firefox is not
downloaded automatically. Unknown host-platform catalogues fall back to measured
desktop personas, never silently to an Android handset; the existing platform
mismatch warning stays visible rather than claiming a native Linux persona.
`chromium_runtime`, when supplied, must be `fury`;
other products' binaries and arbitrary fingerprint/launch fields are rejected.

Account fields are `domain_name`, `username`, `password`, `fakey` (TOTP),
`email` and `email_password`. `twofa` and `emailPassword` are accepted aliases;
providing an alias and its canonical spelling together is an error. Every login
write needs the new explicit **Write environment logins** grant
(`credentials:write`), in addition to `profiles:write`. It is off by default and
does not grant reading existing passwords. Legacy wildcard tokens do not receive
it. Account and email rows appear in the environment's ordinary **Logins** tab;
other manually saved logins and edited labels, sites and notes are preserved.
Passwords and normalized authenticator secrets are sealed with the existing
local vault. A locked/unavailable vault or an unreadable preserved secret stops
the complete save rather than clearing it or saving plaintext.

`user_proxy_config` accepts `proxy_type` (`http`, `https`, `socks5`),
`proxy_host`, `proxy_port` (number or string), `proxy_user` and `proxy_password`.
It needs `proxies:write`; a password requires a non-empty proxy username.
Use only `{"proxy_soft":"no_proxy"}` to explicitly remove proxy/pool binding
and allow that environment to open directly. Omitting a proxy at creation does
**not** silently allow direct access. Proxy changes on a running environment
return 409, without creating an orphan proxy or changing any login/name field.
A replacement creates an ordinary saved proxy; it never edits a different
environment's shared proxy or deletes the previous saved proxy. Saving does not
perform external proxy detection or extraction. Creating into a nonzero stable
`group_id` additionally needs `profile-groups:write`; group IDs are never guessed
from names. Project, group and fingerprint changes are not update fields.

An update requires `user_id` and at least one supported name/account/proxy field.
Omitted fields keep their current values. An empty account string explicitly
clears that field; null, unknown fields and an empty update are errors. Read
`GET /v1/profiles/PROFILE_ID` on the separately enabled native API to obtain the
current `ETag`, then send it as `If-Match`. Creation also returns `data.etag`.
Missing/stale versions return 428/409; refresh/review after an Agent restart.
Renaming and changing logins preserve the environment's fingerprint, proxy and
running instance. Related profile, inline proxy, login and group writes commit
as one transaction: a failure publishes none of them.

Retry a save with its original key and payload after a lost response; the
original receipt is returned without overwriting later native edits or
resurrecting a subsequently deleted environment. A changed payload under the old
key conflicts. Private payload fingerprints are vault-keyed, survive restarts,
and do not store request bodies, plaintext secrets or an unkeyed password-guessing
hash. API replies and persisted receipts never include login/proxy secrets.

**Batch deletion moves environments to Trash; it does not destroy browser data.**
Send `{"user_ids":["PROFILE_ID"]}` to `/api/v1/user/delete`. Empty, repeated,
malformed IDs, non-array values, duplicate top-level JSON fields (including
escaped spellings) and unknown body/query fields are rejected
before any environment changes. There is no `force`, `stop`, `purge` or
team-server parameter. Running or busy environments stay exactly as they are;
stop them separately only when that is your intended action. The native
profile-operation lock, current resource version and data-occupancy checks
remain the final write boundary.

The response retains AdsPower's `deleted` count and `locked` ID list, and adds
`failed`, `results` and `state` (`applied`, `partial`, `failed`). Each requested
ID has a result with `id`, `state`, `status` and stable `code`; unknown IDs are
reported with 404, not silently ignored. `code:0`/HTTP 200 means the batch has a
known processing receipt, **not** that every item was deleted. Check `state`
and the individual results. A protected run reports 409 and remains running.
Internal errors never echo a database message or profile secrets.

Use the ordinary **Trash → Restore** action to recover a deleted environment.
If restoration fails, its row remains available, the error explains how to
recover, and the controls become usable again. Retry Restore or reopen Trash
to check the current state; browser data is not purged. Unexpected database
diagnostics are not shown as user-facing error text.
Retrying the same HTTP key returns the original receipt, including after a
restore: it never deletes the restored environment a second time. To retry
failed/protected items after resolving their cause, review them and submit only
those intended IDs with a new key. A different payload under an existing key
conflicts. Token expiry, revocation and legacy-token replacement are checked
again between item submissions; submitted work may already be applied, while
remaining work stops. Inspect current state after a lost/revoked response
rather than blindly issuing another batch. Old wildcard Tokens retain only
their original `profiles:write` authority and gain no Cookie/group/automation
grants.

Named Tokens also show **Last used** in Settings → Local API. The timestamp
records an admitted request on either listener, not whether the requested
action succeeded. It is written at most once per minute per Token. **No
recorded use** includes older versions that collected no observation and
metadata writes that failed; it is not proof that the Token was never used.
Refresh status or reopen settings to read the saved observation. Revoking a
Token does not erase its previous timestamp. No request body, browsing URL,
client address or plaintext Token is stored with this metadata.

For existing workspaces the usage field is an additive nullable SQLite column.
A failed upgrade reports the database error without replacing existing Token
records. Rolling back to the previous application leaves the extra column in
place: its explicit Token queries continue to work. No destructive schema
rollback or Token regeneration is required. Keep the existing workspace and
backup boundaries; do not replace the database to resolve a migration error.
