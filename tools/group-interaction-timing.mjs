// SPDX-License-Identifier: AGPL-3.0-or-later
// Timing only: native input, application state and IPC stay with the verifier.
export function startGroupSample(el, {label, event, expected}) {
  window.__furyGroupSample = null;
  el.addEventListener(event, () => {
    const begin = performance.now();
    const ready = () => {
      switch (label) {
        case 'filter': case 'collapse': {
          const text = document.querySelector('.profileListCount')?.textContent ?? '';
          return text.includes(`显示 ${expected} / 共 10000`) || text.includes(`Showing ${expected} / 10000 `);
        }
        case 'sort': return document.querySelector('tr[data-row] input[type=checkbox]')?.getAttribute('aria-label') === expected;
        case 'movePreview': return document.querySelector('.profileGroupMove table')?.getAttribute('aria-rowcount') === '1001' && document.querySelectorAll('[data-move-row]').length > 0;
        case 'moveFeedback': return el.disabled || !!document.querySelector('.profileGroupMove [role=status]');
      }
    };
    window.__furyGroupSample = new Promise(resolve => {
      const finish = (elapsed, readyAt = null) => {
        const sample = {label, elapsed, readyAt, seq: (window.__furyGroupLast?.seq ?? 0) + 1};
        window.__furyGroupLast = sample;
        window.dispatchEvent(new CustomEvent('fury-group-sample', {detail: sample}));
        resolve(elapsed);
      };
      const frame = () => {
        if (ready()) {
          const readyAt = performance.now() - begin;
          requestAnimationFrame(() => finish(performance.now() - begin, readyAt));
        } else if (performance.now() - begin > 5000) finish(null);
        else requestAnimationFrame(frame);
      };
      requestAnimationFrame(frame);
    });
  }, {capture: true, once: true});
}

export function summarizeGroupTimeline(records) {
  const durations = [], entries = new Set(), dispatchMax = {};
  const visit = record => {
    if (record.data?.scriptName?.includes('/assets/index-')) entries.add(record.data.scriptName);
    if (Number.isFinite(record.startTime) && Number.isFinite(record.endTime) && record.endTime >= record.startTime) {
      const ms = (record.endTime - record.startTime) * 1000;
      durations.push({type: record.type, ms});
      const event = record.data?.type;
      if (record.type === 'EventDispatch' && ['click', 'input', 'change'].includes(event)) {
        dispatchMax[event] = Math.max(dispatchMax[event] ?? 0, ms);
      }
    }
    for (const child of record.children ?? []) visit(child);
  };
  records.forEach(visit);
  if (!durations.some(record => record.ms > 0)) throw Error('WebKit timeline has no advancing timestamps');
  durations.sort((a, b) => b.ms - a.ms);
  return {records: records.length, timedRecords: durations.length, dispatchMax, entries: [...entries].sort(), maximum: durations[0].ms,
    over200: durations.filter(record => record.ms > 200).length, longest: durations.slice(0, 8)};
}

async function traceWebKit(endpoint) {
  const {createRequire} = await import('node:module');
  const WebSocket = globalThis.WebSocket ?? createRequire(import.meta.url)('undici').WebSocket;
  const html = await (await fetch(endpoint)).text();
  const path = html.match(/\/socket\/\d+\/\d+\/WebPage/)?.[0];
  if (!path) throw Error('Missing isolated WebKit page');
  const socket = new WebSocket(new URL(path, endpoint.replace(/^http/, 'ws')));
  const pending = new Map(), records = [];
  let sequence = 0, target, stopping = false;
  const deadline = setTimeout(() => {console.error('WebKit trace exceeded 360 seconds'); process.exit(1);}, 360000);
  const call = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++sequence;
    const timeout = setTimeout(() => {pending.delete(id); reject(Error(`WebKit ${method} timed out`));}, 10000);
    pending.set(id, {resolve, reject, timeout});
    socket.send(JSON.stringify({id: ++sequence, method: 'Target.sendMessageToTarget',
      params: {targetId: target, message: JSON.stringify({id, method, params})}}));
  });
  const fail = error => {
    stopping = true; clearTimeout(deadline);
    for (const request of pending.values()) clearTimeout(request.timeout);
    console.error(error); process.stdin.destroy(); socket.close(); process.exitCode = 1;
  };
  socket.onerror = () => fail(Error('WebKit trace connection failed'));
  socket.onclose = () => {if (!stopping) fail(Error('WebKit page closed before trace completion'));};
  socket.onmessage = async event => {
    try {
      const outer = JSON.parse(event.data);
      if (outer.method === 'Target.targetCreated' && outer.params.targetInfo.type === 'page' && !target) {
        target = outer.params.targetInfo.targetId;
        await call('Inspector.enable');
        // Page.enable starts WebKit's execution stopwatch. Timeline alone returns zeros.
        await call('Page.enable');
        await call('Timeline.start', {maxCallStackDepth: 0});
        await call('Inspector.initialized');
        process.stdout.write('WEBKIT_GROUP_TRACE_READY\n');
      }
      const data = outer.method === 'Target.dispatchMessageFromTarget' ? JSON.parse(outer.params.message) : outer;
      const request = pending.get(data.id);
      if (request) {
        pending.delete(data.id); clearTimeout(request.timeout);
        if (data.error) request.reject(Error(JSON.stringify(data.error))); else request.resolve(data.result);
      }
      if (data.method === 'Timeline.eventRecorded') records.push(data.params.record);
    } catch (error) {fail(error);}
  };
  process.stdin.once('data', async () => {
    try {
      await call('Timeline.stop');
      await call('Page.disable');
      const result = summarizeGroupTimeline(records);
      stopping = true; clearTimeout(deadline); socket.close();
      process.stdout.write(JSON.stringify(result) + '\n');
      process.stdin.destroy();
    } catch (error) {fail(error);}
  });
}

// The isolated GTK build reports samples through the accessible document title.
// Controls and application results are never changed by this observer.
function installNativeTiming() {
  document.title = 'Fury group timing ready';
  window.addEventListener('fury-group-sample', event => {
    document.title = 'Fury group sample ' + JSON.stringify(event.detail);
  });
  for (const event of ['input', 'change', 'click']) document.addEventListener(event, e => {
    const el = e.target.closest('input,select,button');
    if (!el) return;
    let label, expected;
    if (event === 'input' && el.id === 'profile-search') {
      expected = {'': 10000, 'Scale 0': 10000, 'Scale 09': 1000}[el.value];
      if (expected === undefined) return;
      label = 'filter';
    } else if (event === 'click' && el.matches('tr[data-group] button[aria-expanded]')) {
      label = 'collapse'; expected = el.getAttribute('aria-expanded') === 'true' ? 9000 : 10000;
    } else if (event === 'change' && el.getAttribute('aria-label') === 'Environment order') {
      if (!['manual', 'name'].includes(el.value)) return;
      label = 'sort'; expected = el.value === 'manual' ? 'Scale 00999' : 'Scale 00000';
    } else if (event === 'change' && el.getAttribute('aria-label') === 'Move selected to group…' && el.value) {
      label = 'movePreview';
    } else if (event === 'click' && el.matches('.profileGroupMove button.primary')) {
      label = 'moveFeedback';
    } else return;
    startGroupSample(el, {label, event, expected});
  }, {capture: true});
}

if (typeof window !== 'undefined') installNativeTiming();
if (typeof process !== 'undefined' && process.argv[2] === '--trace-webkit') await traceWebKit(process.argv[3]);
if (typeof process !== 'undefined' && process.argv[2] === '--instrument-build') {
  const {readFileSync, writeFileSync, copyFileSync} = await import('node:fs');
  const {join} = await import('node:path');
  const root = process.argv[3], html = join(root, 'index.html');
  const assets = process.argv[4] === 'cookie-preview-timing.mjs'
    ? ['cookie-preview-timing.mjs']
    : ['group-interaction-timing.mjs', 'workspace-visual.mjs'];
  const source = readFileSync(html, 'utf8');
  if (assets.some(file => source.includes(`/assets/${file}`))) throw Error('Build already instrumented');
  if (!source.includes('</head>')) throw Error('Missing build document head');
  for (const file of assets) copyFileSync(new URL(file, import.meta.url), join(root, 'assets', file));
  const tags = assets.map(file => `<script type="module" src="/assets/${file}"></script>`).join('\n');
  writeFileSync(html, source.replace('</head>', `${tags}\n</head>`));
}
