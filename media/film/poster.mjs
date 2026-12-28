import { writeFileSync } from 'node:fs';
import {
  surface,
  field,
  stripes,
  scope,
  sun,
  interceptor,
  rect,
  circle,
  path,
  label,
  wordmark,
  output,
  ivory,
  steel,
  red,
  blue,
  green,
  amber,
} from './art.mjs';

const c = surface(1280);
field(c);
scope(c, 1220, 408, 338, 2);
sun(c, 1220, 408, 252);
interceptor(c, 1234, 401, 1.42, 0.68, 0.3, 1.5);
stripes(c, 96, 154);
label(c, 'PROJECT WINGMAN   /   AGENT FLEET', 180, 151, 24, steel, 'Mono', 'left', 3.5);
wordmark(c, 91, 299, 740);
label(c, 'The concept in 36 seconds', 96, 465, 48);
circle(c, 153, 610, 61, '#ed3746');
circle(c, 153, 610, 73, '#ff526161', 2);
path(c, 'M138 583L184 610 138 637Z', ivory);
label(c, 'WATCH FILM', 252, 624, 37, ivory, 'Mono', 'left', 4);
rect(c, 96, 793, 1408, 2, '#b6dcfc40');
for (let i = 0; i < 40; i++) rect(c, 96 + 18 * i, 793 - (i % 4) * 3, 2, 12 + (i % 4) * 3, '#b3dafa6b');
for (const [i, color] of [green, green, blue, green, amber, green, red, blue, ivory].entries())
  circle(c, 1190 + 38 * i, 794, 9, color);
writeFileSync(process.argv[2] ?? output('airstrike-poster.png'), c.canvas.toBuffer('image/png'));
