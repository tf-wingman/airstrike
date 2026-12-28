import { group, path, red } from './art.mjs';
import { title, cue, fps, seconds } from './flight.mjs';
import { plan, hosts, methods } from './plan.mjs';
import { matrix, evidence } from './results.mjs';

const chapters = [
  [0, (c, t) => title(c, t)],
  [3.5, plan],
  [9, hosts],
  [14, methods],
  [19, matrix],
  [25, evidence],
  [31.5, (c, t) => title(c, t, true)],
];

// The matrix and evidence share an uninterrupted camera movement. Other
// scene pairs overlap for a brief sweep along the interceptor wing angle.
export function draw(c, frame, preview = false) {
  const t = frame / fps;
  if (t < 0 || t >= seconds) throw Error('Frame outside the film');
  const current = chapters.findLastIndex(([start]) => start <= t);
  const [start, scene] = chapters[current];
  const local = t - start;
  if (current > 0 && scene !== evidence && local < 0.36) {
    const [prior, previous] = chapters[current - 1];
    previous(c, t - prior, preview);
    const p = local / 0.36;
    const edge = -65 + 1970 * p * p * (3 - 2 * p);
    c.save();
    c.beginPath();
    c.moveTo(0, 0);
    c.lineTo(edge, 0);
    c.lineTo(edge - 230, 900);
    c.lineTo(0, 900);
    c.clip();
    scene(c, local, preview);
    c.restore();
    group(c, edge, 0, 1, 0, 1, () => {
      path(c, 'M0 0H30L-200 900H-230Z', red);
      path(c, 'M40 0H53L-177 900H-190Z', red);
    });
  } else scene(c, local, preview);
  cue(c, t);
}
