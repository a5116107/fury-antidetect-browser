// SPDX-License-Identifier: AGPL-3.0-or-later
import type {CookieData} from "./api";

/** Exact partition metadata shared by previews, saved scope and confirmations. */
export function cookiePartitionScope(cookie:Partial<CookieData>):string {
  const native=cookie.partition as {type?:unknown;storeId?:unknown;firstPartyDomain?:unknown}|undefined;
  const provenance=native?.type==="gecko"&&typeof native.storeId==="string"&&typeof native.firstPartyDomain==="string"
    ?[native.storeId,native.firstPartyDomain].filter(Boolean).join(" / "):"";
  return [provenance,cookie.partitionKey?`${cookie.partitionKey.topLevelSite} / ${String(cookie.partitionKey.hasCrossSiteAncestor)}`:""].filter(Boolean).join(" · ");
}
