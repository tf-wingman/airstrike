import { createCanvas, GlobalFonts, loadImage, Path2D } from '@napi-rs/canvas';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

export const night = '#091426',
  ivory = '#fcf7eb',
  blue = '#66AEFF',
  green = '#4cdba1',
  amber = '#ffbd4a',
  red = '#ff5261',
  cyan = '#72ddeb',
  steel = '#b3cbdf';
export const TAU = 2 * Math.PI;
export const clamp = (t) => Math.min(1, Math.max(0, t));
export const mix = (a, b, t) => a + (b - a) * t;
export const ease = (t) => 1 - (1 - clamp(t)) ** 3;
export const output = (name) => new URL('../../assets/' + name, import.meta.url);

for (const [face, weight, alias] of [
  ['barlow-condensed', 800, 'Condensed'],
  ['space-grotesk', 700, 'Sans'],
  ['ibm-plex-mono', 500, 'Mono'],
]) {
  const source = './node_modules/@fontsource/' + face + '/files/' + face + '-latin-' + weight + '-normal.woff2';
  if (!GlobalFonts.registerFromPath(fileURLToPath(new URL(source, import.meta.url)), alias))
    throw Error('Could not register ' + face);
}

// Keep the aircraft, logotype and launch insignia tied to the tracked brand vectors.
const banner = readFileSync(output('airstrike-banner.svg'), 'utf8');
const definitions = banner.match(/<defs>[\s\S]*?<\/defs>/)[0];
function layer(box, body) {
  return loadImage(
    Buffer.from(
      '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="2048" viewBox="' +
        box +
        '">' +
        definitions +
        body +
        '</svg>',
    ),
  );
}
const mark = await layer('-14 64 876 100', banner.match(/<g id="wordmark"[\s\S]*?<\/g>/)[0]);
const body = banner.match(/<g id="airframe"[\s\S]*?<\/g>/)[0];
const jet = await layer('-232 -224 464 376', body);
export const logo = await loadImage(readFileSync(output('airstrike.svg')));
export function wordmark(c, x, y, width) {
  c.drawImage(mark, x, y, width, (width * 100) / 876);
}

export function surface(width) {
  const canvas = createCanvas(width, (width * 9) / 16);
  const c = canvas.getContext('2d');
  c.scale(width / 1600, width / 1600);
  return c;
}
export function group(c, x, y, scale, angle, alpha, draw) {
  if (scale <= 0 || alpha <= 0) return;
  c.save();
  c.translate(x, y);
  c.rotate(angle);
  c.scale(scale, scale);
  c.globalAlpha *= clamp(alpha);
  draw();
  c.restore();
}
export function rect(c, x, y, w, h, color) {
  c.fillStyle = color;
  c.fillRect(x, y, w, h);
}
export function path(c, d, color, width = 0) {
  const p = new Path2D(d);
  if (width) {
    c.strokeStyle = color;
    c.lineWidth = width;
    c.stroke(p);
  } else {
    c.fillStyle = color;
    c.fill(p);
  }
}
export function circle(c, x, y, r, color, width = 0) {
  c.beginPath();
  c.arc(x, y, r, 0, TAU);
  if (width) {
    c.lineWidth = width;
    c.strokeStyle = color;
    c.stroke();
  } else {
    c.fillStyle = color;
    c.fill();
  }
}
export function label(c, message, x, y, size, color = ivory, face = 'Sans', align = 'left', spacing = 0) {
  c.save();
  c.font = size + 'px ' + face;
  c.textAlign = align;
  c.fillStyle = color;
  c.letterSpacing = spacing + 'px';
  c.fillText(message, x, y);
  c.restore();
}
export function stripes(c, x, y, color = red) {
  for (let i = 0; i < 3; i++) group(c, x + 21 * i, y, 1, 0, 1, () => path(c, 'M0 0L7 -23H21L14 0Z', color));
}
export function field(c, lightX = 1160, lightY = 340) {
  const fog = c.createRadialGradient(lightX, lightY, 0, lightX, lightY, 1040);
  fog.addColorStop(0, '#223c5b');
  fog.addColorStop(0.8, night);
  fog.addColorStop(1, '#07101f');
  rect(c, 0, 0, 1600, 900, fog);
  for (let x = 0; x <= 1600; x += 80) rect(c, x, 0, 1, 900, '#a2daff14');
  for (let y = 50; y < 900; y += 80) rect(c, 0, y, 1600, 1, '#a2daff14');
  for (let x = 80; x < 1600; x += 160)
    for (let y = 50; y < 900; y += 160) {
      rect(c, x - 5, y, 11, 1, '#acdaff3a');
      rect(c, x, y - 5, 1, 11, '#acdaff3a');
    }
}
export function scope(c, x, y, r, t) {
  for (const factor of [0.82, 1, 1.26, 1.65]) circle(c, x, y, r * factor, '#abcdf13e', 1.4);
  group(c, x, y, 1, t * 0.13, 1, () => {
    for (let i = 0; i < 120; i++) {
      c.rotate(TAU / 120);
      const h = i % 5 === 0 ? 24 : 9;
      rect(c, -1, -r - h / 2, 2, h, i % 5 === 0 ? '#badbfaac' : '#badbfa5c');
    }
  });
  for (let i = 0; i < 4; i++)
    group(c, x, y, 1, (i * TAU) / 4, 1, () => path(c, 'M-10 -' + (r + 30) + 'h20l-10 12Z', steel));
}
export function sun(c, x, y, r) {
  const gradient = c.createLinearGradient(x, y - r, x, y + r);
  gradient.addColorStop(0, '#ff764d');
  gradient.addColorStop(0.52, '#ef3448');
  gradient.addColorStop(1, '#971c3c');
  circle(c, x, y, r, gradient);
  circle(c, x, y, r + 10, '#ff536247', 2);
  c.save();
  c.beginPath();
  c.arc(x, y, r, 0, TAU);
  c.clip();
  for (let i = 0; i < 6; i++) rect(c, x - r, y + r * (0.3 + i * 0.13), r * 2, 2 + i * 1.5, '#0b162b5a');
  c.restore();
}
export function interceptor(c, x, y, size, angle, t, trail = 1) {
  group(c, x, y, size, angle, 1, () => {
    const length = trail * (360 + 13 * Math.sin(31 * t));
    const exhaust = c.createLinearGradient(0, 110, 0, 110 + length);
    for (const [p, value] of [
      [0, '#fff7c1'],
      [0.09, '#ff9259'],
      [0.42, '#ff4054b8'],
      [1, '#ed244500'],
    ])
      exhaust.addColorStop(p, value);
    for (const start of [-35, 14]) rect(c, start, 110, 21, length, exhaust);
    c.drawImage(jet, -232, -224, 464, 376);
  });
}
