// Draws the app icon (the listening strip) and writes icon.png + icon.ico.
const fs = require('fs'), zlib = require('zlib'), path = require('path');
const S = 256;
const BLUE = [31, 43, 196], BONE = [242, 239, 230], ORANGE = [255, 91, 46];
const rows = [
  [[28, 70, BONE], [112, 36, BONE], [164, 64, BONE]],
  [[52, 112, BONE], [180, 30, ORANGE]],
  [[28, 30, BONE], [74, 90, ORANGE], [180, 48, BONE]],
  [[96, 132, BONE]],
];
const raw = Buffer.alloc((S * 4 + 1) * S);
for (let y = 0; y < S; y++) for (let x = 0; x < S; x++) {
  let c = BLUE;
  rows.forEach((segs, i) => {
    const top = 40 + i * 48;
    if (y >= top && y < top + 32) for (const [sx, w, col] of segs) if (x >= sx && x < sx + w) c = col;
  });
  raw.set([...c, 255], y * (S * 4 + 1) + 1 + x * 4);
}
const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc = (b) => (b.reduce((c, v) => crcTable[(c ^ v) & 255] ^ (c >>> 8), 0xffffffff) ^ 0xffffffff) >>> 0;
const chunk = (type, data) => {
  const body = Buffer.concat([Buffer.from(type), data]);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length, 0); body.copy(out, 4); out.writeUInt32BE(crc(body), body.length + 4);
  return out;
};
const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(S, 0); ihdr.writeUInt32BE(S, 4); ihdr.set([8, 6, 0, 0, 0], 8);
const png = Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
const head = Buffer.alloc(22);
head.writeUInt16LE(1, 2); head.writeUInt16LE(1, 4); head.writeUInt16LE(1, 10); head.writeUInt16LE(32, 12);
head.writeUInt32LE(png.length, 14); head.writeUInt32LE(22, 18);
const dir = path.join(__dirname, '..', 'src-tauri', 'icons');
fs.writeFileSync(path.join(dir, 'icon.png'), png);
fs.writeFileSync(path.join(dir, 'icon.ico'), Buffer.concat([head, png]));
