// Plays a silent track with fake song details inside the test app, so Windows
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
  navigator.mediaSession.metadata = new MediaMetadata({ title: 'Amber Satellite', artist: 'Night Ferry', album: 'Quiet Tides LP' });
  window.testAudio = audio;
  await audio.play();
  return 'playing';
})()
