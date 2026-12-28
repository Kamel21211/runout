// Test stand-in for ListenBrainz with invented data. Only used with a separate RUNOUT_HOME.
// HISTORY sets the number of listens. Some requests fail on purpose.
const http = require('http');

// Sample data for screenshots and tests: real artists, randomly generated listening.
const LIBRARY = [
  ['Kendrick Lamar', 'DAMN.', ['HUMBLE.', 'DNA.', 'LOVE.', 'ELEMENT.']],
  ['Post Malone', 'Hollywood\'s Bleeding', ['Circles', 'Wow.', 'Goodbyes', 'Sunflower']],
  ['Drake', 'Take Care', ['Marvins Room', 'Headlines', 'Over My Dead Body', 'Take Care']],
  ['The Weeknd', 'After Hours', ['Blinding Lights', 'Save Your Tears', 'In Your Eyes', 'Heartless']],
  ['Billie Eilish', 'HIT ME HARD AND SOFT', ['LUNCH', 'BIRDS OF A FEATHER', 'CHIHIRO', 'WILDFLOWER']],
  ['Travis Scott', 'ASTROWORLD', ['SICKO MODE', 'STARGAZING', 'CAN\'T SAY', 'YOSEMITE']],
  ['Dua Lipa', 'Future Nostalgia', ['Levitating', 'Physical', 'Don\'t Start Now', 'Break My Heart']],
  ['SZA', 'SOS', ['Kill Bill', 'Snooze', 'Good Days', 'Nobody Gets Me']],
  ['J. Cole', '2014 Forest Hills Drive', ['No Role Modelz', 'Wet Dreamz', 'G.O.M.D.', 'Love Yourz']],
  ['Olivia Rodrigo', 'SOUR', ['drivers license', 'deja vu', 'good 4 u', 'traitor']],
  ['Tyler, The Creator', 'IGOR', ['EARFQUAKE', 'NEW MAGIC WAND', 'I THINK', 'RUNNING OUT OF TIME']],
  ['Ariana Grande', 'thank u, next', ['7 rings', 'needy', 'NASA', 'bloodline']],
];
let seed = 7;
const rand = (n) => { seed = (seed * 48271) % 2147483647; return seed % n; };

const history = [];
let at = Math.floor(Date.now() / 1000) - 3600;
while (history.length < Number(process.env.HISTORY || 3500)) {
  const [artist, album, songs] = LIBRARY[Math.min(rand(12), rand(12))];
  const session = 3 + rand(14);
  for (let i = 0; i < session; i += 1) {
    const length = 150 + rand(120);
    history.push({
      listened_at: at,
      track_metadata: {
        track_name: songs[rand(songs.length)],
        artist_name: artist,
        release_name: album,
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
  // Stand-in for Last.fm: the same invented history, offset so it mostly overlaps.
  if (url.pathname === '/2.0/') {
    const to = Number(url.searchParams.get('to'));
    const track = history.filter((l) => l.listened_at < to).slice(0, 200).map((l) => ({
      name: l.track_metadata.track_name,
      artist: { '#text': l.track_metadata.artist_name },
      album: { '#text': l.track_metadata.release_name },
      date: { uts: String(l.listened_at - 200) },
    }));
    return reply(200, { recenttracks: { track } });
  }
  calls += 1;
  if (calls === 3) return reply(200, '<!DOCTYPE html><title>Verifying your browser</title>', 'text/html');
  if (calls === 5) return reply(429, { code: 429, error: 'Too many requests' });
  if (url.pathname.endsWith('/listen-count')) return reply(200, { payload: { count: history.length } });
  if (url.pathname.endsWith('/playing-now')) {
    return reply(200, { payload: { listens: [{ track_metadata: { track_name: 'Blinding Lights', artist_name: 'The Weeknd' } }] } });
  }
  const before = Number(url.searchParams.get('max_ts'));
  const count = Number(url.searchParams.get('count'));
  const listens = history.filter((l) => l.listened_at < before).slice(0, count);
  console.log('page', listens.length, 'before', before);
  return reply(200, { payload: { listens } });
}).listen(8765, '127.0.0.1', () => console.log('mock ready'));
