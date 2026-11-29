// SPDX-License-Identifier: AGPL-3.0-or-later
export const isGeckoVersion = (version: string | undefined) => !!version?.startsWith("camoufox-");
export const engineName = (version: string) => isGeckoVersion(version)
  ? `Firefox · Camoufox ${version.slice("camoufox-".length)}`
  : `Chromium ${version}`;
