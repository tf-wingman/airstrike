import {
  field,
  group,
  label,
  path,
  rect,
  circle,
  ivory,
  steel,
  cyan,
  red,
  night,
  green,
  ease,
  TAU,
} from './art.mjs';
import { chapter, arrive, route, instrument } from './flight.mjs';

export function plan(c, t) {
  field(c, 1250, 590);
  chapter(c, '01', 'TARGET   /   DOCUMENT EDITOR', 'Define one rule.', t);
  arrive(c, t + 0.1, () => {
    group(c, 90, 335, 1, 0, 1, () => {
      circle(c, 28, 1, 35, ivory);
      circle(c, 28, -9, 10, night);
      path(c, 'M9 19Q9 -2 28 0Q47 -2 47 19Z', night);
      label(c, 'YOU', 90, 12, 31, steel, 'Mono', 'left', 3);
    });
    label(c, 'Viewers cannot', 90, 487, 78);
    label(c, 'change a file.', 90, 579, 78);
  });
  group(c, 0, 0, 1, 0, ease((t - 0.75) / 0.4), () => route(c, 706, 452, 855, 452, t - 0.8));
  const p = ease((t - 1.1) / 0.65);
  group(c, 1174, 492, p, -0.08 * (1 - p), p, () => {
    for (let i = 2; i >= 0; i--)
      group(c, 0, 0, 1, i * 0.055, 1, () => {
        path(c, 'M-314 -218H229L315 -132V218H-314Z', [ivory, '#7b9aba', '#486383'][i]);
      });
    path(c, 'M229 -218V-132H315Z', '#aec1da');
    label(c, 'AGENT', -238, -132, 27, '#34516f', 'Mono', 'left', 3);
    label(c, 'Spec Matrix', -238, -54, 64, night);
    for (let row = 0; row < 2; row++) {
      const y = 51 + 104 * row;
      rect(c, -238, y - 65, 480, 2, '#b6c3cd');
      arrive(c, t - 1.68 - row * 0.73, () => {
        label(c, row ? 'Reopen' : 'Save', -238, y, 37, night);
        path(c, 'M-80 ' + (y - 12) + 'h38m-14-14 14 14-14 14', '#607a92', 4);
        label(c, row ? 'Original file' : 'Refused', -12, y, 37, '#006e67');
      });
    }
  });
  arrive(c, t - 2.82, () => label(c, 'An agent turns that rule into tests.', 90, 751, 45, cyan));
}

function chip(c, x, y, color, caption, type, p) {
  group(c, x, y, 1, 0, p, () => {
    rect(c, 0, -55, 390, 110, '#0d1b31');
    path(c, 'M0 40V-55H372L390 -37V55H17Z', color + '91', 2);
    if (type === 'matrix') {
      for (let i = 0; i < 9; i++) rect(c, 32 + (i % 3) * 19, -25 + Math.floor(i / 3) * 19, 12, 12, color);
    } else {
      for (let i = -1; i <= 1; i++) {
        rect(c, 32, i * 19 - 8, 60, 14, color);
        rect(c, 39, i * 19 - 4, 7, 6, night);
      }
    }
    label(c, caption, 117, 12, 36);
  });
}

export function hosts(c, t) {
  field(c, 830, 470);
  chapter(c, '02', 'TEST EXECUTOR', 'Schedule tests on dedicated hosts.', t);
  for (let i = 0; i < 2; i++) {
    const y = 411 + i * 174;
    chip(
      c,
      90,
      y,
      cyan,
      i ? 'Resources' : 'Spec Matrix',
      i ? 'server' : 'matrix',
      ease((t - 0.08 - i * 0.18) / 0.4),
    );
    route(c, 480, y, 698, 498, t - 0.42 - i * 0.16);
  }
  for (let i = 0; i < 3; i++) {
    const y = 332 + i * 166;
    const phase = t - 1.36 - i * 0.18;
    group(c, 0, 0, 1, 0, ease((phase + 0.42) / 0.42), () => {
      route(c, 932, 498, 1120, y, phase, green);
      chip(c, 1120, y, phase > 0.94 ? green : steel, 'Host 0' + (i + 1), 'server', 1);
      for (let j = 0; j < 3; j++) circle(c, 1420 + j * 27, y, 8, phase > 0.98 + j * 0.28 ? green : '#476281');
    });
  }
  const p = ease((t - 0.4) / 0.52);
  instrument(c, 815, 498, 0.95 * p, t, () => {
    for (let i = 0; i < 3; i++) {
      const lift = (Math.sin(t * 4 + i * 1.17) + 1) * 5;
      group(c, 0, i * 25 - 40 - lift, 1, 0, 1, () => {
        path(c, 'M-54 0L0 -31L54 0L0 31Z', i === 2 ? ivory : cyan);
        path(c, 'M-54 0L0 -31L54 0L0 31Z', night, 5);
      });
    }
    label(c, 'EXECUTOR', 0, 80, 32, ivory, 'Mono', 'center', 2);
  });
  arrive(c, t - 1.47, () =>
    label(c, 'The executor matches each job to an available host.', 800, 776, 37, steel, 'Sans', 'center'),
  );
}

function constellation(c, t) {
  const nodes = [[0, 0]];
  for (let i = 0; i < 6; i++) {
    const a = (TAU * i) / 6 + t * 0.23;
    nodes.push([Math.cos(a) * 85, Math.sin(a) * 85]);
  }
  for (let i = 1; i < 7; i++) {
    const [x, y] = nodes[i];
    const [x2, y2] = nodes[(i % 6) + 1];
    path(c, 'M0 0L' + x + ' ' + y + 'L' + x2 + ' ' + y2, '#8ecee2', 3);
    circle(c, x, y, 10 + 4 * Math.sin(t * 5 + i), cyan);
  }
  circle(c, 0, 0, 19, ivory);
}

export function methods(c, t) {
  field(c, 1190, 440);
  const p = ease((t + 0.23) / 0.83);
  path(c, 'M0 0H' + 877 * p + 'L' + 708 * p + ' 900H0Z', ivory);
  chapter(c, '03', 'PROGRAMS', '', t, true);
  const left = ease((t - 0.1) / 0.45);
  group(c, 395, 338, left, 0, 1, () => {
    circle(c, 0, 0, 140, '#132d50');
    group(c, 0, 0, 1, t * 0.17, 1, () => {
      for (let i = 0; i < 60; i++) {
        c.rotate(TAU / 60);
        rect(c, -1.4, 151, 3, i % 5 ? 8 : 17, '#4c667d90');
      }
    });
    path(c, 'M-47 -40L-93 0L-47 40M45 -40L91 0L45 40', ivory, 16);
    path(c, 'M-20 62L18 -62', red, 16);
  });
  arrive(c, t - 0.28, () => {
    label(c, 'CODE BY DEFAULT', 395, 635, 72, night, 'Condensed', 'center');
    label(c, 'Did the file change?', 395, 717, 42, '#365271', 'Sans', 'center');
  });
  const right = ease((t - 1.27) / 0.49);
  instrument(c, 1184, 338, right, t, () => constellation(c, t));
  arrive(c, t - 1.45, () => {
    label(c, 'AI FOR JUDGMENT', 1184, 635, 72, ivory, 'Condensed', 'center');
    label(c, 'Is the summary accurate?', 1184, 717, 42, cyan, 'Sans', 'center');
  });
}
