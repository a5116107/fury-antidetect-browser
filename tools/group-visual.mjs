// SPDX-License-Identifier: AGPL-3.0-or-later
// One in-page check shared by the Windows driver and the isolated GTK build.
export async function inspectGroupControl(el) {
  await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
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

  // Composite the actual CSS colours, including transparent controls and the
  // active link's color-mix(). Fail closed for unmeasured surfaces.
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
  const controls = {
    title:document.querySelector('.profileGroupNavTitle > span'), activeCount:document.querySelector('.profileGroupLink.active .count'),
    name:leaf.querySelector('.ellipsis'), count:leaf.querySelector('.count'), actions:leaf.nextElementSibling,
    project:document.querySelector('.profileGroupToolbar > span'), refresh:el, total:document.querySelector('.profileListCount'),
  };
  let minimum = Infinity;
  for (const [label, node] of Object.entries(controls)) {
    if (!node?.textContent.trim() || !node.offsetWidth || !node.offsetHeight) throw Error('Missing text ' + label);
    const layers = [];
    for (let n = node; n; n = n.parentElement) {
      const style = getComputedStyle(n);
      if (style.backgroundImage !== 'none' || style.opacity !== '1') throw Error('Unsupported surface ' + label);
      layers.push(style.backgroundColor);
    }
    ctx.clearRect(0,0,1,1);
    layers.reverse().forEach(paint);
    const bg = luminance();
    paint(getComputedStyle(node).color);
    const fg = luminance();
    const ratio = (Math.max(bg,fg) + .05) / (Math.min(bg,fg) + .05);
    if (!(ratio >= 4.5)) throw Error(`${label} contrast ${ratio} below 4.5`);
    minimum = Math.min(minimum, ratio);
  }
  return {zoom, target:'refresh', minimum};
}

// The test-only WebKit document exposes results via its AT-SPI title. F8
// cycles page zoom. F9 observes the currently focused control without moving it.
if (typeof window !== 'undefined') {
  let seq = 0;
  window.addEventListener('keydown', async event => {
    if (!['F8','F9'].includes(event.key) || event.repeat) return;
    event.preventDefault();
    const result = {seq:++seq};
    try {
      if (event.key === 'F8') {
        const root = document.documentElement;
        root.style.zoom = ({'':'1.5', '1.5':'2', '2':''})[root.style.zoom];
        result.zoom = Number(getComputedStyle(root).zoom);
      } else Object.assign(result, await inspectGroupControl(document.activeElement));
    } catch (error) { result.error = error.message; }
    document.title = 'Fury visual ' + JSON.stringify(result);
  });
}
