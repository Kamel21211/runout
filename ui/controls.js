'use strict';

// Player buttons shared by the Now page and the mini player.
const PlayerControls = (() => {
  const ICONS = {
    shuffle: 'M14 4h6v6l-2.3-2.3-12 12-1.4-1.4 12-12zM4.3 5.7l1.4-1.4 5 5-1.4 1.4zM14 20l2.3-2.3-3-3 1.4-1.4 3 3L20 14v6z',
    previous: 'M6 5h2v14H6zM19 5v14L9 12z',
    play: 'M8 5l11 7-11 7z',
    pause: 'M7 5h4v14H7zM13 5h4v14h-4z',
    next: 'M16 5h2v14h-2zM5 5l10 7-10 7z',
    repeat: 'M7 7h10v3l4-4-4-4v3H5v6h2zM17 17H7v-3l-4 4 4 4v-3h12v-6h-2z',
  };
  const icon = (name) => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${ICONS[name]}"/></svg>`;
  const REPEAT_LABEL = { off: 'Repeat is off', all: 'Repeating all', one: 'Repeating this song' };

  function attach(box, bar, onError) {
    let now = null;
    const send = (action, to) => window.__TAURI__.core
      .invoke('control_player', { control: to === undefined ? { action } : { action, to } })
      .catch(onError);

    const button = (name, label, click) => {
      const node = document.createElement('button');
      node.type = 'button';
      node.innerHTML = icon(name);
      node.title = label;
      node.setAttribute('aria-label', label);
      node.addEventListener('click', click);
      box.append(node);
      return node;
    };

    // Off, all, one, off. Players without "one" skip it.
    const nextRepeat = () => {
      const { repeat, repeat_one: one } = now.controls;
      if (repeat === 'off') return 'all';
      return repeat === 'all' && one ? 'one' : 'off';
    };

    const shuffle = button('shuffle', 'Shuffle', () => send('shuffle', !now.controls.shuffle));
    button('previous', 'Previous', () => send('previous'));
    const toggle = button('play', 'Play', () => send('toggle'));
    button('next', 'Next', () => send('next'));
    const repeat = button('repeat', 'Repeat', () => send('repeat', nextRepeat()));

    bar.addEventListener('click', (event) => {
      if (!now?.controls.seek || !now.duration_ms) return;
      const { left, width } = bar.getBoundingClientRect();
      const share = Math.min(1, Math.max(0, (event.clientX - left) / width));
      send('seek', Math.round(share * now.duration_ms));
    });

    let shownPlaying = null;
    let shownRepeat = null;

    return {
      show(state) {
        now = state;
        box.hidden = !state.track;
        bar.classList.toggle('seekable', Boolean(state.track && state.controls.seek));
        if (state.playing !== shownPlaying) {
          shownPlaying = state.playing;
          toggle.innerHTML = icon(state.playing ? 'pause' : 'play');
          toggle.title = state.playing ? 'Pause' : 'Play';
          toggle.setAttribute('aria-label', toggle.title);
        }
        const { shuffle: shuffled, repeat: mode } = state.controls;
        shuffle.disabled = shuffled === null;
        shuffle.setAttribute('aria-pressed', String(shuffled === true));
        repeat.disabled = mode === null;
        repeat.setAttribute('aria-pressed', String(mode === 'all' || mode === 'one'));
        if (mode !== shownRepeat) {
          shownRepeat = mode;
          repeat.innerHTML = icon('repeat') + (mode === 'one' ? '<sup>1</sup>' : '');
          repeat.title = REPEAT_LABEL[mode] || 'Repeat';
          repeat.setAttribute('aria-label', repeat.title);
        }
      },
    };
  }

  return { attach };
})();
