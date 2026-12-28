import {
  field,
  group,
  label,
  path,
  rect,
  circle,
  scope,
  ivory,
  steel,
  green,
  blue,
  amber,
  red,
  night,
  ease,
  mix,
  clamp,
  TAU,
} from './art.mjs';
import { chapter, arrive } from './flight.mjs';

const lights = { Pass: green, Running: blue, 'Not run': ivory, Blocked: amber, Fail: red };
function light(c, x, y, r, state, t) {
  group(c, x, y, r / 26, 0, 1, () => {
    if (state === 'Not run') return circle(c, 0, 0, 22, ivory, 5);
    circle(c, 0, 0, 26, lights[state]);
    if (state === 'Running') {
      path(c, 'M-7 -13L13 0L-7 13Z', night);
      c.beginPath();
      c.arc(0, 0, 32, t * 5, t * 5 + TAU * 0.24);
      c.lineWidth = 3;
      c.strokeStyle = blue;
      c.stroke();
    }
    if (state === 'Blocked') path(c, 'M-3 -15h6v18h-6Z M-3 8h6v6h-6Z', night);
    if (state === 'Pass') path(c, 'M-13 0L-4 9 13 -10', night, 6);
    if (state === 'Fail') path(c, 'M-11 -11L11 11M-11 11L11 -11', night, 6);
  });
}

// The camera travels into one viewer check. Its position and scale at the
// cut match the inspection dial in the next shot.
const focus = [594, 514],
  dial = [300, 468],
  radius = 90;
const roles = ['Owner', 'Viewer', 'Editor', 'Guest'];
const actions = ['Save', 'Reopen', 'Share', 'Export'];
const outcomes = [
  ['Pass', 'Pass', 'Pass', 'Running'],
  ['Pass', 'Fail', 'Blocked', 'Not run'],
  ['Pass', 'Pass', 'Running', 'Not run'],
  ['Pass', 'Pass', 'Blocked', 'Not run'],
];
function state(row, col, t) {
  const final = outcomes[row][col];
  const start = 0.34 + row * 0.2 + col * 0.43;
  const end = final === 'Fail' ? 3.42 : start + 0.62;
  return t < start || final === 'Not run' ? 'Not run' : t < end ? 'Running' : final;
}

export function matrix(c, t, preview) {
  const advance = clamp((t - 5.07) / 0.93);
  const p = advance * advance * (3 - 2 * advance);
  const lock = ease((t - 3.46) / 0.48);
  const scale = mix(1, radius / 26, p);
  const x = mix(focus[0], dial[0], p),
    y = mix(focus[1], dial[1], p);
  // Keep the light still and shorten the dissolve at preview size. A gradual
  // change across the entire grid leaves visible trails between WebP frames.
  const opacity = 1 - (preview ? ease((p - 0.78) / 0.22) : p);
  field(c, preview ? 300 : mix(830, 300, p), 468);
  group(c, 0, 0, 1, 0, 1 - ease((t - 4.9) / 0.27), () => {
    chapter(c, '04', 'RESULT MATRIX   /   EXAMPLE RUN', 'Find the failing check.', t);
    for (const [i, name] of Object.keys(lights).entries()) {
      const h = 331 + i * 97;
      arrive(c, t - 0.18 - i * 0.16, () => {
        light(c, 1176, h, 25, name, t);
        label(c, name, 1235, h + 13, 40);
      });
    }
  });
  group(c, x, y, scale, 0, opacity, () => {
    c.translate(-focus[0], -focus[1]);
    rect(c, 90, 285, 930, 474, '#0b172beb');
    rect(c, 90, 285, 930, 82, '#26405f');
    group(c, 0, 0, 1, 0, lock, () => {
      rect(c, 90, 465, 930, 98, '#ff526119');
      rect(c, 513, 285, 162, 474, '#ff526119');
    });
    label(c, 'Role', 130, 339, 35, steel);
    for (const [col, name] of actions.entries()) {
      const xx = 432 + col * 162;
      rect(c, xx - 81, 285, 2, 474, '#85a3c73c');
      label(c, name, xx, 339, 34, col === 1 && lock ? red : ivory, 'Sans', 'center');
    }
    for (const [row, role] of roles.entries()) {
      const yy = 416 + 98 * row;
      rect(c, 90, yy - 49, 930, 2, '#85a3c73c');
      label(c, role, 130, yy + 13, 40, row === 1 && lock ? red : ivory);
      for (let col = 0; col < 4; col++)
        if (row !== 1 || col !== 1) light(c, 432 + 162 * col, yy, 26, state(row, col, t), t);
    }
    const span = mix(1.63, 1, lock);
    group(c, focus[0], focus[1], span, 0, lock, () => {
      for (let i = 0; i < 4; i++)
        group(c, 0, 0, 1, (i * TAU) / 4, 1, () => path(c, 'M-44 -22V-44H-22', red, 4));
    });
  });
  group(c, x, y, 1, 0, p, () => scope(c, 0, 0, 158, t - 6));
  light(c, x, y, 26 * scale, state(1, 1, t), t);
}

export function evidence(c, t) {
  field(c, 300, 468);
  chapter(c, '05', 'TEST EVIDENCE   /   VIEWER', 'Inspect the failed check.', t);
  scope(c, ...dial, 158, t);
  light(c, ...dial, radius, 'Fail', t);
  for (let i = 0; i < 2; i++) {
    const y = 324 + 166 * i;
    const color = i ? red : green;
    arrive(c, t - 0.23 - i * 1.18, () => {
      light(c, 605, y, 24, i ? 'Fail' : 'Pass', t);
      label(c, i ? 'REOPEN  /  FAIL' : 'SAVE  /  PASS', 662, y + 11, 31, color, 'Mono', 'left', 2);
      label(c, i ? 'Expected v1. Found v2.' : '“Permission denied”', 662, y + 89, 60);
    });
  }
  rect(c, 90, 686, 1420 * ease((t - 2.23) / 0.48), 2, '#8da3c27a');
  arrive(c, t - 2.63, () =>
    label(c, 'The app said no. The file still changed.', 800, 777, 64, ivory, 'Sans', 'center'),
  );
}
