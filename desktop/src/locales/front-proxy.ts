// SPDX-License-Identifier: AGPL-3.0-or-later

// Explicit fallback for the new keys; existing locale completeness stays checked.
export const frontProxyEnglish = {
  "fp.frontOnly": "Global front proxy only",
  "fp.frontOnlyHint": "The global front proxy is enabled. Without an exit proxy this local profile uses the front hop alone. Direct access is only permitted after disabling the front hop and explicitly allowing no-proxy mode.",
  "pxc.frontProxy": "The front proxy failed. Check the local proxy client and listener. No direct fallback was used.",
  "fp.title": "Global front proxy",
  "fp.hint": "Browser → front proxy → this profile's exit proxy → website. Point the front hop at your local v2rayN HTTP/SOCKS5 listener; TUN is not required.",
  "fp.enable": "Use the front proxy on this machine",
  "fp.protocol": "Front proxy protocol",
  "fp.host": "Front proxy host",
  "fp.port": "Front proxy port",
  "fp.username": "Front proxy username (optional)",
  "fp.password": "Front proxy password (optional)",
  "fp.keepPassword": "Leave empty to keep the saved password",
  "fp.clearAuth": "Clear saved front proxy authentication",
  "fp.scope": "Close all profiles before saving. Checks, exit lookup, rotation and extension downloads use the same route. No failed hop falls back to direct. A local profile without an exit uses the front proxy alone; WireGuard exits are not supported while it is enabled. Changing the endpoint requires new credentials or clearing authentication.",
  "fp.save": "Save front proxy",
  "fp.test": "Test front proxy",
  "fp.working": "Working…",
  "fp.loading": "Loading front proxy settings…",
  "fp.saved": "Saved. New profile launches and proxy checks use this route.",
  "fp.tested": "Front hop connected: {ip} · {country}. This tests the front proxy, not a profile's final exit.",
  "net.code.front_proxy": "The front proxy failed. Check the local proxy client and its listener; the exit proxy was not bypassed.",
} as const;
