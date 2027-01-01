// A stand-in for Spotify's sign-in and Web API, for testing playing from Runout.
// Start a test build with RUNOUT_SPOTIFY_URL=http://127.0.0.1:8796
const http = require('http');

const PORT = 8796;
const song = { uri: 'spotify:track:4uLU6hMCjMI75M1A2tKUQC', name: 'HUMBLE.', artists: [{ name: 'Kendrick Lamar' }], album: { name: 'DAMN.' } };
let played = 0;

http.createServer((request, response) => {
  const url = new URL(request.url, `http://127.0.0.1:${PORT}`);
  let body = '';
  request.on('data', (chunk) => { body += chunk; });
  request.on('end', () => {
    console.log(request.method, url.pathname, url.searchParams.get('device_id') ?? '', request.method === 'PUT' ? body : '');
    const send = (status, value) => { response.writeHead(status, { 'Content-Type': 'application/json' }); response.end(value ? JSON.stringify(value) : ''); };
    if (url.pathname === '/authorize') {
      const back = `${url.searchParams.get('redirect_uri')}?code=testcode&state=${url.searchParams.get('state')}`;
      response.writeHead(302, { Location: back });
      response.end();
    } else if (url.pathname === '/api/token') send(200, { access_token: 'test-access', refresh_token: 'test-refresh', expires_in: 3600, scope: 'user-modify-playback-state user-read-playback-state user-read-recently-played' });
    else if (url.pathname === '/v1/me/player/recently-played') send(200, { items: [{ played_at: new Date(Date.now() - 600000).toISOString(), track: { ...song, duration_ms: 177000 } }] });
    else if (url.pathname === '/v1/search') send(200, { tracks: { items: [song] } });
    else if (url.pathname === '/v1/me/player/devices') send(200, { devices: [{ id: 'test-pc', type: 'Computer', is_active: false, is_restricted: false }] });
    // The first try has no active device, as after a fresh start.
    else if (url.pathname === '/v1/me/player/play') send(played++ === 0 ? 404 : 204);
    else send(404);
  });
}).listen(PORT, '127.0.0.1', () => console.log(`spotify on ${PORT}`));
