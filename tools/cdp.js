// Drives the running app's WebView for visual checks.
// Usage: node cdp.js eval "<js>" | shot <file.png> [width height] [full]
const fs = require('fs');

async function main() {
  const [command, argument, width, height, full] = process.argv.slice(2);
  const targets = await (await fetch('http://127.0.0.1:9333/json')).json();
  const page = targets.find((t) => t.type === 'page');
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve) => socket.addEventListener('open', resolve));
  let id = 0;
  const waiting = new Map();
  socket.addEventListener('message', (event) => {
    const message = JSON.parse(event.data);
    waiting.get(message.id)?.(message);
  });
  const send = (method, params = {}) => new Promise((resolve) => {
    id += 1;
    waiting.set(id, resolve);
    socket.send(JSON.stringify({ id, method, params }));
  });

  if (command === 'bypass') {
    await send('Page.enable');
    await send('Page.setBypassCSP', { enabled: true });
    await send('Page.reload');
    console.log('reloaded without CSP');
  } else if (command === 'play') {
    const reply = await send('Runtime.evaluate', { expression: fs.readFileSync(argument, 'utf8'), awaitPromise: true, returnByValue: true, userGesture: true });
    console.log(JSON.stringify(reply.result.exceptionDetails?.exception?.description ?? reply.result.result.value));
  } else if (command === 'eval') {
    const reply = await send('Runtime.evaluate', { expression: argument, awaitPromise: true, returnByValue: true });
    console.log(JSON.stringify(reply.result.exceptionDetails?.exception?.description ?? reply.result.result.value));
  } else {
    if (width) {
      await send('Emulation.setDeviceMetricsOverride', { width: Number(width), height: Number(height), deviceScaleFactor: 1, mobile: false });
      await send('Runtime.evaluate', { expression: "window.dispatchEvent(new Event('resize'))" });
      await new Promise((resolve) => setTimeout(resolve, 1200));
    }
    const shot = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: full === 'full' });
    fs.writeFileSync(argument, Buffer.from(shot.result.data, 'base64'));
    console.log('saved', argument);
  }
  socket.close();
}

main().catch((error) => { console.error(String(error)); process.exit(1); });
