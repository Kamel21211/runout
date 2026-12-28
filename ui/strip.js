// The listening strip: one row per day, midnight to midnight, one block per play.
'use strict';

const Strip = (() => {
  const LABEL_W = 92;
  const AXIS_H = 22;
  const ROW_H = { 14: 28, 60: 11, 365: 3 };
  const FALLBACK = ['#f2efe6', '#ffd23f', '#ff8a5c', '#ff9ecf', '#7ce8c4', '#8fd6ff'];
  let hits = [];
  let lastRows = [];

  const hash = (text) => [...text].reduce((h, c) => (h * 31 + c.codePointAt(0)) >>> 0, 7);

  // Cover colours are lifted so dark sleeves stay visible on the blue field.
  function readable(hex) {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
    const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
    let h = 0;
    if (d) h = max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    const l = (max + min) / 2;
    const s = d ? d / (1 - Math.abs(2 * l - 1)) : 0;
    return `hsl(${h * 60} ${Math.min(100, s * 115)}% ${Math.max(66, l * 100)}%)`;
  }

  const colorOf = (seg) => (seg.color ? readable(seg.color) : FALLBACK[hash(seg.artist) % FALLBACK.length]);

  function label(date, days, index) {
    const d = new Date(`${date}T12:00:00`);
    if (days === 14) return index === 0 ? 'Today' : d.toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short' });
    if (days === 60) return d.getDay() === 1 ? d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' }) : '';
    return d.getDate() === 1 ? d.toLocaleDateString('en-GB', { month: 'short', year: '2-digit' }) : '';
  }

  function draw(canvas, rows) {
    lastRows = rows;
    const days = rows.length;
    const rowH = ROW_H[days] || 11;
    const width = canvas.clientWidth;
    if (!width) return; // drawn when its page is opened
    const height = AXIS_H + days * rowH;
    const scale = window.devicePixelRatio || 1;
    canvas.width = width * scale;
    canvas.height = height * scale;
    canvas.style.height = `${height}px`;
    const ctx = canvas.getContext('2d');
    ctx.scale(scale, scale);
    ctx.font = '10px Azeret, monospace';
    ctx.textBaseline = 'middle';
    const plot = width - LABEL_W;
    const x = (minute) => LABEL_W + (minute / 1440) * plot;

    for (let hour = 0; hour <= 24; hour += 3) {
      ctx.fillStyle = 'rgba(242,239,230,.2)';
      ctx.fillRect(Math.min(x(hour * 60), width - 1), AXIS_H - 6, 1, height);
      ctx.fillStyle = '#b4bcff';
      ctx.textAlign = hour === 0 ? 'left' : hour === 24 ? 'right' : 'center';
      ctx.fillText(`${String(hour % 24).padStart(2, '0')}:00`, x(hour * 60), 8);
    }

    hits = [];
    rows.forEach((row, index) => {
      const top = AXIS_H + index * rowH;
      const barH = Math.max(2, rowH - (days === 14 ? 8 : days === 60 ? 3 : 1));
      ctx.textAlign = 'left';
      ctx.fillStyle = index === 0 ? '#f2efe6' : '#b4bcff';
      ctx.fillText(label(row.date, days, index), 0, top + barH / 2);
      ctx.fillStyle = 'rgba(13,18,96,.4)';
      ctx.fillRect(LABEL_W, top, plot, barH);
      for (const seg of row.segments) {
        const left = x(seg.start);
        const w = Math.max(1.5, (seg.length / 1440) * plot - (days === 14 ? 0.5 : 0));
        ctx.fillStyle = colorOf(seg);
        ctx.fillRect(left, top, w, barH);
        hits.push({ left, top, w: Math.max(w, 4), h: barH, seg, date: row.date });
      }
    });

    const now = new Date();
    const nowX = x(now.getHours() * 60 + now.getMinutes());
    ctx.fillStyle = '#ff5b2e';
    ctx.fillRect(nowX - 1, AXIS_H - 6, 2, rowH + 4);
  }

  function attachTip(canvas, tip) {
    canvas.addEventListener('mousemove', (event) => {
      const box = canvas.getBoundingClientRect();
      const px = event.clientX - box.left, py = event.clientY - box.top;
      const hit = hits.find((h) => px >= h.left && px <= h.left + h.w && py >= h.top && py <= h.top + h.h);
      tip.hidden = !hit;
      if (!hit) return;
      const minute = Math.floor(hit.seg.start);
      const time = `${String(Math.floor(minute / 60)).padStart(2, '0')}:${String(minute % 60).padStart(2, '0')}`;
      tip.textContent = `${hit.date} ${time} · ${hit.seg.track} · ${hit.seg.artist}`;
      tip.style.left = `${Math.max(0, Math.min(px + 12, box.width - 320))}px`;
      tip.style.top = `${py + 14}px`;
    });
    canvas.addEventListener('mouseleave', () => { tip.hidden = true; });
    window.addEventListener('resize', () => draw(canvas, lastRows));
  }

  return { draw, attachTip };
})();
