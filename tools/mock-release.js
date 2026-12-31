// A stand-in GitHub release for testing in-app updates.
// Usage: node mock-release.js <new-Runout-portable.zip>   then start a test build with
// RUNOUT_UPDATE_URL=http://127.0.0.1:8797/latest (add BAD_SUM=1 to serve a wrong checksum).
const crypto = require('crypto');
const fs = require('fs');
const http = require('http');

const PORT = 8797;
const ZIP = 'Runout-windows-x64-portable.zip';
const SUMS = 'SHA256-windows-x64.txt';

const zip = fs.readFileSync(process.argv[2]);
const hash = process.env.BAD_SUM ? '0'.repeat(64) : crypto.createHash('sha256').update(zip).digest('hex');
const asset = (name) => ({ name, browser_download_url: `http://127.0.0.1:${PORT}/${name}` });
const routes = {
  '/latest': () => JSON.stringify({ tag_name: 'v9.9.9', assets: [asset(ZIP), asset(SUMS)] }),
  [`/${ZIP}`]: () => zip,
  [`/${SUMS}`]: () => `${hash} *${ZIP}\n`,
};

http.createServer((request, response) => {
  const route = routes[request.url];
  console.log(request.url, request.headers['user-agent']);
  response.writeHead(route ? 200 : 404);
  response.end(route ? route() : 'not found');
}).listen(PORT, '127.0.0.1', () => console.log(`release on ${PORT}`));
