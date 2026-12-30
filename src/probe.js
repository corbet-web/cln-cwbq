// What is measured inside the finished page. It runs through the DevTools protocol, which the
// page's content policy does not bind, so even default-src 'none' stays in force while we look.
// It only measures; what counts as a fault or as kept is decided outside, in Rust.
async (opt) => {
  const root = document.documentElement;
  const body = document.body || root;
  const vw = root.clientWidth;
  const out = { vw, scrollWidth: root.scrollWidth };
  const style = (el) => getComputedStyle(el);
  const box = (el) => el.getBoundingClientRect();
  const shown = (el) => el.checkVisibility({ visibilityProperty: true, opacityProperty: true });
  const name = (el) => {
    let s = el.tagName.toLowerCase();
    if (el.id) s += '#' + el.id;
    else if (typeof el.className === 'string' && el.className.trim()) s += '.' + el.className.trim().split(/\s+/).slice(0, 3).join('.');
    return s;
  };
  const all = [...body.querySelectorAll('*')];
  const SILENT = ['SCRIPT', 'STYLE', 'TEMPLATE', 'LINK', 'META', 'NOSCRIPT'];

  // Elements outside the window, unless a scrolling or clipping ancestor holds them.
  const clipped = (el) => {
    for (let p = el.parentElement; p && p !== body && p !== root; p = p.parentElement) {
      if (style(p).overflowX !== 'visible') return true;
    }
    return false;
  };
  out.offscreen = [];
  for (const el of all) {
    const cs = style(el);
    if (cs.display === 'none' || cs.visibility === 'hidden' || SILENT.includes(el.tagName)) continue;
    const r = box(el);
    if (r.width === 0 || r.height === 0) continue;
    const parkedLeft = r.right <= 0; // out of sight on purpose, a skip link
    if ((r.right > vw + 1 || (r.left < -1 && !parkedLeft)) && !clipped(el)) out.offscreen.push(`${name(el)} spans ${Math.round(r.left)}..${Math.round(r.right)}px`);
  }

  // Empty sections: a <section> always, another top block only if it takes up room.
  const MEDIA = 'img, svg, canvas, video, picture, iframe, object, embed, input, select, textarea, button';
  out.empty = [];
  for (const el of new Set([...body.children, ...document.querySelectorAll('section, main > *')])) {
    if (SILENT.includes(el.tagName) || ['BR', 'HR', 'DIALOG'].includes(el.tagName) || el.shadowRoot) continue;
    if (!el.checkVisibility() || el.getAttribute('aria-hidden') === 'true') continue;
    if (el.matches(MEDIA) || el.querySelector(MEDIA) || style(el).backgroundImage !== 'none') continue;
    if ((el.innerText || '').trim()) continue;
    const r = box(el);
    if (el.tagName === 'SECTION' || (r.width > 1 && r.height > 1)) out.empty.push(name(el));
  }

  // Placeholders in the text on the screen, also text a script put there.
  const found = new Set();
  const walker = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const p = n.parentElement;
    if (!p || SILENT.includes(p.tagName) || !p.checkVisibility()) continue;
    for (const m of n.data.match(/\{\{|\}\}|\{%|\bTODO\b|\bundefined\b|\bNaN\b|\b[Ll][Oo][Rr][Ee][Mm]\b/g) || []) {
      // Template braces are ordinary content of a code sample.
      if (/^[{}%]+$/.test(m) && p.closest('pre, code, kbd, samp')) continue;
      found.add(m);
    }
  }
  out.placeholders = [...found];

  // Pictures that do not load.
  out.brokenImages = [];
  for (const img of document.images) {
    if (img.loading === 'lazy' && !img.checkVisibility()) continue; // never asked for
    const good = await Promise.race([img.decode().then(() => true, () => false), new Promise((ok) => setTimeout(() => ok(img.complete && img.naturalWidth > 0), 3000))]);
    if (!good) out.brokenImages.push(img.getAttribute('src') || img.getAttribute('srcset') || 'an <img> without src');
  }
  out.blankAlt = [...document.querySelectorAll('img[alt]')].filter((i) => i.alt !== '' && !i.alt.trim()).map(name);
  out.images = document.images.length + document.querySelectorAll('input[type="image"]').length;
  out.failedSheets = [...document.querySelectorAll('link[rel~="stylesheet"]')].filter((l) => !l.disabled && !l.sheet).map((l) => l.getAttribute('href') || '');

  // Sections that lie on each other or lose content.
  const flow = (el) => !SILENT.includes(el.tagName) && el.checkVisibility() && ['static', 'relative'].includes(style(el).position) && box(el).width > 1 && box(el).height > 1;
  const main = document.querySelector('main');
  out.overlaps = [];
  for (const parent of new Set([body, main, ...document.querySelectorAll('main section')])) {
    if (!parent) continue;
    const kids = [...parent.children].filter((c) => flow(c) && !['inline', 'contents'].includes(style(c).display));
    for (let i = 1; i < kids.length; i++) {
      const a = box(kids[i - 1]);
      const b = box(kids[i]);
      const w = Math.min(a.right, b.right) - Math.max(a.left, b.left);
      const h = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
      if (w > 2 && h > 2 && style(kids[i]).float === 'none' && style(kids[i - 1]).float === 'none') out.overlaps.push(`${name(kids[i - 1])} and ${name(kids[i])} overlap by ${Math.round(h)}px`);
    }
  }
  out.clipped = [];
  for (const el of document.querySelectorAll('section, main > *, body > *')) {
    if (!flow(el) || el.getAttribute('aria-hidden') === 'true') continue;
    const cs = style(el);
    const cut = (o) => o === 'hidden' || o === 'clip';
    if (cut(cs.overflowY) && el.scrollHeight > el.clientHeight + 2 && el.clientHeight > 0) out.clipped.push(`${name(el)} hides ${el.scrollHeight - el.clientHeight}px of its height`);
  }

  // Accessibility. No preload: it would fetch files and count as the page's requests.
  out.axe = null;
  if (window.axe) {
    try {
      const res = await window.axe.run(document, { preload: false, resultTypes: ['violations'], runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'] } });
      out.axe = res.violations.map((v) => {
        const n = v.nodes[0];
        const why = ((n.any || [])[0] || (n.all || [])[0] || (n.none || [])[0] || {}).message || '';
        return { id: v.id, impact: v.impact || '', help: v.help, count: v.nodes.length, first: n.target.join(' '), why };
      });
    } catch (e) {
      out.axeError = String((e && e.message) || e);
    }
  }

  // The width of the main container: the first box from the body inwards that does not fill the
  // window; inside a full-width main, the widest box that does not.
  const full = vw - 100;
  const chain = [];
  for (let e = main; e && e !== root; e = e.parentElement) chain.unshift(e);
  if (!main) chain.push(body);
  let container = chain.map((e) => box(e).width).find((w) => w < full);
  if (container === undefined) {
    let widest = 0;
    const walk = (el) => {
      for (const c of el.children) {
        const cs = style(c);
        if (SILENT.includes(c.tagName) || cs.display === 'none' || cs.visibility === 'hidden' || cs.position === 'absolute' || cs.position === 'fixed') continue;
        if (cs.display === 'inline' || cs.display === 'contents') { walk(c); continue; }
        const r = box(c);
        if (r.width === 0 || r.height === 0) continue;
        if (r.width < full) widest = Math.max(widest, r.width);
        else walk(c);
      }
    };
    walk(main || body);
    container = widest || box(main || body).width;
  }
  out.container = container;

  // Body sections: <section> elements of main without the opening hero, or h2 in flowing prose.
  out.sections = null;
  if (main) {
    if (opt.flow === 'continuous-prose') out.sections = [...main.querySelectorAll('h2')].filter(shown).length;
    else {
      const top = [...main.querySelectorAll('section')].filter((s) => {
        const up = s.parentElement.closest('section');
        return (!up || !main.contains(up)) && s.checkVisibility();
      });
      if (top.length) out.sections = top.length - (top[0].querySelector('h1') ? 1 : 0);
      else out.sections = [...main.children].filter((c) => /^(DIV|ARTICLE)$/.test(c.tagName) && c.querySelector('h2, h3') && c.checkVisibility()).length || null;
    }
  }
  out.hasMain = !!main;

  // Characters per wrapped line of running prose, without last and single lines.
  const lines = [];
  // The longest paragraph that stands on one line: it has no full line, but it can be too long.
  let longest = 0;
  let budget = 30000;
  for (const p of (main || body).querySelectorAll('p')) {
    if (budget <= 0 || !shown(p) || p.closest('figcaption, figure, caption, table, nav, header, footer, aside, [role="note"]')) continue;
    const counts = [];
    let bottom = -Infinity;
    const range = document.createRange();
    const texts = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
    for (let n = texts.nextNode(); n && budget > 0; n = texts.nextNode()) {
      for (let i = 0; i < n.data.length && budget > 0; i++, budget--) {
        range.setStart(n, i);
        range.setEnd(n, i + 1);
        const r = range.getClientRects()[0];
        if (!r || r.width === 0) continue; // white space the layout removed
        if (r.top >= bottom - r.height / 2) {
          counts.push(0);
          bottom = r.bottom;
        }
        counts[counts.length - 1]++;
      }
    }
    if (counts.length > 1) lines.push(...counts.slice(0, -1));
    else longest = Math.max(longest, counts[0] || 0);
  }
  out.longestLine = longest;
  lines.sort((a, b) => a - b);
  out.lines = lines.length ? { median: (lines[Math.floor((lines.length - 1) / 2)] + lines[Math.floor(lines.length / 2)]) / 2, n: lines.length } : null;

  // Pointer targets. A link inside a sentence is excepted, as in WCAG 2.5.8.
  const targets = [];
  let targetCount = 0;
  for (const el of document.querySelectorAll('a[href], button, input:not([type="hidden"]), select, textarea, summary, [role="button"], [role="link"], [tabindex]:not([tabindex="-1"])')) {
    if (!shown(el) || el.disabled) continue;
    let r = box(el);
    if (r.width === 0 || r.height === 0 || r.right <= 0 || r.bottom + scrollY <= 0) continue;
    if (el.matches('input[type="checkbox"], input[type="radio"]')) {
      for (const l of el.labels || []) if (box(l).width * box(l).height > r.width * r.height) r = box(l);
    }
    if (style(el).display === 'inline') {
      const block = el.parentElement.closest('p, li, td, dd, dt, blockquote, figcaption');
      if (block && block.textContent.trim().length > el.textContent.trim().length) continue;
    }
    targetCount++;
    targets.push({ el: name(el) + (el.textContent.trim() ? ` "${el.textContent.trim().slice(0, 30)}"` : ''), w: r.width, h: r.height });
  }
  targets.sort((a, b) => Math.min(a.w, a.h) - Math.min(b.w, b.h));
  out.targets = targets.slice(0, 20);
  out.targetCount = targetCount;

  // Colours, as the screen gets them: any CSS colour syntax is painted on one pixel and read back.
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 1;
  const pen = canvas.getContext('2d', { willReadFrequently: true });
  const rgba = (css) => {
    pen.fillStyle = '#010203';
    pen.fillStyle = css;
    const first = pen.fillStyle;
    pen.fillStyle = '#040506';
    pen.fillStyle = css;
    if (first !== pen.fillStyle) return null; // not a colour
    pen.clearRect(0, 0, 1, 1);
    pen.fillRect(0, 0, 1, 1);
    const d = pen.getImageData(0, 0, 1, 1).data;
    return [d[0], d[1], d[2], d[3] / 255];
  };
  const over = (top, under) => [0, 1, 2].map((i) => Math.round(top[i] * top[3] + under[i] * (1 - top[3]))).concat(1);
  const hex = (c) => '#' + c.slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join('');
  // The browser's own canvas, where the page paints nothing. Asked rather than assumed: it turns
  // dark with the page's colour scheme, which a <meta> can set without any style sheet.
  const sample = document.createElement('cwbq-canvas');
  sample.style.setProperty('background-color', 'Canvas', 'important');
  body.appendChild(sample);
  let ground = rgba(style(sample).backgroundColor) || [255, 255, 255, 1];
  sample.remove();
  const own = [root, body].map((e) => rgba(style(e).backgroundColor)).find((c) => c && c[3] > 0);
  if (own) ground = over(own, ground);
  out.ground = hex(ground);

  // The colour behind an element, or null when a picture or gradient lies there; `washed` when a
  // half-transparent fill is part of it.
  const behind = (el) => {
    const layers = [];
    for (let e = el; e && e !== root; e = e.parentElement) {
      const cs = style(e);
      if (cs.backgroundImage !== 'none') return null;
      const c = rgba(cs.backgroundColor);
      if (c && c[3] > 0) layers.push(c);
      if (c && c[3] >= 0.999) break;
    }
    const washed = layers.some((c) => c[3] < 0.999);
    return { colour: layers.reverse().reduce((under, c) => over(c, under), ground), washed };
  };
  const faded = (el) => {
    let o = 1;
    for (let e = el; e; e = e.parentElement) o *= Number(style(e).opacity);
    return o;
  };
  const inks = new Map();
  const otherInks = new Map();
  const colours = new Set();
  const faces = { display: {}, body: {}, mono: {} };
  const pairs = new Map();
  const sizes = new Map();
  const dimmed = new Set();
  let skipped = 0;
  // All text there is, running text, and the longest piece of running text no paragraph holds.
  let allChars = 0;
  let proseChars = 0;
  let loose = 0;
  for (const el of document.querySelectorAll(':disabled, [aria-disabled="true"]')) {
    if (shown(el) && faded(el) < 1) dimmed.add(name(el));
  }
  for (const el of [body, ...all]) {
    if (SILENT.includes(el.tagName) || !shown(el)) continue;
    const r = box(el);
    if (r.width <= 1 || r.height <= 1 || r.right <= 0 || r.bottom + scrollY <= 0) continue;
    const cs = style(el);
    const paint = (css) => {
      const c = css && rgba(css);
      if (c && c[3] > 0.5) colours.add(hex(c));
    };
    paint(cs.backgroundColor);
    if (parseFloat(cs.borderTopWidth) > 0) paint(cs.borderTopColor);
    if (parseFloat(cs.borderLeftWidth) > 0) paint(cs.borderLeftColor);
    if (parseFloat(cs.borderBottomWidth) > 0) paint(cs.borderBottomColor);
    if (el instanceof SVGElement) {
      if (cs.fill !== 'none') paint(cs.fill);
      if (cs.stroke !== 'none') paint(cs.stroke);
    }
    if (el.matches('input[type="checkbox"], input[type="radio"], input[type="range"], progress') && cs.accentColor !== 'auto') paint(cs.accentColor);
    const chars = [...el.childNodes].filter((n) => n.nodeType === 3).reduce((n, t) => n + t.data.trim().length, 0);
    if (!chars) continue;
    paint(cs.color);
    if (cs.textDecorationLine !== 'none') paint(cs.textDecorationColor);
    const first = cs.fontFamily.split(',')[0].trim().replace(/^["']|["']$/g, '');
    const slot = el.closest('pre, code, kbd, samp') ? 'mono' : el.closest('h1, h2, h3, h4, h5, h6') ? 'display' : el.closest('p, li, td, dd, blockquote') ? 'body' : null;
    if (slot) faces[slot][first] = faces[slot][first] || name(el);
    // The running text of <main>: the ink and the body size are read from it.
    const prose = (el.closest('main') || !main) && !el.closest('a, button, h1, h2, h3, h4, h5, h6, pre, code, nav, header, footer');
    allChars += chars;
    if (prose) {
      proseChars += chars;
      sizes.set(parseFloat(cs.fontSize), (sizes.get(parseFloat(cs.fontSize)) || 0) + chars);
      if (!el.closest('p')) loose = Math.max(loose, chars);
    }
    const opacity = faded(el);
    if (opacity < 1 && !el.closest('[aria-hidden="true"]')) dimmed.add(name(el));
    const bg = behind(el);
    const fg = rgba(cs.color);
    if (!bg || !fg) { skipped++; continue; }
    fg[3] *= opacity;
    const seen = over(fg, bg.colour);
    // A page with headings only has its ink there.
    const tally = prose ? inks : el.closest('a, button') ? null : otherInks;
    if (tally) tally.set(hex(seen), (tally.get(hex(seen)) || 0) + chars);
    const key = `${hex(seen)} ${hex(bg.colour)} ${bg.washed}`;
    if (!pairs.has(key)) pairs.set(key, { fg: hex(seen), bg: hex(bg.colour), washed: bg.washed, el: name(el) });
  }
  out.ink = [...(inks.size ? inks : otherInks)].sort((a, b) => b[1] - a[1]).map((x) => x[0])[0] || null;
  out.chars = allChars;
  out.proseChars = proseChars;
  out.looseProse = loose;
  out.textSize = [...sizes].sort((a, b) => b[1] - a[1]).map((x) => x[0])[0] || parseFloat(style(body).fontSize);
  out.dimmed = [...dimmed].slice(0, 50);
  out.colours = [...colours].slice(0, 300);
  out.pairs = [...pairs.values()].slice(0, 300);
  out.skippedPairs = skipped;
  out.faces = faces;
  out.wanted = {};
  for (const [k, v] of Object.entries(opt.colours || {})) {
    const c = rgba(v);
    out.wanted[k] = c ? hex(c) : null;
  }

  out.fontFaces = document.fonts.size;
  out.fontsLoaded = [...document.fonts].filter((f) => f.status === 'loaded').length;
  return out;
}
