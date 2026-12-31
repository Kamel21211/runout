'use strict';

// Runout's own title bar: the header drags the window and holds its buttons.
// macOS keeps its native bar, so nothing changes there.
(() => {
  if (navigator.userAgent.includes('Mac')) return;
  const win = window.__TAURI__.window.getCurrentWindow();
  const bar = document.getElementById('window-buttons');
  const interactive = 'button, a, input, select, label';
  bar.hidden = false;
  document.body.classList.add('frameless');

  // The header, or the empty space beside it on a wide screen.
  const onBar = (event) => !event.target.closest(interactive)
    && (event.target.closest('.top') || (event.target === document.body && event.clientY < 70));
  document.addEventListener('mousedown', (event) => {
    if (event.button !== 0 || !onBar(event)) return;
    if (event.detail === 2) win.toggleMaximize();
    else win.startDragging();
  });
  document.getElementById('win-min').addEventListener('click', () => win.minimize());
  document.getElementById('win-max').addEventListener('click', () => win.toggleMaximize());
  // Closing hides to the tray, as before.
  document.getElementById('win-close').addEventListener('click', () => win.close());
})();
