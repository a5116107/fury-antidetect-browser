// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { Script } from 'node:vm';

const require = createRequire(new URL('../desktop/package.json', import.meta.url));
const ts = require('typescript');
const React = require('react');
const { renderToStaticMarkup } = require('react-dom/server');
function loadComponent(file, imports) {
  const source = readFileSync(new URL(`../desktop/src/components/${file}`, import.meta.url), 'utf8');
  const code = ts.transpileModule(source, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX,
  } }).outputText;
  const module = { exports: {} };
  new Script(`(function(require,module,exports){${code}\n})`, { filename: file })
    .runInThisContext()(imports, module, module.exports);
  return module.exports;
}
const clients = [
  ['claude_desktop', 'Claude Desktop', 'ai.clientClaudeDesktop'],
  ['cursor', 'Cursor', 'ai.clientCursor'],
  ['codex_cli', 'Codex CLI', 'ai.clientCodex'],
  ['claude_code', 'Claude Code', 'ai.clientClaudeCode'],
];

function render(connected, language = 'en') {
  let hook = 0;
  const calls = [];
  const state = { agent_problem: null, clients: clients.map(([id]) => ({
    id, installed: true, connected, stale: false, config: `fixture/${id}`,
  })) };
  const labels = {
    ...Object.fromEntries(clients.map(([, name, key]) => [key, name])),
    'ai.connectButton': language === 'zh' ? '连接' : 'Connect',
    'ai.disconnect': language === 'zh' ? '断开' : 'Disconnect',
  };
  const api = {
    assistantsConnect: async id => { calls.push(['connect', id]); return state; },
    assistantsDisconnect: async id => { calls.push(['disconnect', id]); return state; },
  };
  const imports = name => name === 'react' ? { ...React,
    useEffect: () => {}, useState: initial => [hook++ === 0 ? state : initial, () => {}],
  } : name === '../api' ? { api }
    : name === '../i18n' ? { useI18n: () => ({ t: key => labels[key] ?? key, say: String }) }
    : name === './AssistantsUploads' ? { AssistantsUploads: () => null } : require(name);
  const tree = loadComponent('AssistantsView.tsx', imports).AssistantsView();
  return { tree, html: renderToStaticMarkup(tree), calls };
}

function elements(tree, match) {
  if (Array.isArray(tree)) return tree.flatMap(child => elements(child, match));
  if (!React.isValidElement(tree)) return [];
  return [...(match(tree) ? [tree] : []), ...elements(tree.props.children, match)];
}

for (const language of ['en', 'zh']) {
  for (const connected of [false, true]) {
    const { tree, html, calls } = render(connected, language);
    const groups = elements(tree, element => element.props.role === 'group');
    assert.deepEqual(groups.map(group => group.props['aria-label']), clients.map(([, name]) => name),
      'Each client has its own named accessible group, not an anonymous row of identical actions');
    for (const [index, group] of groups.entries()) {
      const buttons = elements(group, element => element.type === 'button');
      assert.equal(buttons.length, 1, 'Only this client action is inside its group');
      assert.equal(buttons[0].props.disabled, false);
      await buttons[0].props.onClick();
      assert.deepEqual(calls.at(-1), [connected ? 'disconnect' : 'connect', clients[index][0]],
        'The named group action still targets exactly one matching client');
    }
    assert.equal((html.match(/role="group"/g) ?? []).length, 4);
  }
}
console.log('ASSISTANTS_CLIENT_ACCESSIBILITY: PASS four named groups; English/Chinese connect/disconnect target only their own client');

async function verifyCaptureContext() {
  let hook = 0, fieldsAvailable = false;
  let completeGrant;
  const values = [], calls = [];
  const tabs = { run_id: 'fixture-run', tabs: [{ id: 'fixture-tab', title: 'Fixture', url: 'http://fixture.invalid/' }] };
  const api = {
    assistantsUpload: async request => {
      calls.push(['upload', request]);
      if (request.action === 'tabs') return tabs;
      if (request.action === 'fields') {
        if (!fieldsAvailable) throw new Error('The selected tab changed');
        return { tab_id: 'fixture-tab', run_id: 'fixture-run', snapshot_id: 'fixture-snapshot', fields: [] };
      }
      return { grants: [] };
    },
    assistantsConsole: async request => { calls.push(['console', request]); return { grants: [] }; },
    assistantsHar: async request => {
      calls.push(['har', request]);
      return request.action === 'grant' ? new Promise(resolve => { completeGrant = resolve; }) : { grants: [] };
    },
  };
  const imports = name => name === 'react' ? { ...React,
    useEffect: () => {},
    useRef: initial => { const index = hook++; return values[index] ??= { current: initial }; },
    useState: initial => {
      const index = hook++;
      if (!(index in values)) values[index] = typeof initial === 'function' ? initial() : initial;
      return [values[index], value => { values[index] = typeof value === 'function' ? value(values[index]) : value; }];
    },
  } : name === '../api' ? { api }
    : name === '../i18n' ? { useI18n: () => ({ t: key => key, say: String }) } : require(name);
  const { AssistantsUploads } = loadComponent('AssistantsUploads.tsx', imports);
  const render = () => { hook = 0; return AssistantsUploads(); };
  const settle = () => new Promise(resolve => setImmediate(resolve));
  const section = (tree, label) => elements(tree, e => e.type === 'section' && e.props['aria-label'] === label)[0];
  const button = (tree, label) => elements(tree, e => e.type === 'button' && e.props.children === label)[0];
  const select = (tree, label) => elements(tree, e => e.type === 'select' && e.props['aria-label'] === label)[0];
  const checkboxes = tree => elements(tree, e => e.type === 'input' && e.props.type === 'checkbox');
  const assertContextDisabled = tree => {
    assert.equal(button(section(tree, 'ai.consoleTitle'), 'ai.uploadRefresh').props.disabled, true,
      'Console authorization refresh needs an actual run/tab context');
    assert.equal(button(section(tree, 'ai.harTitle'), 'ai.uploadRefresh').props.disabled, true,
      'HAR authorization refresh needs an actual run/tab context');
  };
  let tree = render();
  assertContextDisabled(tree);
  select(tree, 'ai.uploadProfile').props.onChange({ target: { value: 'fixture-profile' } });
  await settle(); tree = render();
  select(tree, 'ai.uploadTab').props.onChange({ target: { value: 'fixture-tab' } });
  await settle(); tree = render();
  assert.ok(elements(tree, e => e.props.role === 'alert').length, 'The failed tab scan is visible');
  assertContextDisabled(tree);
  let har = section(tree, 'ai.harTitle');
  checkboxes(har)[2].props.onChange({ target: { checked: true } });
  tree = render(); har = section(tree, 'ai.harTitle');
  checkboxes(har)[4].props.onChange({ target: { checked: true } });
  tree = render();
  assert.equal(button(section(tree, 'ai.harTitle'), 'ai.harGrant').props.disabled, true,
    'Selected fields and confirmation do not authorize a tab whose run context was never resolved');
  assert.equal(calls.filter(([kind, request]) => kind === 'har' && request.action === 'grant').length, 0);

  fieldsAvailable = true;
  select(tree, 'ai.uploadTab').props.onChange({ target: { value: 'fixture-tab' } });
  await settle(); tree = render();
  har = section(tree, 'ai.harTitle');
  assert.ok(checkboxes(har).every(box => !box.props.checked), 'Reselecting the target clears every field and confirmation');
  assert.equal(button(har, 'ai.uploadRefresh').props.disabled, false);
  checkboxes(har)[2].props.onChange({ target: { checked: true } });
  tree = render(); har = section(tree, 'ai.harTitle');
  assert.equal(button(har, 'ai.harGrant').props.disabled, true, 'A valid target and fields still require fresh confirmation');
  checkboxes(har)[4].props.onChange({ target: { checked: true } });
  tree = render(); har = section(tree, 'ai.harTitle');
  assert.equal(button(har, 'ai.harGrant').props.disabled, false);
  elements(har, e => e.type === 'select')[0].props.onChange({ target: { value: '1000' } });
  tree = render(); har = section(tree, 'ai.harTitle');
  assert.equal(checkboxes(har)[4].props.checked, false, 'Changing the capture duration clears prior consent');
  assert.equal(button(har, 'ai.harGrant').props.disabled, true);
  checkboxes(har)[4].props.onChange({ target: { checked: true } });
  tree = render(); har = section(tree, 'ai.harTitle');
  button(har, 'ai.harGrant').props.onClick();
  tree = render(); har = section(tree, 'ai.harTitle');
  assert.ok(checkboxes(har).every(box => box.props.disabled), 'Pending authorization locks fields and consent');
  assert.equal(button(har, 'ai.harWorking').props.disabled, true);
  assert.equal(button(har, 'ai.uploadRefresh').props.disabled, true, 'Pending authorization has no competing refresh');
  completeGrant({});
  await settle(); tree = render(); har = section(tree, 'ai.harTitle');
  assert.deepEqual(calls.find(([kind, request]) => kind === 'har' && request.action === 'grant')[1], {
    action: 'grant', id: 'fixture-profile', tab_id: 'fixture-tab', expected_run_id: 'fixture-run',
    fields: { request_headers: false, response_headers: false, request_body: true, response_body: false },
    sample_ms: 1000, confirmed: true,
  });
  assert.ok(checkboxes(har).every(box => !box.props.checked), 'A completed grant resets every field and confirmation');
  assert.equal(button(har, 'ai.harGrant').props.disabled, true, 'A second grant requires a new explicit selection');
}
await verifyCaptureContext();
console.log('ASSISTANTS_CAPTURE_CONTEXT: PASS initial/stale targets disabled; valid target and fresh per-capture consent required; exact run/tab/fields submitted');
