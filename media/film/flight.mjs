import { Path2D } from '@napi-rs/canvas';
import {
  field,
  wordmark,
  scope,
  sun,
  interceptor,
  logo,
  group,
  rect,
  path,
  circle,
  label,
  stripes,
  ivory,
  steel,
  cyan,
  night,
  red,
  ease,
  mix,
  clamp,
  TAU,
} from './art.mjs';

// All choreography uses seconds and a 1600 by 900 logical stage.
export const seconds = 36;
export const fps = 30;
export const arrive = (c, t, draw) => {
  const p = ease(t / 0.52);
  group(c, 0, 35 * (1 - p), 1, 0, p, draw);
};

export function chapter(c, number, title, heading, t, light = false) {
  const ink = light ? night : ivory;
  stripes(c, 90, 100, light ? '#dc243f' : red);
  label(c, number + '  /  ' + title, 174, 99, 27, ink, 'Mono', 'left', 3);
  wordmark(c, 1272, 75, 234);
  if (heading) arrive(c, t, () => label(c, heading, 90, 218, 81, ink, 'Condensed'));
}

export function title(c, t, end = false) {
  field(c);
  const start = ease(t / 0.92);
  const lift = end ? 0 : clamp((t - 2.82) / 0.65) ** 3;
  const x = 1208,
    y = 453;
  scope(c, x, y, 307 + 24 * start, t + end * 3);
  sun(c, x, y, 200 + 54 * start);
  if (end) {
    interceptor(c, x - (1 - start) * 970, y + (1 - start) * 1160 - 15 * t, 1.42, 0.68, t, 1.4);
  } else {
    interceptor(c, x, y + 720 * (1 - start) - lift * 940 - 12 * t, 1.45, 0, t, 1.5);
  }
  group(c, 100 + 76 * (1 - start), 450, 1, 0, 1, () => {
    circle(c, 46, -165, 53, ivory);
    c.drawImage(logo, 4, -207, 84, 84);
    label(c, 'PROJECT WINGMAN / AGENT FLEET', 124, -153, 28, steel, 'Mono', 'left', 3);
    const p = ease((t - 0.08) / 0.7);
    c.save();
    c.beginPath();
    c.rect(-8, -50, 785 * p, 110);
    c.clip();
    wordmark(c, -5, -43, 718);
    c.restore();
    arrive(c, t - 0.42, () =>
      label(c, end ? 'For the glory of mankind.' : 'Agentic Testing Framework', 0, 158, 54),
    );
    rect(c, 0, 216, 680, 2, '#9ccaff53');
    rect(c, 0, 215, 140 * ease((t - 0.7) / 0.72), 5, red);
    for (let i = 0; i < 10; i++) rect(c, 702 + 8 * i, 216 - (i % 2) * 7, 2, 8 + (i % 2) * 7, steel);
  });
}

// Dotted flight line and a packet travelling along a smooth two-leg route.
export function route(c, x1, y1, x2, y2, t, color = cyan) {
  const bend = (x2 - x1) * 0.5;
  const point = (p) => [
    mix(x1, x2, p) + 3 * p * (1 - p) * (1 - 2 * p) * (bend - (x2 - x1) / 3),
    mix(y1, y2, p * p * (3 - 2 * p)),
  ];
  const line = new Path2D();
  line.moveTo(x1, y1);
  line.bezierCurveTo(x1 + bend, y1, x2 - bend, y2, x2, y2);
  c.save();
  c.lineWidth = 2;
  c.setLineDash([7, 8]);
  c.strokeStyle = color + '66';
  c.stroke(line);
  c.restore();
  if (t < 0) return;
  for (let i = 0; i < 24; i++) {
    const p = ((t * 0.93) % 1) - 0.007 * i;
    if (p >= 0)
      circle(
        c,
        ...point(p),
        5.5 - i * 0.15,
        color +
          Math.round(246 * (1 - i / 24))
            .toString(16)
            .padStart(2, '0'),
      );
  }
  circle(c, ...point((t * 0.93) % 1), 6, ivory);
}

export function instrument(c, x, y, scale, t, draw) {
  group(c, x, y, scale, 0, 1, () => {
    circle(c, 0, 0, 139, '#0b182b');
    circle(c, 0, 0, 139, '#82cce870', 3);
    group(c, 0, 0, 1, t * 0.17, 1, () => {
      for (let i = 0; i < 60; i++) {
        c.rotate(TAU / 60);
        rect(c, -1.4, 151, 2.8, i % 5 ? 7 : 18, '#bbdbf990');
      }
    });
    draw();
  });
}

export function cue(c, t) {
  if (t < 3.5 || t > 31.5) return;
  const progress = (t - 3.5) / 28;
  const x = 90 + 1420 * progress;
  rect(c, 90, 824, 1420, 2, '#a6c9eb5c');
  rect(c, 90, 824, 1420 * progress, 3, red);
  group(c, x, 825, 1, 0, 1, () => path(c, 'M-9 -8 12 0 -9 8 -4 0Z', red));
}
