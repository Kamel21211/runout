// Plays a silent track with sample song details inside the test app, so Windows
// reports a media session. Prints the session's metadata once it is playing.
(async () => {
  const rate = 8000, seconds = 120, data = new Uint8Array(44 + rate * seconds).fill(128);
  const view = new DataView(data.buffer);
  const tag = (offset, text) => [...text].forEach((c, i) => data.set([c.charCodeAt(0)], offset + i));
  tag(0, 'RIFF'); view.setUint32(4, 36 + rate * seconds, true); tag(8, 'WAVEfmt ');
  view.setUint32(16, 16, true); view.setUint16(20, 1, true); view.setUint16(22, 1, true);
  view.setUint32(24, rate, true); view.setUint32(28, rate, true); view.setUint16(32, 1, true);
  view.setUint16(34, 8, true); tag(36, 'data'); view.setUint32(40, rate * seconds, true);
  const audio = new Audio(URL.createObjectURL(new Blob([data], { type: 'audio/wav' })));
  // Original placeholder art, so screenshots show a cover without copying a real one.
  const cover = document.createElement('canvas');
  cover.width = cover.height = 512;
  const art = cover.getContext('2d');
  art.fillStyle = '#14110f';
  art.fillRect(0, 0, 512, 512);
  [['#c8102e', 230], ['#f2efe6', 160], ['#ffb000', 90]].forEach(([color, radius]) => {
    art.fillStyle = color;
    art.beginPath();
    art.arc(336, 196, radius, 0, Math.PI * 2);
    art.fill();
  });
  art.fillStyle = '#14110f';
  art.fillRect(0, 372, 512, 140);
  art.fillStyle = '#f2efe6';
  art.font = '900 56px sans-serif';
  art.fillText('SAMPLE', 32, 462);
  const image = URL.createObjectURL(await new Promise((done) => cover.toBlob(done, 'image/png')));
  navigator.mediaSession.metadata = new MediaMetadata({ title: 'HUMBLE.', artist: 'Kendrick Lamar', album: 'DAMN.', artwork: [{ src: image, sizes: '512x512', type: 'image/png' }] });
  window.testAudio = audio;
  await audio.play();
  return 'playing';
})()
