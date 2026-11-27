// SPDX-License-Identifier: AGPL-3.0-or-later
/** One bounded queue for the import preview and saved-proxy checks.
 * Cancellation drains in-flight read-only checks but never starts another. */
export async function runProxyBatch<T>(
  rows: readonly T[], check: (row: T) => Promise<void>,
  progress: (done: number, total: number) => void, signal: AbortSignal,
): Promise<void> {
  let next = 0;
  let done = 0;
  const errors: unknown[] = [];
  const worker = async () => {
    while (!signal.aborted && next < rows.length) {
      const row = rows[next++];
      try { await check(row); } catch (e) { errors.push(e); }
      finally { progress(++done, rows.length); }
    }
  };
  await Promise.all(Array.from({ length: Math.min(3, rows.length) }, worker));
  if (errors.length) throw new Error("Some checks failed before returning a result");
}
