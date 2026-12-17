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
export interface ModelStart extends Record<string, unknown> {
  request_id: string; connection_id: string; expected_revision: number;
  prompt: string; tools: string[]; ack_send: boolean;
}
export const modelTerminal = (state: ModelTurnState) => ["completed", "failed", "cancelled", "unknown"].includes(state);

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
