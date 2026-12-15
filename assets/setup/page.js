'use strict';
// The setup page. Talks only to the program that serves it (src/setup.rs). All text from outside goes in as text, never as HTML.
const $ = (id) => document.getElementById(id);
const sections = ['s0', 's1', 's2', 's3'];
let token = sessionStorage.getItem('jj-setup') || '', step = 0, busy = false, ready = false, rulesFile = '', networks = [];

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
function stop(title, text) {
  $('stop-title').textContent = title; $('stop-text').textContent = text;
  document.querySelector('nav').hidden = true; $('live').textContent = '';
  open('s-stop');
}
function show(n) {
  step = n;
  document.body.dataset.step = n;
  [...$('steps').children].forEach((li, i) => { li.classList.toggle('done', i < n); if (i === n) li.setAttribute('aria-current', 'step'); else li.removeAttribute('aria-current'); });
  $('back').hidden = n === 0 || n === 3; $('next').hidden = n === 3;
  $('next').textContent = n === 2 ? 'Start the node' : 'Next';
  $('next').disabled = n === 2 && !ready;
  open(sections[n]);
}
function clearErrors() {
  for (const e of document.querySelectorAll('.error')) e.textContent = '';
  for (const e of document.querySelectorAll('[aria-invalid]')) { e.removeAttribute('aria-invalid'); e.removeAttribute('aria-describedby'); }
}
const inputOf = { network: 'newName', dir: 'dir', peers: 'peers', rulesHash: 'rulesHash', rulesFile: 'rulesFile', blockTime: 'blockTime' };
function fail(p) {
  const c = choice();
  if (p.field === 'fromGenesis') { show(2); verdict(false, [], 'No signed', 'checkpoint.', 'The first start on this network needs one.'); $('trust').hidden = false; $('e-fromGenesis').textContent = p.text; return; }
  if (c.kind === 'catalogue' && p.field !== 'dir') { show(2); verdict(false, [], 'Not', 'started.', 'A check failed. Nothing was written.'); $('e-any').textContent = p.text; return; }
  if (!$('e-' + p.field)) { show(2); verdict(false, [], 'Not', 'started.', 'A check failed. Nothing was written.'); $('e-any').textContent = p.text; return; }
  show(p.field === 'dir' ? 1 : 0);
  $('e-' + p.field).textContent = p.text;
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
    const d = document.createElement('div'), t = document.createElement('dt'), x = document.createElement('dd');
    t.textContent = c.what; if (c.node) x.append(c.node); else x.textContent = c.text;
    if (c.warn) d.className = 'warn';
    d.append(t, x); return d;
  }));
}
function verdict(good, checks, a, b, text) {
  ready = good; $('next').disabled = !good;
  const em = document.createElement('em'); em.textContent = b;
  $('check-title').replaceChildren(a + ' ', em); $('check-text').textContent = text;
  rows($('checks'), checks); $('trust').hidden = true;
}
async function work(text, f) {
  if (busy) return;
  busy = true; $('next').disabled = $('back').disabled = true; $('live').textContent = text;
  try { await f(); } catch (e) {
    if (e.why === 'closed' || e.why === 'token') stop('This page is closed.', 'Start it again with: jjnet setup');
    else if (e.why) $('live').textContent = 'The program refused this (' + e.why + ').';
    else stop('No answer from jjnet.', 'Was its window closed? Start again with: jjnet setup');
  }
  busy = false; $('back').disabled = false; $('next').disabled = step === 2 && !ready;
  if ($('live').textContent === text) $('live').textContent = '';
}
async function check() {
  const r = await call('check', choice());
  clearErrors();
  if (r.problem) return fail(r.problem);
  show(2); verdict(true, r.checks, 'Ready to', 'start.', 'This is what was checked and what the node will do.');
}
function next() {
  if (busy) return;
  clearErrors();
  if (step < 2) $('fromGenesis').checked = false;          // that consent is asked for every time
  if (step === 0) {
    const c = choice();
    if (!c.kind) { $('e-kind').textContent = 'Choose one of these.'; return; }
    $('mine-text').textContent = c.kind === 'new' ? 'Without mining there are no blocks. It uses processor time.' : 'Uses processor time. You can also do this later.';
    if (mineFor !== c.kind) { $('mine').checked = c.kind === 'new'; mineFor = c.kind; }
    return show(1);
  }
  if (step === 1) return work('Checking', check);
  if (step === 2 && ready) return work('Starting', async () => {
    const r = await call('start', choice());
    if (r.problem) return fail(r.problem);
    show(3); watch();
  });
}
let mineFor = '';
async function watch() {
  $('run-title').textContent = 'Starting.'; $('run-text').textContent = 'The node reads its folder and looks for others.';
  for (let n = 0; n < 60; n++) {
    let r;
    try { r = await call('state'); } catch (e) { return stop('The node stopped.', 'The reason is in the window where jjnet runs.'); }
    $('command').textContent = r.command; $('again').hidden = false;
    if (r.node) {
      sessionStorage.removeItem('jj-setup');
      $('run-title').textContent = 'Your node is running.';
      $('run-text').textContent = 'It runs as long as the window of jjnet is open. Ctrl+C there stops it. This page is done and can be closed.';
      const a = document.createElement('a'); a.href = 'http://127.0.0.1:' + r.port + '/metrics'; a.textContent = 'Open the live page of your node';
      const c = r.node.checkpoint;
      rows($('run'), [
        ...(c ? [{ what: 'Checkpoint', text: c.reached ? 'Block ' + c.height + ' is in your chain.' : 'The node now looks for a chain with block ' + c.height + '. It takes no other.' }] : []),
        { what: 'Rules hash', text: r.node.rulesHash },
        { what: 'Folder', text: r.dir },
        { what: 'Progress', node: a },
      ]);
      return;
    }
    await new Promise((f) => setTimeout(f, 1000));
  }
  $('run-title').textContent = 'Still starting.'; $('run-text').textContent = 'Look at the window where jjnet runs.';
}
function list() {
  const open = networks.filter((n) => n.open);
  $('intro').textContent = open.length ? 'Choose a known network, join one you were invited to, or start your own.' : 'There is no public JJ network yet. You can join one that somebody runs, or start your own to try things out.';
  $('networks').replaceChildren(...(networks.length ? networks : [null]).map((n) => {
    const o = document.createElement('div'), l = document.createElement('label'), i = document.createElement('input'), d = document.createElement('span'), t = document.createElement('span'), b = document.createElement('b'), s = document.createElement('small');
    o.className = 'option'; d.className = 'dot';
    if (n && n.open) { i.type = 'radio'; i.name = 'kind'; i.value = 'catalogue'; i.dataset.name = n.name; l.append(i); } else o.classList.add('none');
    b.textContent = n ? n.label : 'Public network';
    s.textContent = !n ? 'None yet. A later release will list it here.' : !n.open ? n.name + ', ' + n.state : n.name + '. ' + (n.checkpoint ? 'Signed checkpoint: block ' + n.checkpoint.height + ', ' + n.checkpoint.date + '.' : 'No valid signed checkpoint in this program.');
    t.append(b, s); l.append(d, t); o.append(l); return o;
  }));
}
async function begin() {
  const key = location.hash.slice(1);
  if (key) history.replaceState(null, '', '/');          // the key does not stay in the address bar or the history
  try {
    if (key && !token) { token = (await call('open', { key })).token; sessionStorage.setItem('jj-setup', token); }
    if (!token) return stop('This address is not complete.', 'Copy the whole address from the window where jjnet runs, or start again with: jjnet setup');
    const r = await call('info');
    networks = r.networks; list(); $('dir').value = r.dir;
    if (r.started) { show(3); return watch(); }
    show(0);
  } catch (e) {
    sessionStorage.removeItem('jj-setup');
    if (e.why === 'used') stop('This address was already used.', 'It works once. Start again with: jjnet setup');
    else if (e.why) stop('This address is not valid.', 'Start again with: jjnet setup');
    else stop('No answer from jjnet.', 'Was its window closed? Start again with: jjnet setup');
  }
}
$('next').addEventListener('click', next);
$('back').addEventListener('click', () => { if (!busy) { clearErrors(); $('live').textContent = ''; show(step - 1); } });
for (const f of ['f0', 'f1']) $(f).addEventListener('submit', (e) => { e.preventDefault(); next(); });
for (const f of ['f0', 'f1']) $(f).addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target.matches('input:not([type=file])')) { e.preventDefault(); next(); } });
$('f0').addEventListener('change', () => { $('e-kind').textContent = ''; });
$('fromGenesis').addEventListener('change', () => { if ($('fromGenesis').checked) work('Checking', check); });
$('rulesFile').addEventListener('change', async () => {
  const f = $('rulesFile').files[0];
  $('fileName').textContent = f ? f.name : 'No file chosen';
  rulesFile = !f ? '' : f.size > 500000 ? 'too large' : await f.text();
});
$('copy').addEventListener('click', async () => {
  try { await navigator.clipboard.writeText($('command').textContent); $('copy').textContent = 'Copied'; } catch (e) { getSelection().selectAllChildren($('command')); }
});
document.querySelector('nav').hidden = false;
open('s-wait');
begin();
