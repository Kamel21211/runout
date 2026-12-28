// Test stand-in for ListenBrainz with invented data. Only used with a separate RUNOUT_HOME.
// HISTORY sets the number of listens. Some requests fail on purpose.
const http = require('http');

const ARTISTS = ['Paper Comet', 'Night Ferry', 'The Lantern Year', 'Copper Orchard', 'Saint Meridian', 'Low Tide Radio', 'Vera Holloway', 'The Glasshouses', 'Juniper Static', 'Marlow & Finch', 'Halftone', 'Desert Switchboard'];
const FIRST = ['Slow', 'Silver', 'Paper', 'Northern', 'Quiet', 'Amber', 'Electric', 'Hollow', 'Summer', 'Midnight'];
const SECOND = ['Harbour', 'Signal', 'Arcade', 'Weather', 'Letters', 'Motel', 'Garden', 'Satellite', 'Tides', 'Windows'];
let seed = 7;
const rand = (n) => { seed = (seed * 48271) % 2147483647; return seed % n; };

const history = [];
let at = Math.floor(Date.now() / 1000) - 3600;
while (history.length < Number(process.env.HISTORY || 3500)) {
  const artist = ARTISTS[Math.min(rand(12), rand(12))];
  const album = 1 + rand(3);
  const session = 3 + rand(14);
  for (let i = 0; i < session; i += 1) {
    const length = 150 + rand(120);
    history.push({
      listened_at: at,
      track_metadata: {
        track_name: `${FIRST[rand(10)]} ${SECOND[(ARTISTS.indexOf(artist) + rand(4)) % 10]}`,
        artist_name: artist,
        release_name: `${FIRST[(ARTISTS.indexOf(artist) + album) % 10]} ${SECOND[(album * 3 + ARTISTS.indexOf(artist)) % 10]} ${['EP', 'Sessions', 'LP'][album - 1]}`,
        additional_info: { artist_names: [artist], duration_ms: length * 1000, music_service: 'spotify.com', submission_client: 'listenbrainz' },
      },
    });
    at -= rand(10) === 0 ? 20 : length;
  }
  at -= 3600 * (2 + rand(14));
}

let calls = 0;
http.createServer((request, response) => {
  const url = new URL(request.url, 'http://localhost');
  const reply = (status, body, type = 'application/json') => {
    response.writeHead(status, { 'content-type': type });
    response.end(typeof body === 'string' ? body : JSON.stringify(body));
  };
  if (url.pathname === '/1/validate-token') {
    const good = request.headers.authorization === 'Token 11111111-2222-3333-4444-555555555555';
    reply(200, good ? { valid: true, user_name: 'demo listener' } : { valid: false });
    return;
  }
  calls += 1;
  if (calls === 3) return reply(200, '<!DOCTYPE html><title>Verifying your browser</title>', 'text/html');
  if (calls === 5) return reply(429, { code: 429, error: 'Too many requests' });
  if (url.pathname.endsWith('/listen-count')) return reply(200, { payload: { count: history.length } });
  if (url.pathname.endsWith('/playing-now')) {
    return reply(200, { payload: { listens: [{ track_metadata: { track_name: 'Northern Signal', artist_name: 'Paper Comet' } }] } });
  }
  const before = Number(url.searchParams.get('max_ts'));
  const count = Number(url.searchParams.get('count'));
  const listens = history.filter((l) => l.listened_at < before).slice(0, count);
  console.log('page', listens.length, 'before', before);
  return reply(200, { payload: { listens } });
}).listen(8765, '127.0.0.1', () => console.log('mock ready'));
