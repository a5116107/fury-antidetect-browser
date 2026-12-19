// SPDX-License-Identifier: AGPL-3.0-or-later
// Observe the actual, privately launched GTK WebView without a second browser.
export async function evaluateWebKit(endpoint, expression, {timeout = 15000} = {}) {
  const url = new URL(endpoint);
  if (url.hostname !== '127.0.0.1') throw Error('WebKit inspection requires the owned loopback endpoint');
  const {createRequire} = await import('node:module');
  const WebSocket = globalThis.WebSocket ?? createRequire(import.meta.url)('undici').WebSocket;
  const response = await fetch(url, {signal: AbortSignal.timeout(timeout)});
  if (!response.ok) throw Error(`WebKit discovery returned ${response.status}`);
  const path = (await response.text()).match(/\/socket\/\d+\/\d+\/WebPage/)?.[0];
  if (!path) throw Error('Owned WebKit page is not advertised');
  const socket = new WebSocket(new URL(path, endpoint.replace(/^http/, 'ws')));
  const pending = new Map();
  let sequence = 0, target, timer, finished = false;
  const call = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++sequence;
    pending.set(id, {resolve, reject});
    socket.send(JSON.stringify({id: ++sequence, method: 'Target.sendMessageToTarget',
      params: {targetId: target, message: JSON.stringify({id, method, params})}}));
  });
  try {
    return await new Promise((resolve, reject) => {
      timer = setTimeout(() => reject(Error('Owned WebKit inspection timed out')), timeout);
      socket.onerror = () => reject(Error('Owned WebKit inspection connection failed'));
      socket.onclose = () => {if (!finished) reject(Error('Owned WebKit page closed before inspection completed'));};
      socket.onmessage = async event => {
        try {
          const outer = JSON.parse(event.data);
          if (outer.error) throw Error(outer.error.message);
          if (outer.method === 'Target.targetCreated' && outer.params.targetInfo.type === 'page' && !target) {
            target = outer.params.targetInfo.targetId;
            await call('Inspector.enable');
            await call('Page.enable');
            await call('Inspector.initialized');
            const result = await call('Runtime.evaluate', {returnByValue: true, expression: `JSON.stringify((${expression}))`});
            if (result.wasThrown || result.result?.subtype === 'error') throw Error(result.result?.description ?? 'WebKit evaluation failed');
            if (typeof result.result?.value !== 'string') throw Error('WebKit inspection returned no JSON value');
            resolve(JSON.parse(result.result.value));
          }
          const message = outer.method === 'Target.dispatchMessageFromTarget' ? JSON.parse(outer.params.message) : outer;
          const request = pending.get(message.id);
          if (request) {
            pending.delete(message.id);
            if (message.error) request.reject(Error(message.error.message));
            else request.resolve(message.result);
          }
        } catch (error) {reject(error);}
      };
    });
  } finally {
    finished = true;
    clearTimeout(timer);
    for (const request of pending.values()) request.reject(Error('WebKit inspection closed'));
    pending.clear();
    socket.close();
  }
}
