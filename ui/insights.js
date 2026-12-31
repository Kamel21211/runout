'use strict';

// The Insights page. Helpers ($, el, num, mins, day, invoke, safely) come from app.js.
const Insights = (() => {
  const DAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  let picked = null;

  const hourName = (h) => `${String(h).padStart(2, '0')}:00`;
  const monthName = (key) => new Date(`${key}-01T12:00:00`).toLocaleDateString('en-GB', { month: 'short', year: 'numeric' });

  function renderMilestones(data) {
    const total = Math.floor(data.total_ms / 60000);
    const last = data.milestones.at(-1);
    const from = last ? last.minutes : 0;
    $('next-mark').textContent = `${num(data.next_milestone - total)} minutes to ${num(data.next_milestone)}.`;
    $('mark-progress').style.width = `${Math.max(0, Math.min(100, ((total - from) / (data.next_milestone - from)) * 100))}%`;
    $('marks').replaceChildren(...[...data.milestones].reverse().map((m) => {
      const item = el('li');
      item.append(el('b', num(m.minutes)), el('span', day(m.at)));
      return item;
    }));
  }

  function renderClock(grid) {
    const max = Math.max(1, ...grid.flat());
    let best = [0, 0];
    const cells = [el('span')];
    for (let h = 0; h < 24; h += 1) cells.push(el('span', h % 3 === 0 ? String(h) : '', { class: 'hour' }));
    grid.forEach((row, d) => {
      cells.push(el('span', DAYS[d]));
      row.forEach((ms, h) => {
        if (ms > grid[best[0]][best[1]]) best = [d, h];
        cells.push(el('i', undefined, { style: `--heat:${ms / max}`, title: `${DAYS[d]} ${hourName(h)}: ${num(mins(ms))} min` }));
      });
    });
    $('clock').replaceChildren(...cells);
    $('clock-line').textContent = grid[best[0]][best[1]]
      ? `You listen most on ${DAYS[best[0]]} around ${hourName(best[1])}.`
      : 'Nothing counted yet.';
  }

  function renderMonthSongs(list) {
    $('month-songs').replaceChildren(...list.map((m) => {
      const row = el('tr');
      const cells = [monthName(m.month), m.track, m.artist, `${num(m.plays)}×`];
      row.append(...cells.map((v) => el('td', v, { title: v })));
      const cell = el('td');
      cell.append(Play.button(m.artist, m.track));
      row.append(cell);
      return row;
    }));
  }

  function renderSide(id, side) {
    const head = el('h3', String(side.year));
    const line = el('p', `${num(mins(side.ms))} minutes · ${num(side.plays)} plays · ${num(side.artists)} artists`, { class: 'range-line' });
    const list = el('ol', undefined, { class: 'ranked' });
    list.append(...side.top.map((a) => {
      const item = el('li');
      const text = el('div');
      text.append(el('b', a.name, { title: a.name }));
      item.append(text, el('em', `${num(mins(a.ms))} min`));
      return item;
    }));
    $(id).replaceChildren(head, line, list);
  }

  function renderMovers(id, list) {
    $(id).replaceChildren(...list.map((m) => {
      const item = el('li');
      const text = el('div');
      text.append(el('b', m.name, { title: m.name }));
      item.append(text, el('em', `${num(mins(m.before_ms))} → ${num(mins(m.after_ms))} min`));
      return item;
    }));
    if (!list.length) $(id).replaceChildren(el('p', 'Nobody.', { class: 'empty' }));
  }

  async function renderComparison() {
    if (!picked) return;
    const [before, after] = picked;
    const c = await invoke('get_comparison', { before, after });
    renderSide('year-before', c.before);
    renderSide('year-after', c.after);
    renderMovers('rose', c.rose);
    renderMovers('dropped', c.dropped);
  }

  function renderPickers(years) {
    $('versus').hidden = years.length < 2;
    if (years.length < 2) return;
    if (!picked || !picked.every((y) => years.includes(y))) picked = years.slice(-2);
    ['pick-before', 'pick-after'].forEach((id, i) => {
      $(id).replaceChildren(...years.map((y) => el('option', String(y), { value: y })));
      $(id).value = String(picked[i]);
    });
  }

  async function refresh() {
    const data = await invoke('get_insights');
    renderMilestones(data);
    renderClock(data.clock);
    renderMonthSongs(data.month_songs);
    renderPickers(data.years);
    await renderComparison();
  }

  function attach() {
    for (const id of ['pick-before', 'pick-after']) {
      $(id).addEventListener('change', safely(() => {
        picked = [Number($('pick-before').value), Number($('pick-after').value)];
        return renderComparison();
      }));
    }
  }

  return { refresh, attach };
})();
