// SPDX-License-Identifier: AGPL-3.0-or-later
// Inspect without scrolling. Overscan and sticky headers can leave a row in
// the accessibility tree while hiding its text from the user.
export async function inspectMovePreview(rows) {
  const zoom = Number(getComputedStyle(document.documentElement).zoom);
  const dialog = rows.closest('.profileGroupMove');
  const bounds = node => {
    const {left, top, right, bottom} = node.getBoundingClientRect();
    return [left, top, right, bottom].map(Math.round);
  };
  const index = node => Number(node?.getAttribute('aria-rowindex'));
  const until = performance.now() + 2500;
  let state, previous;
  do {
    await new Promise(resolve => requestAnimationFrame(resolve));
    const rendered = rows.querySelectorAll('tr[data-move-row]');
    const first = rendered[0], last = rendered[rendered.length - 1];
    const start = rows.scrollTop <= 1;
    // Compare the rendered edges in one coordinate system. scrollHeight and
    // clientHeight are rounded independently at fractional device scales.
    const end = last && last.getBoundingClientRect().bottom <= rows.getBoundingClientRect().bottom + 1;
    const name = (start ? first : last)?.querySelector('strong');
    const rect = name?.getBoundingClientRect();
    const hit = rect && [.1, .5, .9].every(y =>
      name.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height * y)));
    const [left, top, right, bottom] = bounds(dialog);
    if (document.activeElement === rows && rendered.length < 100 && hit && left >= 0 && top >= 0 &&
        right <= innerWidth + 1 && bottom <= innerHeight + 1 && (start && index(first) === 2 || end && index(last) === 1001)) {
      const target = start ? 'first' : 'last';
      if (previous === target) return {zoom, target};
      previous = target;
    } else previous = undefined;
    state = {zoom, focus:document.activeElement.className, dialog:bounds(dialog), body:bounds(rows.parentElement),
      rows:bounds(rows), scroll:[rows.scrollTop, rows.clientHeight, rows.scrollHeight],
      range:[index(first), index(last)], last:last && bounds(last), name:name && bounds(name), hit};
  } while (performance.now() < until);
  throw Error('Move preview ' + JSON.stringify(state));
}

// One in-page check shared by the Windows driver and the isolated GTK build.
export async function inspectWorkspaceControl(el, mode = 'group') {
  await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  // Composite foregrounds with real theme surfaces, including transparency.
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 1;
  const ctx = canvas.getContext('2d', {willReadFrequently:true});
  function paint(color) {
    if (!CSS.supports('color', color)) throw Error('Unsupported colour ' + color);
    ctx.fillStyle = color;
    ctx.fillRect(0, 0, 1, 1);
  }
  function luminance() {
    const [r,g,b,a] = ctx.getImageData(0,0,1,1).data;
    if (a !== 255) throw Error('Incomplete background');
    const linear = v => v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4;
    return .2126 * linear(r/255) + .7152 * linear(g/255) + .0722 * linear(b/255);
  }
  function contrast(surface, color) {
    const layers = [];
    for (let node = surface; node; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (style.backgroundImage !== 'none' || style.opacity !== '1') {
        throw Error('Unsupported surface ' + JSON.stringify([node.tagName,node.className,style.backgroundImage,style.opacity]));
      }
      layers.push(style.backgroundColor);
    }
    ctx.clearRect(0,0,1,1);
    layers.reverse().forEach(paint);
    const bg = luminance();
    paint(color);
    const fg = luminance();
    return (Math.max(bg,fg) + .05) / (Math.min(bg,fg) + .05);
  }

  if (mode === 'activity') {
    const dialog = document.querySelector('.cookieWorkspace');
    const panel = dialog?.querySelector('.siteActivity');
    const table = panel?.querySelector('.siteActivityTableWrap');
    const viewport = [innerWidth, innerHeight];
    const box = node => {
      const {left, top, right, bottom} = node.getBoundingClientRect();
      return [left, top, right, bottom].map(Math.round);
    };
    const r = el.getBoundingClientRect();
    const target = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    const addresses = table?.querySelectorAll('tbody code') || [];
    const state = {
      zoom: Number(getComputedStyle(document.documentElement).zoom), viewport,
      theme: document.documentElement.dataset.theme,
      label: el.getAttribute('aria-label') || el.labels?.[0]?.firstChild?.textContent.trim() ||
        (el.matches('button') ? el.textContent.trim() : ''),
      rows: addresses.length, revealed: [...addresses].filter(n => n.textContent.endsWith('?q=PRIVATE#SECRET')).length,
      tableFocused: el === table, visibleFocus: el.matches(':focus-visible'),
      rect: box(el), dialog: dialog && box(dialog),
      tableScroll: table && [table.scrollTop, table.clientHeight, table.scrollHeight],
      overflow: [scrollX, scrollY, panel ? panel.scrollWidth - panel.clientWidth : 0],
      hit: el.contains(target), focused: el === document.activeElement,
    };
    const fits = ([l,t,r,b]) => l >= 0 && t >= 0 && r > l && b > t && r <= viewport[0]+1 && b <= viewport[1]+1;
    if (!state.dialog || !dialog.contains(el) || !fits(state.dialog) || !fits(state.rect) || !state.hit ||
        !state.focused || state.overflow.some(n => Math.abs(n) > 1)) {
      throw Error('Website activity focus or reflow ' + JSON.stringify(state));
    }
    const style = getComputedStyle(el);
    const textNodes = [el.labels?.[0] || el, panel?.querySelector('.siteActivityViews [aria-pressed="true"]'),
      panel?.querySelector('.siteActivitySummary .hint'), panel?.querySelector('.siteActivityPrivacy .hint'),
      table?.querySelector('code')].filter(Boolean);
    state.textContrast = Math.min(...textNodes.map(node => contrast(node, getComputedStyle(node).color)));
    state.boundaryContrast = contrast(el.parentElement, style.borderTopColor);
    state.focusContrast = contrast(el.parentElement, style.outlineColor);
    state.outline = [style.outlineStyle, style.outlineWidth];
    // Renderers quantize CSS border/outline lengths after page zoom.
    if (!state.visibleFocus || style.outlineStyle === 'none' || parseFloat(style.outlineWidth) * state.zoom < 1.5 ||
        state.textContrast < 4.5 || state.boundaryContrast < 3 || state.focusContrast < 3) {
      throw Error('Website activity focus visibility or contrast ' + JSON.stringify(state));
    }
    return state;
  }

  const root = document.documentElement;
  const zoom = Number(getComputedStyle(root).zoom);
  const r = el.getBoundingClientRect();
  const hit = (x, y) => el.contains(document.elementFromPoint(r.x + r.width * x, r.y + r.height * y));
  if (el !== document.activeElement || r.width <= 0 || r.height <= 0 || r.left < 0 || r.right > innerWidth + 1 ||
      r.top < 0 || r.bottom > innerHeight + 1 || !hit(.5,.5) || !hit(.5,.05) || !hit(.5,.95) || !hit(.05,.5) || !hit(.95,.5)) {
    const clips = [];
    for (let parent = el.parentElement; parent; parent = parent.parentElement) {
      if (getComputedStyle(parent).overflow === 'visible') continue;
      const rect = parent.getBoundingClientRect();
      clips.push([parent.className || parent.tagName, rect.top, rect.bottom, parent.clientHeight, parent.scrollHeight, parent.scrollTop]);
    }
    const stack = document.elementsFromPoint(r.x + r.width / 2, r.y + r.height / 2)
      .map(node => `${node.tagName}.${node.className}`);
    throw Error('Focus clipped ' + JSON.stringify({focused:el === document.activeElement, rect:r, center:hit(.5,.5), stack, clips}));
  }
  const top = document.querySelector('.main').getBoundingClientRect().top;
  const bottom = document.querySelector('.sidebar').getBoundingClientRect().bottom;
  if (scrollY || scrollX || top || Math.abs(bottom - innerHeight) > 1 || root.scrollWidth > innerWidth + 1 || root.scrollHeight > innerHeight + 1)
    throw Error('Workspace overflow ' + JSON.stringify({zoom, scrollY, scrollX, top, bottom, height:innerHeight, width:innerWidth}));
  const leaf = document.querySelector('.profileGroupTree '.repeat(5) + '.profileGroupLink');
  if (el === leaf) return {zoom, target:'leaf'};
  if (el === leaf.nextElementSibling) return {zoom, target:'actions'};
  if (!el.matches('.profileGroupToolbar > button')) throw Error('Unexpected group control');

  const controls = {
    title:document.querySelector('.profileGroupNavTitle > span'), activeCount:document.querySelector('.profileGroupLink.active .count'),
    name:leaf.querySelector('.ellipsis'), count:leaf.querySelector('.count'), actions:leaf.nextElementSibling,
    project:document.querySelector('.profileGroupToolbar > span'), refresh:el, total:document.querySelector('.profileListCount'),
  };
  let minimum = Infinity;
  for (const [label, node] of Object.entries(controls)) {
    if (!node?.textContent.trim() || !node.offsetWidth || !node.offsetHeight) throw Error('Missing text ' + label);
    const ratio = contrast(node, getComputedStyle(node).color);
    if (!(ratio >= 4.5)) throw Error(`${label} contrast ${ratio} below 4.5`);
    minimum = Math.min(minimum, ratio);
  }
  return {zoom, target:'refresh', minimum};
}

// The test-only WebKit document exposes results via its AT-SPI title. F8
// cycles page zoom. F9 observes the currently focused control without moving it.
if (typeof window !== 'undefined') {
  let seq = 0, lastKey;
  window.addEventListener('keydown', async event => {
    if (!['F8','F9'].includes(event.key)) {lastKey = event; return;}
    if (event.repeat) return;
    event.preventDefault();
    const result = {seq:++seq};
    try {
      if (event.key === 'F8') {
        const root = document.documentElement;
        root.style.zoom = ({'':'1.5', '1.5':'2', '2':''})[root.style.zoom];
        result.zoom = Number(getComputedStyle(root).zoom);
        result.entry = document.querySelector('script[type=module][src]')?.getAttribute('src');
      } else {
        const active = document.activeElement;
        const rows = document.querySelector('.profileGroupMoveRows');
        const activity = document.querySelector('.cookieWorkspace .siteActivity') || active.closest('.cookieWorkspace');
        Object.assign(result, activity ? await inspectWorkspaceControl(active, 'activity') :
          rows ? await inspectMovePreview(rows) : await inspectWorkspaceControl(active));
      }
    } catch (error) {
      result.error = error.message;
      if (lastKey) result.key = {
        key: lastKey.key, code: lastKey.code, shift: lastKey.shiftKey, prevented: lastKey.defaultPrevented,
        dialog: !!lastKey.target?.closest?.('.cookieWorkspace'),
      };
    }
    document.title = 'Fury visual ' + JSON.stringify(result);
  }, {capture: true});
}
