# Global front proxy

## Goal and approved scope

Add a local, global HTTP/SOCKS5 front proxy to Fury. Every profile keeps its own
existing exit proxy. The path is browser → Fury relay → front proxy → exit proxy
→ destination. This implementation neither requires TUN nor edits v2rayN.
The front client's existing routing still chooses the outbound to the exit
gateway; overseas-source requirements need an overseas outbound for that gateway.

The first implementation uses an explicit local proxy endpoint, not automatic
Windows/PAC discovery. Existing installations retain their previous route while
the front proxy is disabled. Local settings and credentials never sync to the
team server. Front/exit failures never fall back to direct access or skip a hop.
WireGuard exits must fail explicitly while this TCP front proxy is enabled.

## Contracts

- Reuse the existing HTTP CONNECT/SOCKS5 authentication and relay implementation.
- Preserve per-profile exit identity and remote destination DNS. With a front
  proxy, send the exit gateway hostname to that proxy rather than resolving it
  locally.
- Persist settings through the agent's existing encrypted vault, with atomic
  replacement and redacted reads. Reject invalid protocols/hosts/ports before
  changing live state; report the failed hop without credential-bearing errors.
- Apply one route to browsing, proxy checks, exit lookup and rotation requests.
- Save changes only while profiles are closed; active streams must not silently
  switch identity. The disabled setting is the explicit rollback to old behavior.
- Reuse the existing Settings controls/styles. Provide Chinese and English labels
  and the existing translation fallback for other interface languages.

## Tasks and acceptance

1. FP1 — agent transport/config: real local two-hop tests, encrypted round-trip,
   malformed input and no-direct-fallback checks. Existing single-hop tests pass.
2. FP2 — desktop settings/IPC: read/save/disable/test controls; no credential echo;
   type check/build pass; browser and checker consume the same route.
3. FP3 — local delivery: build the modified Windows client and agent; preserve the
   installed release as rollback; restart with existing data; exercise settings
   and a local profile flow; commit task-owned source locally, never upstream.

## Verification boundaries

Local fixtures prove route order, authentication, final endpoint selection and
failure behavior. No dynamic proxy credentials were supplied, so the external
provider's source-IP policy and actual overseas egress remain separate checks.
Installer/core downloads in `dist-win/` are existing reusable artifacts; Cargo,
npm and build caches use their existing locations. No second checkout is needed.
