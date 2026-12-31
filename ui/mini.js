'use strict';

const $ = (id) => document.getElementById(id);

function show(now) {
  $('track').textContent = now.track || 'Nothing playing';
  $('track').title = now.track || '';
  $('artist').textContent = now.track ? now.artist : 'Press play in Spotify.';
  $('art').hidden = !now.art;
  if (now.art && $('art').src !== now.art) $('art').src = now.art;
  $('progress').style.width = now.duration_ms ? `${Math.min(100, (now.position_ms / now.duration_ms) * 100)}%` : '0';
  $('today').textContent = `${Math.floor(now.today_ms / 60000).toLocaleString('en-US')} minutes today`;
  document.body.classList.toggle('playing', Boolean(now.playing));
}

async function start() {
  await window.__TAURI__.event.listen('tick', (event) => show(event.payload));
  show(await window.__TAURI__.core.invoke('get_now'));
}

start().catch((error) => { $('artist').textContent = String(error); });
