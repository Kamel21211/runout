'use strict';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const PAGE = 50;
const HERO_MIN_PX = 64;
const HERO_LINE = 0.86;
const HERO_MAX_SHARE = 0.6;
const HERO_STRETCH = [55, 150];
const LEDGER_MAX = 5000;
const UPDATE_EVERY_MS = 6 * 60 * 60 * 1000;
const PAGE_KEY = 'page';
let page = 'now';
const REFRESH_MS = 60000;
const SYNC_REFRESH_MS = 15000;
let rangeDays = null;
let stripDays = 14;
let ledgerLimit = PAGE;
let totalMs = 0;
let revision = '';
let lastRefresh = 0;
let pending = null;
let hasFiles = false;
let hasExtended = false;
let lastUpdateCheck = 0;
let dismissed = null;
let account = null;
let lastfmUser = null;

// The Spotify guide stays until the all-time export is in.
function showPanels() {
  $('phone').hidden = Boolean(account);
  $('backfill').hidden = hasExtended;
  $('backfill-state').textContent = hasFiles
    ? 'You have added the last year. The all-time history adds every earlier year, with albums.'
    : 'Spotify keeps every play you ever made. You have to ask for it.';
  $('synced-line').hidden = !account;
  $('lastfm').hidden = Boolean(lastfmUser);
  $('lastfm-line').hidden = !lastfmUser;
}

const el = (tag, text, attrs = {}) => {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
  return node;
};
const num = (n) => n.toLocaleString('en-US');
const mins = (ms) => Math.floor(ms / 60000);
const clock = (ms) => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, '0')}`;
const plural = (n, word) => `${num(n)} ${word}${n === 1 ? '' : 's'}`;
const day = (value) => new Date(value).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' });

function showError(error) {
  $('status').textContent = `Something went wrong: ${error}`;
  $('status').className = 'status error';
}

// Size the lifetime number to span the page.
function fitHero() {
  const box = $('minutes').parentElement;
  if (!box.clientWidth) return; // another page is showing
  box.style.fontSize = '200px';
  box.style.fontStretch = '';
  const ratio = box.clientWidth / $('minutes').offsetWidth;
  let size = Math.min(200 * ratio, window.innerHeight * HERO_MAX_SHARE);
  box.style.fontSize = `${size}px`;
  // The Now page fits the window: the big number gives up whatever height is missing.
  const over = document.documentElement.scrollHeight - window.innerHeight;
  if (over > 0) {
    size = Math.max(HERO_MIN_PX, size - over / HERO_LINE);
    box.style.fontSize = `${size}px`;
  }
  widenHero(box);
}

// A short window limits the number's height, so wider letters take up the rest of the line.
function widenHero(box) {
  let [fits, tooWide] = HERO_STRETCH;
  for (let step = 0; step < 8; step += 1) {
    const middle = (fits + tooWide) / 2;
    box.style.fontStretch = `${middle}%`;
    if ($('minutes').offsetWidth <= box.clientWidth) fits = middle;
    else tooWide = middle;
  }
  box.style.fontStretch = `${fits}%`;
}

function setTotal(ms) {
  totalMs = ms;
  const text = num(mins(ms));
  const changed = $('minutes').textContent.length !== text.length;
  $('minutes').textContent = text;
  $('seconds').textContent = `+${String(Math.floor(ms / 1000) % 60).padStart(2, '0')}s`;
  if (changed) fitHero();
}

function renderFacts(d, todayMs) {
  const facts = [
    ['songs played', num(d.all.plays)],
    ['different songs', num(d.all.tracks)],
    ['artists', num(d.all.artists)],
    ['albums', num(d.all.albums)],
    ['minutes today', num(mins(todayMs))],
    ['days with music', num(d.active_days)],
    ['day streak', num(d.streak)],
    ['longest streak', num(d.best_streak)],
    ['skipped under 30s', num(d.all.skipped)],
    ['biggest day, min', d.best_day ? num(mins(d.best_day[1])) : '0'],
  ];
  $('facts').replaceChildren(...facts.map(([label, value]) => {
    const box = el('div');
    box.append(el('dt', label), el('dd', value));
    if (label.startsWith('biggest') && d.best_day) box.title = day(`${d.best_day[0]}T12:00:00`);
    return box;
  }));
}

function renderArtists(list) {
  if (!list.length) {
    $('artists').replaceChildren(el('li', 'No plays in this period yet.', { class: 'empty' }));
    return;
  }
  const top = list[0].ms || 1;
  $('artists').replaceChildren(...list.map((a) => {
    const share = a.ms / top;
    const item = el('li', undefined, { style: `--share:${share * 100}%` });
    const name = el('b', a.name, { style: `font-size:${20 + share * 56}px;font-stretch:${60 + share * 80}%` });
    item.append(name, el('span', `${num(mins(a.ms))} min · ${plural(a.plays, 'play')}`));
    return item;
  }));
}

function renderRanked(id, list, playable) {
  $(id).replaceChildren(...list.map((r) => {
    const item = el('li');
    const text = el('div');
    text.append(el('b', r.name, { title: r.name }), el('small', r.by));
    item.append(text, el('em', `${plural(r.plays, 'play')} · ${num(mins(r.ms))} min`));
    if (playable) item.append(Play.button(r.by, r.name));
    return item;
  }));
  if (!list.length) $(id).replaceChildren(el('p', 'Nothing yet.', { class: 'empty' }));
}

function renderBars(id, values, labels, titles) {
  const max = Math.max(1, ...values);
  $(id).replaceChildren(...values.map((v, i) => {
    const bar = el('div', undefined, { title: `${titles[i]}: ${num(mins(v))} min` });
    bar.append(el('i', undefined, { style: `--h:${(v / max) * 100}%` }));
    if (labels[i]) bar.append(el('span', labels[i]));
    return bar;
  }));
}

// Months with no listening still take their place on the axis.
function fillMonths(months) {
  const byKey = new Map(months);
  const now = new Date();
  const first = months.length ? months[0][0].split('-').map(Number) : [now.getFullYear(), now.getMonth() + 1];
  const count = (now.getFullYear() - first[0]) * 12 + now.getMonth() + 1 - first[1] + 1;
  return Array.from({ length: Math.max(12, count) }, (_, i) => {
    const date = new Date(now.getFullYear(), now.getMonth() - (Math.max(12, count) - 1 - i), 1);
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}`;
    return { key, date, ms: byKey.get(key) || 0 };
  });
}

async function refreshDashboard() {
  const { dashboard: d, imported, extended, today_ms: todayMs } = await invoke('get_dashboard', { days: rangeDays });
  renderFacts(d, todayMs);
  $('since').textContent = d.first_at ? `since ${day(d.first_at)}` : 'counting starts with your first song';
  $('first-run').hidden = d.active_days > 0;
  hasFiles = imported;
  hasExtended = extended;
  showPanels();
  $('range-line').textContent = `${num(mins(d.range.ms))} minutes · ${plural(d.range.plays, 'play')} · ${plural(d.range.tracks, 'song')} · ${plural(d.range.artists, 'artist')}`;
  renderArtists(d.top_artists);
  renderRanked('tracks', d.top_tracks, true);
  renderRanked('albums', d.top_albums);
  const months = fillMonths(d.months);
  const every = Math.ceil(months.length / 12);
  renderBars(
    'months',
    months.map((m) => m.ms),
    months.map((m, i) => (i % every === 0 ? m.date.toLocaleDateString('en-GB', { month: 'short', year: '2-digit' }) : '')),
    months.map((m) => m.key),
  );
  $('years').replaceChildren(...[...d.years].reverse().map(([year, ms, plays]) => {
    const row = el('tr');
    row.append(el('td', year), el('td', num(mins(ms))), el('td', num(plays)));
    return row;
  }));
}

async function refreshStrip() {
  Strip.draw($('strip'), await invoke('get_strip', { days: stripDays }));
}

async function refreshLedger() {
  const { rows, total } = await invoke('get_ledger', { query: $('search').value, limit: ledgerLimit });
  $('ledger').replaceChildren(...rows.map((r) => {
    const row = el('tr');
    const when = new Date(r.started_at).toLocaleString('en-GB', { day: '2-digit', month: 'short', year: '2-digit', hour: '2-digit', minute: '2-digit' });
    const heard = `${r.estimated ? '≈' : ''}${clock(r.ms)}`;
    row.append(...[when, r.track, r.artist, r.album, heard].map((v) => el('td', v, { title: v })));
    const cell = el('td');
    cell.append(Play.button(r.artist, r.track));
    row.append(cell);
    return row;
  }));
  $('ledger-count').textContent = total ? `${num(rows.length)} of ${plural(total, 'entry').replace('entrys', 'entries')}` : 'No entries yet.';
  const capped = rows.length >= LEDGER_MAX && total > rows.length;
  if (capped) $('ledger-count').textContent += '. Search to reach older ones.';
  $('more').hidden = capped || rows.length >= total;
}

async function refreshAll() {
  lastRefresh = Date.now();
  // Only the page on screen needs its heavy view; the others load when opened.
  const loaders = { timeline: refreshStrip, ledger: refreshLedger, insights: Insights.refresh };
  const extra = loaders[page]?.();
  await Promise.all([refreshDashboard(), extra]);
}

function showPage(name) {
  const found = [...document.querySelectorAll('.page')].some((p) => p.dataset.page === name);
  page = found ? name : 'now';
  localStorage.setItem(PAGE_KEY, page);
  for (const p of document.querySelectorAll('.page')) p.hidden = p.dataset.page !== page;
  for (const b of $('tabs').children) {
    if (b.dataset.go === page) b.setAttribute('aria-current', 'page');
    else b.removeAttribute('aria-current');
  }
  window.scrollTo(0, 0);
  if (page === 'now') fitHero();
  safely(refreshAll)();
}

const safely = (task) => () => task().catch(showError);

let controls;

function onTick(now) {
  setTotal(now.total_ms);
  const sync = now.sync;
  if (account !== sync.user) {
    account = sync.user;
    showPanels();
  }
  if (account) {
    const at = new Date(sync.checked_at).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
    const state = sync.notice ? ` ${sync.notice}`
      : sync.busy ? ' Still downloading older history.'
      : sync.received === 0 ? ' No plays received yet. Check Spotify is connected on ListenBrainz.' : '';
    $('synced-text').textContent = `Synced with ListenBrainz as ${account}${sync.checked_at ? `, checked ${at}` : ''}.${state}`;
  }
  const lastfm = now.lastfm;
  if (lastfmUser !== lastfm.user) {
    lastfmUser = lastfm.user;
    showPanels();
  }
  if (lastfmUser) {
    const state = lastfm.error ? ` ${lastfm.error}` : lastfm.busy ? ' Still downloading older history.' : '';
    $('lastfm-text').textContent = `Synced with Last.fm as ${lastfmUser}: ${num(lastfm.received)} plays.${state}`;
  }
  // Something Spotify plays elsewhere only shows up through the sync.
  // The song just paused here is not "another device".
  const remote = sync.remote || lastfm.remote;
  const elsewhere = !now.playing && remote && remote[0] !== now.track && remote;
  const active = Boolean(now.track) || Boolean(elsewhere);
  $('now').classList.toggle('idle', !active);
  $('now').classList.toggle('elsewhere', Boolean(elsewhere));
  $('status').className = `status${now.playing || elsewhere ? ' on' : ''}`;
  $('record').classList.toggle('spinning', now.playing);
  $('status').textContent = now.playing ? 'Counting now'
    : elsewhere ? 'Playing on another device'
    : sync.busy ? 'Downloading your history from ListenBrainz'
    : lastfm.busy ? 'Downloading your history from Last.fm'
    : now.spotify_open ? 'Spotify is open and paused' : 'Waiting for Spotify';
  const problem = now.error || sync.error;
  if (problem) {
    $('status').textContent = problem;
    $('status').className = 'status error';
  }
  $('now-where').textContent = elsewhere ? 'On another device' : now.track ? (now.playing ? 'On this PC' : 'Paused on this PC') : '';
  $('now-track').textContent = elsewhere ? elsewhere[0] : now.track || 'Nothing playing';
  $('now-artist').textContent = elsewhere ? elsewhere[1]
    : now.track ? [now.artist, now.album].filter(Boolean).join(' · ')
    : 'Press play in Spotify and it shows up here.';
  if (elsewhere) now = { ...now, art: null };
  // Another device cannot be controlled from here.
  controls.show(elsewhere ? { ...now, track: null } : now);
  $('art').hidden = !now.art;
  if (now.art && $('art').src !== now.art) $('art').src = now.art;
  $('progress').style.width = now.duration_ms ? `${Math.min(100, (now.position_ms / now.duration_ms) * 100)}%` : '0';
  // The big clock matches the player; what has been counted so far sits under it.
  $('position').textContent = clock(now.position_ms);
  $('clock-note').textContent = `of ${clock(now.duration_ms)} · ${clock(now.listened_ms)} counted`;

  // Redraw history when a song changes, and every few seconds while it plays.
  const key = `${now.track}|${now.artist}`;
  const due = now.playing && Date.now() - lastRefresh > REFRESH_MS;
  if (key !== revision || due) {
    revision = key;
    safely(refreshAll)();
  }
}

// News inside the quiet period is redrawn when it ends, never thrown away.
function refreshSoon() {
  if (pending) return;
  const wait = Math.max(0, SYNC_REFRESH_MS - (Date.now() - lastRefresh));
  pending = setTimeout(() => { pending = null; safely(refreshAll)(); }, wait);
}

function pickGroup(id, apply) {
  $(id).addEventListener('click', (event) => {
    const button = event.target.closest('button');
    if (!button) return;
    for (const b of $(id).children) b.setAttribute('aria-pressed', String(b === button));
    apply(button.dataset.days).catch(showError);
  });
}

async function importPaths(paths) {
  if (!paths || !paths.length) return;
  $('status').textContent = 'Reading your Spotify files…';
  await invoke('import_paths', { paths });
  await refreshAll();
}

async function start() {
  pickGroup('range', (value) => { rangeDays = value ? Number(value) : null; return refreshDashboard(); });
  pickGroup('strip-range', (value) => { stripDays = Number(value); return refreshStrip(); });
  Strip.attachTip($('strip'), $('tip'));
  Insights.attach();
  Play.attach();
  controls = PlayerControls.attach($('controls'), $('progress').parentElement, showError);
  $('mini-btn').addEventListener('click', safely(() => invoke('open_mini')));
  $('milestone-close').addEventListener('click', () => { $('milestone').hidden = true; });
  await listen('milestone', (event) => {
    $('milestone-text').textContent = `You passed ${num(event.payload)} minutes of music.`;
    $('milestone').hidden = false;
  });
  $('first-sources').addEventListener('click', () => showPage('sources'));
  $('tabs').addEventListener('click', (event) => {
    const tab = event.target.closest('button');
    if (tab) showPage(tab.dataset.go);
  });
  let typing;
  $('search').addEventListener('input', () => {
    clearTimeout(typing);
    typing = setTimeout(() => { ledgerLimit = PAGE; safely(refreshLedger)(); }, 200);
  });
  $('more').addEventListener('click', () => { ledgerLimit += PAGE; safely(refreshLedger)(); });
  $('privacy-btn').addEventListener('click', safely(() => invoke('plugin:opener|open_url', { url: 'https://www.spotify.com/account/privacy/' })));
  $('update-now').addEventListener('click', installUpdate);
  $('update-later').addEventListener('click', () => { $('update').hidden = true; dismissed = $('update').dataset.version; });
  $('update-check').addEventListener('click', () => { dismissed = null; checkUpdate(true); });
  $('import-btn').addEventListener('click', safely(async () => {
    const options = { multiple: true, filters: [{ name: 'Spotify data', extensions: ['zip', 'json', 'csv'] }] };
    await importPaths(await invoke('plugin:dialog|open', { options }));
  }));
  $('autostart').addEventListener('change', safely(() =>
    invoke(`plugin:autostart|${$('autostart').checked ? 'enable' : 'disable'}`)));
  window.addEventListener('resize', fitHero);
  // The card and the banners change height as songs and notices come and go.
  const refit = new ResizeObserver(() => requestAnimationFrame(fitHero));
  for (const id of ['now', 'facts', 'first-run', 'update', 'milestone', 'play-bar']) refit.observe($(id));

  await listen('tauri://drag-enter', () => { $('drop').hidden = false; });
  await listen('tauri://drag-leave', () => { $('drop').hidden = true; });
  await listen('tauri://drag-drop', (event) => {
    $('drop').hidden = true;
    importPaths(event.payload.paths).catch(showError);
  });
  await listen('notice', (event) => {
    $('status').textContent = event.payload;
    safely(refreshAll)();
  });
  for (const link of document.querySelectorAll('[data-url]')) {
    link.addEventListener('click', safely(() => invoke('plugin:opener|open_url', { url: link.dataset.url })));
  }
  $('sync-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    $('sync-error').textContent = 'Checking with ListenBrainz…';
    try {
      await invoke('connect_listenbrainz', { token: $('sync-token').value });
      $('sync-error').textContent = '';
      $('sync-token').value = '';
    } catch (error) {
      $('sync-error').textContent = String(error);
    }
  });
  $('lastfm-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    $('lastfm-error').textContent = 'Checking with Last.fm…';
    try {
      await invoke('connect_lastfm', { user: $('lastfm-user').value, key: $('lastfm-key').value });
      $('lastfm-error').textContent = '';
      $('lastfm-key').value = '';
    } catch (error) {
      $('lastfm-error').textContent = String(error);
    }
  });
  $('lastfm-disconnect').addEventListener('click', safely(() => invoke('disconnect_lastfm')));
  $('disconnect').addEventListener('click', safely(() => invoke('disconnect_listenbrainz')));
  await listen('synced', refreshSoon);
  // Reopening from the tray may be on a new day, with nothing else to trigger a redraw.
  window.addEventListener('focus', refreshSoon);
  window.addEventListener('focus', () => checkUpdate(false));
  setInterval(() => checkUpdate(false), UPDATE_EVERY_MS);
  await listen('tick', (event) => onTick(event.payload));

  await document.fonts.ready;
  $('autostart').checked = await invoke('plugin:autostart|is_enabled');
  onTick(await invoke('get_now'));
  showPage(localStorage.getItem(PAGE_KEY));
  $('version').textContent = await invoke('plugin:app|version');
  checkUpdate(false);
}

// Asked on opening, then every few hours. Being offline is not worth a message unless asked.
async function checkUpdate(asked) {
  if (!asked && Date.now() - lastUpdateCheck < UPDATE_EVERY_MS) return;
  lastUpdateCheck = Date.now();
  if (asked) $('update-result').textContent = 'Checking…';
  try {
    const found = await invoke('check_update');
    if (asked) $('update-result').textContent = found ? `Version ${found.version} is available.` : 'You have the latest version.';
    if (!found || found.version === dismissed) return;
    $('update').dataset.version = found.version;
    $('update').dataset.restarts = found.restarts;
    $('update-text').textContent = `Runout ${found.version} is available. You have ${found.current}. Your history stays as it is.`;
    $('update-now').disabled = false;
    $('update').hidden = false;
  } catch (error) {
    if (asked) $('update-result').textContent = `Could not check: ${error}`;
    else lastUpdateCheck = 0;
  }
}

async function installUpdate() {
  $('update-now').disabled = true;
  $('update-text').textContent = 'Downloading the update…';
  try {
    await invoke('install_update');
    $('update-text').textContent = $('update').dataset.restarts === 'true'
      ? 'Installed. Runout is restarting…'
      : 'Downloaded. Finish in the installer that opened, then start Runout again.';
  } catch (error) {
    $('update-text').textContent = `Update failed: ${error}`;
    $('update-now').disabled = false;
  }
}

start().catch(showError);
