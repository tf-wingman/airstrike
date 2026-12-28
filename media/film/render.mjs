import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { pipeline } from 'node:stream/promises';
import { output, surface } from './art.mjs';
import { fps, seconds } from './flight.mjs';
import { draw } from './scenes.mjs';
import { rate, score } from './score.mjs';

const preview = process.argv[2] === '--preview';
const filename = preview ? 'airstrike-preview.webp' : 'airstrike.mp4';
const destination = resolve(process.argv[preview ? 3 : 2] ?? fileURLToPath(output(filename)));
const frequency = preview ? 12 : fps;
const width = preview ? 640 : 1920;
const height = (width * 9) / 16;

async function* frames() {
  const c = surface(width);
  for (let frame = 0; frame < seconds * fps; frame += fps / frequency) {
    draw(c, frame, preview);
    // The canvas is reused as soon as the next frame is requested.
    yield Buffer.from(c.canvas.data());
  }
}

// Stream raw frames with backpressure and publish only a finished container.
const temp = mkdtempSync(join(dirname(destination), '.film-'));
try {
  const audio = join(temp, 'mix.f32');
  const movie = join(temp, filename);
  if (!preview) writeFileSync(audio, score());
  const codec = preview
    ? ['-c:v', 'libwebp_anim', '-pix_fmt', 'bgra', '-quality', '74', '-compression_level', '5', '-loop', '0']
    : [
        '-f',
        'f32le',
        '-ar',
        String(rate),
        '-ac',
        '2',
        '-i',
        audio,
        '-threads',
        '5',
        '-c:v',
        'libx264',
        '-preset',
        'medium',
        '-crf',
        '17',
        '-pix_fmt',
        'yuv420p',
        '-vf',
        'scale=out_color_matrix=bt709',
        '-colorspace',
        'bt709',
        '-color_primaries',
        'bt709',
        '-color_trc',
        'bt709',
        '-c:a',
        'aac',
        '-b:a',
        '144k',
        '-movflags',
        '+faststart',
        '-metadata',
        'title=AirStrike — Agentic Testing Framework',
        '-metadata',
        'artist=Project Wingman',
      ];
  const encoder = spawn(
    'ffmpeg',
    [
      '-loglevel',
      'error',
      '-nostdin',
      '-f',
      'rawvideo',
      '-pix_fmt',
      'rgba',
      '-s',
      width + 'x' + height,
      '-r',
      String(frequency),
      '-i',
      'pipe:0',
      ...codec,
      movie,
    ],
    { stdio: ['pipe', 'ignore', 'inherit'] },
  );
  const [[code]] = await Promise.all([once(encoder, 'close'), pipeline(frames(), encoder.stdin)]);
  if (code !== 0) throw Error('FFmpeg exited with status ' + code);
  renameSync(movie, destination);
} finally {
  rmSync(temp, { recursive: true, force: true });
}
