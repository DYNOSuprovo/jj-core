'use strict';
// The setup page. Talks only to the program that serves it (src/setup.rs). All text from outside goes in as text, never as HTML.
const $ = (id) => document.getElementById(id);
const sections = ['s0', 's1', 's2', 's3'];
let token = sessionStorage.getItem('jj-setup') || '', step = 0, busy = false, ready = false, rulesFile = '', networks = [];

// Texts come by key from texts.json ([English, Turkish]); an element keeps its key and values, so that a change of language redraws everything.
let texts = {}, lang = (() => {
  let l = null;
  try { l = localStorage.getItem('jj-dil'); } catch (e) { /* not allowed: ask the browser's language */ }
  return l === 'tr' || l === 'en' ? l : (navigator.language || '').toLowerCase().startsWith('tr') ? 'tr' : 'en';
})();
const put = new WeakMap();
const t = (key, values = []) => values.reduce((s, v, i) => s.split('{' + i + '}').join(v), (texts[key] || [key, key])[lang === 'tr' ? 1 : 0]);
function say(el, key, ...values) {
  if (!key) { delete el.dataset.t; el.textContent = ''; return; }
  el.dataset.t = key; put.set(el, values); el.textContent = t(key, values);
}
function speak() {
  document.documentElement.lang = lang;
  for (const e of document.querySelectorAll('[data-t]')) e.textContent = t(e.dataset.t, put.get(e));
  for (const e of document.querySelectorAll('[data-p]')) e.placeholder = t(e.dataset.p);
  for (const e of document.querySelectorAll('[data-a]')) e.setAttribute('aria-label', t(e.dataset.a));
  $('lang').textContent = lang === 'en' ? 'TR' : 'EN'; $('lang').setAttribute('aria-label', t('language')); $('lang').lang = lang === 'en' ? 'tr' : 'en';
}
async function call(path, body) {
  const r = await fetch('/api/' + path, { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-JJ-Token': token }, body: JSON.stringify(body || {}) });
  const v = await r.json();
  if (!r.ok) throw Object.assign(new Error('refused'), { why: v.refused });
  return v;
}
function open(id) {
  for (const s of document.querySelectorAll('.step')) s.classList.toggle('open', s.id === id);
  window.scrollTo(0, 0);
  const h = $(id).querySelector('h1');
  if (h) h.focus({ preventScroll: true });
}
function stop(key) {
  say($('stop-title'), key); say($('stop-text'), key + '_text');
  document.querySelector('nav').hidden = true; say($('live'));
  open('s-stop');
}
function show(n) {
  step = n;
  document.body.dataset.step = n;
  [...$('steps').children].forEach((li, i) => { li.classList.toggle('done', i < n); if (i === n) li.setAttribute('aria-current', 'step'); else li.removeAttribute('aria-current'); });
  $('back').hidden = n === 0 || n === 3; $('next').hidden = n === 3;
  say($('next'), n === 2 ? 'start' : 'next');
  $('next').disabled = n === 2 && !ready;
  open(sections[n]);
}
function clearErrors() {
  for (const e of document.querySelectorAll('.error')) say(e);
  for (const e of document.querySelectorAll('[aria-invalid]')) { e.removeAttribute('aria-invalid'); e.removeAttribute('aria-describedby'); }
}
const inputOf = { network: 'newName', dir: 'dir', peers: 'peers', rulesHash: 'rulesHash', rulesFile: 'rulesFile', blockTime: 'blockTime' };
function fail(p) {
  const c = choice();
  if (p.field === 'fromGenesis') { show(2); verdict(false, [], 'q_no_checkpoint', 'no_checkpoint_text'); $('trust').hidden = false; say($('e-fromGenesis'), p.key, ...p.values); return; }
  if ((c.kind === 'catalogue' && p.field !== 'dir') || !$('e-' + p.field)) { show(2); verdict(false, [], 'q_not_started', 'not_started_text'); say($('e-any'), p.key, ...p.values); return; }
  show(p.field === 'dir' ? 1 : 0);
  say($('e-' + p.field), p.key, ...p.values);
  const i = $(inputOf[p.field]);
  if (i) { i.setAttribute('aria-invalid', 'true'); i.setAttribute('aria-describedby', 'e-' + p.field); i.focus(); i.scrollIntoView({ block: 'center' }); }
}
function choice() {
  const r = document.querySelector('input[name=kind]:checked'), kind = r ? r.value : '';
  return {
    kind, network: kind === 'new' ? $('newName').value : (r && r.dataset.name) || '',
    rulesHash: $('rulesHash').value, rulesFile, peers: kind === 'rules' ? $('peers').value : '', fromGenesis: $('fromGenesis').checked,
    blockTime: $('blockTime').value, dir: $('dir').value, mine: $('mine').checked,
  };
}
function rows(dl, list) {
  dl.replaceChildren(...list.map((c) => {
    const d = document.createElement('div'), h = document.createElement('dt'), x = document.createElement('dd');
    say(h, c.what); if (c.node) x.append(c.node); else if (c.key) say(x, c.key, ...(c.values || [])); else x.textContent = c.text;
    if (c.warn) d.className = 'warn';
    d.append(h, x); return d;
  }));
}
function verdict(good, checks, title, text) {
  ready = good; $('next').disabled = !good;
  say($('check-title'), title); say($('check-text'), text);
  rows($('checks'), checks); $('trust').hidden = true;
}
async function work(text, f) {
  if (busy) return;
  busy = true; $('next').disabled = $('back').disabled = true; say($('live'), text);
  try { await f(); } catch (e) {
    if (e.why === 'closed' || e.why === 'token') stop('s_closed');
    else if (e.why) say($('live'), 'refused', e.why);
    else stop('s_silent');
  }
  busy = false; $('back').disabled = false; $('next').disabled = step === 2 && !ready;
  if ($('live').dataset.t === text) say($('live'));
}
async function check() {
  const r = await call('check', choice());
  clearErrors();
  if (r.problem) return fail(r.problem);
  show(2); verdict(true, r.checks, 'q_ready', 'ready_text');
}
function next() {
  if (busy) return;
  clearErrors();
  if (step < 2) $('fromGenesis').checked = false;          // that consent is asked for every time
  if (step === 0) {
    const c = choice();
    if (!c.kind) { say($('e-kind'), 'choose_one'); return; }
    say($('mine-text'), c.kind === 'new' ? 'mine_new' : 'mine_join');
    if (mineFor !== c.kind) { $('mine').checked = c.kind === 'new'; mineFor = c.kind; }
    return show(1);
  }
  if (step === 1) return work('busy_check', check);
  if (step === 2 && ready) return work('busy_start', async () => {
    const r = await call('start', choice());
    if (r.problem) return fail(r.problem);
    show(3); watch();
  });
}
let mineFor = '';
async function watch() {
  say($('run-title'), 'q_starting'); say($('run-text'), 'starting_text');
  for (let n = 0; n < 60; n++) {
    let r;
    try { r = await call('state'); } catch (e) { return stop('s_stopped'); }
    $('command').textContent = r.command; $('again').hidden = false;
    if (r.node) {
      sessionStorage.removeItem('jj-setup');
      say($('run-title'), 'q_running'); say($('run-text'), 'running_text');
      const a = document.createElement('a'); a.href = 'http://127.0.0.1:' + r.port + '/metrics'; say(a, 'live_page');
      const c = r.node.checkpoint;
      rows($('run'), [
        ...(r.node.test ? [{ what: 'w_coins', key: 'c_test' }] : []),
        ...(c ? [{ what: 'w_checkpoint', key: c.reached ? 'run_reached' : 'run_waiting', values: [String(c.height)] }] : []),
        ...(c && c.left ? [{ what: 'w_left', key: 'run_left', values: [c.left.height, c.left.tip.slice(0, 12), c.left.after, c.height].map(String), warn: true }] : []),
        { what: 'w_hash', text: r.node.rulesHash },
        { what: 'w_folder', text: r.dir },
        { what: 'w_progress', node: a },
      ]);
      return;
    }
    await new Promise((f) => setTimeout(f, 1000));
  }
  say($('run-title'), 'q_slow'); say($('run-text'), 'slow_text');
}
function list() {
  const open = networks.filter((n) => n.open);
  say($('intro'), open.length ? 'intro_some' : 'intro_none');
  $('networks').replaceChildren(...(networks.length ? networks : [null]).map((n) => {
    const o = document.createElement('div'), l = document.createElement('label'), i = document.createElement('input'), d = document.createElement('span'), w = document.createElement('span'), b = document.createElement('b'), s = document.createElement('small');
    o.className = 'option'; d.className = 'dot';
    if (n && n.open) { i.type = 'radio'; i.name = 'kind'; i.value = 'catalogue'; i.dataset.name = n.name; l.append(i); } else o.classList.add('none');
    if (n) b.textContent = n.label; else say(b, 'public');
    if (!n) say(s, 'public_none'); else if (!n.open) say(s, n.state !== 'planned' ? 'net_closed' : n.test ? 'net_test_planned' : 'net_planned', n.name);
    else if (n.test && n.freeStart) say(s, 'net_test', n.name);
    else if (n.checkpoint) say(s, 'net_checkpoint', n.name, String(n.checkpoint.height), n.checkpoint.date); else say(s, 'net_no_checkpoint', n.name);
    w.append(b, s); l.append(d, w); o.append(l); return o;
  }));
}
async function begin() {
  const key = location.hash.slice(1);
  if (key) history.replaceState(null, '', '/');          // the key does not stay in the address bar or the history
  try {
    texts = await (await fetch('/texts.json')).json(); speak();
    if (key && !token) { token = (await call('open', { key })).token; sessionStorage.setItem('jj-setup', token); }
    if (!token) return stop('s_incomplete');
    const r = await call('info');
    networks = r.networks; list(); $('dir').value = r.dir;
    if (r.started) { show(3); return watch(); }
    show(0);
  } catch (e) {
    sessionStorage.removeItem('jj-setup');
    if (e.why === 'used') stop('s_used');
    else if (e.why) stop('s_invalid');
    else stop('s_silent');
  }
}
$('next').addEventListener('click', next);
$('back').addEventListener('click', () => { if (!busy) { clearErrors(); say($('live')); show(step - 1); } });
for (const f of ['f0', 'f1']) $(f).addEventListener('submit', (e) => { e.preventDefault(); next(); });
for (const f of ['f0', 'f1']) $(f).addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target.matches('input:not([type=file])')) { e.preventDefault(); next(); } });
$('f0').addEventListener('change', () => { say($('e-kind')); });
$('lang').addEventListener('click', () => {
  lang = lang === 'en' ? 'tr' : 'en';
  try { localStorage.setItem('jj-dil', lang); } catch (e) { /* only for this page then */ }
  speak();
});
$('fromGenesis').addEventListener('change', () => { if ($('fromGenesis').checked) work('busy_check', check); });
$('rulesFile').addEventListener('change', async () => {
  const f = $('rulesFile').files[0];
  if (f) say($('fileName'), 'file_chosen', f.name); else say($('fileName'), 'no_file');
  rulesFile = !f ? '' : f.size > 500000 ? 'too large' : await f.text();
});
$('copy').addEventListener('click', async () => {
  try { await navigator.clipboard.writeText($('command').textContent); say($('copy'), 'copied'); } catch (e) { getSelection().selectAllChildren($('command')); }
});
document.querySelector('nav').hidden = false;
open('s-wait');
begin();
