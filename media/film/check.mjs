import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { output, surface } from './art.mjs';
import { fps, seconds } from './flight.mjs';
import { draw } from './scenes.mjs';

const movie = process.argv[2] ?? fileURLToPath(output('airstrike.mp4'));
const metadata = JSON.parse(execFileSync('ffprobe', ['-v', 'error', '-show_streams', '-of', 'json', movie]));
assert.equal(metadata.streams.length, 2, 'Expected one video and one audio stream');
const [video, audio] = metadata.streams;
assert.equal(video.codec_name, 'h264');
assert.equal(video.pix_fmt, 'yuv420p');
assert.equal(video.width, 1920);
assert.equal(video.height, 1080);
assert.equal(video.avg_frame_rate, fps + '/1');
assert.equal(+video.nb_frames, seconds * fps);
assert.equal(audio.codec_name, 'aac');
assert.equal(audio.channels, 2);
for (const track of [video, audio]) assert.equal(+track.duration, seconds);
const bytes = readFileSync(movie);
assert(bytes.indexOf('moov') > 0 && bytes.indexOf('moov') < bytes.indexOf('mdat'), 'Expected a fast-start MP4');

// Decode the entire movie. Compare small RGB samples with live animation
// frames, allowing for compression, font hinting and chroma subsampling.
const step = 45,
  width = 320,
  pixels = (width * width * 9) / 16;
const samples = execFileSync(
  'ffmpeg',
  [
    '-v',
    'error',
    '-xerror',
    '-nostdin',
    '-i',
    movie,
    '-map',
    '0:a',
    '-f',
    'null',
    '-',
    '-map',
    '0:v',
    '-vf',
    'select=not(mod(n\\,' + step + ')),scale=320:180',
    '-fps_mode',
    'vfr',
    '-pix_fmt',
    'rgb24',
    '-f',
    'rawvideo',
    'pipe:1',
  ],
  { maxBuffer: 8 * 1024 * 1024 },
);
const count = Math.ceil((fps * seconds) / step);
assert.equal(samples.length, count * pixels * 3);
const c = surface(width);
for (let i = 0; i < count; i++) {
  draw(c, i * step);
  const frame = c.canvas.data();
  let total = 0;
  for (let j = 0; j < pixels; j++)
    for (let k = 0; k < 3; k++) total += Math.abs(frame[j * 4 + k] - samples[(i * pixels + j) * 3 + k]);
  const error = total / (pixels * 3);
  assert(error < 10, 'Mismatch at frame ' + i * step + ' with mean error ' + error.toFixed(2));
}
console.log('Verified ' + video.nb_frames + ' frames, stereo audio and ' + count + ' storyboard samples.');
