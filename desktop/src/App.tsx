// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useI18n, type Key } from "./i18n";
import { useProfileGroups, useProfileGroupOverview } from "./useProfileGroups";
import { reorderChange, completeGroupScope, profileSections, overviewSections, groupRef, reconcileWorkspaceGroups, type GroupScope, type GroupOrderIntent } from "./profileGroups";
import { ProfileGroupNavigation, ProfileGroupToolbar } from "./components/ProfileGroups";
import { api, ApiError, type LocalProxy, type Me, type MirrorStatus, type Profile, type Project, type ProxyPool, type Shell, type Farm } from "./api";
import { Login } from "./components/Login";
import { ProfileDialog } from "./components/ProfileDialog";
import { BulkProfiles } from "./components/BulkProfiles";
import { Cookies } from "./components/Cookies";
import { Extensions } from "./components/Extensions";
import { RecoveryBanners } from "./components/RecoveryKey";
import { NetworkReport } from "./components/NetworkReport";
import { HealthCheck } from "./components/HealthCheck";
import { BookmarksView } from "./components/BookmarksView";
import { ExtensionsView } from "./components/ExtensionsView";
import { AssistantsView } from "./components/AssistantsView";
import { TaskCenter } from "./components/TaskCenter";
import {Devices} from "./components/Devices";
import { TaskEditor } from "./components/TaskEditor";
import { useAsk } from "./components/Ask";
import {MirrorStart,MirrorWorkspace} from "./components/MirrorWorkspace";
import { CommandPalette, type Command } from "./components/CommandPalette";
import { ProfileTable, isOpenHere } from "./components/ProfileTable";
import { Proxies } from "./components/Proxies";
import { Trash } from "./components/Trash";
import { Users } from "./components/Users";
import { ServerSetup } from "./components/ServerSetup";
import { Enrol } from "./components/Enrol";
import { Signup } from "./components/Signup";
import { useUpdates } from "./useUpdates";
import { Settings } from "./components/Settings";
import { Sidebar, type View } from "./components/Sidebar";
import { ShareDialog } from "./components/ShareDialog";
import { CsvImport } from "./components/CsvImport";
import { AntidetectImport } from "./components/AntidetectImport";
import { BrowserImport } from "./components/BrowserImport";
import { IconButton } from "./components/Icon";
import { useTheme } from "./theme";
import { exitSharing } from "./consistency";
import { countryPrefix } from "./flag";
import { isSuggested, setStage as saveStage } from "./status";
import { Select } from "./components/Select";
import { OUR_SERVERS, versionNewer } from "./defaults";
import { proxyActionKey, type ProxyAction } from "./proxyAction";
import { ProfileViews } from "./components/ProfileViews";
import { ProfileAnnotations } from "./components/ProfileAnnotations";
import { useProfileWorkspace } from "./useProfileWorkspace";
import { EMPTY_PROFILE_FILTERS, matchingProfiles, profileKey, profileListScope, recordProfileUse, type ProfileView, type ProfileFilters } from "./profileWorkspace";
import { nextSort } from "./sort";

/** What the browser build the agent asks for changes, for the bar that offers
 *  it. One sentence for every build told a Mac being offered 0.3.8 about a
 *  taskbar icon, canvas fixes and "about 150 MB" (13.10.2026). A build with
 *  no line of its own gets a plain one; the size is shown by the download. */
const CORE_WHAT: Record<string, Key> = {
  "0.6.9": "app.coreWhat069",
  "0.6.8": "app.coreWhat068",
  "0.5.4": "app.coreWhat054",
  "0.4.14": "app.coreWhat0414",
  "0.4.12": "app.coreWhat0412",
  "0.3.8": "app.coreWhat038",
  "0.3.7": "app.coreWhat037",
};

type PoolAssignmentStatus = "ready" | "running" | "already" | "saving" | "saved" | "failed";
type PoolAssignmentRow = { profile: Profile; status: PoolAssignmentStatus; error?: string };
type PoolAssignmentReview = { pool: ProxyPool; phase: "review" | "applying" | "done"; rows: PoolAssignmentRow[] };
function coreWhat(need: string): Key {
  return CORE_WHAT[need] ?? "app.coreWhatOther";
}

export function App({ restorePending = false }: { restorePending?: boolean }) {
  const [showRestoreWarning, setShowRestoreWarning] = useState(restorePending);
  // The shell answers what the interface cannot know on its own: whether this
  // installation works alone or against a server, what this machine is called,
  // and whether there is a live session. In local mode there is no session and
  // no account — that is the point of it.
  const [shell, setShell] = useState<Shell | null>(null);
  // Redeeming an invitation is reachable from the sign-in screen and, unlike
  // it, works before this machine has a server configured — the code carries
  // the address. So it is its own state rather than a branch of `signed_in`.
  const [enrolling, setEnrolling] = useState(false);
  // Held only between the click and the first poll that sees the download
  // running, so one button press cannot become two downloads.
  const [coreBusy, setCoreBusy] = useState(false);
  const [signingUp, setSigningUp] = useState(false);
  const authKey = JSON.stringify([shell?.mode, shell?.server_url, shell?.signed_in, shell?.last_email]);
  const authSession = useRef({key: authKey});
  if (authSession.current.key !== authKey) authSession.current = {key: authKey};
  const authOwner = authSession.current;
  const [account, setAccount] = useState<{owner: object; value: Me} | null>(null);
  const me = account?.owner === authOwner ? account.value : null;
  const [projects, setProjects] = useState<Project[]>([]);
  const [active, setActive] = useState<Project | null>(null);
  const [profileList, setProfiles] = useState<Profile[]>([]);
  const [loadedProfileScope, setLoadedProfileScope] = useState("");
  // For the row verdicts (consistency.ts): which personas exist, and which
  // exit each proxy was last seen coming out of. Both are cheap lists the
  // agent already keeps; refreshed with the rows.
  const [personaIds, setPersonaIds] = useState<Set<string> | null>(null);
  const [proxyList, setProxyList] = useState<LocalProxy[] | null>(null);
  const [proxyPools, setProxyPools] = useState<ProxyPool[]>([]);
  const [poolAssignment, setPoolAssignment] = useState<PoolAssignmentReview | null>(null);
  const [proxyActions, setProxyActions] = useState<Map<string, ProxyAction>>(new Map());
  const proxyScope = `${shell?.mode ?? "boot"}:${shell?.server_url ?? ""}:${shell?.signed_in ?? false}:${me?.org_id ?? ""}:${me?.user_id ?? ""}`;
  const proxyScopeRef = useRef(proxyScope);
  const activeProxyActions = useRef(new Set<string>());
  const [shared, setShared] = useState<Profile[]>([]);
  /** The profiles a share dialog is open for, or null. */
  const [sharing, setSharing] = useState<Profile[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Profiles whose start/switch is in flight. Per scope/profile, not global:
  // a team launch can take minutes (it pulls the profile from the server
  // first), and holding every button in the list for that long read as the
  // application having frozen -- "the Open button does not press", 27.09.2026.
  const [switching, setSwitching] = useState<Set<string>>(new Set());
  const switchFlights = useRef(new Set<string>());
  const { update, dismissed, dismiss, installing, installError, installUpdate, settings: updateSettings } = useUpdates();
  // The team server's version against the newest release, for the people
  // who can update it: owners and admins of a server that is not ours. The
  // tester who runs his own heard of server updates only when told
  // (14.10.2026). A server without `server_version` predates 0.4.2.
  const [dismissedServer, setDismissedServer] = useState<string | null>(() => {
    try {
      return localStorage.getItem("fury.serverUpdate.dismissed");
    } catch {
      return null;
    }
  });
  const [editing, setEditing] = useState<Profile | null | undefined>(undefined);
  // The tab the profile dialog opens on; set only by the no-proxy refusal.
  const [editTab, setEditTab] = useState<"Proxy" | undefined>(undefined);
  // A launch refused for having no proxy: the bar then offers the way out
  // instead of describing where it is ("нашёл) неочевидно)))", 17.11.2026).
  const [noProxyFor, setNoProxyFor] = useState<Profile | null>(null);
  const [workspaceFilters, setFilters] = useState(EMPTY_PROFILE_FILTERS);
  const { query, tag, stage, openOnly, favoritesOnly } = workspaceFilters;
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [annotations, setAnnotations] = useState<Profile[] | null>(null);
  const workspaceScope = shell?.mode === "local" ? "local" : proxyScope;
  const workspace = useProfileWorkspace(workspaceScope);
  const expectedProfileScope = profileListScope(workspaceScope, active);
  const profileScopeRef = useRef(expectedProfileScope); profileScopeRef.current = expectedProfileScope;
  const profileReadEpoch = useRef(0);
  const profiles = loadedProfileScope === expectedProfileScope ? profileList : [];
  const groupDraftDirty = useRef(false);
  const navigationPending = useRef(false);
  const [groupOrderPending, setGroupOrderPending] = useState<{scope: string; intent: GroupOrderIntent; name: string} | null>(null);
  const favorites = useMemo(() => new Set(workspace.prefs.favorites), [workspace.prefs.favorites]);
  /** `undefined` closed, `null` making new ones, a profile means copying it. */
  const [bulk, setBulk] = useState<Profile | null | undefined>(undefined);
  const [csv, setCsv] = useState(false);
  const [gologin, setGologin] = useState(false);
  const [browserImport, setBrowserImport] = useState(false);
  const [cookieKey, setCookieKey] = useState<string | null>(null);
  const cookieProfile = cookieKey ? profiles.find(p => profileKey(p) === cookieKey) : undefined;
  const [extFor, setExtFor] = useState<Profile | null>(null);
  const extensionProfile = extFor ? profiles.find(p => profileKey(p) === profileKey(extFor)) ?? extFor : null;
  const [netFor, setNetFor] = useState<Profile | null>(null);
  const [healthFor, setHealthFor] = useState<Profile | null>(null);
  const [healthRevision, setHealthRevision] = useState(0);
  // The synchronised group, polled while it runs so the banner's counter and
  // membership stay true to the agent rather than to the click that started it.
  const [mirror, setMirror] = useState<MirrorStatus | null>(null);
  const [mirrorNote, setMirrorNote] = useState<string | null>(null);
  const [mirrorFor,setMirrorFor]=useState<Profile[]|null>(null);
  const [mirrorError,setMirrorError]=useState<string|null>(null);
  const [mirrorRefresh,setMirrorRefresh]=useState(0);
  const [taskFor,setTaskFor]=useState<Profile[]|null>(null);
  // Farming plans (agent/src/farm.rs). The agent starts local sessions on
  // its own; a team one needs this window -- the lock and the keys are here --
  // so while it is open it claims the due ones and starts them the way the
  // Warm button does. It also sets the stage a finished profile asked for.
  const [farms, setFarms] = useState<{ now_ms: number; farms: Farm[]; error:string|null } | null>(null);
  const [taskError,setTaskError]=useState<string|null>(null);
  const profilesNow = useRef<Profile[]>([]);
  profilesNow.current = profiles;
  useEffect(() => {
    if (!shell?.agent_ready) return;
    let stop = false;
    let timer:ReturnType<typeof setTimeout>;
    const tick = async () => {
      try {
        if(shell.signed_in && shell.org_key_ready) {
          for(const d of await api.farmDue()) {
            if(stop)return;
            try{await api.farmDispatch(d.farm_id,d.profile_id);}catch{/* The persisted run holds its own failure; list still refreshes. */}
          }
        }
        const list = await api.farmList();
        for (const f of list.farms) for(const [pid,tr] of Object.entries(f.tracks)) {
          if(!tr.stage_pending)continue;
          const p=profilesNow.current.find(x=>x.id===pid);
          if(!p)continue;
          if((p.status??"")==="warming"){try{await saveStage(p,tr.stage_pending);}catch{continue;}}
          await api.farmStageApplied(f.id,pid);
        }
        if(!stop){setFarms(list);setTaskError(list.error?say({code:list.error}):null);}
      }catch(e){if(!stop)setTaskError(say(e));}
      if(!stop)timer=setTimeout(()=>void tick(),2000);
    };
    void tick();
    return ()=>{stop=true;clearTimeout(timer);};
  }, [shell?.agent_ready,shell?.signed_in,shell?.org_key_ready,shell?.server_url]);
  const refreshFarms = async () => {
    await api.farmReload();
    const list=await api.farmList();setFarms(list);setTaskError(list.error?say({code:list.error}):null);
  };
  useEffect(() => {
    if (!shell?.agent_ready) {setMirrorError("unavailable");return;}
    let stop = false;
    let timer:ReturnType<typeof setTimeout>;
    const tick = async () => {
      try {
        const s = await api.mirrorStatus();
        if (!stop) {setMirror(previous=>previous?.instance===s.instance&&previous.revision>s.revision?previous:s.active?s:null);setMirrorError(null);}
      } catch {
        if (!stop) setMirrorError("unavailable");
      }
      if(!stop)timer=setTimeout(()=>void tick(),2000);
    };
    void tick();
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [shell?.agent_ready,mirrorRefresh]);
  const [view, setView] = useState<View>("profiles");
  const [taskDeviceId,setTaskDeviceId]=useState<string>();
  useEffect(()=>{if(view!=="devices")setTaskDeviceId(undefined);},[view]);
  // Commit the filter and selection together so the first new result set
  // never exposes bulk actions for the previous one. Only copy filter fields
  // when applying a saved view, which also carries its own ID and layout.
  const setWorkspaceFilters = ({query, tag, stage, openOnly, favoritesOnly}: ProfileFilters) => {
    setFilters({query, tag, stage, openOnly, favoritesOnly});
    setSelected(previous => previous.size ? new Set() : previous);
  };
  useEffect(() => {
    setSelected(previous => previous.size ? new Set() : previous);
  }, [expectedProfileScope]);
  useEffect(() => {
    setWorkspaceFilters(EMPTY_PROFILE_FILTERS); setAnnotations(null); setCookieKey(null);
    setShared([]); setHealthFor(null); setExtFor(null); setNetFor(null); setPaletteOpen(false);
    setEditing(undefined); setBulk(undefined); setCsv(false); setGologin(false); setBrowserImport(false);
  }, [workspaceScope]);
  const applyView = async (v: ProfileView) => {
    if (navigationPending.current || !workspace.isCurrent()) return false;
    navigationPending.current = true;
    try {
      if (groupDraftDirty.current && await ask({title: t("cm.unsaved"), confirmLabel: t("ux.draftDiscard"), danger: true}) === null) return false;
      if (!workspace.isCurrent()) return false;
      setActive(v.project ? projects.find(p => p.id === v.project!.id && p.origin === v.project!.origin) ?? null : null);
      setWorkspaceFilters(v);
      workspace.update(p => ({ ...p, columns: v.columns, sort: v.sort, grouping: v.grouping ? {...p.grouping, ...structuredClone(v.grouping)} : p.grouping }));
      return true;
    } finally { navigationPending.current = false; }
  };
  /** A line of information at the top of the window, and — when it is about a
   *  launch — which profile it is about.
   *
   *  One piece of state rather than two, so the sentence and the thing it
   *  describes cannot get out of step. `forProfile` is null for a notice with
   *  no lifetime: an export that finished, an import that landed. */
  const [notice, setNotice] = useState<{ text: string; forProfile: string | null } | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** Which settings tab opens. "Connect a server" in Users means the team
   *  tab; it opened on General, one more click away from the only field that
   *  matters there, and a tester could not find where to sign in (14.10.2026). */
  const [settingsTab, setSettingsTab] = useState<"general" | "network" | "team" | "about" | "devices">("general");
  // Applied at the root before anything renders, so the first paint is already
  // the right theme rather than a flash of the wrong one.
  useTheme();
  const { t, say } = useI18n();
  const updateMessage = !installError ? t("app.updateHow")
    : installError instanceof ApiError && installError.code === "profiles_open" ? t("app.updateCloseProfiles")
    : installError instanceof ApiError && installError.code === "update.inProgress" ? say(installError)
    : t("app.updateFailed", { message: say(installError) });
  const reportError = (failure: unknown) => {
    if (failure instanceof ApiError && failure.code === "err.agentDown") {
      // The service banner owns recovery; do not duplicate it as a business
      // failure or leave a stale error after the next successful connection.
      setShell(previous => previous ? { ...previous, agent_ready: false } : previous);
      return;
    }
    setError(say(failure));
  };
  const { ask, dialog: askDialog } = useAsk();
  const navigateWorkspace = async (nextView: View, project = active) => {
    if (navigationPending.current || (nextView === view && project?.id === active?.id && project?.origin === active?.origin)) return;
    navigationPending.current = true;
    try {
      if (groupDraftDirty.current && await ask({title: t("cm.unsaved"), confirmLabel: t("ux.draftDiscard"), danger: true}) === null) return;
      setActive(project);
      setView(nextView);
    } finally { navigationPending.current = false; }
  };

  const [fatal, setFatal] = useState<string | null>(null);

  // A team check cannot be stored on the server yet, so keep its observation
  // while this account is open. A different server, account or organisation
  // starts a new scope instead of showing an old account's exit beside a new
  // one.
  useEffect(() => {
    proxyScopeRef.current = proxyScope;
    setProxyActions(new Map());
  }, [proxyScope]);
  const visibleProxyActions = proxyScopeRef.current === proxyScope ? proxyActions : new Map<string, ProxyAction>();

  useEffect(() => {
    // Caught, because this is the one call with nothing behind it. Without a
    // catch a failure here left the splash on screen for ever — an application
    // that looks like it is still starting, and never will.
    api.shell().then(setShell, (e) => setFatal(say(e)));
  }, []);

  // ⌘K, or Ctrl+K where there is no command key. Registered on the window so it
  // works from anywhere, including with focus in the search field.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key.toLowerCase() === "k" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        setPaletteOpen((open) => !open);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const local = shell?.mode === "local";
  // Where a NEW profile is made: the open project's world, else the shell's.
  // With no project open on a connected shell the dialogs ask instead.
  const newOrigin: "local" | "team" =
    active?.origin === "local" || active?.origin === "team" ? active.origin : local ? "local" : "team";
  const canChooseOrigin = !local && !active;
  // The CSV and anti-detect imports file profiles on this computer.
  const importsHere = local || !active || active.origin === "local";
  // Local mode has nobody to sign in as. Team mode does, and until it happens
  // there is nothing to show.
  const ready = shell !== null && (local || shell.signed_in);
  const workspaceReady = ready && (local || me !== null);
  const groupProject = active ? projects.find(p => p.origin === active.origin && p.id === active.id) ?? active : null;
  const groupWorkspace = useProfileGroups(workspaceScope, groupProject, workspaceReady && view === "profiles");
  const overviewScopes = useMemo(() => {
    if (active) return [];
    const scopes: GroupScope[] = projects.filter(project => profiles.some(p => p.origin === project.origin && p.project_id === project.id));
    if (profiles.some(p => p.origin === "local" && p.project_id === null)) scopes.push({origin: "local", id: null, name: t("pg.noProject")});
    return scopes;
  }, [active, projects, profiles, t]);
  const groupOverview = useProfileGroupOverview(workspaceScope, overviewScopes, workspaceReady && view === "profiles" && !active);
  useEffect(() => {
    const snapshots = active ? [{project: active, data: groupWorkspace.data, error: groupWorkspace.error}] : groupOverview;
    let missing = false;
    workspace.update(p => {
      let next = p;
      for (const {project, data, error} of snapshots) if (data && !error) next = reconcileWorkspaceGroups(next, project, data);
      missing = next.grouping.selected !== p.grouping.selected;
      return next;
    });
    if (missing) setNotice({text: t("groups.missing"), forProfile: null});
  }, [active?.id, active?.origin, groupWorkspace.data, groupWorkspace.error, groupOverview, workspaceScope, workspace.prefs]);

  const load = useCallback(async () => {
    setError(null);
    try {
      const [list, identity] = await Promise.all([api.projects(), local ? Promise.resolve(null) : api.me()]);
      if (authOwner !== authSession.current) return;
      setProjects(list);
      // The app opens on every profile, not on whichever project happened to
      // sort first. A project is a filter the operator chooses; choosing one
      // for them hides the rest of their work behind a click they did not know
      // they had to make. A project that disappears while selected drops the
      // filter rather than jumping to another one.
      setActive((current) => (current ? (list.find((p) => p.id === current.id && p.origin === current.origin) ?? null) : null));
      // Identity only exists with a server.
      setAccount(identity ? {owner: authOwner, value: identity} : null);
    } catch (e) {
      if (authOwner !== authSession.current) return;
      if (e instanceof ApiError && e.status === 401) void api.shell().then(setShell);
      else reportError(e);
    }
  }, [local, authOwner]);

  useEffect(() => {
    if (ready) void load();
  }, [ready, load]);

  // `scope` overrides which project's rows to load, for the one case the state
  // cannot answer: a caller that has just deleted the active project. React
  // applies setActive on the next render, so this callback still closes over
  // the old value and would ask the server for a project that no longer
  // exists — which answers 404, and 404 renders as "not found, or you no
  // longer have access" next to a delete that in fact worked.
  const refreshProfiles = useCallback(async (scope?: string | null) => {
    const project = scope === undefined ? active : scope === null ? null : projects.find(p => p.id === scope) ?? null;
    const requestScope = profileListScope(workspaceScope, project), request = ++profileReadEpoch.current;
    const isCurrent = () => workspace.isCurrent() && requestScope === profileScopeRef.current && request === profileReadEpoch.current;
    if (!workspaceReady) {
      setProfiles([]);
      setLoadedProfileScope("");
      return;
    }
    try {
      // Publish recovery even when a dependent list read fails. Keep last
      // known rows during reconnection rather than replacing them with zero.
      const current = await api.shell();
      if (!isCurrent()) return;
      setShell(current);
      if (!current.agent_ready) return;
      // Projects come along, because their counts change whenever a profile is
      // created, deleted or restored — including from another window or from
      // the agent directly. Refreshing only the rows left the sidebar showing a
      // number the table contradicted.
      // No project selected means every profile on this machine. That is the
      // Profiles view: the master list an operator actually works from, with a
      // project as a filter over it rather than the only way in.
      const [rows, list] = await Promise.all([
        api.profiles(
          scope === undefined ? active?.id : (scope ?? undefined),
          // Which side the chosen folder is on. A local folder's contents come
          // from the agent; asking the server about it returns "not found"
          // about a project it has never heard of.
          scope === undefined ? active?.origin : projects.find((p) => p.id === scope)?.origin,
        ),
        api.projects(),
      ]);
      // A previous project's slow response must not repopulate a newer scope,
      // including the unfiltered master list that has no project guard.
      if (!isCurrent()) return;
      setProfiles(rows);
      // Retire the open dialog only on an authoritative refresh, never on a failed read.
      setCookieKey(key => key && rows.some(p => profileKey(p) === key) ? key : null);
      // Native extension operations briefly open the target. An editor opened
      // during that interval must follow its later stopped state while keeping
      // its unsaved form values and the rest of the original editing snapshot.
      setEditing(current => {
        if (!current) return current;
        const live = rows.find(p => profileKey(p) === profileKey(current));
        return live && live.running !== current.running ? {...current, running:live.running} : current;
      });
      setLoadedProfileScope(requestScope);
      setSelected(previous => {
        if (!previous.size) return previous;
        const currentKeys = new Set(rows.map(profileKey));
        const retained = [...previous].filter(key => currentKeys.has(key));
        return retained.length === previous.size ? previous : new Set(retained);
      });
      setProjects(list);
      // Not awaited with the rows: a failure here costs the verdicts, not
      // the list.
      void api.personas().then((ps) => {if (isCurrent()) setPersonaIds(new Set(ps.map((x) => x.id)));}, () => {});
      void api.proxies().then(rows => {if (isCurrent()) setProxyList(rows);}, () => {});
      if (current.mode === "local") void api.proxyPools().then(rows => {if (isCurrent()) setProxyPools(rows);}, () => {if (isCurrent()) setProxyPools([]);});
      else setProxyPools([]);
      // A launch notice outlives its launch by exactly one poll.
      //
      // Here rather than in the Close button, because the browser is closed
      // from its own window at least as often as from ours, and a message that
      // only clears when you press the right button is the same bug with a
      // narrower door. A profile that has left the list entirely counts as
      // closed too.
      setNotice((n) => {
        if (n?.forProfile == null) return n;
        const row = rows.find((p) => p.id === n.forProfile);
        const stillOpen =
          row !== undefined &&
          isOpenHere(row, {
            local: current.mode === "local",
            userId: me?.user_id,
            machine: current.machine_name,
          });
        return stillOpen ? n : null;
      });
      // Borrowed profiles come from a different endpoint and a different
      // account's organisation, so they are fetched separately and their
      // failure is not allowed to empty the main list -- a server that answers
      // about your own profiles and stumbles on somebody else's grant should
      // cost you the borrowed ones only.
      if (current.mode !== "local") {
        try {
          const shared = await api.sharedWithMe();
          if (isCurrent()) setShared(shared);
        } catch {
          if (isCurrent()) setShared([]);
        }
      } else {
        setShared([]);
      }
      return rows;
    } catch (e) {
      if (!isCurrent()) return;
      if (e instanceof ApiError && e.status === 401) void api.shell().then(setShell);
      else reportError(e);
    }
  }, [active, workspaceReady, me?.user_id, workspaceScope]);

  useEffect(() => {
    void refreshProfiles();
    // A browser can be closed from its own window, and in team mode a colleague
    // can take or release a lock. Either way the table has to notice without
    // being asked, or "is this open?" becomes a chat message — the problem the
    // column exists to remove.
    const timer = setInterval(() => void refreshProfiles(), 5_000);
    return () => clearInterval(timer);
  }, [refreshProfiles]);

  // Tags are searchable annotations; business groups are independent project
  // metadata and never grant access to a profile.
  const {tags, stages, stageCounts, runningCount} = useMemo(() => {
    const tags = new Set<string>(), stageCounts = new Map<string, number>();
    let runningCount = 0;
    for (const p of profiles) {
      for (const tag of p.tags) tags.add(tag);
      const status = (p.status ?? "").trim().toLowerCase();
      if (status) stageCounts.set(status, (stageCounts.get(status) ?? 0) + 1);
      if (p.running) runningCount++;
    }
    return {tags: [...tags].sort(), stages: [...stageCounts.keys()].sort(), stageCounts, runningCount};
  }, [profiles]);
  const exitCounts = useMemo(() => exitSharing(profiles, proxyList), [profiles, proxyList]);
  const switchingProfiles = useMemo(() => {
    if (!switching.size) return new Set<string>();
    return new Set([...profiles, ...shared].filter(p => switching.has(JSON.stringify([workspaceScope, profileKey(p)]))).map(profileKey));
  }, [profiles, shared, switching, workspaceScope]);

  const matches = useMemo(() => matchingProfiles(profiles, workspaceFilters, favorites), [profiles, workspaceFilters, favorites]);
  const groupData = active ? groupWorkspace.data : null;
  const canManageGroups = !!groupProject && (groupProject.origin === "local" || !!groupProject.permissions?.includes("manage_groups"));
  // List folds, filters and polling status unrelated to groups leave the tree
  // mounted. Sidebar edits always merge into the current operator's preferences.
  const {sort: groupSort, selected: groupSelection, treeCollapsed} = workspace.prefs.grouping;
  const groupNavigation = useMemo(() => active && <ProfileGroupNavigation key={groupWorkspace.key}
    project={active} data={groupData} error={groupWorkspace.error} loading={groupWorkspace.loading} saving={groupWorkspace.saving}
    prefs={{sort: groupSort, selected: groupSelection, treeCollapsed}} canManage={canManageGroups}
    onChange={change => workspace.update(p => ({...p, grouping: change(p.grouping)}))}
    onSelect={ref => {setSelected(new Set()); workspace.update(p => ({...p, grouping: {...p.grouping, selected: ref}}));}}
    onApply={groupWorkspace.apply} onRefresh={groupWorkspace.refresh} onDraftChange={dirty => {groupDraftDirty.current = dirty;}} />,
    [active, groupWorkspace.key, groupData, groupWorkspace.error, groupWorkspace.loading, groupWorkspace.saving,
      groupSort.key, groupSort.dir, groupSelection, treeCollapsed, canManageGroups, workspace.update, groupWorkspace.apply, groupWorkspace.refresh]);
  const overview = active ? null : groupOverview;
  const groupsComplete = useMemo(() => !!active && !!groupData && completeGroupScope(active, groupData, profiles), [active, groupData, profiles]);
  // A personal fold/sort changes presentation, not the 10k-row partition.
  const groupedSections = useMemo(() => active && groupData && groupsComplete ? profileSections(active, groupData, matches, {...workspace.prefs.grouping, collapsed: [], profileSorts: {}}) : undefined,
    [active, groupData, groupsComplete, matches, workspace.prefs.grouping.sort.key, workspace.prefs.grouping.sort.dir]);
  const sections = useMemo(() => !active ? overviewSections(overview ?? [], profiles, matches, workspace.prefs.grouping) : groupedSections?.map(section => {
    const collapsed = workspace.prefs.grouping.collapsed.includes(section.ref), sort = workspace.prefs.grouping.profileSorts[section.ref];
    return collapsed || sort ? {...section, collapsed, sort} : section;
  }).filter(section => !workspace.prefs.grouping.selected || !workspace.prefs.grouping.selected.startsWith(`${active.origin}:${active.id}:`) || (section.ref === workspace.prefs.grouping.selected || section.ancestors?.some(id => groupRef(active, id) === workspace.prefs.grouping.selected))),
    [active, overview, groupedSections, profiles, matches, workspace.prefs.grouping]);
  // Reuse each partition. A fold only needs the group lengths until the
  // operator selects rows. Overview headers include their children in counts.
  const shown = useMemo(() => sections
    ? sections.filter(section => !section.collapsed && !section.projectHeader).map(section => section.profiles)
    : [matches], [sections, matches]);
  const shownCount = shown.reduce((total, rows) => total + rows.length, 0);
  const chosen = useMemo(() => {
    const picked: Profile[] = [];
    if (selected.size) for (const rows of shown) for (const profile of rows) {
      if (selected.has(profileKey(profile))) picked.push(profile);
    }
    return picked;
  }, [shown, selected]);
  const openable = useMemo(() => chosen.filter(p => !p.running), [chosen]);
  const closable = useMemo(() => chosen.filter(p => p.running), [chosen]);
  const groupRanks = useMemo(() => active && groupData ? new Map(groupData.members.map(m => [`${active.origin}:${m.profile_id}`, m.rank]))
    : new Map((overview ?? []).flatMap(scope => scope.data && !scope.error ? scope.data.members.map(m => [`${scope.project.origin}:${m.profile_id}`, m.rank] as const) : [])), [active, groupData, overview]);

  if (fatal) {
    return (
      <div className="splash">
        <div>Fury</div>
        <p className="error" style={{ maxWidth: 460, marginTop: "var(--s-4)" }}>
          {fatal}
        </p>
        <button className="ghost" onClick={() => window.location.reload()}>
          {t("app.retry")}
        </button>
      </div>
    );
  }

  if (!shell) return <div className="splash">Fury</div>;

  if (signingUp) {
    return (
      <Signup
        version={shell.version}
        onDone={() => {
          setSigningUp(false);
          void api.shell().then(setShell);
        }}
        onCancel={() => setSigningUp(false)}
        serverUrl={shell.server_url}
      />
    );
  }

  if (enrolling) {
    return (
      <Enrol
        version={shell.version}
        onDone={() => {
          setEnrolling(false);
          void api.shell().then(setShell);
        }}
        onCancel={() => setEnrolling(false)}
        serverUrl={shell.server_url}
      />
    );
  }

  if (!local && !shell.signed_in) {
    return shell.server_url ? (
      <Login
        version={shell.version}
        onSuccess={() => void api.shell().then(setShell)}
        onEnrol={() => setEnrolling(true)}
        onSignup={() => setSigningUp(true)}
        onLocal={() => void api.shell().then(setShell)}
        lastEmail={shell.last_email}
      />
    ) : (
      <ServerSetup
        version={shell.version}
        onDone={setShell}
        onSignup={() => setSigningUp(true)}
        onEnrol={() => setEnrolling(true)}
        onLocal={() => void api.shell().then(setShell)}
        lastServer={shell.last_server}
        lastEmail={shell.last_email}
      />
    );
  }

  // Signed in and holding nothing that can open a profile.
  //
  // With the key remembered — the default — this does not happen: it comes
  // back from the keychain with the session. It is reached by someone who
  // turned that off, and by a member who has not been handed the key yet, and
  // for the second the password is not the answer. Both are told which.
  if (!local && !shell.org_key_ready) {
    return (
      <Login
        version={shell.version}
        onSuccess={() => void api.shell().then(setShell)}
        onEnrol={() => setEnrolling(true)}
        onSignup={() => setSigningUp(true)}
        onLocal={() => void api.shell().then(setShell)}
        unlockFor={shell.last_email}
        awaitingKey={shell.awaiting_key}
      />
    );
  }

  if (!local && !me) return <div className="splash"><div>Fury</div><p role="status">{error ?? t("pw.identityLoading")}</p>
    {error && <button onClick={() => void load()}>{t("app.retry")}</button>}</div>;

  const signOut = async () => {
    await api.logout();
    setAccount(null);
    setProjects([]);
    setActive(null);
    setShell(await api.shell());
  };

  const onSwitch = async (profile: Profile, force = false) => {
    const key = JSON.stringify([workspaceScope, profileKey(profile)]);
    if (switchFlights.current.has(key) || !workspace.isCurrent()) return;
    switchFlights.current.add(key);
    setSwitching((prev) => new Set(prev).add(key));
    setError(null);
    setNoProxyFor(null);
    try {
      const res = await api.switchProfile(profile.id, force, profile.origin);
      if (res.state === "activated") workspace.update(p => recordProfileUse(p, profile, Date.now()));
      if (!workspace.isCurrent()) return;
      // Restrictions are the technical half of "an operator cannot take the
      // data home", and they are applied silently. Saying which ones landed is
      // the difference between a browser that behaves oddly and one whose
      // limits were explained.
      // Named in words, not in flags. This printed the field names off the
      // wire — "autofill_only, deny_cdp, lock_data_export, lock_devtools,
      // wipe_on_exit" — which is the server's vocabulary and nobody else's, and
      // in a bar that looks like the one errors use. It was read as five things
      // having gone wrong. They are one thing, decided on purpose: this account
      // was opened for somebody who may use it and may not carry it away.
      const applied = Object.entries(res.restrictions ?? {})
        .filter(([, on]) => on)
        .map(([k]) => t(restrictionKey(k)))
        .filter(Boolean);
      setNotice({text: [t(`focus.${res.state}`, {name: profile.name}), applied.length ? t("app.launchRestricted", {list: applied.join("; ")}) : ""].filter(Boolean).join(" "), forProfile: profile.id});
      await refreshProfiles();
    } catch (e) {
      if (!workspace.isCurrent()) return;
      reportError(e);
      if (e instanceof ApiError && e.code === "err.noProxy") setNoProxyFor(profile);
    } finally {
      switchFlights.current.delete(key);
      setSwitching((prev) => {
        const next = new Set(prev);
        next.delete(key);
        return next;
      });
    }
  };

  const unfiltered = !query.trim() && !tag && !stage && !openOnly && !favoritesOnly;
  const canReorder = canManageGroups && groupsComplete && unfiltered && !groupWorkspace.saving && !groupWorkspace.error;
  const selectedSection = sections?.find(section => section.ref === workspace.prefs.grouping.selected);
  const currentGroupSort = selectedSection?.sort ?? workspace.prefs.sort;
  const creationGrouping = groupProject && groupData && canManageGroups ? {project: groupProject, data: groupData,
    initial: groupData.groups.find(g => groupRef(groupProject, g.id) === workspace.prefs.grouping.selected)?.id ?? null} : null;
  const setGroupSort = (key: import("./profileWorkspace").ProfileSortKey | null) => workspace.update(p => {
    const ref = selectedSection?.ref;
    if (!ref) return {...p, sort: {key, dir: key === "lastOpened" ? "desc" : "asc"}};
    const profileSorts = {...p.grouping.profileSorts};
    if (key === null) delete profileSorts[ref]; else profileSorts[ref] = {key, dir: key === "lastOpened" ? "desc" : "asc"};
    return {...p, grouping: {...p.grouping, profileSorts}};
  });
  const orderPending = groupOrderPending?.scope === groupWorkspace.key ? groupOrderPending : null;
  const reorder = async (intent: GroupOrderIntent, expectedRevision = groupData?.revision): Promise<"saved" | "noop" | "failed"> => {
    if (!canReorder || !groupData || expectedRevision === undefined) return "failed";
    if (intent.kind === "group") {
      if (workspace.prefs.grouping.sort.key !== "manual" || workspace.prefs.grouping.sort.dir !== "asc" || sections?.length !== groupData.groups.length + 1) return "failed";
    } else {
      const section = sections?.find(s => s.id === intent.group_id), order = section?.sort ?? workspace.prefs.sort;
      if (!section || section.collapsed || order.key !== "manual" || order.dir !== "asc") return "failed";
    }
    const name = intent.kind === "group" ? groupData.groups.find(g => g.id === intent.id)?.name ?? "" : profiles.find(p => p.id === intent.id)?.name ?? "";
    setGroupOrderPending({scope: groupWorkspace.key, intent, name});
    try {
      const change = reorderChange(groupData, intent);
      if (!change) {setGroupOrderPending(null); return "noop";}
      if (await groupWorkspace.apply(change, expectedRevision)) {setGroupOrderPending(null); return "saved";}
    } catch { setError(t("groups.changed")); }
    return "failed";
  };

  const runProxyAction = async (
    action: "check" | "rotate",
    origin: "local" | "team",
    proxyId: string,
    checkerOverride?: string | null,
  ): Promise<boolean> => {
    const key = proxyActionKey(origin, proxyId);
    const scope = proxyScopeRef.current;
    const activeKey = `${scope}:${key}`;
    if (activeProxyActions.current.has(activeKey)) return false;
    if (action === "rotate") {
      const bound=profiles.filter(p=>p.proxy?.id===proxyId && p.origin===origin);
      if (bound.some(p=>p.running)) {setError(t("ux.runningProtected"));return false;}
      if (await ask({title:t("ux.rotateTitle"),detail:t("ux.rotateConfirm",{n:bound.length}),confirmLabel:t("px.rotateNow"),danger:true})===null) return false;
      if (scope!==proxyScopeRef.current || activeProxyActions.current.has(activeKey)) return false;
    }
    activeProxyActions.current.add(activeKey);
    const previousExit = proxyActions.get(key)?.exit;
    setProxyActions((actions) => new Map(actions).set(key, {
      action,
      status: "pending",
      exit: previousExit,
    }));
    let rechecking = false;
    try {
      if (action === "rotate") {
        const rotated = await api.rotateProxy(proxyId, origin);
        if (!rotated.ok) {
          if (scope === proxyScopeRef.current) {
            setProxyActions((actions) => new Map(actions).set(key, {
              action,
              status: "error",
              exit: previousExit,
              error: say({
                code: rotated.error_code ? `px.${rotated.error_code}` : null,
                message: rotated.error ?? t("px.rotateFailed"),
                vars: { status: rotated.status ?? "" },
              }),
            }));
          }
          return false;
        }
        rechecking = true;
        if (scope === proxyScopeRef.current) {
          setProxyActions((actions) => new Map(actions).set(key, {
            action: "check",
            status: "pending",
            exit: null,
            afterRotation: true,
          }));
        }
      }
      const result = await api.checkProxy("", checkerOverride ?? null, proxyId, origin);
      if (scope === proxyScopeRef.current) {
        setProxyActions((actions) => new Map(actions).set(key, {
          action: "check",
          status: result.ok ? "ok" : "error",
          exit: result.ok
            ? { ip: result.ip, country: result.country, city: result.city, region: result.region, timezone: result.timezone }
            : rechecking ? null : previousExit,
          ms: result.network_ms ?? result.ms,
          checkedAt: result.checked_at ?? Date.now(),
          proxyConnected: result.proxy_ok,
          checkerStatus: result.checker_status,
          geoSource: result.geo_source,
          checkerCountry: result.checker_country,
          suggestedKind: result.suggested_kind,
          error: result.ok
            ? undefined
            : say({
              code: result.error_code ? `pxc.${result.error_code}` : null,
              message: result.error,
              vars: { why: result.error_detail ?? "" },
            }),
          errorCode: result.ok ? null : result.error_code,
        }));
      }
      return result.ok;
    } catch (e) {
      if (scope === proxyScopeRef.current) {
        setProxyActions((actions) => new Map(actions).set(key, {
          action: rechecking ? "check" : action,
          status: "error",
          exit: rechecking ? null : previousExit,
          error: say(e),
          checkedAt: Date.now(),
        }));
      }
      return false;
    } finally {
      activeProxyActions.current.delete(activeKey);
    }
  };

  const checkProfileProxy = async (p: Profile) => {
    if (!p.proxy || (p.origin !== "local" && p.origin !== "team")) return;
    await runProxyAction("check", p.origin, p.proxy.id);
  };

  const rotateProfileProxy = async (p: Profile) => {
    if (!p.proxy || p.origin !== "local") return;
    await runProxyAction("rotate", p.origin, p.proxy.id);
  };

  const toggle = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      next.has(id) ? next.delete(id) : next.add(id);
      return next;
    });

  const toggleAll = () => {
    // Select exactly the filtered, expanded rows, including those off screen.
    const next = new Set<string>();
    if (chosen.length !== shownCount) {
      for (const rows of shown) for (const profile of rows) next.add(profileKey(profile));
    }
    setSelected(next);
  };

  /** One at a time, deliberately.
   *
   *  Each launch expands a profile directory, brings up a relay and starts a
   *  browser; ten of those at once turns a laptop into a space heater and makes
   *  every one of them slower. Sequential also means a failure stops the run
   *  instead of burying itself in nine others. */
  const openMany = async () => {
    setBusy(true);
    setError(t("bar.openingMany"));
    try {
      for (const p of openable) {
        if (!workspace.isCurrent()) break;
        await api.launch(p.id, false, p.origin);
        workspace.update(w => recordProfileUse(w, p, Date.now()));
        await refreshProfiles();
      }
      setError(null);
    } catch (e) {
      reportError(e);
    } finally {
      setBusy(false);
    }
  };

  const onStop = async (profile: Profile) => {
    setBusy(true);
    try {
      await api.stop(profile.id, profile.origin);
      await refreshProfiles();
    } catch (e) {
      reportError(e);
    } finally {
      setBusy(false);
    }
  };

  const commands: Command[] = [
    { id: "act:new", label: t("cmd.newProfile"), run: () => setEditing(null) },
    { id: "act:settings", label: t("cmd.settings"), run: () => { setSettingsTab("general"); setSettingsOpen(true); } },
    { id: "act:trash", label: t("cmd.trash"), run: () => void navigateWorkspace("trash") },
  ];
  const recentRanks = new Map(workspace.prefs.grouping.recentProfiles.map((key, index) => [key, index]));
  const commandGroups = new Map<string, string>();
  if (paletteOpen) for (const section of sections ?? []) if (!section.projectHeader && section.name) {
    for (const profile of section.profiles) commandGroups.set(profileKey(profile), section.name);
  }
  const profileCommands: Command[] = paletteOpen ? profiles.filter(p => p.permissions.includes("launch"))
    .sort((a, b) => (recentRanks.get(profileKey(a)) ?? Infinity) - (recentRanks.get(profileKey(b)) ?? Infinity))
    .map(p => ({id: `run:${profileKey(p)}`, label: `${isOpenHere(p, {local, userId: me?.user_id, machine: shell.machine_name}) ? t("focus.switch") : t("focus.startSwitch")} ${p.name}`,
      hint: [p.project_name, commandGroups.get(profileKey(p)), p.proxy?.country, p.proxy?.display].filter(Boolean).join(" · "),
      favorite: favorites.has(profileKey(p)), recentAt: recentRanks.has(profileKey(p)) ? workspace.prefs.grouping.recentUsedAt[profileKey(p)] ?? null : undefined,
      run: () => void onSwitch(p)})) : [];


  // Lives here rather than in Settings because it needs the active project, the
  // ask() dialog and the notice bar — all of which belong to this screen.
  const exportProject = async () => {
          if (!active || busy) return;
          const path = await ask({
            title: t("ex.exportTitle"),
            detail: t("ex.exportDetail"),
            placeholder: t("ex.path"),
            initial: `${active.name.replace(/[^\w.-]+/g, "-")}.fury`,
            confirmLabel: t("nav.export"),
          });
          if (!path) return;
          const pass = await ask({
            title: t("ex.passphrase"),
            secret: true,
            detail: t("ex.exportDetail"),
            placeholder: t("ex.passphrase"),
            confirmLabel: t("nav.export"),
          });
          if (!pass) return;
          setBusy(true);
          setError(null);
          try {
            const r = await api.exportProject(active.id, path, pass);
            setNotice({
              text: t("ex.done", { kb: Math.round(r.bytes / 1024), path: r.path }),
              forProfile: null,
            });
          } catch (e) {
            reportError(e);
          } finally {
            setBusy(false);
          }
  };

  const importProject = async () => {
          if (busy) return;
          const path = await ask({
            title: t("ex.importTitle"),
            detail: t("ex.importDetail"),
            placeholder: t("ex.path"),
            confirmLabel: t("nav.import"),
          });
          if (!path) return;
          const pass = await ask({
            title: t("ex.passphrase"),
            secret: true,
            placeholder: t("ex.passphrase"),
            confirmLabel: t("nav.import"),
          });
          if (!pass) return;
          setBusy(true);
          setError(null);
          try {
            const r = await api.importProject(path, pass);
            setNotice({ text: t("ex.imported", { n: r.profiles }), forProfile: null });
            await load();
          } catch (e) {
            reportError(e);
          } finally {
            setBusy(false);
          }
  };

  const reviewPoolAssignment = (pool: ProxyPool) => {
    setPoolAssignment({
      pool,
      phase: "review",
      rows: chosen.map(profile => ({
        profile,
        status: profile.running ? "running" : profile.proxy_pool_id === pool.id ? "already" : "ready",
      })),
    });
  };

  const applyPoolAssignment = async () => {
    const review = poolAssignment;
    if (!review || review.phase !== "review") return;
    setBusy(true);
    setPoolAssignment(current => current ? {
      ...current,
      phase: "applying",
      rows: current.rows.map(row => row.status === "ready" ? { ...row, status: "saving" } : row),
    } : current);
    setError(null);
    let saved = 0;
    let failed = 0;
    for (const row of review.rows) {
      if (row.status !== "ready") continue;
      try {
        await api.saveProfile({
          ...row.profile,
          proxy: null,
          proxy_id: null,
          proxy_pool_id: review.pool.id,
          allow_no_proxy: false,
        }, row.profile.origin);
        saved++;
        setPoolAssignment(current => current ? {
          ...current,
          rows: current.rows.map(item => item.profile.id === row.profile.id ? { ...item, status: "saved", error: undefined } : item),
        } : current);
      } catch (failure) {
        failed++;
        setPoolAssignment(current => current ? {
          ...current,
          rows: current.rows.map(item => item.profile.id === row.profile.id ? { ...item, status: "failed", error: say(failure) } : item),
        } : current);
      }
    }
    setSelected(new Set());
    await refreshProfiles();
    setBusy(false);
    setPoolAssignment(current => current ? { ...current, phase: "done" } : current);
    const skipped = review.rows.filter(row => row.status === "running" || row.status === "already").length;
    setNotice({ text: t("pool.bulkResult", { saved, failed, skipped }), forProfile: null });
  };

  // Read once per render rather than reached for in three places in the JSX.
  const dl = shell?.core_download ?? null;

  return (
    <div className={`app${view === "proxies" ? " proxyWorkspace" : ""}`}>
      {askDialog}
      {poolAssignment && <div className="scrim" onMouseDown={event => event.target === event.currentTarget && poolAssignment.phase !== "applying" && setPoolAssignment(null)}>
        <section className="modal poolAssignmentModal" role="dialog" aria-modal="true" aria-labelledby="pool-assignment-title">
          <header className="modalHead"><h2 id="pool-assignment-title">{t("pool.bulkTitle", { name: poolAssignment.pool.name })}</h2></header>
          <div className="poolAssignmentBody">
            <p className="hint">{t("pool.bulkHint", { count: poolAssignment.rows.length })}</p>
            <p className="small muted">{t("pool.bulkCapacityHint", { endpoints: poolAssignment.pool.members.filter(member => member.available && !member.lease_state).length })}</p>
            <ul className="poolAssignmentRows" aria-live={poolAssignment.phase === "applying" ? "polite" : undefined}>
              {poolAssignment.rows.map(row => {
                const current = row.profile.proxy_pool_name || row.profile.proxy?.name || row.profile.proxy?.display || t("pool.noCurrentProxy");
                return <li key={row.profile.id}>
                  <div><strong>{row.profile.name}</strong><span className="small muted">{t("pool.currentAssignment", { current })}</span></div>
                  <span className={`poolAssignmentStatus is-${row.status}`}>{t(`pool.bulk.${row.status}`)}</span>
                  {row.error && <p className="error small">{row.error}</p>}
                </li>;
              })}
            </ul>
          </div>
          <footer className="modalFoot">
            <span className="small muted" role="status">{poolAssignment.phase === "applying" ? t("pool.bulkApplying") : poolAssignment.phase === "done" ? t("pool.bulkDone") : ""}</span>
            <div className="spacer" />
            {poolAssignment.phase === "review" && <button className="ghost" onClick={() => setPoolAssignment(null)}>{t("ui.cancel")}</button>}
            {poolAssignment.phase === "review" && <button className="primary" disabled={busy || poolAssignment.rows.every(row => row.status !== "ready")} onClick={() => void applyPoolAssignment()}>{t("pool.bulkApply")}</button>}
            {poolAssignment.phase === "done" && <button className="primary" onClick={() => setPoolAssignment(null)}>{t("ui.close")}</button>}
          </footer>
        </section>
      </div>}
      <Sidebar
        projects={projects}
        active={active}
        shell={shell}
        me={me}
        groupNavigation={groupNavigation}
        onNavigate={(nextView, project) => void navigateWorkspace(nextView, project)}
        view={view}
        onNewProfile={() => setEditing(null)}
        onSettings={() => { setSettingsTab("general"); setSettingsOpen(true); }}
        onSupport={() => { setSettingsTab("about"); setSettingsOpen(true); }}
        onRenameProject={async (p) => {
          const name = await ask({
            title: t("proj.rename"),
            placeholder: t("proj.newName"),
            initial: p.name,
            confirmLabel: t("ui.save"),
          });
          if (!name) return;
          await api.renameProject(p.id, name, p.origin);
          await load();
          await refreshProfiles();
        }}
        onDeleteProject={async (p) => {
          const go = await ask({
            title: t("proj.delete"),
            // Naming the number is the difference between a warning someone
            // reads and one they click through.
            detail:
              p.profile_count > 0
                ? t("proj.confirmDelete", { name: p.name, n: p.profile_count })
                : t("proj.confirmDeleteEmpty", { name: p.name }),
            confirmLabel: t("ui.delete"),
            danger: true,
          });
          if (go === null) return;
          try {
            await api.deleteProject(p.id, p.origin);
          } catch (e) {
            // Reported rather than swallowed. Without this the delete failed
            // in silence and the project simply stayed in the sidebar, which
            // is indistinguishable from a click that did not register.
            reportError(e);
            return;
          }
          setActive(null);
          await load();
          // The rows change too, not just the sidebar: every profile that was
          // in this project is now in none, and until this ran the table went
          // on naming a project that no longer exists.
          //
          // `null` explicitly: see refreshProfiles.
          await refreshProfiles(null);
        }}
        /* Which side the new folder goes on is now the caller's to say, and
           the sidebar offers both when there is a server. Connected to one, the
           + used to make a project ON IT and there was no way to make a local
           folder at all -- so a local profile had nowhere to be filed, and
           "why is a local folder not being created" was the right question with
           the answer "it never was". */
        /* A whole local folder onto the server, in one action: make a project
           of the same name, then send everything in it. Per profile was the
           only way and does not survive somebody with dozens of folders. */
        onSendProject={async (p) => {
          const rows = await api.profiles(p.id, "local");
          if (rows.length === 0) return;
          const go = await ask({
            title: t("proj.sendAll"),
            detail: t("proj.sendAllConfirm", { n: String(rows.length), name: p.name }),
            confirmLabel: t("up.send"),
          });
          if (go === null) return;
          setBusy(true);
          try {
            const made = await api.createProjectIn(p.name, "team");
            const target = (made as { id: string }).id;
            // Counted, and the first failure named rather than swallowed.
            //
            // This was a bare loop that stopped on the first error and reported
            // it alone: the folder had been created by then, so the sidebar
            // showed a team project with nothing in it and a message about a
            // request, and the two did not obviously belong to each other. What
            // an operator needs to know is how many of the n arrived — and if
            // none did, that the empty folder on the server is the reason.
            let sent = 0;
            let failure: string | null = null;
            for (const row of rows) {
              try {
                await api.uploadProfile(row.id, target);
                sent++;
              } catch (e) {
                failure ??= `${row.name}: ${say(e)}`;
              }
            }
            setError(
              failure === null
                ? t("proj.sendAllDone", { n: String(sent), name: p.name })
                : t("proj.sendAllPartly", {
                    sent: String(sent),
                    n: String(rows.length),
                    name: p.name,
                    why: failure,
                  }),
            );
          } catch (e) {
            reportError(e);
          } finally {
            setBusy(false);
            await load();
            await refreshProfiles();
          }
        }}
        /* And the other end: everything in a server project, to one person.
           The dialog says what it cannot do -- a profile added tomorrow is not
           covered, because each carries its own key. */
        onShareProject={async (p) => {
          const rows = await api.profiles(p.id, "team");
          if (rows.length === 0) return;
          setError(t("proj.shareAllNote", { n: String(rows.length) }));
          setSharing(rows);
        }}
        onNewProject={async (origin) => {
          const name = await ask({
            title: origin === "local" ? t("app.newProjectHere") : t("app.newProject"),
            placeholder: t("app.projectName"),
            confirmLabel: t("ui.create"),
          });
          if (!name) return;
          await api.createProjectIn(name, origin);
          await load();
        }}
      />
      <main className="main">
        <header className="head" hidden={view === "proxies" || view === "tasks" || view === "devices"}>
          <h1>
            {view === "trash"
              ? t("trash.title")
              : view === "tasks"
                ? t("nav.tasks")
                : view === "proxies"
                ? t("nav.proxies")
                : view === "devices"
                ? t("nav.devices")
                : view === "extensions"
                ? t("nav.extensions")
                : view === "bookmarks"
                ? t("nav.bookmarks")
                : view === "assistants"
                ? t("nav.assistants")
                : view === "users"
                  ? t("nav.users")
                  : view === "sharedWithMe"
                    ? t("nav.sharedWithMe")
                    : (active?.name ?? t("nav.profiles"))}
          </h1>
          {view === "profiles" && (
            <span className="muted">{loadedProfileScope === expectedProfileScope ? t("app.profileCount", { n: profiles.length }) : t("pg.loadingProfiles")}</span>
          )}
          {view === "sharedWithMe" && (
            <span className="muted">{t("app.profileCount", { n: shared.length })}</span>
          )}
        </header>

        {showRestoreWarning && <div className="notice warnBar" role="alert">
          <span>{t("backup.restorePending")}</span>
          <button className="ghost" onClick={() => setShowRestoreWarning(false)}>{t("app.dismiss")}</button>
        </div>}
        {!shell.agent_ready && (
          <div className="notice" role="status" aria-live="polite" data-service-recovery>
            {t("app.serviceRecovering")}
          </div>
        )}

        {view!=="tasks" && farms?.farms.some(f=>f.review_required) && <div className="notice warnBar" role="status"><span>{t("task.reviewBanner")}</span><button onClick={()=>void navigateWorkspace("tasks")}>{t("nav.tasks")}</button></div>}
        {view === "tasks" && <TaskCenter snapshot={farms} error={taskError} onRefresh={refreshFarms} shell={shell} onOpenDevice={id=>{setTaskDeviceId(id);setView("devices");}}/>}

        {mirror && <MirrorWorkspace status={mirror} unavailable={mirrorError} onStatus={setMirror} onRefresh={()=>setMirrorRefresh(n=>n+1)}/>}
        {mirrorNote && <div className="notice" role="status"><span>{mirrorNote}</span><button className="ghost" onClick={()=>setMirrorNote(null)}>{t("app.dismiss")}</button></div>}

        {/* Shown before anything is attempted, not after Launch fails. The
            application is one download and the browser is another, and somebody
            who took only the first has an app that looks entirely finished
            until the moment they press the button. Saying so on arrival turns a
            confusing failure into a five-minute errand. */}
        {/* Two different situations, and they used to share one bar.
            A browser that is not installed blocks everything and needs a
            download. A FURY_CORE naming a deleted build blocks nothing any more
            — it is ignored — but it is somebody's leftover and will confuse
            them again next week, so it is worth saying without shouting. */}
        {/* A button rather than a command to paste. The browser is a second,
            134 MB download — that split is deliberate and stays — but asking
            somebody to open a terminal to finish installing a desktop
            application is asking most people to give up.

            Only ever on press. Nothing here polls for versions or downloads on
            a schedule: an anti-detect browser that phones a known host at a
            predictable time is a beacon, and this is the same request the user
            would have made by visiting the releases page. See
            agent/src/core_download.rs. */}
        {view!=="devices" && view!=="tasks" && shell.agent_ready && !shell.core_ready && (
          <div className="notice warnBar" role="status">
            <div style={{ flex: 1 }}>
              <strong>
                {shell.core_outdated
                  ? t("app.coreOutdated", {
                      have: shell.core_outdated.have.split(".")[0],
                      need: String(shell.core_outdated.need),
                    })
                  : t("app.noCore")}
              </strong>
              <div className="muted" style={{ marginTop: "var(--s-1)" }}>
                {dl?.running
                  ? dl.total > 0
                    ? t("app.coreDownloading", {
                        done: Math.round(dl.downloaded / 1e6).toString(),
                        total: Math.round(dl.total / 1e6).toString(),
                      })
                    : t("app.coreStarting")
                  : (dl?.error ??
                    (shell.core_outdated ? t("app.coreOutdatedHow") : null) ??
                    shell.core_problem ??
                    t("app.noCoreHow"))}
              </div>
              {dl?.running && dl.total > 0 && (
                <progress
                  value={dl.downloaded}
                  max={dl.total}
                  style={{ width: "100%", marginTop: "var(--s-1)" }}
                />
              )}
            </div>
            <button
              disabled={dl?.running || coreBusy}
              onClick={async () => {
                setCoreBusy(true);
                try {
                  await api.downloadCore();
                } catch (e) {
                  // Said, not swallowed: a refusal here used to vanish and the
                  // button looked dead (09.10.2026).
                  reportError(e);
                } finally {
                  // Cleared by the next poll seeing running: true. Held only
                  // for the gap between the click and that poll, so the button
                  // cannot be pressed twice into two downloads.
                  setTimeout(() => setCoreBusy(false), 3000);
                }
              }}
            >
              {dl?.running ? t("app.coreDownloadingShort") : t("app.coreDownload")}
            </button>
          </div>
        )}

        {/* Checks only announce a release. Installation requires an explicit click. */}
        {update && update.status === "available" && update.latest !== dismissed && (
          <div className="notice" role="status">
            <div style={{ flex: 1 }}>
              <strong>{t("app.updateAvailable", { version: (update.latest ?? "").replace(/^v/, ""), current: update.current })}</strong>
              <div className="muted" style={{ marginTop: "var(--s-1)" }}>
                {installing
                  ? installing.stage === "downloading" && installing.total
                    ? t("app.updateStage.downloading", {
                        percent: Math.min(100, Math.round((installing.received / installing.total) * 100)),
                      })
                    : t(`app.updateStage.${installing.stage === "downloading" ? "downloadingNoSize" : installing.stage}`)
                  : updateMessage}
              </div>
            </div>
            {update.notes && (
              <details className="updateReleaseNotes">
                <summary>{t("app.updateNotes")}</summary>
                <p>{update.notes}</p>
              </details>
            )}
            <button className="primary" disabled={!!installing || updateSettings.manualBusy} onClick={() => void installUpdate()}>
              {t("app.updateInstall")}
            </button>
            <button className="ghost" disabled={!!installing} onClick={dismiss}>
              {t("app.updateLater")}
            </button>
          </div>
        )}

        {/* Recovery (docs/25): an attempt to recover an account in this
            team, for the owner and admins who can cancel it, and the owner's
            reminder to make a recovery key. */}
        {me && shell?.mode === "team" && (
          <RecoveryBanners
            me={me}
            onOpenSettings={() => { setSettingsTab("team"); setSettingsOpen(true); }}
          />
        )}

        {/* The team server behind the newest release. Shown to owners and
            admins of a server we do not run, once per release; the steps are
            docs/14-team-server.md, "Обновление". */}
        {(() => {
          const latest = (update?.latest ?? update?.current ?? "").replace(/^v/, "");
          const host = (() => {
            try {
              return shell?.server_url ? new URL(shell.server_url).hostname : "";
            } catch {
              return "";
            }
          })();
          if (!me || !latest || !host || OUR_SERVERS.includes(host)) return null;
          if (me.role !== "owner" && me.role !== "admin") return null;
          if (me.server_version && !versionNewer(latest, me.server_version)) return null;
          // Without a version the server is older than 0.4.2; only worth
          // saying once a release that reports one exists.
          if (!me.server_version && !versionNewer(latest, "0.4.1")) return null;
          if (dismissedServer === latest) return null;
          return (
            <div className="notice" role="status">
              <div style={{ flex: 1 }}>
                <strong>
                  {me.server_version
                    ? t("app.serverUpdate", { host, version: me.server_version, latest })
                    : t("app.serverUpdateUnknown", { host, latest })}
                </strong>
                <div className="muted" style={{ marginTop: "var(--s-1)" }}>{t("app.serverUpdateHow", { latest })}</div>
              </div>
              <button
                className="ghost"
                onClick={() =>
                  void api.openUrl("https://github.com/furyteamtop/fury-antidetect-browser/blob/main/docs/14-team-server.md")
                }
              >
                {t("app.serverUpdateSteps")}
              </button>
              <button
                className="ghost"
                onClick={() => {
                  try {
                    localStorage.setItem("fury.serverUpdate.dismissed", latest);
                  } catch {
                    /* a private window: dismissed for this session only */
                  }
                  setDismissedServer(latest);
                }}
              >
                {t("app.updateLater")}
              </button>
            </div>
          );
        })()}

        {/* The right Chrome, an older build of it -- agent/src/main.rs,
            core_stale. Profiles keep launching; this only offers the build
            the application expects, and says what the old one lacks. A
            tester ran the 0.2.3 core for days with Chromium's icon and
            without the canvas fixes, because nothing said a newer one
            existed (02.10.2026). Same download as the bar above, on press. */}
        {shell.agent_ready && shell.core_ready && shell.core_stale && (
          <div className="notice" role="status">
            <div style={{ flex: 1 }}>
              <strong>
                {shell.core_stale.have
                  ? t("app.coreStale", { have: shell.core_stale.have, need: shell.core_stale.need })
                  : t("app.coreStaleUnknown", { need: shell.core_stale.need })}
              </strong>
              <div className="muted" style={{ marginTop: "var(--s-1)" }}>
                {dl?.running
                  ? dl.total > 0
                    ? t("app.coreDownloading", {
                        done: Math.round(dl.downloaded / 1e6).toString(),
                        total: Math.round(dl.total / 1e6).toString(),
                      })
                    : t("app.coreStarting")
                  : (dl?.error ?? t("app.coreStaleHow", { what: t(coreWhat(shell.core_stale.need)) }))}
              </div>
              {dl?.running && dl.total > 0 && (
                <progress
                  value={dl.downloaded}
                  max={dl.total}
                  style={{ width: "100%", marginTop: "var(--s-1)" }}
                />
              )}
            </div>
            <button
              disabled={dl?.running || coreBusy}
              onClick={async () => {
                setCoreBusy(true);
                try {
                  await api.downloadCore();
                } catch (e) {
                  reportError(e);
                } finally {
                  setTimeout(() => setCoreBusy(false), 3000);
                }
              }}
            >
              {dl?.running ? t("app.coreDownloadingShort") : t("app.coreUpdate")}
            </button>
          </div>
        )}

        {shell.agent_ready && shell.core_ready && shell.core_problem && (
          <div className="notice" role="status">
            <div>
              <strong>{t("app.staleCoreVar")}</strong>
              <div className="muted" style={{ marginTop: "var(--s-1)" }}>
                {shell.core_problem}
              </div>
            </div>
          </div>
        )}

        {notice && (
          <div className="notice infoBar" role="status">
            {notice.text}
            <button className="ghost" onClick={() => setNotice(null)}>
              {t("app.dismiss")}
            </button>
          </div>
        )}

        {error && (
          <div className="notice" role="status">
            {error}
            {noProxyFor && (
              <button
                className="primary"
                onClick={() => {
                  setEditTab("Proxy");
                  setEditing(noProxyFor);
                  setError(null);
                  setNoProxyFor(null);
                }}
              >
                {t("app.openProxySettings")}
              </button>
            )}
            <button className="ghost" onClick={() => { setError(null); setNoProxyFor(null); }}>
              {t("app.dismiss")}
            </button>
          </div>
        )}

        {view === "profiles" && (
          <div className="toolbar">
            <ProfileViews key={workspaceScope} prefs={workspace.prefs} filters={workspaceFilters} active={active} projects={projects} onApply={applyView} onChange={workspace.update} error={workspace.error} onReset={workspace.reset} onRetry={workspace.retry} disabled={busy} />
            {/* No "New profile" here. It is the first thing in the sidebar,
                permanently, and a second copy of the primary action a few
                pixels away is two places to look for one decision.

                Making MANY is a different decision and does belong here: it is
                the one people reach for after the first few profiles, and it
                acts on the project this toolbar is already filtering. */}
            {/* The three ways to get many profiles at once, in one menu: three
                buttons of their own pushed the filters and Refresh onto a
                second line at an ordinary window width (14.10.2026).

                CSV and the other antidetect import into this computer only: a
                team profile's proxy carries sealed credentials on the server --
                see CsvImport. Offered whenever the profiles would land here:
                local mode, a local project, or no project on a connected shell.
                It used to follow the shell's mode alone, so a connected shell
                never showed it, even inside a local project (reported
                10.10.2026: "where is the import"). */}
            <Select
              aria-label={t("bar.addMany")}
              style={{ width: "auto" }}
              value=""
              onChange={(e) => {
                const v = e.target.value;
                if (v === "many") setBulk(null);
                else if (v === "csv") setCsv(true);
                else if (v === "antidetect") setGologin(true);
                else if (v === "browser") setBrowserImport(true);
              }}
            >
              <option value="">{t("bar.addMany")}</option>
              <option value="many">{t("bp.button")}</option>
              {importsHere && <option value="csv">{t("csv.button")}</option>}
              {importsHere && <option value="antidetect">{t("gl.button")}</option>}
              {importsHere && <option value="browser">{t("browserImport.button")}</option>}
            </Select>
            <input
              className="search" id="profile-search" aria-label={t("bar.search")} maxLength={500}
              placeholder={t("bar.search")}
              value={query}
              onChange={(e) => setWorkspaceFilters({...workspaceFilters, query: e.target.value})}
            />
            {tags.length > 0 && (
              <Select aria-label={t("bar.allTags")} style={{ width: "auto" }} value={tag} onChange={(e) => setWorkspaceFilters({...workspaceFilters, tag: e.target.value})}>
                <option value="">{t("bar.allTags")}</option>
                <option value={"\u0000none"}>{t("bar.untagged")}</option>
                {tags.map((x) => (
                  <option key={x} value={x}>
                    {x}
                  </option>
                ))}
              </Select>
            )}
            {stages.length > 0 && (
              <Select aria-label={t("bar.allStages")} style={{ width: "auto" }} value={stage} onChange={(e) => setWorkspaceFilters({...workspaceFilters, stage: e.target.value})}>
                <option value="">{t("bar.allStages")}</option>
                <option value={"\u0000none"}>{t("bar.noStage")}</option>
                {stages.map((x) => (
                  <option key={x} value={x}>
                    {isSuggested(x) ? t(`status.${x}` as never) : x} ({stageCounts.get(x)})
                  </option>
                ))}
              </Select>
            )}
            <label className="row" style={{ gap: 6, whiteSpace: "nowrap" }}>
              <input
                type="checkbox"
                style={{ width: 14, height: 14, accentColor: "var(--accent)" }}
                checked={openOnly}
                onChange={(e) => setWorkspaceFilters({...workspaceFilters, openOnly: e.target.checked})}
              />
              <span className="muted small">
                {t("bar.openOnly", { n: runningCount })}
              </span>
            </label>
            <label className="profileFieldToggle"><input type="checkbox" checked={favoritesOnly} onChange={e => setWorkspaceFilters({...workspaceFilters, favoritesOnly: e.target.checked})} />{t("pw.favorites")}</label>
            {(query || tag || stage || openOnly || favoritesOnly) && <button className="ghost" onClick={() => setWorkspaceFilters(EMPTY_PROFILE_FILTERS)}>{t("pw.reset")}</button>}
            <div className="spacer" />
            <IconButton
              icon="refresh"
              label={t("bar.refresh")}
              onClick={() => void refreshProfiles()}
            />
            {/* Its own line, always: it appears and disappears with the
                selection, and a block that reflows the filters above it every
                time a checkbox is ticked is the "visual mess" this replaced. */}
            {chosen.length > 0 && (
              <div className="bulk">
                {/* One kind of control, each saying what it does in words, in
                    the order a person reaches for them: what is selected, open
                    or close it, where it lives, who gets it, its proxy, the
                    rest, and Delete apart at the end. Until 14.10.2026 this was
                    text buttons, bare icons and two dropdowns side by side, and
                    the way to hand a profile from this machine to the team was
                    an unlabelled arrow that filed it into a project of its own
                    choosing ("I don't understand how to give my team access"). */}
                <span className="muted small">{t("bar.selected", { n: chosen.length })}</span>
                <button disabled={busy} onClick={() => setAnnotations(chosen)}>{t("pw.bulkEdit")}</button>
                <button className="ghost" onClick={() => setSelected(new Set())}>
                  {t("bar.clearSelection")}
                </button>
                <span className="bulkGap" />
                {openable.length > 0 && (
                  <button disabled={busy} onClick={openMany}>
                    {t("bar.openSelected", { n: openable.length })}
                  </button>
                )}
                {closable.length > 0 && (
                  <button
                    disabled={busy}
                    onClick={async () => {
                      setBusy(true);
                      for (const p of closable) await api.stop(p.id, p.origin);
                      await refreshProfiles();
                      setBusy(false);
                    }}
                  >
                    {t("bar.closeSelected", { n: closable.length })}
                  </button>
                )}
                {/* Where the selection lives, both sides in one list. A folder
                    on the same side is a move, as before. A team project for
                    profiles from this machine is how the team gets them: they
                    go to the server, into that project, and everyone the
                    project is open to sees them -- the copy here goes to the
                    trash, so the profile is not listed twice. The other way
                    (server to this machine) does not exist, so a team selection
                    is offered team projects only. */}
                {(() => {
                  const side = chosen.every((p) => p.origin === "local")
                    ? "local"
                    : chosen.every((p) => p.origin === "team")
                      ? "team"
                      : null;
                  const here = projects.filter((p) => p.origin === "local");
                  const team = projects.filter((p) => p.origin === "team");
                  if (here.length + team.length === 0) return null;
                  const sendToTeam = async (target: string) => {
                    const project = projects.find((p) => p.id === target)?.name ?? "";
                    const go = await ask({
                      title: t("bar.moveTo"),
                      detail: t("up.moveConfirm", { n: String(chosen.length), project }),
                      confirmLabel: t("up.moveGo"),
                    });
                    if (go === null) return;
                    setBusy(true);
                    setError(null);
                    let moved = 0;
                    let proxyMoved = false;
                    try {
                      for (const p of chosen) {
                        const r = await api.uploadProfile(p.id, target);
                        proxyMoved = proxyMoved || r.proxy_moved;
                        // Only once it is on the server: a failed send leaves
                        // the profile where it was.
                        await api.deleteProfile(p.id, "local");
                        moved += 1;
                      }
                    } catch (e) {
                      reportError(e);
                    } finally {
                      setSelected(new Set());
                      await load();
                      await refreshProfiles();
                      setBusy(false);
                    }
                    if (moved > 0) {
                      setNotice({
                        text: t("up.moved", { n: moved, project }) + (proxyMoved ? " " + t("up.proxyMoved") : ""),
                        forProfile: null,
                      });
                    }
                  };
                  return (
                    <Select
                      style={{ width: "auto" }}
                      value=""
                      disabled={busy || side === null}
                      title={side === null ? t("bar.moveMixed") : undefined}
                      onChange={async (e) => {
                        const to = e.target.value;
                        if (to === "") return;
                        if (side === "local" && team.some((p) => p.id === to)) {
                          await sendToTeam(to);
                          return;
                        }
                        setBusy(true);
                        try {
                          // "\u0000none" rather than "" for out-of-every-folder:
                          // an empty value is the placeholder, and the two must
                          // not be the same string or picking one does nothing.
                          await api.moveProfiles(
                            chosen.map((p) => p.id),
                            to === "\u0000none" ? null : to,
                            chosen[0].origin,
                          );
                          setSelected(new Set());
                          await load();
                          await refreshProfiles();
                        } catch (err) {
                          reportError(err);
                        } finally {
                          setBusy(false);
                        }
                      }}
                    >
                      <option value="">{t("bar.moveTo")}</option>
                      {side === "local" && (
                        <optgroup label={t("app.projectsHere")}>
                          {here.map((p) => (
                            <option key={p.id} value={p.id}>
                              {p.name}
                            </option>
                          ))}
                          {/* Out of every folder is a local idea: on a server a
                              profile always belongs to a project, because the
                              project is what carries access to it. */}
                          <option value={"\u0000none"}>{t("bar.moveOut")}</option>
                        </optgroup>
                      )}
                      {team.length > 0 && (
                        <optgroup label={t("app.projectsTeam")}>
                          {team.map((p) => (
                            <option key={p.id} value={p.id}>
                              {p.name}
                            </option>
                          ))}
                        </optgroup>
                      )}
                    </Select>
                  );
                })()}
                {/* To one person, by address -- not the same thing as the
                    team. The hover says which is which. A profile from this
                    machine is copied to the server on the way, by the dialog. */}
                {!local && (
                  <button disabled={busy} title={t("bar.shareWhy")} onClick={() => setSharing(chosen)}>
                    {t("row.share")}
                  </button>
                )}
                {/* Proxy for the whole selection (5.7). Offered when every
                    chosen row is on the side the proxy list describes: the
                    list is this machine's in local mode and the server's
                    otherwise, and a local profile cannot point at a server
                    proxy. "Each its own" hands out proxies nobody uses yet,
                    one per profile — the answer to the household warning in
                    the proxy column. */}
                {(() => {
                  const side = local ? "local" : "team";
                  if (!proxyList || proxyList.length === 0 || !chosen.every((p) => p.origin === side)) return null;
                  const used = new Set(profiles.map((p) => p.proxy?.id).filter(Boolean));
                  const free = proxyList.filter((x) => !used.has(x.id));
                  const assign = async (pairs: [Profile, string | null][]) => {
                    setBusy(true);
                    setError(null);
                    let failed = 0;
                    for (const [p, id] of pairs) {
                      try {
                        // The agent takes the id and refuses a partial proxy
                        // object; the server path reads `proxy.id`. Each side
                        // gets the shape it reads.
                        await api.saveProfile(
                          local ? { ...p, proxy_id: id ?? "", proxy: null, proxy_pool_id: null } : { ...p, proxy: id ? { id } : null },
                          p.origin,
                        );
                      } catch {
                        failed++;
                      }
                    }
                    setSelected(new Set());
                    await refreshProfiles();
                    setBusy(false);
                    setNotice({ text: failed > 0 ? t("bar.proxySetFailed", { n: pairs.length - failed, f: failed }) : t("bar.proxySet", { n: pairs.length }), forProfile: null });
                  };
                  return (
                    <Select
                      style={{ width: "auto" }}
                      value=""
                      disabled={busy}
                      onChange={(e) => {
                        const v = e.target.value;
                        if (v === "") return;
                        if (v === "\u0000each") {
                          void assign(chosen.map((p, i) => [p, free[i].id] as [Profile, string]));
                        } else if (v === "\u0000none") {
                          void assign(chosen.map((p) => [p, null] as [Profile, null]));
                        } else {
                          void assign(chosen.map((p) => [p, v] as [Profile, string]));
                        }
                      }}
                    >
                      <option value="">{t("bar.proxyTo")}</option>
                      <option value={"\u0000each"} disabled={free.length < chosen.length}>
                        {t("bar.proxyEach", { n: free.length })}
                      </option>
                      {proxyList.map((x) => (
                        <option key={x.id} value={x.id}>
                          {countryPrefix(x.last_country)}{x.name}{x.last_country ? "" : ` · ${x.host}`}{used.has(x.id) ? ` · ${t("px.usedByN", { n: profiles.filter((p) => p.proxy?.id === x.id).length })}` : ""}
                        </option>
                      ))}
                      {/* A team profile must have a proxy: the server refuses one without. */}
                      {local && <option value={"\u0000none"}>{t("bar.proxyNone")}</option>}
                    </Select>
                  );
                })()}
                {local && proxyPools.length > 0 && chosen.every(profile => profile.origin === "local") && (
                  <Select
                    style={{ width: "auto" }}
                    value=""
                    disabled={busy}
                    aria-label={t("pool.bulkAssign")}
                    onChange={event => {
                      const pool = proxyPools.find(item => item.id === event.target.value);
                      if (pool) reviewPoolAssignment(pool);
                    }}
                  >
                    <option value="">{t("pool.bulkAssign")}</option>
                    {proxyPools.map(pool => {
                      const available = pool.members.filter(member => member.available && !member.lease_state).length;
                      return <option key={pool.id} value={pool.id}>{pool.name} · {t("pool.freeCount", { free: available, total: pool.members.length })}</option>;
                    })}
                  </Select>
                )}
                {/* A team profile is warmed the way it is opened: under its
                    lock, so only by someone who may open it. */}
                {chosen.length >= 1 && chosen.every((p) => p.permissions.includes("launch")) && (
                  <button disabled={busy} title={t("warm.why")} onClick={() => setTaskFor(chosen)}>
                    {t("warm.button", { n: chosen.length })}
                  </button>
                )}
                {chosen.length >= 2 && local && (
                  <button
                    disabled={busy}
                    title={t("mx.startHint")}
                    onClick={()=>setMirrorFor(chosen)}
                  >
                    {t("mir.start", { n: chosen.length })}
                  </button>
                )}
                {/* One profile, not many. Copying acts on a single source and
                    cookies belong to a single jar, so offering either for a
                    multi-selection would mean guessing which one was meant. */}
                {chosen.length === 1 && (
                  <>
                    <button disabled={busy} onClick={() => setBulk(chosen[0])}>
                      {t("bar.cloneOne")}
                    </button>
                    <button disabled={busy} onClick={() => setCookieKey(profileKey(chosen[0]))}>
                      {t("activity.entry")}
                    </button>
                  </>
                )}
                <button
                  className="danger bulkDelete"
                  title={closable.length > 0 ? t("row.closeFirst") : undefined}
                  disabled={busy || closable.length > 0}
                  onClick={async () => {
                    const go = await ask({
                      title: t("bar.deleteSelected", { n: chosen.length }),
                      detail: t("bar.confirmDeleteMany", { n: chosen.length }),
                      confirmLabel: t("ui.delete"),
                      danger: true,
                    });
                    if (go === null) return;
                    setBusy(true);
                    for (const p of chosen) await api.deleteProfile(p.id, p.origin);
                    setSelected(new Set());
                    await load();
                    await refreshProfiles();
                    setBusy(false);
                  }}
                >
                  {t("bar.deleteSelected", { n: chosen.length })}
                </button>
              </div>
            )}

          </div>
        )}

        {/* No project selected is not the same as a project with no profiles,
            and saying the latter to someone who has been granted nothing sends
            them looking for a profile list that was never theirs. */}
        {view === "devices" && local && <Devices initialDeviceId={taskDeviceId} onConfigure={()=>{setSettingsTab("devices");setSettingsOpen(true);}}/>}
        {view === "proxies" && (
          <Proxies
            key={proxyScope}
            draftScope={proxyScope}
            settingsOpen={settingsOpen}
            onFrontSettings={() => {setSettingsTab("network");setSettingsOpen(true);}}
            onOpenProfiles={() => setView("profiles")}
            profiles={profiles}
            local={local}
            myEmail={me?.email ?? null}
            canCheck={local || me?.role === "owner" || me?.role === "admin"}
            onCheckProxy={(proxy, checker) => runProxyAction("check", local ? "local" : "team", proxy.id, checker)}
            onRotateProxy={(proxy) => runProxyAction("rotate", "local", proxy.id)}
            canRotate={local}
            proxyActionFor={(proxy) => visibleProxyActions.get(proxyActionKey(local ? "local" : "team", proxy.id))}
            onProxySaved={(id) => {
              const key = proxyActionKey(local ? "local" : "team", id);
              setProxyActions((actions) => {
                if (!actions.has(key)) return actions;
                const next = new Map(actions);
                next.delete(key);
                return next;
              });
            }}
          />
        )}
        {view === "extensions" && <ExtensionsView profiles={profiles} />}
        {view === "bookmarks" && <BookmarksView profiles={profiles} />}
        {view === "assistants" && <AssistantsView />}

        {view === "users" && (
          <Users
            projects={projects}
            local={local}
            serverUrl={shell.server_url}
            onSignOut={signOut}
            onConnect={() => { setSettingsTab("team"); setSettingsOpen(true); }}
          />
        )}

        {view === "trash" && (
          <Trash
            onChanged={async () => {
              await load();
              await refreshProfiles();
            }}
          />
        )}

        {/* Borrowed profiles, in a room of their own.
            Not merged into the main list, and deliberately: one of these can be
            taken back while you are looking at it, its name was chosen by
            somebody else, and two people can both have a "Shop DE". The column
            that shows a project shows who lent it instead. */}
        {view === "sharedWithMe" && (
          <div className="tableWrap">
            {shared.length === 0 ? (
              <p className="muted" style={{ padding: "var(--s-3)" }}>{t("shared.empty")}</p>
            ) : (
              <ProfileTable
                profiles={shared}
                frontProxyEnabled={shell.front_proxy_enabled}
                showProject
                selected={new Set()}
                selectedCount={0}
                onToggle={() => {}}
                onToggleAll={() => {}}
                me={me}
                thisMachine={shell.machine_name}
                local={false}
                busy={busy}
                native={shell.native}
                switching={switchingProfiles}
                onSwitch={onSwitch}
                onStop={onStop}
                onHealth={setHealthFor}
                healthScope={workspaceScope} healthRevision={healthRevision}
              />
            )}
          </div>
        )}

        {view === "profiles" && (
          <div className="tableWrap">
            {active && groupData && <ProfileGroupToolbar key={groupWorkspace.key} project={active} data={groupData} selected={chosen} currentProfiles={profiles} sorting={selectedSection?.sort?.key ?? (selectedSection ? null : workspace.prefs.sort.key)}
              canManage={canManageGroups} disabled={busy || groupWorkspace.saving || !!groupWorkspace.error} complete={groupsComplete}
              refreshDisabled={busy || groupWorkspace.saving || groupWorkspace.loading}
              onSort={setGroupSort} onApply={groupWorkspace.apply} onChanged={() => setSelected(new Set())}
              onRefresh={async () => {await refreshProfiles(); return await groupWorkspace.refresh();}} />}
            {active && groupData && <p className="hint small profileGroupHint">{t("pg.sharedOrder")}</p>}
            {orderPending && <div className="profileGroupOrderFeedback" role="status"><span>{t("pg.orderPending", {name: orderPending.name})}</span>
              <button disabled={!canReorder || groupWorkspace.loading} onClick={() => void reorder(orderPending.intent)}>{t("pg.retryOrder")}</button>
              <button className="ghost" disabled={groupWorkspace.saving} onClick={() => setGroupOrderPending(null)}>{t("ui.cancel")}</button></div>}
            <p className="profileListCount" role="status">{loadedProfileScope === expectedProfileScope ? t("pw.count", { shown: shownCount, total: profiles.length, selected: chosen.length }) : t("pg.loadingProfiles")}</p>
            {loadedProfileScope !== expectedProfileScope ? <p className="empty pad">{t("pg.loadingProfiles")}</p> : matches.length === 0 && profiles.length > 0 ? <p className="empty pad">{t("pw.empty")}</p> : <ProfileTable
              profiles={matches}
              sections={sections} manualRanks={groupRanks}
              onCollapseSection={ref => {setSelected(new Set()); workspace.update(p => ({...p, grouping: {...p.grouping, collapsed: p.grouping.collapsed.includes(ref) ? p.grouping.collapsed.filter(key => key !== ref) : [...p.grouping.collapsed, ref]}}));}}
              onReorder={reorder} orderRevision={groupData?.revision}
              interactionKey={JSON.stringify([expectedProfileScope,workspaceFilters,workspace.prefs.grouping.selected,workspace.prefs.grouping.collapsed,workspace.prefs.grouping.sort,workspace.prefs.grouping.profileSorts,!active ? groupOverview.map(scope => [groupRef(scope.project,null),!!scope.data,!scope.error]) : null])}
              canReorderGroups={canReorder && workspace.prefs.grouping.sort.key === "manual" && workspace.prefs.grouping.sort.dir === "asc" && sections?.length === (groupData?.groups.length ?? 0) + 1}
              canReorderProfiles={canReorder}
              columns={workspace.prefs.columns} favorites={favorites}
              onFavorite={p => workspace.update(w => ({ ...w, favorites: w.favorites.includes(profileKey(p)) ? w.favorites.filter(k => k !== profileKey(p)) : [...w.favorites, profileKey(p)] }))}
              sorting={{ ...currentGroupSort, click: (key, first) => workspace.update(p => selectedSection ? {...p, grouping: {...p.grouping, profileSorts: {...p.grouping.profileSorts, [selectedSection.ref]: nextSort(currentGroupSort, key, first)}}} : { ...p, sort: nextSort(p.sort, key, first) }) }}
              frontProxyEnabled={shell.front_proxy_enabled}
              showProject={active === null}
              selected={selected}
              selectedCount={chosen.length}
              onToggle={toggle}
              onToggleAll={toggleAll}
              me={me}
              thisMachine={shell.machine_name}
              local={local}
              busy={busy}
              native={shell.native}
              switching={switchingProfiles}
              onSwitch={onSwitch}
              onStop={onStop}
              onEdit={(p) => { setEditTab(undefined); setEditing(p); }}
              onEditProxy={(p) => { setEditTab("Proxy"); setEditing(p); }}
              onCheckProxy={checkProfileProxy}
              onRotateProxy={rotateProfileProxy}
              proxyActions={visibleProxyActions}
              onExtensions={setExtFor}
              onShare={local ? undefined : (p) => setSharing([p])}
              onNetwork={setNetFor}
              onHealth={setHealthFor}
              onCookies={p => setCookieKey(profileKey(p))}
              healthScope={workspaceScope} healthRevision={healthRevision}
              onClone={(p) => setBulk(p)}
              personas={personaIds}
              sharing={exitCounts}
              /* Offered always, and gated per row rather than per mode.
                 It used to be handed over only in local mode, so connecting to
                 a server removed the delete button from EVERY row -- including
                 the local ones now shown beside the server's, which the server
                 has no say over at all. The table shows it when the row's own
                 permissions allow it, and a local row carries all of them. */
              onDelete={
                (async (p) => {
                      const go = await ask({
                        title: t("row.delete"),
                        detail: t("row.confirmDelete", { name: p.name }),
                        confirmLabel: t("ui.delete"),
                        danger: true,
                      });
                      if (go === null) return;
                      await api.deleteProfile(p.id, p.origin);
                      await refreshProfiles();
                })
              }
            />}
          </div>
        )}

        {annotations && <ProfileAnnotations key={workspaceScope} profiles={annotations} onClose={() => setAnnotations(null)} onBusy={setBusy} onRefresh={refreshProfiles} />}

        {sharing && (
          <ShareDialog
            profiles={sharing}
            onClose={() => {
              setSharing(null);
              void refreshProfiles();
            }}
          />
        )}

        {paletteOpen && (
          <CommandPalette
            actions={[
              ...profileCommands.filter(c => c.recentAt !== undefined),
              ...commands,
              ...profileCommands.filter(c => c.recentAt === undefined),
              ...projects.map((p) => ({
                id: `go:${p.origin}:${p.id}`,
                label: p.name,
                hint: t("app.projects"),
                run: () => void navigateWorkspace("profiles", p),
              })),
            ]}
            onClose={() => setPaletteOpen(false)}
          />
        )}

        {settingsOpen && (
          <Settings
            updates={updateSettings}
            shell={shell}
            initialTab={settingsTab}
            hasProject={active !== null}
            onExport={exportProject}
            onImport={importProject}
            onChanged={setShell}
            onEnrol={() => {
              setSettingsOpen(false);
              setEnrolling(true);
            }}
            onSignup={() => {
              setSettingsOpen(false);
              setSigningUp(true);
            }}
            onClose={() => setSettingsOpen(false)}
          />
        )}

        {editing !== undefined && (
          <ProfileDialog
            identityScope={workspaceScope}
            creationGrouping={creationGrouping}
            frontProxyEnabled={shell.front_proxy_enabled}
            projectId={active?.id ?? null}
            teamProjects={projects.filter((p) => p.origin === "team")}
            editing={editing}
            origin={newOrigin}
            canChoose={canChooseOrigin}
            initialTab={editTab}
            onClose={() => { setEditing(undefined); setEditTab(undefined); void refreshProfiles(); void groupWorkspace.refresh(); }}
            onSaved={async () => {
              await load();
              await refreshProfiles();
              await groupWorkspace.refresh();
              setEditing(undefined);
              setEditTab(undefined);
            }}
          />
        )}

        {bulk !== undefined && (
          <BulkProfiles
            creationGrouping={creationGrouping}
            cloneOf={bulk}
            projectId={active?.id ?? null}
            origin={newOrigin}
            canChoose={canChooseOrigin}
            onClose={() => {setBulk(undefined); void refreshProfiles(); void groupWorkspace.refresh();}}
            onDone={() => setSelected(new Set())}
          />
        )}
        {csv && (
          <CsvImport
            creationGrouping={creationGrouping}
            projectId={active?.origin === "local" ? active.id : null}
            onDone={async () => {await refreshProfiles(); await groupWorkspace.refresh();}}
            onClose={() => setCsv(false)}
          />
        )}

        {gologin && (
          <AntidetectImport
            creationGrouping={creationGrouping}
            projectId={active?.origin === "local" ? active.id : null}
            onDone={async () => {await refreshProfiles(); await groupWorkspace.refresh();}}
            onClose={() => setGologin(false)}
          />
        )}

        {browserImport && (
          <BrowserImport
            profiles={profiles}
            onDone={async () => { await refreshProfiles(); await groupWorkspace.refresh(); }}
            onClose={() => setBrowserImport(false)}
          />
        )}

        {cookieProfile && (
          <Cookies key={`${workspaceScope}:${cookieKey}`}
            profile={{...cookieProfile,running:isOpenHere(cookieProfile,{local,userId:me?.user_id,machine:shell.machine_name})}}
            onClose={() => setCookieKey(null)}
            onStart={async () => { await api.launch(cookieProfile.id, false, cookieProfile.origin, true); workspace.update(p => recordProfileUse(p, cookieProfile, Date.now())); await refreshProfiles(); }} />
        )}
        {mirrorFor&&<MirrorStart profiles={mirrorFor} current={mirror} onStatus={s=>setMirror(s.active?s:null)} onStarted={()=>{void refreshProfiles();}} onClose={()=>setMirrorFor(null)}/>}
        {taskFor&&<TaskEditor initialProfiles={taskFor} shell={shell} onClose={()=>setTaskFor(null)} onCreated={async(_id,note)=>{await refreshFarms();setTaskFor(null);setView("tasks");if(note)setMirrorNote(note);}}/>}
        {healthFor && <HealthCheck key={`${workspaceScope}:${profileKey(healthFor)}`} profile={healthFor} onClose={() => {setHealthFor(null); setHealthRevision(value => value + 1);}} onStarted={async () => { workspace.update(p => recordProfileUse(p, healthFor, Date.now())); await refreshProfiles(); }} />}
        {netFor && netFor.proxy && (
          <NetworkReport proxy={netFor.proxy} onClose={() => setNetFor(null)} />
        )}
        {extensionProfile && (
          <Extensions
            profile={extensionProfile}
            running={isOpenHere(extensionProfile, { local, userId: me?.user_id, machine: shell.machine_name })}
            onClose={() => setExtFor(null)}
          />
        )}
      </main>
    </div>
  );
}

/** A restriction as a sentence, from the flag the server sends.
 *
 *  Spelled out rather than composed as `restrict.${k}`: the flags arrive as
 *  free text over the wire, and a key built from one would neither typecheck
 *  nor fail visibly — it would render the key, which is the thing this exists
 *  to stop. An unknown flag falls back to `restrict.other`, so a server that
 *  learns a new one says something true rather than something raw. */
function restrictionKey(
  flag: string,
): "restrict.autofillOnly" | "restrict.denyCdp" | "restrict.lockDataExport" | "restrict.lockDevtools" | "restrict.wipeOnExit" | "restrict.other" {
  switch (flag) {
    case "autofill_only":
      return "restrict.autofillOnly";
    case "deny_cdp":
      return "restrict.denyCdp";
    case "lock_data_export":
      return "restrict.lockDataExport";
    case "lock_devtools":
      return "restrict.lockDevtools";
    case "wipe_on_exit":
      return "restrict.wipeOnExit";
    default:
      return "restrict.other";
  }
}
