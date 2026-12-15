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
      const finish = elapsed => {
        const sample = {label, elapsed, seq: (window.__furyGroupLast?.seq ?? 0) + 1};
        window.__furyGroupLast = sample;
        window.dispatchEvent(new CustomEvent('fury-group-sample', {detail: sample}));
        resolve(elapsed);
      };
      const frame = () => {
        if (ready()) requestAnimationFrame(() => finish(performance.now() - begin));
        else if (performance.now() - begin > 5000) finish(null);
        else requestAnimationFrame(frame);
      };
      requestAnimationFrame(frame);
    });
  }, {capture: true, once: true});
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
if (typeof process !== 'undefined' && process.argv[2] === '--instrument-build') {
  const {readFileSync, writeFileSync, copyFileSync} = await import('node:fs');
  const {join} = await import('node:path');
  const root = process.argv[3], html = join(root, 'index.html');
  const tag = '<script type="module" src="/assets/group-interaction-timing.mjs"></script>';
  const source = readFileSync(html, 'utf8');
  if (source.includes(tag)) throw Error('Build already instrumented');
  if (!source.includes('</head>')) throw Error('Missing build document head');
  copyFileSync(new URL(import.meta.url), join(root, 'assets/group-interaction-timing.mjs'));
  writeFileSync(html, source.replace('</head>', `${tag}\n</head>`));
}
