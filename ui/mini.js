'use strict';

const $ = (id) => document.getElementById(id);

let controls;

function show(now) {
  $('track').textContent = now.track || 'Nothing playing';
  $('track').title = now.track || '';
  $('artist').textContent = now.track ? now.artist : 'Press play in Spotify.';
  $('art').hidden = !now.art;
  if (now.art && $('art').src !== now.art) $('art').src = now.art;
  $('progress').style.width = now.duration_ms ? `${Math.min(100, (now.position_ms / now.duration_ms) * 100)}%` : '0';
  controls.show(now);
  $('today').textContent = `${Math.floor(now.today_ms / 60000).toLocaleString('en-US')} minutes today`;
  document.body.classList.toggle('playing', Boolean(now.playing));
}

async function start() {
  const win = window.__TAURI__.window.getCurrentWindow();
  controls = PlayerControls.attach($('controls'), $('progress').parentElement, (error) => { $('today').textContent = String(error); });
  document.addEventListener('mousedown', (event) => {
    if (event.button === 0 && !event.target.closest('button, .progress')) win.startDragging();
  });
  $('close').addEventListener('click', () => win.close());
  document.addEventListener('keydown', (event) => { if (event.key === 'Escape') win.close(); });
  await window.__TAURI__.event.listen('tick', (event) => show(event.payload));
  show(await window.__TAURI__.core.invoke('get_now'));
}

start().catch((error) => { $('artist').textContent = String(error); });
