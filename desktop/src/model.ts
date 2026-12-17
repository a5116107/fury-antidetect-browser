// SPDX-License-Identifier: AGPL-3.0-or-later
export interface ModelConnection {
  id: string; revision: number; name: string; base_url: string; model: string;
  has_key: boolean; timeout_secs: number;
}
export type ModelTurnState = "connecting" | "streaming" | "awaiting_confirmation" | "executing" | "stopping" | "completed" | "failed" | "cancelled" | "unknown";
export interface ModelTurn {
  request_id: string; connection_id: string; revision: number; model: string;
  state: ModelTurnState; text: string; content_retained: boolean;
  code: string | null; retry_after_secs: number | null; finish: string | null;
  steps: number; tools: { name: string; state: string; result_digest: string | null }[];
  pending: { confirmation_id: string; name: string; arguments: Record<string, unknown> } | null;
}
export interface ModelTool { name: string; description: string }
export interface ModelRepair {
  language: "javascript" | "python"; source: string; disabled: boolean;
  onApply: (original: string, source: string, language: ModelRepair["language"]) => Promise<void>;
}
export interface ModelStart extends Record<string, unknown> {
  request_id: string; connection_id: string; expected_revision: number;
  prompt: string; tools: string[]; ack_send: boolean;
}
export const modelTerminal = (state: ModelTurnState) => ["completed", "failed", "cancelled", "unknown"].includes(state);

/** Only the explicit source contract may become a reviewed script draft. */
export function modelRepairSource(text: string): string | null {
  try {
    const value:unknown=JSON.parse(text);
    if(!value||typeof value!=="object"||Array.isArray(value)||Object.keys(value).length!==1||!("source" in value))return null;
    const source=value.source;
    return typeof source==="string"&&source.trim()&&!source.includes("\0")&&new TextEncoder().encode(source).length<=49152?source:null;
  }catch{return null;}
}

/** One contiguous replacement with exact added/removed text and nearby context. */
export function modelScriptDiff(before: string, after: string): string {
  const old=before.split("\n"),next=after.split("\n");let first=0,last=0;
  while(first<old.length&&first<next.length&&old[first]===next[first])first++;
  while(last<old.length-first&&last<next.length-first&&old[old.length-1-last]===next[next.length-1-last])last++;
  const visible=(line:string)=>line.replaceAll("\r","␍");
  return [`@@ -${first+1},${old.length-first-last} +${first+1},${next.length-first-last} @@`,
    ...old.slice(Math.max(0,first-3),first).map(line=>" "+visible(line)),
    ...old.slice(first,old.length-last).map(line=>"-"+visible(line)),
    ...next.slice(first,next.length-last).map(line=>"+"+visible(line)),
    ...old.slice(old.length-last,old.length-last+3).map(line=>" "+visible(line))].join("\n");
}

/** Timestamped UUIDs match the service's finite receipt-retention contract. */
export function modelRequestId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  let time = BigInt(Date.now());
  for (let i = 5; i >= 0; i--) { bytes[i] = Number(time & 255n); time >>= 8n; }
  bytes[6] = (bytes[6] & 15) | 112;
  bytes[8] = (bytes[8] & 63) | 128;
  const hex = Array.from(bytes, value => value.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0,8)}-${hex.slice(8,12)}-${hex.slice(12,16)}-${hex.slice(16,20)}-${hex.slice(20)}`;
}

const REFERENCE = "fury.ai.latest";
export function modelReference(): {request_id: string; connection_id: string} | null {
  try {
    const value = JSON.parse(localStorage.getItem(REFERENCE) ?? "null");
    const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
    return value && uuid.test(value.request_id) && uuid.test(value.connection_id)
      ? { request_id:value.request_id, connection_id:value.connection_id } : null;
  } catch { return null; }
}
export function retainModelReference(value: {request_id: string; connection_id: string}) {
  try { localStorage.setItem(REFERENCE, JSON.stringify({request_id:value.request_id,connection_id:value.connection_id})); }
  catch { /* The live task remains readable while this window is open. */ }
}
export function clearModelReference() {
  try { localStorage.removeItem(REFERENCE); } catch { /* No conversation is stored here. */ }
}
