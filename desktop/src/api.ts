// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

// The server is the only authority on what a user may do. Nothing here decides
// permissions; it reads the set the server resolved and renders accordingly.
//
// Two transports, one surface:
//
//   * In the packaged app, every call is a Tauri command. The session token
//     lives in Rust and in the OS keychain, and never enters this document.
//   * Under `npm run dev` in a plain browser there is no Rust side, so calls go
//     out via fetch through Vite's proxy and the token sits in localStorage.
//
// The browser path is kept because the edit-reload loop for the interface is
// seconds there and tens of seconds through a Tauri rebuild. It is a
// development convenience and is not what ships — which is why the token
// handling differs, and why that difference is stated here rather than hidden.

import { invoke } from "@tauri-apps/api/core";

export const isDesktop =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export interface ProfileSheet {name: string; rows: string[][]}

export interface BackupSummary {
  id: string; path: string; created_at: string; app_version: string;
  profiles: number; proxies: number; cookie_profiles: number; files: number;
  bytes: number; plain_bytes: number; sha256: string;
}

export interface DeviceHostConfig {distribution:string;sdk_root:string}
export interface CloudDevice {
  id:string;name:string;node:DeviceHostConfig;ram_mib:number;cores:number;width:number;height:number;density:number;
  proxy_id:string|null;pool_id:string|null;dns_url:string;dns_ca_pem:string|null;
  state:"creating"|"stopped"|"starting"|"running"|"stopping"|"needs_recovery"|"error";
  generation:string;revision:string;created_at:number;updated_at:number;last_error:string|null;
}
export type DeviceDraft=Pick<CloudDevice,"name"|"ram_mib"|"cores"|"width"|"height"|"density"|"proxy_id"|"pool_id"|"dns_url"|"dns_ca_pem">;
export interface DeviceHostReport {
  protocol:number;sdk_root:string;verified:boolean;memory_available:number;disk_available:number;
  checks:{id:string;state:"verified"|"action_required";detail:string}[];
}
export interface DeviceHostChecked {config:DeviceHostConfig;report:DeviceHostReport}
export interface BackupRestored {
  id: string; path: string; profiles: number; proxies: number; cookie_profiles: number; files: number; plain_bytes: number;
}
export interface BackupStatus {
  id: string | null; operation: "create" | "verify" | "restore" | null;
  state: "idle" | "running" | "cancelling" | "complete" | "cancelled" | "interrupted" | "failed";
  status_saved?: false;
  stage: string; result: (BackupSummary & { history_saved?: false }) | BackupRestored | null; error: string | null;
}
export type BackupOperation =
  | {operation: "create"; directory: string; password: string; ui: Record<string, string>}
  | {operation: "verify"; path: string; password: string}
  | {operation: "restore"; path: string; password: string; target: string};

export type Perm =
  | "view" | "launch" | "edit_profile" | "edit_fingerprint" | "edit_proxy"
  | "reveal_secrets" | "export_cookies" | "create_profile" | "delete_profile"
  | "manage_access" | "read_site_activity" | "manage_site_data" | "manage_groups" | "reset_profile";

export interface Project {
  /** Which world it lives in: this machine, or the server. */
  origin: Origin;
  id: string;
  name: string;
  profile_count: number;
  /** Resolved on the server; absent on older clients means no new authority. */
  permissions?: Perm[];
}

export interface ProxySummary {
  id: string;
  name: string;
  kind: string;
  /** Already masked by the server when the caller lacks reveal_secrets.
   *  Never masked in local mode — there is nobody to hide it from. */
  display: string;
  has_rotation?: boolean;
  country: string | null;
  last_ip?: string | null;
  /** The exit's zone from the last check, if any — what "follow the exit" resolves to. */
  last_timezone?: string | null;
}

export interface LockInfo {
  user_id: string;
  user_email: string;
  machine_name: string;
  acquired_at: string;
  expires_at: string;
}

/** A login stored beside a profile: what a shared account needs besides cookies. */
export interface Credential {
  id: string;
  profile_id: string;
  label: string;
  site: string;
  /** Team server revision used to bind one-shot fill authorization to this exact record. */
  revision?: string;
  /** Metadata-only team row: password/username are intentionally not disclosed. */
  autofill_only?: boolean;
  username: string | null;
  password: string | null;
  /** An `otpauth://` URI once saved; a bare base32 secret is accepted on input.
   *  Present here because the operator has to be able to see and correct what
   *  they typed — there is nobody on this machine to hide it from. */
  totp: string | null;
  notes: string;
  /** Team mode only: sealed secrets could not be opened with this machine's
   *  organisation key, usually after a key rotation. */
  unreadable?: boolean;
}

export interface TotpCode {
  code: string;
  seconds_remaining: number;
  /** The one after this. Shown so a code handed over with two seconds left is
   *  not a login that fails for a reason nobody blames on the clock. */
  next: string;
}

/** Which world a row came from: this machine's own store, or the server.
 *
 *  Connected to a server the list carries both, so the shell's mode no longer
 *  tells an action where to send itself -- the row does. Every call that acts
 *  on ONE existing profile passes it. */
export type Origin = "local" | "team" | "shared";

export interface ProfileGroupSnapshot {
  revision: number;
  groups: { id: string; parent_id?: string | null; name: string; rank: number; revision: number; created_at: string; profile_count: number }[];
  members: { profile_id: string; group_id: string | null; rank: number }[];
}
export type ProfileGroupEdit = {
  expected_revision: number;
  change: { action: "create"; name: string; parent_id?: string | null } | { action: "rename"; id: string; name: string }
    | { action: "move_group"; id: string; parent_id: string | null }
    | { action: "delete"; id: string } | { action: "assign"; profile_ids: string[]; group_id: string | null }
    | { action: "reorder_group"; id: string; previous_id: string | null; next_id: string | null }
    | { action: "reorder_profiles"; profile_ids: string[]; group_id: string | null; previous_id: string | null; next_id: string | null };
};

export interface Profile {
  id: string;
  origin: Origin;
  /** How many people hold this profile through a share. Zero for a local one. */
  shared_with: number;
  /** Team profiles: the current version's size on the server, encrypted and
   *  compressed. Absent before the first upload and from older servers. */
  bundle_bytes?: number | null;
  /** Null when the profile is in no project. Profiles is the master list —
   *  every profile on this machine — and a project is a grouping a profile can
   *  be put into or taken out of without ever being at risk. */
  project_id: string | null;
  /** Where it is filed, so the flat list can show it without a call per row. */
  project_name: string | null;
  name: string;
  /** Round-tripped by the editor; both were absent from the row until 12.09.2026,
   *  and the editor wrote the absence back on every save. */
  notes?: string;
  start_urls?: string[];
  /** The account's stage — see status.ts. Empty is none. */
  status?: string;
  tags: string[];
  persona_id: string;
  /** Zero in team mode — the server never exposes a seed. */
  fp_seed: number;
  proxy: ProxySummary | null;
  /** Which proxy, on the way IN. `proxy` above is what comes back OUT. */
  proxy_id?: string | null;
  /** Local-only automatic proxy pool; mutually exclusive with proxy_id. */
  proxy_pool_id?: string | null;
  /** Filled in by the local profile list for a human-readable assignment. */
  proxy_pool_name?: string | null;
  /** May this one open with no proxy at all? Off everywhere it was not asked
   *  for, and never true for a team profile — that one opens on somebody
   *  else's machine, where "this machine" would be theirs. */
  allow_no_proxy?: boolean;
  /** Null means "follow the proxy's exit", resolved at launch. */
  timezone: string | null;
  languages: string[] | null;
  /** Machine fields pinned by hand over the persona. Absent or empty is "as
   *  the machine has it". Validated with the persona on save and at launch. */
  overrides?: MachineOverrides;
  /** Names of domain lists the relay applies. Local profiles only; absent
   *  from what a server returns. */
  blocklists?: string[];
  lock: LockInfo | null;
  permissions: Perm[];
  /** Local mode only: the agent knows what it launched. In team mode a
   *  colleague's browser shows up through `lock`, not here. */
  running: boolean;
  last_opened_at: string | null;
}

/** A named list of domains the relay refuses — or, with `@allow-only` on its
 *  first line, the only domains it permits; or, with `@local`, hosts on this
 *  machine's own network that every profile here reaches directly. */
export interface DomainList {
  name: string;
  domains: number;
  allow_only: boolean;
  local: boolean;
}

export interface LoginOutcome {
  me: Me | null;
  challenge: string | null;
  must_enrol_totp: boolean;
}

export interface SecurityPolicy {
  second_factor: "off" | "new_device" | "always";
  ip_allowlist: string[];
  owner_exempt_from_allowlist: boolean;
  /** A fresh code before purging, removing a member, changing the policy. */
  sensitive_actions_2fa: boolean;
}

export interface SsoProvider {
  org_id:string; slug:string; label:string; issuer:string; client_id:string;
  redirect_uri:string; enabled:boolean; revision:string;
}
export interface SsoBinding {id:string;user_id:string;email:string;subject:string}

export interface LoginEvent {
  id: number;
  email: string;
  outcome: string;
  ip: string | null;
  machine_name: string;
  user_agent: string | null;
  at: string;
}

export interface SessionRow {
  id: string;
  user_id: string;
  email: string;
  machine_name: string;
  ip: string | null;
  user_agent: string | null;
  created_at: string;
  last_seen_at: string;
  current: boolean;
}

/** A link, or a folder of them: a folder is a node with no `url`. */
export interface BookmarkNode {
  title: string;
  url?: string | null;
  children?: BookmarkNode[];
}

/** A tree of folders and links given to many profiles. See agent/src/bookmarks.rs. */
export interface BookmarkSet {
  id: string;
  name: string;
  nodes: BookmarkNode[];
  profiles: string[];
  all_profiles: boolean;
}

/** A warm-up on a schedule, over days. See agent/src/farm.rs. */
export interface FarmSpec {
  request_id?: string;
  action?: "warm" | "health" | "workflow" | "device_start" | "device_stop";
  workflow?: import("./workflow").WorkflowInvocation|null;
  once_at_ms?: number | null;
  trigger?: {kind:"interval";every_minutes:number;runs:number;start_at_ms:number}|{kind:"on_open";runs:number}|null;
  close_after?: boolean;
  name: string;
  urls: string[];
  days: number;
  sites_per_day: [number, number];
  /** Local hours, [from, to), in each profile's own timezone. */
  hours: [number, number];
  dwell_seconds: [number, number];
  follow_link: boolean;
  at_once: number;
  set_stage: boolean;
}

export interface FarmTarget {
  resource?: "profile"|"device";
  id: string;
  name: string;
  origin: Origin;
  timezone: string | null;
  server?: string | null;
}

export type FarmOutcome =
  | { kind: "done"; sites: number; cookies: number }
  | { kind: "failed"; error: string }
  | { kind: "skipped"; why: string }
  | { kind: "partial"; sites: number; cookies: number; code: string }
  | { kind: "cancelled" | "interrupted" };

export interface FarmSession {
  run_id: string;
  at_ms: number;
  urls: string[];
  started_ms?: number | null;
  ended?: FarmOutcome | null;
}

export interface FarmTrack {
  days_done: number;
  day?: string | null;
  sessions: FarmSession[];
  sites: number;
  cookies?: number | null;
  last_error?: string | null;
  stage_pending?: string | null;
}

export interface TaskRun {
  id: string; profile_id: string; planned_ms: number; started_ms: number; finished_ms: number | null;
  state: "running" | "done" | "partial" | "failed" | "cancelled" | "interrupted" | "skipped";
  phase: string; done: number; total: number; code: string | null;
}
export interface FarmList { now_ms: number; farms: Farm[]; error: string | null }
export interface Farm {
  can_control?: boolean;
  cancelled: boolean; review_required: boolean; revision: number; history: TaskRun[];

  id: string;
  created_ms: number;
  spec: FarmSpec;
  targets: FarmTarget[];
  tracks: Record<string, FarmTrack>;
  paused: boolean;
}

export interface FarmDue {
  farm_id: string;
  profile_id: string;
  name: string;
  origin: Origin;
}



/** A role the organisation named itself: a set of project rights given to
 *  people project by project. Changing it changes everyone on it. */
export interface AccessRole {
  id: string;
  name: string;
  permissions: Perm[];
  updated_at: string;
  /** How many project grants follow it. */
  grants: number;
}

export interface OrgDomainList {
  id: string;
  name: string;
  body: string;
  updated_at: string;
  domains: number;
  allow_only: boolean;
  local: boolean;
}

export interface MirrorStatus {
  instance:string;
  active: boolean;
  typing: boolean;
  paused:boolean;
  revision:number;
  members: { profile_id: string; name: string; pages: number; connected:boolean; state:"ready"|"waiting"|"attention"|"disconnected";
    targets:{id:string;title:string}[];target:string;pending:number;delivered:number;failed:number;error:string|null }[];
  mirrored: number;
}
export interface MirrorResult { profile_id:string;ok:boolean;code?:string|null;bounds?:MirrorBounds }
export interface MirrorBounds {left:number;top:number;width:number;height:number}
export interface MirrorLayout {revision:number;items:{profile_id:string;bounds:MirrorBounds}[]}
export interface MirrorDistribution {revision:number;results:MirrorResult[]}

export interface Diagnosis {
  ok: boolean;
  steps: { step: string; ok: boolean; ms: number | null; detail: string; code: string | null }[];
  exit: {
    ip: string | null; country: string | null; region: string | null; city: string | null;
    timezone: string | null; org: string | null;
  };
  notes: { code: string; detail: string }[];
}

export interface Extension {
  id: string;
  name: string;
  version: string;
  path: string;
}

/** What the batch dialog remembers under a name. Never a seed, never a
 *  persona: those are per profile by design. */
export interface ProfileTemplate {
  name: string;
  pattern: string;
  proxy_id: string;
  proxy_pool_id?: string;
  tags: string[];
  status: string;
  start_urls: string[];
  languages: string[];
  timezone: string;
  notes: string;
}

/** Where the key pinning an extension's id came from (agent ext.rs): the
 *  developer's manifest, one this machine made for an earlier install of an
 *  extension with this name, or one made just now. Null for a .crx. */
export type KeySource = "manifest" | "saved" | "generated" | null;

/** Original Chromium .crx/.zip or Firefox .xpi, or a Chromium folder's
 *  files with paths relative to the folder chosen. */
export type ExtensionPackage =
  | { packageB64: string }
  | { files: { path: string; b64: string }[] };

export interface XpiPreview {
  package: { id: string; name: string; version: string; sha256: string; licence: string | null;
    permissions: string[]; optional_permissions: string[]; content_scripts: string[];
    data_collection_required: string[]; data_collection_optional: string[] };
  expected_revision: string;
  source?: string | null;
  package_b64?: string | null;
}

/** One open account-recovery attempt (server recovery.rs). */
export interface RecoveryAttempt {
  id: string;
  email: string;
  factor: "totp" | "email" | "wait";
  created_at: string;
  ready_at: string | null;
  ip: string | null;
  machine_name: string;
}

export interface RecoveryStatus {
  has_key: boolean;
  created_at: string | null;
  pending: RecoveryAttempt[];
}

/** Where a recovery stands: which second step, and whether it is passed. */
export interface RecoveryStep {
  factor: "totp" | "email" | "wait";
  ready: boolean;
  ready_at: string | null;
}

export interface ExtensionEverywhere {
  id: string;
  name: string;
  version: string;
  profiles: { id: string; name: string; version: string }[];
}

/** One row of shared/extensions/catalogue.json. */
export interface CatalogueEntry {
  id: string;
  name: string;
  summary: { en: string; ru: string };
  category: string;
  homepage: string;
  licence: string;
  added_by: string;
  added_on: string;
}

export interface StoreInstallResult {
  extension: Extension | null;
  installed: string[];
  skipped: { id: string; reason: string }[];
  /** How many distinct proxies the package was fetched through. */
  routes: number;
}

export interface Usage {
  total: number;
  cache: number;
  keep: number;
  files: number;
}

/** Mirrors fury_shared::overrides::MachineOverrides. Every key optional. */
export interface MachineOverrides {
  core_version?: string;
  ui_locale?: string;
  screen?: { width: number; height: number; device_pixel_ratio: number };
  cores?: number;
  memory_gb?: number;
  /** Id of a persona of the same OS whose GPU this one takes. */
  gpu?: string;
  geolocation?: { latitude: number; longitude: number };
  /** Canvas and WebGL readback: noised (absent, the default) or this machine's own. */
  canvas?: "noise" | "real";
  netinfo?: {
    effectiveType?: "slow-2g" | "2g" | "3g" | "4g";
    downlink?: number;
    rtt?: number;
    saveData?: boolean;
  };
  fonts_hidden?: string[];
  /** Next-launch native resource saving; absent/null on an edit preserves it. */
  resource_policy?: {
    block_images?: boolean;
    block_video?: boolean;
    allowed_origins?: string[];
  } | null;
}

export interface CoreRelease {version:string;release:string;archive:string;size:number;sha256:string;recommended:boolean}
export interface CoreInventory {installed:{version:string;managed:boolean;valid:boolean;references:number}[];available:CoreRelease[]}
export interface CoreProgress {running:boolean;stage:string;version:string|null;downloaded:number;total:number;installed:string|null;error:string|null}

/** What the pickers may offer for one machine, filtered by its OS. */
export interface OverrideOptions {
  screens: [number, number][];
  device_pixel_ratios: number[];
  cores: number[];
  memory_gb: number[];
  gpus: { id: string; renderer: string }[];
  ui_locales: string[];
}

export type Vendor = "gologin" | "dolphin" | "adspower" | "undetectable" | "kameleo" | "vision" | "octo";

export interface VendorProfile {
  id: string;
  name: string;
  notes: string;
  tags: string[];
  /** "win", "mac", "lin", "android", or "" when the source does not say. */
  os: string;
  /** host:port, for showing. */
  proxy: string | null;
  /** What that source needs back to read the profile; passed through. */
  extra: unknown;
}

export interface VendorDetail {
  proxy_line: string | null;
  proxy_note: string | null;
  start_url: string | null;
  cookies: unknown[];
  /** Why there are no cookies, when the source says: sync off, a running profile. */
  cookie_note?: string | null;
  /** The OS when only the profile's detail says it (Octo); wins over the list's. */
  os?: string | null;
}

export interface BrowserImportProfile {
  dir: string;
  name: string;
  path: string;
}

export interface BrowserImportBrowser {
  kind: string;
  label: string;
  profiles: BrowserImportProfile[];
}

export interface BrowserImportReport {
  files: number;
  bytes: number;
  cookies_skipped: number;
}

export interface Persona {
  id: string;
  os: string;
  gpu: string;
  screen: string;
  weight: number;
  source: string | null;
  /** Not built in: captured here, fetched from the team, or FURY_PERSONAS. */
  own?: boolean;
}

/** A machine in this computer's personas folder: captured here, or an
 *  organisation machine the app fetched. */
export interface KeptPersona {
  id: string;
  persona: Record<string, unknown> & { id: string };
  in_team: boolean | null;
}

export interface Preview {
  user_agent: string;
  platform: string;
  languages: string[];
  timezone: string;
  hardware_concurrency: number;
  device_memory: number;
  /** null when the profile reports the monitor it runs on (no screen pinned). */
  screen: string | null;
  gpu_vendor: string;
  gpu_renderer: string;
  client_hints_platform: string;
  chrome_version: string;
  client_hints: string;
  avail: string | null;
  device_pixel_ratio: number | null;
  color_depth: number;
  max_touch_points: number;
  /** null when the persona has no WebGPU adapter data. */
  webgpu: string | null;
  webgl_extensions: number;
  audio_sample_rate: number;
  /** null when the persona carries no voice list — the vector then follows the host. */
  voices: number | null;
  media_devices: string | null;
  ui_locale: string;
  webrtc: string;
  js_heap_gb: number | null;
  persona_source: string | null;
  persona_weight: number;
  fonts: number;
  noise: { canvas: boolean; audio: boolean; client_rects: boolean };
  /** Contradictions that make this device impossible. Non-empty blocks saving:
   *  an inconsistent profile stands out more than an un-spoofed one. */
  problems: string[];
  options: OverrideOptions;
  /** The persona's own values, for "as the machine has it". */
  base: {
    screen: [number, number];
    device_pixel_ratio: number;
    cores: number;
    memory_gb: number;
    gpu: string;
  };
  /** Only when the profile pins a position; otherwise it follows the exit. */
  geolocation: { latitude: number; longitude: number } | null;
}

export type ImportProtocol = "auto" | "http" | "https" | "socks5";
export interface ProxySourceConfig { provider:string; url:string; allow_http:boolean; response:"text"|"json"; json_path:string; fields:[string,string,string,string] }
export interface ProxySourceView { provider:string; endpoint:string; source_id:string; parameters:{name:string;value:string}[]; response:"text"|"json"; json_path:string; fields:[string,string,string,string]; allow_http:boolean }
export interface ProxyDraft {
  text: string; prefix: string; protocol: ImportProtocol; checker: string; custom: string; selected?: number[];
}
export interface ProxyImportRow {
  session?: ProxySessionInfo | null;
  existing?: boolean;
  line: number; status: "valid" | "duplicate" | "header" | "error";
  kind?: string; host?: string; port?: number; shape?: string;
  has_auth?: boolean; has_rotation?: boolean; error?: string; code?: string;
}
export interface ProxyImportResult {
  saved: { id: string; line: number; host: string; port: number; kind: string; shape: string }[];
  rejected: { line: number; error: string; code?: string }[];
  skipped: { line: number; code: string; id?: string }[];
}
export interface ProxyCheckResult {
    checked_at?: number;
    route_changed?: boolean;
    proxy_ok?: boolean;
    checker_status?: number;
    region?: string | null;
    geo_source?: string;
    geo_warning?: string;
    network_ms?: number;
    protocol_cached?: boolean;
    ok: boolean; error?: string; ip?: string; country?: string;
    city?: string; timezone?: string; org?: string; ms?: number;
    /** ipinfo.io's country when the IP database places the exit elsewhere:
     *  where the server physically is (agent/src/geodb.rs). */
    checker_country?: string | null;
    /** Why it failed, for the interface's own sentence (ipc.rs check_failure). */
    error_code?: string | null;
    /** The checker's own words when it answered without an IP (error_code
     *  noIp, issue 39): "HTTP 429: Rate limit exceeded". */
    error_detail?: string | null;
    /** A protocol this address DOES answer on, when the one it was given got
     *  nothing. Present only on a failure, and only when the other family
     *  previously completed a real request on the same configured route. */
    suggested_kind?: string | null;
  }
export type ProxyImportCheck = ProxyCheckResult & { kind?: string };

/** What `parse_proxy_line` found in a pasted line. */
export interface ParsedProxyLine {
  session?: ProxySessionInfo | null;
  kind: string;
  host: string;
  port: number;
  username: string | null;
  password: string | null;
  shape: "Url" | "HostPort" | "HostPortUserPass" | "AtSign" | "UserPassHostPort" | "HostPortAtUserPass";
  rotate_url?: string | null;
}

export interface LocalProxy {
  session?: ProxySessionInfo | null;
  bound_count?: number;
  running_count?: number;
  shared_with_profiles?: number;
  last_check?: ProxyCheckResult;
  id: string;
  name: string;
  kind: string;
  host: string;
  port: number;
  username: string | null;
  password: string | null;
  /** A team proxy: its login and password are on the server, sealed, and
   *  never sent here. Blank fields in the form keep them. */
  sealed?: boolean;
  /** A team proxy: who added it, by email; null when nobody is recorded. */
  added_by?: string | null;
  /** A team proxy: whether this account may change or delete it. `false` only
   *  when the server said so; absent from an older server, which does not. */
  may_change?: boolean | null;
  last_country: string | null;
  last_ip: string | null;
  /** The exit's zone from the last check; absent from a server-side proxy. */
  last_timezone?: string | null;
  /** Provider link that hands out a new exit IP. */
  rotate_url: string | null;
  /** Where to ask what the exit looks like; null uses the default. */
  checker_url: string | null;
}

export interface ProxyPoolMember {
  proxy_id: string;
  name: string;
  kind: string;
  host: string;
  port: number;
  resource_kind: "fixed" | "session_template" | "dynamic_extracted";
  position: number;
  available: boolean;
  lease_id: string | null;
  lease_state: "reserved" | "active" | "recovery_required" | null;
  lease_profile_id: string | null;
  lease_profile_name: string | null;
  lease_device_id: string | null;
  lease_device_name: string | null;
  lease_owner_pid: number | null;
}

export interface ProxyPool {
  id: string;
  name: string;
  profile_count: number;
  trashed_profile_count: number;
  members: ProxyPoolMember[];
}

export interface ProxySessionInfo {
  format: "sid" | "session";
  requested_country: string;
  label: string;
  requested_duration: number | null;
  duration_parameter: string | null;
  provider_options: Array<[string, string]>;
  revision: string;
}

export interface Me {
  user_id: string;
  email: string;
  org_id: string;
  role: "owner" | "admin" | "manager" | "member";
  /** The team server's own version. Missing on servers before 0.4.2. */
  server_version?: string;
}

/** What the shell knows before anyone signs in. */
export interface Shell {
  server_url: string | null;
  machine_name: string;
  signed_in: boolean;
  native: boolean;
  /** "local" needs no account at all; "team" is a server someone chose. */
  mode: "local" | "team";
  agent_ready: boolean;
  front_proxy_enabled?: boolean;
  /** Whether a browser is installed at all. The application and the browser are
   *  two downloads, so "the app runs" and "there is something to launch" are
   *  different questions. */
  core_ready: boolean;
  /** The agent's own sentence about why there is none, when it has one — a
   *  stale FURY_CORE reads nothing like a missing download. */
  core_problem: string | null;
  /** Installed, but a different Chrome from the one this version claims to
   *  be. core_ready is false with it, so the download bar shows. */
  core_outdated?: { have: string; need: number } | null;
  /** The right Chrome, but an older Fury build of it than this version
   *  expects. Not blocking: core_ready stays true and profiles launch; the
   *  shell offers the new build. `have` is null for a core installed before
   *  releases were recorded. */
  core_stale?: { have: string | null; need: string } | null;
  /** Progress of a core download the user asked for, straight from the agent.
   *  Absent until the agent has been asked once. `running` false with
   *  `installed` set means it finished; with `error` set means it did not. */
  /** Where the agent writes its own log. Shown on the About screen: a person
   *  reporting a problem should not have to be told the path per platform. */
  log_file?: string | null;
  core_download?: {
    running: boolean;
    downloaded: number;
    total: number;
    installed: string | null;
    error: string | null;
  } | null;
  /** Whether the organisation key is remembered between launches. */
  remember_org_key: boolean;
  /** This build, for the About panel and for any bug report that follows. */
  version: string;
  /** Whether this process holds the organisation key. A session survives a
   *  restart; the key deliberately does not. So "signed in" and "able to
   *  decrypt" are different states, and both have to be visible. */
  org_key_ready: boolean;
  last_email: string | null;
  /** The server this machine was last pointed at, kept after it stops being
   *  pointed at one — so returning is a button that knows the address rather
   *  than a first-run screen asking for it. */
  last_server: string | null;
  /** Signed in, holding no key, and there is none on the server to hold — the
   *  member enrolled and nobody has handed it over yet. Distinct from
   *  `org_key_ready` being false for the ordinary reason, because a password
   *  fixes one of those and cannot fix the other. False against a server too
   *  old to answer the question. */
  awaiting_key: boolean;
}

/** Note what is absent: the lock token. It authorises overwriting a bundle,
 *  so in the desktop build it stays in Rust — the interface only needs to know
 *  when the lock lapses and how a launch would be constrained. */
export interface LaunchResult {
  /** True when a browser actually started. False in team mode, where all that
   *  happened was taking the lock — saying otherwise would have the operator
   *  waiting for a window that never appears. */
  launched: boolean;
  pid?: number;
  expires_at?: string;
  restrictions?: Record<string, boolean>;
  renewed?: boolean;
}
export type FocusResult = {
  running: true; run_id: string;
  state: "activated" | "awaiting_activation" | "no_window" | "headless" | "unsupported";
  launched: boolean; restrictions?: Record<string, boolean>;
} | {running: false; state: "lease_acquired"; launched: false; restrictions?: Record<string, boolean>};

const TOKEN_KEY = "fury.token";

export type ActivityKind = "sites" | "visits" | "tabs";
export type ActivityRequest =
  | {action:"read";request_id:string;days?:7|30|90|null}
  | {action:"page";snapshot:string;kind:ActivityKind;offset?:number;limit?:number;full_url?:boolean;site?:string}
  | {action:"close";snapshot:string}
  | {action:"cancel";request_id:string};
export interface ActivitySite {key:string;registrable_domain:string|null;origins:string[];retained_visits:number|null;last_visit_ms:number|null;current_tabs:number}
export interface ActivityVisit {id:string;at_ms:number;site_key:string;origin:string;url:string}
export interface ActivityTab {id:string;site_key:string;origin:string;url:string}
export interface ActivityPage {
  snapshot:string;expires_in_seconds:number;engine:"chromium"|"gecko";
  source:"native_retained_history"|"controlled_browser_tabs";observed_at_ms:number;days:7|30|90|null;
  history_state:"not_retained"|"retained_snapshot"|"busy";
  tabs_state:"not_running"|"connection_required"|"observed"|"unavailable";tabs_observed_at_ms:number|null;
  kind:ActivityKind;offset:number;total:number;items:(ActivitySite|ActivityVisit|ActivityTab)[];
  next_offset:number|null;retained_visits:number|null;current_tabs:number;
}

export interface IdentityCopy {name:string;proxy:boolean;locale:boolean;start_urls:boolean;annotations:boolean}
export interface IdentityReceipt {operation_id:string;profile_id:string;target_id:string;mode:"copy"|"replace"|"reset";version:string;seed:string;state:"applied"|"restored"}
export interface IdentityRecord {
  plan:{operation_id:string;profile_id:string;expected_version:string;mode:"copy"|"replace"|"reset";copy:IdentityCopy|null;created_at:number;expires_at:number;
    before:{seed:string;revision:number};next_seed:string;fields:{key:string;before:unknown;after:unknown;changed:boolean}[]};
  result:IdentityReceipt|null;after:{seed:string;revision:number}|null;restored:boolean;
  reset?:{version:string;files:number;bytes:number;pending_cookies:boolean;phase:"prepared"|"erasing"|"applied";owner:string};
}
export interface IdentityStatus {version:string;seed:string;records:IdentityRecord[]}

// A build that once ran in the browser leaves a token behind in the webview's
// data store, where it survives every later launch of the packaged app. The
// server would happily keep renewing it — sessions slide forward on each
// authenticated request — so the copy the desktop stopped using is exactly the
// copy nothing will ever expire. Drop it on sight.
if (isDesktop && typeof localStorage !== "undefined") {
  localStorage.removeItem(TOKEN_KEY);
  localStorage.removeItem("fury.machine_id");
}

/** A profile a bulk action (warming, mirroring) could not take. `code` is
 *  set when the reason is one of the application's own, so it can be shown in
 *  the interface's language rather than the agent's. */
export type Assistants = {
  agent: string | null;
  agent_problem: "missing" | "not_installed" | null;
  /** `connected` reflects Fury's matching per-client config entry, not a live client handshake. */
  clients: { id: "claude_desktop" | "cursor" | "codex_cli" | "claude_code"; installed: boolean; connected: boolean; stale: boolean; config: string }[];
  snippet: string | null;
  skill_installed: boolean;
  skill_path: string;
};

export type McpConnectionTest = { protocol_version: string; version: string; tools: number };

export type Refusal = { id: string; reason: string; code?: string | null };

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
    public body: unknown = null,
    /** Set for failures this application produced itself, so the interface can
     *  say them in the operator's language. The message is the fallback. */
    public code: string | null = null,
  ) {
    super(message);
  }
}

/** Turns a status and the server's JSON body into something worth reading. */
function describe(status: number, body: any): string {
  if (body?.error === "denied") {
    return `Not permitted: this action needs "${body.missing_permission}".`;
  }
  if (body?.error === "locked") {
    const h = body.holder ?? {};
    return `In use by ${h.user_email ?? "someone"} on ${h.machine_name ?? "another machine"}.`;
  }
  if (status === 401) return "Session expired. Sign in again.";
  // 404 covers both "gone" and "not yours" — the server deliberately does not
  // distinguish them, so neither does this message.
  if (status === 404) return "Not found, or you no longer have access.";
  if (body?.message) return body.message;
  // status 0 means the request never reached a server; the Rust side has
  // already written a specific sentence for that case.
  if (status === 0) return "Could not reach the server.";
  return `Request failed (${status}).`;
}

// ---------------------------------------------------------------------------
// desktop transport
// ---------------------------------------------------------------------------

/** Rust rejects with the serialised ApiErr — {status, body, message}. */
/** What an invitation code is for. `creates_org_key` is the server's word, not
 *  the client's: a member who decided for themselves that they were an owner
 *  would generate a second organisation key, and their data would then be
 *  readable by nobody. */
export type Invitation = {
  email: string;
  organization: string;
  role: string;
  creates_org_key: boolean;
  /** The server sends six digits to `email` and wants them back before the
   *  account is made (server 0018). Absent on an older server. */
  email_check?: boolean;
};

export type UpdateProgress = {
  stage: "idle" | "checking" | "stopping" | "downloading" | "installing" | "restarting" | "failed";
  received: number;
  total: number | null;
  error: string | null;
};

async function cmd<T>(name: string, args: Record<string, unknown> = {}): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (raw: any) {
    const status = typeof raw?.status === "number" ? raw.status : 0;
    const body = raw?.body ?? null;
    // Prefer the message the transport wrote (it names the actual host and
    // failure), falling back to the shared description for server-side errors.
    const fromBody = describe(status, body);
    const message =
      status === 0 && typeof raw?.message === "string" ? raw.message : fromBody;
    throw new ApiError(status, message, body, typeof raw?.code === "string" ? raw.code : null);
  }
}

// ---------------------------------------------------------------------------
// browser transport (development only)
// ---------------------------------------------------------------------------

export function storedToken(): string | null {
  return isDesktop ? null : localStorage.getItem(TOKEN_KEY);
}

async function http<T>(path: string, init: RequestInit = {}): Promise<T> {
  const token = storedToken();
  const res = await fetch(path, {
    ...init,
    headers: {
      "Content-Type": "application/json",
      ...(token ? { Authorization: `Bearer ${token}` } : {}),
      ...(init.headers ?? {}),
    },
  });

  if (res.status === 204) return undefined as T;
  const body = await res.json().catch(() => null);

  if (!res.ok) {
    // 401 means the session is gone — expired, or revoked because someone
    // removed this operator. Both mean the same thing to the UI, and holding a
    // dead token would only produce a wall of errors.
    if (res.status === 401) localStorage.removeItem(TOKEN_KEY);
    throw new ApiError(res.status, describe(res.status, body), body);
  }
  return body as T;
}

/** Stable per installation, so the lock list names the same browser each time. */
function devMachineId(): string {
  const key = "fury.machine_id";
  let id = localStorage.getItem(key);
  if (!id) {
    id = crypto.randomUUID();
    localStorage.setItem(key, id);
  }
  return id;
}

// ---------------------------------------------------------------------------

export interface FrontProxySettings {
  enabled: boolean;
  follow_system: boolean;
  effective?: { kind: "http" | "socks5"; host: string; port: number };
  system?: SystemFrontProxy;
  system_error?: string;
  kind: "http" | "socks5";
  host: string;
  port: number;
  username: string;
  has_password: boolean;
}

export interface HealthSettings {
  revision?: string;
  dns_url: string; dns_expected: string[]; ipv6_url: string; ipv6_expected: string[];
  stun_urls: string[]; allow_http: boolean;
}
export interface HealthCheckItem {
  key: string; verdict: "pass" | "warn" | "unknown"; code: string; source: string; facts: string[];
}
export interface HealthReport {
  settings_revision: string;
  id: string; profile_id: string; launch_id: string; started_at: number; finished_at: number | null;
  state: "running" | "complete" | "cancelled" | "interrupted" | "error";
  verdict: "pass" | "warn" | "unknown"; browser_version: string; checks: HealthCheckItem[];
}
export interface HealthStatus {
  settings_revision: string;
  running: boolean; available: boolean; current_launch_id: string | null; report: HealthReport | null;
}
export interface HealthSummary {
  id: string; started_at: number; state: HealthReport["state"]; check: HealthCheckItem | null;
}

export interface FrontProxyUpdate {
  enabled: boolean;
  follow_system: boolean;
  kind: "http" | "socks5";
  host: string;
  port: number;
  username: string | null;
  password: string | null;
  clear_auth: boolean;
}

export type LocalApiScope =
  | "status:read" | "personas:read" | "profiles:read" | "profiles:write"
  | "profiles:automation" | "profiles:reset" | "profiles:start" | "profiles:stop" | "credentials:write" | "proxies:read" | "proxies:write"
  | "proxies:import" | "proxies:check" | "proxies:rotate" | "proxies:credentials:read"
  | "tasks:read" | "tasks:cancel" | "health:read" | "devices:read" | "devices:start" | "devices:stop"
  | "cookies:read" | "cookies:export" | "cookies:write" | "sites:read" | "sites:clear"
  | "profile-groups:read" | "profile-groups:write" | "profiles:focus";

export interface LocalApiToken {
  id: string;
  name: string;
  scopes: LocalApiScope[];
  created_at: number;
  expires_at: number | null;
  revoked_at: number | null;
  last_used_at: number | null;
}

export interface LocalApiSettings {
  enabled: boolean;
  port: number;
  listener: { state: "disabled" | "listening" | "error"; error: string | null };
  legacy_token_active: boolean;
  compatibility_enabled: boolean;
  compatibility_port: number;
  compatibility_listener: { state: "disabled" | "listening" | "error"; error: string | null };
}

export interface SystemFrontProxy {
  status: "ready" | "off" | "pac" | "unsupported" | "invalid" | "unavailable";
  candidates: Array<{ kind: "http" | "socks5"; host: string; port: number }>;
  has_pac: boolean;
  some_skipped?: boolean;
}

export interface CookieData {
  name: string; domain: string; path: string; value?: string | {type: string; value: string};
  expires?: number; session?: boolean; secure?: boolean; httpOnly?: boolean; sameSite?: string; hostOnly?: boolean;
  partitionKey?: { topLevelSite: string; hasCrossSiteAncestor: boolean }; partitionKeyOpaque?: boolean;
  partition?: unknown; priority?: string; sourceScheme?: string; sourcePort?: number; sameParty?: boolean;
}
export interface CookieRecord { id: string; revision: string; cookie: CookieData; editable: boolean; session: boolean }
export interface CookieInput {text:string;target:string}
export interface SiteCleanupInput {origin:string;cookies:boolean;local_storage:boolean;indexed_db:boolean;cache_storage:boolean;http_cache?:boolean;shared_cookies:boolean;partitioned_cookies:boolean}
export interface SiteCleanupPlan {token:{expires_at:number;version:string;signature:string};origin:string;cookies:number;shared:number;partitioned:number;local_storage:number|null;indexed_db:number|null;cache_storage:number|null;local_code:string|null;indexed_db_code:string|null;cache_storage_code:string|null;http_cache?:boolean|null;http_cache_code?:string|null;open_tabs:number|null;can_apply:boolean}
export interface SiteCleanupCapabilities {http_cache:boolean;http_cache_code:string|null}
export interface SiteCleanupResult {state:"applied"|"needs_review";reason:string|null;results:{kind:"cookies"|"local_storage"|"indexed_db"|"cache_storage"|"http_cache";state:"cleared"|"submitted"|"partial"|"recreated"|"needs_review"|"not_run";before:number|null;remaining:number|null;cleared?:number;not_run?:number;unconfirmed?:number}[]}
export type CookieExportFormat="json"|"netscape"|"header";
export type CookieExportScope={kind:"all"}|{kind:"site";url:string}|{kind:"selected";targets:{id:string;revision:string}[]};
export interface CookieExportPreview {token:{expires_at:number;version:string;signature:string};count:number;complete:boolean;shared:number;third_party:number;domains:{domain:string;count:number}[];formats:Record<CookieExportFormat,{allowed:boolean;reason:string|null}>}
export interface CookieImportToken {expires_at:number;signature:string;jar_version:string;chromium:boolean;updates:number[];capacity_ok:boolean;native_gecko?:boolean}
export interface CookieImportRow {index:number;line:number;format:string;state:"ready"|"needs_target"|"unsupported"|"duplicate"|"invalid";code:string|null;superseded_by:number|null;cookie:Partial<CookieData>;effect:"add"|"update"|"upsert"}
export interface CookieImportPreview {token:CookieImportToken;total:number;counts:Record<string,number>;rows:CookieImportRow[];ready:number[];capacity_ok:boolean;engine:string;offset:number;next_offset:number|null}
export interface CookieImportResult {state:string;reason:string|null;applied:number;failed:number;not_run:number;results:{index:number;state:string}[]}
export interface PendingCookies {
  version:string;created_at:number;state:"queued"|"applying"|"applied"|"needs_review"|"cancelled";valid:boolean;
  total:number;rows:Pick<CookieImportRow,"index"|"line"|"format"|"cookie">[];outcome:CookieImportResult|null;
  offset:number;next_offset:number|null;
}
export type CookieOperation =
  | {action:"import_preview";input:CookieInput;token?:CookieImportToken;offset?:number;limit?:number}
  | {action:"import_apply";input:CookieInput;token:CookieImportToken;selected:number[]}
  | {action:"list"; query?:string; domain?:string|null; session?:boolean|null; cursor?:string|null; limit?:number; reveal?:boolean}
  | {action:"get"; id:string; revision:string; reveal?:boolean}
  | {action:"create"; cookie:CookieData; reveal?:boolean}
  | {action:"update"; id:string; revision:string; cookie:CookieData; reveal?:boolean}
  | {action:"delete"; targets:{id:string;revision:string}[]};
export interface CookieResult {
  records?: CookieRecord[]; record?:CookieRecord; total?:number; environment_total?:number;
  next_cursor?:string|null; snapshot_revision?:string; complete?:boolean; engine?:string;
  can_modify?:boolean; domains?:Record<string,number>; state?:"applied"|"compensated"|"not_applied"|"needs_review";
  results?:{id:string;state:string}[];
}

export const api = {
  deviceHost: ():Promise<{platform:string;config:DeviceHostConfig}>=>cmd("device_host",{action:"get",config:null}),
  deviceHostNodes: ():Promise<{items:string[]}>=>cmd("device_host",{action:"nodes",config:null}),
  deviceHostCheck: (config:DeviceHostConfig):Promise<DeviceHostChecked>=>cmd("device_host",{action:"check",config}),
  deviceHostSave: (config:DeviceHostConfig):Promise<DeviceHostChecked>=>cmd("device_host",{action:"save",config}),
  devices: ():Promise<{items:CloudDevice[]}>=>cmd("devices",{action:"list",params:{}}),
  deviceCreate: (params:DeviceDraft):Promise<CloudDevice>=>cmd("devices",{action:"create",params}),
  deviceAction:(action:"start"|"stop"|"recover"|"delete",device:CloudDevice,confirmed=false):Promise<CloudDevice>=>cmd("devices",{action,params:{id:device.id,revision:device.revision,confirmed}}),
  deviceCall:<T>(device:CloudDevice,command:Record<string,unknown>):Promise<T>=>cmd("devices",{action:"call",params:{id:device.id,generation:device.generation,command}}),
  deviceInstall:(device:CloudDevice):Promise<{installed:boolean}|null>=>cmd("device_install",{id:device.id,generation:device.generation}),
  health: <T>(action: string, id: string, origin: Origin, value?: HealthSettings, runId?: string): Promise<T> =>
    cmd<T>("profile_health", { action, id, origin, value: value ?? null, runId: runId ?? null }),
  proxyDraft: (scope: string): Promise<ProxyDraft | null> => cmd("proxy_draft", { action: "get", scope, draft: null }),
  saveProxyDraft: (scope: string, draft: ProxyDraft): Promise<unknown> => cmd("proxy_draft", { action: "set", scope, draft }),
  clearProxyDraft: (scope: string): Promise<unknown> => cmd("proxy_draft", { action: "clear", scope, draft: null }),
  frontProxy: (): Promise<FrontProxySettings> => cmd("front_proxy_settings"),
  localApiSettings: (): Promise<LocalApiSettings> => cmd("local_api_settings"),
  saveLocalApiSettings: (enabled: boolean, port: number, compatibilityEnabled?: boolean, compatibilityPort?: number): Promise<{ enabled: boolean; port: number }> =>
    cmd("save_local_api_settings", { enabled, port, compatibilityEnabled, compatibilityPort }),
  testLocalApiConnection: (token: string, compatibility: boolean): Promise<{ connected: boolean; status: number; elapsed_ms: number }> =>
    cmd("test_local_api_connection", { token, compatibility }),
  localApiTokens: (): Promise<LocalApiToken[]> => cmd("local_api_tokens"),
  createLocalApiToken: (
    name: string, scopes: LocalApiScope[], expiresInDays: number | null,
    neverExpires: boolean,
  ): Promise<LocalApiToken & { token: string }> =>
    cmd("create_local_api_token", { name, scopes, expiresInDays, neverExpires }),
  revokeLocalApiToken: (id: string): Promise<{ revoked: boolean }> =>
    cmd("revoke_local_api_token", { id }),
  rotateLegacyApiToken: (): Promise<{ token: string }> => cmd("rotate_legacy_api_token"),
  revokeLegacyApiToken: (): Promise<{ revoked: boolean }> => cmd("revoke_legacy_api_token"),
  systemFrontProxy: (): Promise<SystemFrontProxy> => cmd("system_front_proxy"),
  saveFrontProxy: (config: FrontProxyUpdate): Promise<FrontProxySettings> =>
    cmd("save_front_proxy_settings", { config }),
  testFrontProxy: (config: FrontProxyUpdate): Promise<ProxyCheckResult> =>
    cmd("test_front_proxy", { config }),
  shell(): Promise<Shell> {
    if (isDesktop) return cmd<Shell>("shell_state");
    return Promise.resolve({
      mode: "team" as const,
      agent_ready: false,
      core_ready: true,
      core_problem: null,
      core_download: null,
      remember_org_key: true,
      version: "dev",
      org_key_ready: false,
      last_email: null,
      last_server: null,
      awaiting_key: false,
      // Vite proxies /v1, so in this mode the address is fixed by the dev
      // config rather than chosen by the operator.
      server_url: "http://127.0.0.1:8901 (vite proxy)",
      machine_name: navigator.platform || "this browser",
      signed_in: storedToken() !== null,
      native: false,
    });
  },

  setServer(url: string): Promise<Shell> {
    if (!isDesktop) {
      return Promise.reject(
        new ApiError(0, "The server address is fixed by vite.config.ts in development."),
      );
    }
    return cmd<Shell>("set_server", { url });
  },

  /** What an invitation code is for, before anyone types a password. The
   *  address travels with the call because this is how someone reaches a server
   *  for the first time — there is nothing in settings yet. */
  async invitation(url: string, code: string): Promise<Invitation> {
    if (!isDesktop) {
      return Promise.reject(
        new ApiError(0, "Enrolment generates keys in Rust and is desktop-only."),
      );
    }
    return cmd<Invitation>("invitation", { url, code });
  },

  /** Redeem it. The password is passed to Rust and no further: the keys are
   *  generated there, and only wrapped material reaches the server. */
  /** Whether a server takes open sign-ups. An old server that never heard of
   *  the question answers no, which is the right answer. */
  serverAllowsSignup: (url: string): Promise<boolean> =>
    cmd<boolean>("server_allows_signup", { url }),

  /** Make an account with no invitation, on a server that allows it. Creates
   *  an organisation with you as its owner. */
  signup: (url: string, email: string, password: string, orgName: string): Promise<Me> =>
    cmd<Me>("signup", { url, email, password, orgName }),

  async enrol(url: string, code: string, password: string, createsOrg: boolean, emailProof?: string | null): Promise<Me> {
    if (!isDesktop) {
      return Promise.reject(
        new ApiError(0, "Enrolment generates keys in Rust and is desktop-only."),
      );
    }
    return cmd<Me>("enrol", { url, code, password, createsOrg, emailProof: emailProof ?? null });
  },

  /** Ask for the letter with six digits. `sent` false means the last one went
   *  out under a minute ago: wait `retry_after` seconds. */
  invitationEmail: (url: string, code: string, lang: string): Promise<{ sent: boolean; retry_after: number }> =>
    cmd("invitation_email", { url, code, lang }),
  /** The six digits in, the proof that `enrol` carries out. */
  invitationEmailVerify: (url: string, code: string, emailCode: string): Promise<{ email_proof: string }> =>
    cmd("invitation_email_verify", { url, code, emailCode }),
  /** Eight digits from a member's public key as the server lists it, to
   *  compare with what that person's own Fury shows (crypto::verify_code). */
  verifyCode: (publicKey: string): Promise<string> => cmd<string>("verify_code", { publicKey }),
  /** This installation's own code, from the key it made or opened itself.
   *  Null when it has not seen that key (see own_verify_code). */
  ownVerifyCode: (): Promise<string | null> => cmd<string | null>("own_verify_code"),
  /** What a server says before anyone signs in. Empty from an old one. */
  serverInfo: (url: string): Promise<{ open_signup?: boolean; email_check?: boolean }> =>
    cmd("server_info", { url }),

  /** A sign-in comes back as an identity, or as a challenge when the
   *  organisation wants a code first — then `loginTotp` finishes it. */
  async login(email: string, password: string): Promise<LoginOutcome> {
    if (isDesktop) return cmd<LoginOutcome>("login", { email, password });

    const res = await fetch("/v1/auth/login", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ email, password, machine_name: navigator.platform }),
    });
    if (!res.ok) throw new ApiError(res.status, "Wrong email or password.");
    const body = await res.json();
    if (body.second_factor === "totp") return { me: null, challenge: body.challenge, must_enrol_totp: false };
    localStorage.setItem(TOKEN_KEY, body.token);
    return { me: await http<Me>("/v1/me"), challenge: null, must_enrol_totp: !!body.must_enrol_totp };
  },
  async loginTotp(email: string, password: string, challenge: string, code: string): Promise<LoginOutcome> {
    if (isDesktop) return cmd<LoginOutcome>("login_totp", { email, password, challenge, code });

    // The browser build has no local organisation key to unwrap, so the
    // challenge endpoint is enough: keep the issued session exactly as the
    // first login fallback does, then read the authenticated identity.
    const body = await http<{ token: string }>("/v1/auth/login/totp", {
      method: "POST",
      body: JSON.stringify({ challenge, code }),
    });
    localStorage.setItem(TOKEN_KEY, body.token);
    return { me: await http<Me>("/v1/me"), challenge: null, must_enrol_totp: false };
  },
  unlockWorkspace:(password:string):Promise<Me>=>cmd("unlock_workspace",{password}),
  ssoBegin:(workspace:string):Promise<{authorize_url:string;expires_in:number}>=>cmd("sso_begin",{workspace}),
  ssoStatus:():Promise<{state:"pending"|"ready"|"failed";code?:string}>=>cmd("sso_status"),
  ssoComplete:(challenge:string|null=null,code:string|null=null):Promise<LoginOutcome>=>cmd("sso_complete",{challenge,code}),
  ssoCancel:():Promise<void>=>cmd("sso_cancel"),
  ssoConfiguration:(provider:SsoProvider|null=null):Promise<{provider:SsoProvider|null}>=>cmd("sso_configuration",{provider}),
  ssoBindings:():Promise<{bindings:SsoBinding[]}>=>cmd("sso_bindings",{action:"list",value:null}),
  ssoBind:(user_id:string,subject:string):Promise<{id:string}>=>cmd("sso_bindings",{action:"bind",value:{user_id,subject}}),
  ssoUnbind:(id:string):Promise<unknown>=>cmd("sso_bindings",{action:"unbind",value:{id}}),

  // ---- team security -----------------------------------------------------

  // ---- account recovery and owner hand-over (docs/25) ----
  recoveryStatus: (): Promise<RecoveryStatus> => cmd("recovery_status"),
  /** Returns the printed recovery code, once. */
  recoveryCreate: (password: string, totpCode: string | null): Promise<string> =>
    cmd("recovery_create", { password, totpCode }),
  recoveryCancel: (id: string): Promise<unknown> => cmd("recovery_cancel", { id }),
  orgRecoveries: (): Promise<RecoveryAttempt[]> => cmd("org_recoveries"),
  handOverOwnership: (userId: string, password: string, totpCode: string | null): Promise<unknown> =>
    cmd("hand_over_ownership", { userId, password, totpCode }),
  recoveryStart: (email: string, code: string, lang: string): Promise<RecoveryStep> =>
    cmd("recovery_start", { email, code, lang }),
  recoveryPoll: (): Promise<RecoveryStep> => cmd("recovery_poll"),
  recoveryVerify: (code: string): Promise<RecoveryStep> => cmd("recovery_verify", { code }),
  recoveryFinish: (password: string): Promise<{ me: Me; code: string }> => cmd("recovery_finish", { password }),
  recoveryAbandon: (): Promise<void> => cmd("recovery_abandon"),
  saveRecoveryFile: (code: string, email: string): Promise<string> => cmd("save_recovery_file", { code, email }),
  totpStatus: (): Promise<{ enabled: boolean; enabled_at: string | null; pending: boolean; required_by_org: string }> =>
    cmd("totp_status"),
  totpSetup: (): Promise<{ uri: string; secret: string }> => cmd("totp_setup"),
  totpConfirm: (code: string): Promise<{ enabled: boolean }> => cmd("totp_confirm", { code }),
  /** Marks this session as recently verified; see stepUp.ts. */
  totpVerify: (code: string): Promise<{ verified: boolean; minutes: number }> => cmd("totp_verify", { code }),
  totpDisable: (code: string): Promise<{ enabled: boolean }> => cmd("totp_disable", { code }),
  orgSecurity: (): Promise<{ policy: SecurityPolicy; members: { user_id: string; email: string; totp_enabled_at: string | null }[] }> =>
    cmd("org_security"),
  setOrgSecurity: (policy: SecurityPolicy): Promise<{ policy: SecurityPolicy }> => cmd("set_org_security", { policy }),
  loginEvents: (before?: number | null, outcome?: string | null, email?: string | null): Promise<LoginEvent[]> =>
    cmd("login_events", { before: before ?? null, outcome: outcome ?? null, email: email ?? null }),
  sessions: (all: boolean): Promise<SessionRow[]> => cmd("sessions", { all }),
  revokeSession: (id: string): Promise<{ revoked: number }> => cmd("revoke_session", { id }),
  revokeMemberSessions: (userId: string): Promise<{ revoked: number }> => cmd("revoke_member_sessions", { userId }),

  async logout(): Promise<void> {
    if (isDesktop) return cmd<void>("logout");
    // Revoke first, forget second. Clearing the token up front would send the
    // request unauthenticated, leaving a live session on the server — the
    // opposite of what signing out is for. The local token is dropped even if
    // the call fails, so a user on a dead network still ends up logged out.
    try {
      await http("/v1/auth/logout", { method: "POST" });
    } catch {
      // Already invalid, or unreachable. Either way, nothing left to do.
    } finally {
      localStorage.removeItem(TOKEN_KEY);
    }
  },

  me: (): Promise<Me> => (isDesktop ? cmd<Me>("me") : http<Me>("/v1/me")),

  projects: (): Promise<Project[]> =>
    isDesktop ? cmd<Project[]>("projects") : http<Project[]>("/v1/projects"),

  createProjectIn: (name: string, origin: Origin): Promise<{ id: string }> =>
    cmd<{ id: string }>("create_project", { name, origin }),

  /** Every profile when `projectId` is omitted — which is the Profiles view,
   *  and the ordinary case. Passing one narrows it. */
  profiles: (projectId?: string, origin?: Origin): Promise<Profile[]> =>
    isDesktop
      ? cmd<Profile[]>("profiles", { projectId: projectId ?? null, origin: origin ?? null })
      : projectId
        ? http<Profile[]>(`/v1/projects/${projectId}/profiles`)
        : Promise.resolve([]),

  // ---- the team (server only) ------------------------------------------

  /** Who did what, newest first. Owners and admins only; the server refuses
   *  everyone else, so a Member never sees this screen offered. */
  audit: (before?: number, filters?: { action?: string; actor?: string; since?: string; until?: string }): Promise<
    {
      id: number;
      actor: string;
      action: string;
      target_id: string | null;
      detail: unknown;
      at: string;
    }[]
  > => cmd("audit", {
    before: before ?? null,
    action: filters?.action || null,
    actor: filters?.actor || null,
    since: filters?.since || null,
    until: filters?.until || null,
  }),

  orgMembers: (): Promise<{
    members: {
      user_id: string;
      email: string;
      role: string;
      public_key: string;
      has_key: boolean;
      joined_at: string;
      is_you: boolean;
    }[];
    invited: { email: string; role: string; expires_at: string }[];
  }> => cmd("org_members"),

  setRememberOrgKey: (remember: boolean): Promise<Shell> =>
    cmd<Shell>("set_remember_org_key", { remember }),

  invite: (email: string, role: string): Promise<{ code: string; expires_in_hours: number }> =>
    cmd("invite", { email, role }),

  setMemberRole: (userId: string, role: string): Promise<{ role: string; changed: boolean }> =>
    cmd("set_member_role", { userId, role }),

  /** Seal the organisation key to a member's public key. Happens in Rust; the
   *  key itself never reaches this side. */
  handOverKey: (userId: string, publicKey: string): Promise<unknown> =>
    cmd("hand_over_key", { userId, publicKey }),

  grants: (projectId: string): Promise<{
    granted: {
      user_id: string;
      email: string;
      role: string;
      permissions: Perm[];
      domain_lists?: string[];
      access_role?: string | null;
    }[];
    implicit: { user_id: string; email: string; role: string }[];
  }> => cmd("grants", { projectId }),

  /** `domainLists` undefined keeps what the grant already carries. So does
   *  `accessRole` undefined; `null` unlinks the grant from its role, so the
   *  `permissions` sent stand on their own; an id links it, and the server
   *  takes the role's boxes instead of `permissions`. */
  grantAccess: (
    projectId: string,
    userId: string,
    permissions: Perm[],
    domainLists?: string[],
    accessRole?: string | null,
  ): Promise<unknown> =>
    cmd("grant_access", {
      projectId,
      userId,
      permissions,
      domainLists: domainLists ?? null,
      accessRole: accessRole ?? null,
      link: accessRole !== undefined,
    }),

  /** The organisation's own roles (server 0017) — readable by every member,
   *  written by owners and admins. */
  accessRoles: (): Promise<AccessRole[]> => cmd<AccessRole[]>("access_roles"),
  saveAccessRole: (id: string | null, name: string, permissions: Perm[]): Promise<{ id: string; grants_rewritten: number }> =>
    cmd("save_access_role", { id, name, permissions }),
  deleteAccessRole: (id: string): Promise<unknown> => cmd("delete_access_role", { id }),

  /** The organisation's domain lists — readable by every member, written by
   *  owners and admins, attached to grants. */
  orgDomainLists: (): Promise<OrgDomainList[]> => cmd<OrgDomainList[]>("org_domain_lists"),
  saveOrgDomainList: (id: string | null, name: string, body: string): Promise<{ id: string; domains: number }> =>
    cmd("save_org_domain_list", { id, name, body }),
  deleteOrgDomainList: (id: string): Promise<unknown> => cmd("delete_org_domain_list", { id }),

  revokeAccess: (projectId: string, userId: string): Promise<unknown> =>
    cmd("revoke_access", { projectId, userId }),

  /** Remove a member and replace the organisation key. Pass null to rotate
   *  without removing anyone — after a lost laptop, say. */
  removeMember: (userId: string | null): Promise<{ generation: number; unreadable?: number }> =>
    cmd("remove_member", { userId }),

  /** AI assistants over MCP: which are connected, and connecting them. See
   *  src-tauri/assistants.rs. */
  assistants: (): Promise<Assistants> => cmd("assistants_state"),
  assistantsTest: (): Promise<McpConnectionTest> => cmd("assistants_test"),
  model: <T>(method: "connections.list" | "connections.save" | "connections.remove" | "connections.test" | "tools" | "turn.start" | "turn.status" | "turn.stop" | "turn.confirm", request: Record<string, unknown> = {}): Promise<T> => cmd("assistants_model", { method, request }),
  assistantsUpload: <T>(request: Record<string, unknown>): Promise<T> => cmd("assistants_upload", { request }),
  assistantsConsole: <T>(request: Record<string, unknown>): Promise<T> => cmd("assistants_console", { request }),
  assistantsHar: <T>(request: Record<string, unknown>): Promise<T> => cmd("assistants_har", { request }),
  assistantsConnect: (client: string): Promise<Assistants> => cmd("assistants_connect", { client }),
  assistantsDisconnect: (client: string): Promise<Assistants> => cmd("assistants_disconnect", { client }),
  assistantsInstallSkill: (): Promise<Assistants> => cmd("assistants_install_skill"),

  /** Ask the release feed whether there is a newer build. Installing is
   *  installUpdate, below. */
  checkUpdate: (network = true): Promise<{
    current: string;
    latest: string | null;
    notes: string | null;
    status: "unconfigured" | "unchecked" | "current" | "available" | "unreachable";
  }> =>
    isDesktop
      ? cmd("check_update", { network })
      : Promise.resolve({
          current: "dev",
          latest: null,
          notes: null,
          status: "unconfigured" as const,
        }),

  /** Move profiles into a project, or out of every project with `null`. */
  moveProfiles: (
    ids: string[],
    projectId: string | null,
    origin?: Origin,
  ): Promise<{ moved: number }> =>
    isDesktop
      ? cmd<{ moved: number }>("move_profiles", { ids, projectId, origin: origin ?? null })
      : Promise.reject(new ApiError(0, "Moving profiles is desktop-only for now.")),

  launch: (profileId: string, force = false, origin?: Origin, diagnostics = false): Promise<LaunchResult> =>
    isDesktop
      ? cmd<LaunchResult>("launch", { profileId, force, origin: origin ?? null, diagnostics })
      : http<LaunchResult>(`/v1/profiles/${profileId}/lock`, {
          method: "POST",
          body: JSON.stringify({
            machine_id: devMachineId(),
            machine_name: navigator.platform,
            force,
          }),
        }).then((r) => ({ ...r, launched: false })),

  switchProfile: (profileId: string, force = false, origin?: Origin): Promise<FocusResult> =>
    isDesktop ? cmd<FocusResult>("switch_profile", {profileId, force, origin: origin ?? null})
      : api.launch(profileId, force, origin).then(result=>({running:false, state:"lease_acquired", launched:false, restrictions:result.restrictions})),

  stop: (profileId: string, origin?: Origin): Promise<unknown> =>
    isDesktop
      ? cmd<unknown>("stop", { profileId, origin: origin ?? null })
      : http(`/v1/profiles/${profileId}/unlock`, { method: "POST" }),

  disconnectServer: (): Promise<Shell> => cmd<Shell>("disconnect_server"),
  saveServerKit: (dir: string): Promise<{ path: string; files: number }> =>
    cmd<{ path: string; files: number }>("save_server_kit", { dir }),
  personas: (): Promise<Persona[]> => cmd<Persona[]>("personas"),
  preview: (spec: {
    persona_id: string;
    fp_seed: number | string;
    /** Null follows the exit; the caller passes what it knows of it so the
     *  panel shows what the launch will claim, not what the field contains. */
    timezone: string | null;
    languages: string[] | null;
    overrides?: MachineOverrides;
    /** Not saved yet: answer with what saving it will store. */
    is_new?: boolean;
  }): Promise<Preview> => cmd<Preview>("preview", { spec }),
  /** `origin` picks this machine's list or the team's; absent, the shell's mode. */
  proxies: (origin?: Origin): Promise<LocalProxy[]> =>
    cmd<LocalProxy[]>("proxies", { origin: origin ?? null }),
  proxyPools: (): Promise<ProxyPool[]> => cmd<ProxyPool[]>("proxy_pools"),
  saveProxyPool: (
    name: string,
    members: { proxy_id: string; resource_kind: ProxyPoolMember["resource_kind"] }[],
    id?: string,
  ): Promise<{ id: string }> => cmd("save_proxy_pool", { id: id ?? null, name, members }),
  deleteProxyPool: (id: string): Promise<{ deleted: boolean }> => cmd("delete_proxy_pool", { id }),
  recoverProxyLease: (id: string, confirmClosed: boolean): Promise<{ released: boolean }> =>
    cmd("recover_proxy_lease", { id, confirmClosed }),

  /** Existing local vault or permission-checked team credential inventory. */
  credentials: (profileId: string, origin: Origin): Promise<Credential[]> =>
    cmd<Credential[]>("credentials", { profileId, origin }),
  credentialFill: <T>(request: Record<string, unknown>, origin: Origin): Promise<T> =>
    cmd("fill_credential", { request, origin }),
  saveCredential: (credential: Credential, origin: Origin): Promise<{ id: string }> =>
    cmd<{ id: string }>("save_credential", { credential, origin }),
  deleteCredential: (id: string, profileId: string, origin: Origin): Promise<unknown> =>
    cmd("delete_credential", { id, profileId, origin }),
  /** Ask the agent to fetch and install the browser. Returns once the download
   *  has started; watch shell.core_download for the rest. */
  downloadCore: (): Promise<void> => cmd<void>("download_core"),
  coreVersions: (): Promise<CoreInventory> => cmd("core_versions", {action:"list",version:null,path:null}),
  coreInstall: (version:string,path?:string):Promise<unknown> => cmd("core_versions",{action:"install",version,path:path||null}),
  coreRemove: (version:string):Promise<unknown> => cmd("core_versions",{action:"remove",version,path:null}),
  coreProgress: ():Promise<CoreProgress> => cmd("core_versions",{action:"status",version:null,path:null}),
  coreCancel: ():Promise<unknown> => cmd("core_versions",{action:"cancel",version:null,path:null}),
  pickCoreArchive: ():Promise<string|null> => cmd("choose_core_archive"),
  backupStatus: ():Promise<BackupStatus> => cmd("backup_job", {action:"status",request:null,id:null}),
  backupHistory: ():Promise<{items:BackupSummary[];restored:boolean}> => cmd("backup_job",{action:"history",request:null,id:null}),
  backupStart: (operation:BackupOperation,requestId:string):Promise<BackupStatus> => cmd("backup_job",{action:"start",request:{...operation,request_id:requestId},id:null}),
  backupCancel: (id:string):Promise<{cancelled:boolean}> => cmd("backup_job",{action:"cancel",request:null,id}),
  backupChoose: (kind:"archive"|"directory",initial:string|null=null):Promise<string|null> => cmd("backup_choose",{kind,initial}),
  backupOpen: ():Promise<void> => cmd("backup_open"),
  backupPreferences: (applied=false):Promise<Record<string,string>> => cmd("backup_preferences",{applied}),
  profileCoreStatus: (id:string):Promise<{old:string|null;selected:string;committed:boolean;restoring:boolean}|null>=>cmd("profile_core",{action:"status",id,version:null,ack:null}),
  profileCore: (action:"switch"|"restore"|"keep",id:string,version?:string):Promise<unknown>=>cmd("profile_core",{action,id,version:version??null,ack:true}),

  /** Open a link in the operator's own browser. An <a target="_blank"> inside
   *  the application window has nowhere to go — the window is not a browser —
   *  so a link that looks like one does nothing until it goes through here. */
  openUrl: (url: string): Promise<void> => cmd<void>("open_url", { url }),

  /** Download, verify against the release key, install and restart (from
   *  0.3.0; src-tauri/update.rs). Rejects with code `profiles_open`,
   *  a channel error or `update_failed`; on success the application
   *  restarts and the promise never settles. */
  installUpdate: (): Promise<void> => cmd<void>("install_update"),
  updateProgress: (): Promise<UpdateProgress> => cmd<UpdateProgress>("update_progress"),

  totpCode: (profileId: string, id: string, origin: Origin): Promise<TotpCode> =>
    cmd<TotpCode>("totp_code", { profileId, id, origin }),

  saveProxy: (proxy: Partial<LocalProxy>, origin?: Origin): Promise<{ id: string }> =>
    cmd<{ id: string }>("save_proxy", { proxy, origin: origin ?? null }),
  deleteProxy: (id: string, origin?: Origin): Promise<unknown> =>
    cmd("delete_proxy", { id, origin: origin ?? null }),
  checkProxy: (url: string, checkerUrl?: string | null, proxyId?: string | null, origin?: Origin): Promise<ProxyCheckResult> => cmd("check_proxy", { url, checkerUrl: checkerUrl || null, proxyId: proxyId || null, origin: origin ?? null }),
  /** The check step by step; the first failing step carries a `code` the
   *  interface translates. See agent/src/diagnose.rs. */
  diagnoseProxy: (url: string, checkerUrl?: string | null, proxyId?: string | null): Promise<Diagnosis> =>
    cmd<Diagnosis>("diagnose_proxy", { url, checkerUrl: checkerUrl || null, proxyId: proxyId || null }),
  rotateProxy: (id: string, origin?: Origin): Promise<{ ok: boolean; status?: number; error?: string; error_code?: string }> =>
    cmd("rotate_proxy", { id, origin: origin ?? null }),
  renewProxySession: (id: string, expectedRevision: string, origin?: Origin): Promise<{ id: string; session: ProxySessionInfo }> =>
    cmd("renew_proxy_session", { id, expectedRevision, origin: origin ?? null }),
  // ---- giving one profile to one person --------------------------------

  /** Seals the profile key to the recipient and posts it. All of that happens
   *  in Rust: the key is derived from the organisation key, which the webview
   *  never sees and must not. */
  shareProfile: (
    profileId: string,
    email: string,
    permissions: string[],
    expiresAt?: string | null,
  ): Promise<{ ok: boolean }> =>
    cmd("share_profile", { profileId, email, permissions, expiresAt: expiresAt ?? null }),

  profileShares: (
    profileId: string,
  ): Promise<{ user_id: string; email: string; permissions: number; expires_at: string | null }[]> =>
    cmd("profile_shares", { profileId }),

  revokeShare: (profileId: string, userId: string): Promise<unknown> =>
    cmd("revoke_share", { profileId, userId }),

  /** Copy a local profile onto the server, browser data and all.
   *
   *  The local original stays where it is. `proxy_moved` comes back true when an
   *  exit went with it: it is re-sealed under the organisation key, joins the
   *  team's proxy list, and becomes usable by anyone the profile is shared
   *  with. */
  uploadProfile: (
    id: string,
    projectId: string,
  ): Promise<{ id: string; bytes: number; proxy_moved: boolean }> =>
    cmd("upload_profile", { id, projectId }),

  /** What other people have given to this account. */
  sharedWithMe: (): Promise<Profile[]> => cmd<Profile[]>("shared_with_me"),

  patchProfileMetadata: (id: string, expected: import("./profileWorkspace").MetadataSnapshot, changes: import("./profileWorkspace").MetadataChanges, origin: Origin): Promise<{ id: string; current: import("./profileWorkspace").MetadataSnapshot }> =>
    cmd("patch_profile_metadata", { id, edit: { expected, changes }, origin }),
  profileGroups: (projectId: string | null, origin: "local" | "team", edit: ProfileGroupEdit | null = null): Promise<ProfileGroupSnapshot> =>
    isDesktop ? cmd("profile_groups", { projectId, origin, edit })
      : http(`/v1/projects/${encodeURIComponent(projectId ?? "")}/groups`, edit ? { method:"POST", body:JSON.stringify(edit) } : {}),
  saveProfile: (profile: unknown, origin?: Origin): Promise<{ id: string }> =>
    cmd<{ id: string }>("save_profile", { profile, origin: origin ?? null }),
  deleteProfile: (id: string, origin?: Origin): Promise<unknown> =>
    cmd("delete_profile", { id, origin: origin ?? null }),

  /** Many profiles from one template. Each gets its own seed and its own
   *  persona — see the agent for why that is the whole safety property. */
  createProfiles: (
    count: number,
    namePattern: string,
    template: unknown,
    origin?: Origin,
  ): Promise<{ created: unknown[]; failed: { n: number; error: string }[] }> =>
    cmd("create_profiles", { count, namePattern, template, origin: origin ?? null }),
  /** Saved answers to the batch dialog, by name (docs/16 5.6). */
  templates: (): Promise<ProfileTemplate[]> => cmd("templates"),
  saveTemplate: (template: ProfileTemplate): Promise<{ saved: string }> => cmd("save_template", { template }),
  deleteTemplate: (name: string): Promise<unknown> => cmd("delete_template", { name }),

  /** Copies the setup, never the identity: same persona and proxy, a fresh
   *  seed, no browser data. */
  /** The copy is made where the profile lives — the agent locally, the server
   *  in team mode — because only they hold the fields the listing omits. */
  cloneProfile: (
    id: string,
    count: number,
    name?: string,
    origin?: Origin,
  ): Promise<{ created: unknown[]; failed?: { n: number; error: string }[] }> =>
    cmd("clone_profile", { id, count, name: name || null, origin: origin ?? null }),

  /** One line as the block importer would read it, or null if it is not one. */
  parseProxyLine: (line: string): Promise<ParsedProxyLine | null> =>
    cmd("parse_proxy_line", { line }),

  /** `http` or `socks5` when exactly one answers at this address, null when
   *  neither or both do. No credentials are sent. See relay.rs `sniff_kind`. */
  sniffProxyKind: (host: string, port: number): Promise<{ kind: "http" | "socks5" | null }> =>
    cmd("sniff_proxy_kind", { host, port }),

  proxySource: <T>(params: Record<string,unknown>): Promise<T> => cmd("proxy_source",{params}),
  previewProxyImport: (text: string, protocol: ImportProtocol, checkerUrl?: string, origin?: "local" | "team"): Promise<{ rows: ProxyImportRow[] }> =>
    cmd("preview_proxy_import", { text, protocol, checkerUrl: checkerUrl || null, origin: origin ?? null }),
  checkProxyImport: (text: string, protocol: ImportProtocol, checkerUrl: string): Promise<ProxyImportCheck> =>
    cmd("check_proxy_import", { text, protocol, checkerUrl: checkerUrl || null }),
  importProxies: (
    text: string, namePrefix: string, origin?: Origin,
    options?: { protocol: ImportProtocol; selected: number[]; kinds: Record<number, string>; checkerUrl: string },
  ): Promise<ProxyImportResult> => cmd("import_proxies", {
    request: {
      text, namePrefix, origin: origin ?? null, protocol: options?.protocol ?? "auto",
      selected: options?.selected ?? null, kinds: options?.kinds ?? null,
      checkerUrl: options?.checkerUrl || null,
    },
  }),

  parseProfileWorkbook: (encoded: string): Promise<ProfileSheet[]> => cmd("parse_profile_workbook", {encoded}),

  parseCookieInput: async (input:CookieInput):Promise<{cookies:unknown[]}> => isDesktop ? cmd("parse_cookie_input",{input}) : http("/v1/cookies/parse",{method:"POST",body:JSON.stringify(input)}),
  planSiteCleanup:(id:string,origin:Origin,requestId:string,input:SiteCleanupInput):Promise<SiteCleanupPlan>=>cmd("manage_cookies",{id,origin,requestId,operation:{action:"site_plan",input}}),
  siteCleanupCapabilities:(id:string,origin:Origin,requestId:string):Promise<SiteCleanupCapabilities>=>cmd("manage_cookies",{id,origin,requestId,operation:{action:"site_capabilities"}}),
  applySiteCleanup:(id:string,origin:Origin,requestId:string,input:SiteCleanupInput,token:SiteCleanupPlan["token"]):Promise<SiteCleanupResult>=>cmd("manage_cookies",{id,origin,requestId,operation:{action:"site_apply",input,token,ack:true}}),
  previewCookieExport:(id:string,origin:Origin,requestId:string,scope:CookieExportScope,format:CookieExportFormat):Promise<CookieExportPreview>=>cmd("manage_cookies",{id,origin,requestId,operation:{action:"export_preview",scope,format}}),
  finishCookieExport:(id:string,origin:Origin,requestId:string,scope:CookieExportScope,format:CookieExportFormat,token:CookieExportPreview["token"],save:boolean):Promise<{saved?:boolean;cancelled?:boolean;count?:number;text?:string}>=>cmd("finish_cookie_export",{id,origin,requestId,operation:{action:"export_read",scope,format,token,ack:true},save}),
  previewCookieImport: (id:string,origin:Origin,requestId:string,input:CookieInput,token?:CookieImportToken,offset=0):Promise<CookieImportPreview> => cmd("manage_cookies",{id,origin,requestId,operation:{action:"import_preview",input,token,offset,limit:100}}),
  applyCookieImport: (id:string,origin:Origin,requestId:string,input:CookieInput,token:CookieImportToken,selected:number[]):Promise<CookieImportResult> => cmd("manage_cookies",{id,origin,requestId,operation:{action:"import_apply",input,token,selected}}),
  pendingCookies:(id:string,origin:Origin,requestId:string,offset=0):Promise<{pending:PendingCookies|null}>=>cmd("pending_cookies",{id,origin,requestId,operation:{action:"inspect",offset}}),
  previewPendingCookies:(id:string,origin:Origin,requestId:string,input:CookieInput,token?:CookieImportToken,offset=0):Promise<CookieImportPreview>=>cmd("pending_cookies",{id,origin,requestId,operation:{action:"preview",input,token,offset}}),
  stagePendingCookies:(id:string,origin:Origin,requestId:string,input:CookieInput,token:CookieImportToken,selected:number[]):Promise<{pending:PendingCookies}>=>cmd("pending_cookies",{id,origin,requestId,operation:{action:"stage",input,token,selected,ack:true}}),
  cancelPendingCookies:(id:string,origin:Origin,requestId:string,version:string):Promise<{pending:PendingCookies}>=>cmd("pending_cookies",{id,origin,requestId,operation:{action:"cancel",version}}),
  manageCookies: (id: string, origin: Origin, requestId: string, operation: CookieOperation): Promise<CookieResult> =>
    cmd("manage_cookies", { id, origin, requestId, operation }),
  importCookies: (
    id: string,
    cookies: unknown[],
    origin: Origin,
    requestId?: string,
  ): Promise<{ imported: number; session_only: number; skipped: number }> =>
    cmd("import_cookies", { id, cookies, origin, requestId: requestId ?? null }),

  cookieOperation: (id: string, requestId: string, cancel: boolean, origin: Origin): Promise<{
    active: boolean; operation?: { stage: string; can_cancel: boolean; cancel_requested: boolean };
  }> => cmd("cookie_operation", { id, requestId, cancel, origin }),

  /** Another anti-detect browser, through its API. The token is passed per
   *  call and kept nowhere; `base` overrides where a local API answers. */
  vendorList: (vendor: Vendor, token: string, base: string | null): Promise<VendorProfile[]> =>
    cmd<VendorProfile[]>("vendor_list", { vendor, token, base }),
  vendorProfile: (vendor: Vendor, token: string, base: string | null, profile: VendorProfile): Promise<VendorDetail> =>
    cmd<VendorDetail>("vendor_profile", { vendor, token, base, profile }),
  importBrowsers: (): Promise<BrowserImportBrowser[]> =>
    cmd<BrowserImportBrowser[]>("import_browsers"),
  importBrowserProfile: (profileId: string, path: string): Promise<BrowserImportReport> =>
    cmd<BrowserImportReport>("import_browser_profile", { profileId, path }),
  // ---- synchronised windows ---------------------------------------------

  /** Start mirroring between these profiles. Ones not open are launched with
   *  the debugging port; ones open without it are refused by id. */
  mirrorStart: (profileIds: string[], typing: boolean, acknowledgeCdp:boolean,reconnectId?:string): Promise<{
    joined: string[]; refused: Refusal[]; status: MirrorStatus;
  }> => cmd("mirror_start", { profileIds, typing, acknowledgeCdp,reconnectId:reconnectId??null }),
  mirrorStop: (): Promise<unknown> => cmd("mirror_stop"),
  mirrorStatus: (): Promise<MirrorStatus> => cmd<MirrorStatus>("mirror_status"),
  mirrorAction:<T>(action:"layout"|"distribute"|"configure",params:Record<string,unknown>):Promise<T>=>cmd("mirror_action",{action,params}),

  /** Saved local proxies whose password the keychain will not open now
   *  (they read back blank); `retry` asks the keychain again. */
  vaultStatus: (retry = false): Promise<{ available: boolean; unreadable: string[] }> =>
    cmd("vault_status", { retry }),

  // ---- bookmark sets ---------------------------------------------------------
  bookmarkSets: (): Promise<BookmarkSet[]> =>
    cmd<{ sets: BookmarkSet[] }>("bookmarks_list").then((r) => r.sets),
  saveBookmarkSet: (set: BookmarkSet): Promise<{ id: string }> => cmd("bookmarks_save", { set }),
  deleteBookmarkSet: (id: string): Promise<unknown> => cmd("bookmarks_delete", { id }),

  // ---- farming: warm-ups on a schedule -----------------------------------

  farmList: (): Promise<FarmList> => cmd("farm_list"),
  workflowFile:<T>(action:"import"|"export",params:Record<string,unknown>={}):Promise<T>=>cmd("workflow_file",{action,params}),
  workflows:<T>(action:"list"|"save"|"publish"|"delete"|"version.delete"|"validate"|"secrets.list"|"secrets.save"|"secrets.delete"|"script.inspect"|"script.trust"|"script.revoke"|"recovery.open"|"recovery.save"|"recovery.read"|"recovery.discard",params:Record<string,unknown>={}):Promise<T>=>cmd("workflows",{action,params}),
  workflowRuntime:<T>(action:"trace"|"image"|"control"|"clear",taskId:string,runId:string,value:Record<string,unknown>={}):Promise<T>=>cmd("workflow_runtime",{action,taskId,runId,value}),
  farmReload: (): Promise<unknown> => cmd("farm_reload"),
  farmCreate: (spec: FarmSpec, targets: FarmTarget[]): Promise<{ id: string }> => cmd("farm_create", { spec, targets }),
  farmDelete: (id: string): Promise<unknown> => cmd("farm_delete", { id }),
  farmPause: (id: string, paused: boolean): Promise<unknown> => cmd("farm_pause", { id, paused }),
  farmDue: (): Promise<FarmDue[]> => cmd<FarmDue[]>("farm_due"),
  farmDispatch: (farmId:string,profileId:string):Promise<unknown> => cmd("farm_dispatch",{farmId,profileId}),
  farmAction:(action:"cancel"|"retry"|"acknowledge",id:string,runIds?:string[],ack=false):Promise<unknown> =>cmd("farm_action",{action,id,runIds:runIds??null,ack}),
  farmStageApplied: (farmId: string, profileId: string): Promise<unknown> => cmd("farm_stage_applied", { farmId, profileId }),

  // ---- this machine as a persona ----------------------------------------

  /** Runs the installed Chrome at the probe and converts the dump. ~10 s;
   *  a Chrome window opens and closes. Nothing is sent anywhere. */
  capturePersona: (): Promise<{ persona: Record<string, unknown> & { id: string }; problems: string[]; browser: string }> =>
    cmd("capture_persona"),
  /** Writes it to ~/Downloads/fury-persona-<id>.json; returns the path. */
  savePersonaFile: (persona: unknown): Promise<string> => cmd<string>("save_persona_file", { persona }),
  /** Keep a capture on this machine as a persona; returns its id. */
  usePersonaHere: (persona: unknown): Promise<string> => cmd<string>("use_persona_here", { persona }),
  /** Kept here and added to the organisation's machines on the server. */
  sharePersonaWithTeam: (persona: unknown): Promise<string> => cmd<string>("share_persona_with_team", { persona }),
  /** Removes the machine from the organisation catalogue; the local file stays. */
  deleteOrgPersona: (id: string): Promise<{ deleted: boolean }> => cmd("delete_org_persona", { id }),
  /** Machines kept on this computer; `in_team` null outside team mode or when
   *  the server cannot say. */
  keptPersonas: (): Promise<KeptPersona[]> => cmd<KeptPersona[]>("kept_personas"),

  // ---- domain lists ------------------------------------------------------

  blocklists: (): Promise<DomainList[]> => cmd<DomainList[]>("blocklists"),
  readBlocklist: (name: string): Promise<{ name: string; text: string }> =>
    cmd("read_blocklist", { name }),
  saveBlocklist: (name: string, text: string): Promise<DomainList> =>
    cmd<DomainList>("save_blocklist", { name, text }),
  deleteBlocklist: (name: string): Promise<unknown> => cmd("delete_blocklist", { name }),

  // ---- extensions and disk usage ----------------------------------------

  /** Installed into one profile. Identity survives cloning — see ext.rs. */
  extensions: (profileId: string, origin?: Origin): Promise<Extension[]> =>
    cmd<Extension[]>("extensions", { profileId, origin }),
  /** A package or folder chosen in the webview; XPI needs bound confirmation.
   *  Installing the same extension twice replaces it. */
  installExtension: (profileId: string, pkg: ExtensionPackage, consent?: {sha256:string;expectedRevision:string;ack:true}, origin?: Origin): Promise<Extension & { key_source?: KeySource }> =>
    cmd("install_extension", { profileId, ...pkg, ...consent, origin }),
  previewExtension: (profileId: string, source: {packageB64:string} | {storeId:string}, origin?: Origin): Promise<XpiPreview> =>
    cmd("preview_extension", {profileId,...source,origin}),
  /** Every extension on this machine, grouped by id, with the profiles it is in. */
  allExtensions: (): Promise<ExtensionEverywhere[]> => cmd<ExtensionEverywhere[]>("all_extensions"),
  /** The same, counting the team profiles named here as well. */
  allExtensionsWith: (team: { id: string; name: string; gecko?: boolean }[]): Promise<ExtensionEverywhere[]> =>
    cmd<ExtensionEverywhere[]>("all_extensions_with", { team }),
  /** By Web Store id into team profiles: each one's lock is taken for the
   *  download, so the package comes through that profile's proxy. */
  installExtensionFromStoreTeam: (profileIds: string[], extId: string): Promise<{
    extension: Extension | null; installed: string[]; skipped: { id: string; reason: string }[];
  }> => cmd("install_extension_from_store_team", { profileIds, extId }),
  /** One .crx into many profiles. Open profiles are skipped and named. */
  installExtensionMany: (profileIds: string[], pkg: ExtensionPackage): Promise<{
    extension: Extension | null; installed: string[]; skipped: { id: string; reason: string }[]; key_source: KeySource;
  }> => cmd("install_extension_many", { profileIds, ...pkg }),
  /** One profile's extension with its storage -- so signed in -- into others.
   *  Every browser involved must be closed; see ext::copy_with_state. */
  copyExtensionWithState: (fromProfileId: string, extId: string, profileIds: string[], withState = true): Promise<{
    extension: Extension | null; installed: string[]; skipped: { id: string; reason: string }[];
  }> => cmd("copy_extension_with_state", { fromProfileId, extId, profileIds, withState }),
  removeExtension: (profileId: string, id: string, origin?: Origin): Promise<unknown> =>
    cmd("remove_extension", { profileId, id, origin }),
  extensionCatalogue: (): Promise<CatalogueEntry[]> => cmd("extension_catalogue"),
  /** By Web Store id, fetched through each profile's own proxy (docs/12, B). */
  installExtensionFromStore: (profileIds: string[], extId: string): Promise<StoreInstallResult> =>
    cmd("install_extension_from_store", { profileIds, extId }),

  siteActivity: async <T=ActivityPage>(id:string,origin:Origin,request:ActivityRequest):Promise<T> => {
    if(!isDesktop) throw new ApiError(0,"Website activity uses the desktop-managed browser data service.",null,"activity.desktopOnly");
    return cmd("site_activity",{id,origin,request});
  },
  identityStatus: (id:string,origin:Origin):Promise<IdentityStatus> => cmd("profile_identity",{id,origin,action:"status",request:null}),
  prepareIdentity: (id:string,origin:Origin,request:{request_id:string;mode:"copy"|"replace"|"reset";copy:IdentityCopy|null}):Promise<IdentityRecord> => cmd("profile_identity",{id,origin,action:"prepare",request}),
  confirmIdentity: (id:string,origin:Origin,action:"commit"|"restore",request:{operation_id:string;expected_version:string;ack:boolean}):Promise<IdentityReceipt> => cmd("profile_identity",{id,origin,action,request}),
  resetIdentity: (id:string,origin:Origin,request:{operation_id:string;expected_version:string;data_version:string;ack:boolean;erase_data:boolean}):Promise<IdentityReceipt> => cmd("profile_identity",{id,origin,action:"reset",request}),

  /** How big a profile is on disk and how much of it is cache. */
  profileUsage: (id: string): Promise<Usage> => cmd<Usage>("profile_usage", { id }),
  /** Removes caches only. The agent refuses while the profile is open. */
  trimProfile: (id: string): Promise<{ bytes: number; removed: string[] }> =>
    cmd("trim_profile", { id }),

  exportProject: (id: string, path: string, passphrase: string, withData = true):
    Promise<{ path: string; bytes: number }> =>
    cmd("export_project", { id, path, passphrase, withData }),
  importProject: (path: string, passphrase: string):
    Promise<{ project_id: string; profiles: number }> =>
    cmd("import_project", { path, passphrase }),
  trash: (): Promise<Profile[]> => cmd<Profile[]>("trash"),
  /** Both take the row's origin: the trash holds this machine's deletions and
   *  the server's side by side, and restoring is a different call in each. */
  restoreProfile: (id: string, origin?: Origin): Promise<unknown> =>
    cmd("restore_profile", { id, origin: origin ?? null }),
  purgeProfile: (id: string, origin?: Origin): Promise<unknown> =>
    cmd("purge_profile", { id, origin: origin ?? null }),
  renameProject: (id: string, name: string, origin?: Origin): Promise<unknown> =>
    cmd("rename_project", { id, name, origin: origin ?? null }),
  deleteProject: (id: string, origin?: Origin): Promise<unknown> =>
    cmd("delete_project", { id, origin: origin ?? null }),
};
