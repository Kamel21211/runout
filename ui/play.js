'use strict';

// Play buttons on songs, the Spotify search page and the account form.
// Helpers ($, el, invoke, safely, showPage) come from app.js.
const Play = (() => {
  let linked = false;

  const say = (text) => { $('play-note').textContent = text; $('play-bar').hidden = false; };

  // A small button that plays the song it sits on.
  function button(artist, track) {
    const node = el('button', '▶', { type: 'button', class: 'play-song', title: `Play ${track}`, 'aria-label': `Play ${track}` });
    node.dataset.artist = artist;
    node.dataset.track = track;
    return node;
  }

  async function playSong(artist, track) {
    say(`Asking Spotify for ${track}…`);
    try {
      const started = await invoke('play_song', { artist, track });
      say(started ? `Now playing “${track}”.` : `Opened ${track} in Spotify. Press play there.`);
    } catch (error) {
      say(String(error));
    }
  }

  function renderResults(list) {
    $('results').replaceChildren(...list.map((song) => {
      const item = el('li');
      const text = el('div');
      text.append(el('b', song.track, { title: song.track }), el('small', [song.artist, song.album].join(' · ')));
      const play = el('button', 'Play', { type: 'button' });
      play.addEventListener('click', async () => {
        try {
          await invoke('play_uri', { uri: song.uri });
          say(`Now playing “${song.track}”.`);
        } catch (error) {
          say(String(error));
        }
      });
      item.append(text, play);
      return item;
    }));
    if (!list.length) $('results').replaceChildren(el('li', 'Nothing found.', { class: 'empty' }));
  }

  async function refresh() {
    linked = await invoke('spotify_linked');
    $('spotify-search').hidden = !linked;
    $('spotify-unlinked').hidden = linked;
    $('spotify-connect').hidden = linked;
    $('spotify-line').hidden = !linked;
  }

  function attach() {
    document.addEventListener('click', (event) => {
      const node = event.target.closest('.play-song');
      if (node) playSong(node.dataset.artist, node.dataset.track);
    });
    $('play-close').addEventListener('click', () => { $('play-bar').hidden = true; });
    $('to-sources').addEventListener('click', () => showPage('sources'));
    $('spotify-search').addEventListener('submit', async (event) => {
      event.preventDefault();
      $('results').replaceChildren(el('li', 'Searching…', { class: 'empty' }));
      try {
        renderResults(await invoke('search_spotify', { query: $('spotify-query').value }));
      } catch (error) {
        $('results').replaceChildren(el('li', String(error), { class: 'empty' }));
      }
    });
    $('spotify-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      $('spotify-error').textContent = 'Finish signing in on the Spotify page in your browser…';
      try {
        await invoke('connect_spotify', { clientId: $('spotify-client').value });
        $('spotify-error').textContent = '';
        $('spotify-client').value = '';
        await refresh();
      } catch (error) {
        $('spotify-error').textContent = String(error);
      }
    });
    $('spotify-disconnect').addEventListener('click', safely(async () => {
      await invoke('disconnect_spotify');
      await refresh();
    }));
    safely(refresh)();
  }

  return { attach, button };
})();
