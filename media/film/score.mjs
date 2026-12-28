import { TAU, clamp } from './art.mjs';
import { seconds } from './flight.mjs';

export const rate = 48000;
const sine = (cycles) => Math.sin(TAU * cycles);
const pitch = (midi) => 440 * 2 ** ((midi - 69) / 12);

// The mix is synthesized from a fixed seed. Each voice has short edge fades
// to avoid clicks when a shot changes halfway through a note.
export function score() {
  const mix = new Float32Array(seconds * rate * 2);
  let seed = 127;
  const noise = () => (seed = (Math.imul(1664525, seed) + 1013904223) >>> 0) / 2 ** 31 - 1;
  function emit(start, duration, gain, pan, voice) {
    const begin = Math.round(start * rate);
    const end = Math.min(seconds * rate, Math.round((start + duration) * rate));
    for (let i = begin; i < end; i++) {
      const t = (i - begin) / rate;
      const value = voice(t) * gain * clamp(400 * t) * clamp(80 * (duration - t));
      mix[2 * i] += value * (1 - pan);
      mix[2 * i + 1] += value * (1 + pan);
    }
  }

  function impact(start, strength) {
    emit(start, 0.88, strength, 0, (t) => sine(47 * t + 4.5 * (1 - Math.exp(-24 * t))) * Math.exp(-6 * t));
    emit(start, 0.15, strength * 0.25, 0, (t) => noise() * Math.exp(-47 * t));
  }
  function ping(start, note, level, pan = 0) {
    const hz = pitch(note);
    emit(start, 1.35, level, pan, (t) => {
      const tone = sine(hz * t) + 0.26 * sine(hz * t * 2.003) + 0.12 * sine(hz * t * 3.99);
      return tone * Math.exp(-6 * t);
    });
  }
  function flyby(start, duration, level) {
    let deep = 0,
      air = 0;
    emit(start, duration, level, 0, (t) => {
      deep += (noise() - deep) * 0.028;
      air += (noise() - air) * 0.32;
      const envelope = Math.sin((Math.PI * t) / duration) ** 3;
      return (4.6 * deep + 0.4 * air + 0.13 * sine(148 * t - (41 * t * t) / duration)) * envelope;
    });
  }

  // Four-note voicings at 120 bpm, leaving space around the failed assertion.
  const minor = [38, 57, 62, 65],
    major = [34, 53, 62, 65],
    open = [41, 57, 60, 67],
    suspended = [36, 55, 62, 64];
  const bars = [
    minor,
    minor,
    major,
    major,
    open,
    suspended,
    minor,
    major,
    suspended,
    minor,
    minor,
    major,
    minor,
    minor,
    major,
    suspended,
    minor,
    minor,
  ];
  for (const [bar, notes] of bars.entries()) {
    const start = 2 * bar;
    const quiet = bar >= 12 && bar <= 14;
    for (const [voice, note] of notes.entries()) {
      const hz = pitch(note);
      emit(start, 3.25, voice ? 0.033 : 0.12, voice ? (voice - 2) * 0.22 : 0, (t) => {
        const pad = sine(hz * t) + 0.43 * sine(1.003 * hz * t) + 0.16 * sine(2 * hz * t);
        return pad * clamp(t * 3) * clamp((3.25 - t) * 0.7);
      });
    }
    if (!quiet && bar < 16) {
      impact(start, 0.28);
      if (bar > 1) impact(start + 1, 0.19);
      for (let j = 0; j < 8; j++) {
        const offset = start + j * 0.25;
        const note = notes[[1, 0, 2, 1, 3, 0, 2, 1][j]];
        ping(offset, note, j % 2 ? 0.039 : 0.062, j % 2 ? 0.24 : -0.24);
        if (j % 2) emit(offset, 0.09, 0.028, 0.1, (t) => noise() * Math.exp(-50 * t));
      }
    }
  }
  for (const time of [0, 2.7, 8.68, 13.66, 18.67, 23.98, 30.94]) {
    const plane = time === 0 || time === 2.7 || time === 30.94;
    flyby(time, plane ? 1.45 : 1, plane ? 0.33 : 0.11);
  }
  for (const [at, note] of [
    [0.22, 69],
    [0.47, 76],
    [0.72, 74],
    [5.35, 74],
    [6.08, 77],
    [11.35, 69],
    [11.56, 72],
    [11.77, 76],
    [15.65, 74],
    [19.5, 77],
    [20.25, 81],
    [22.44, 69],
    [22.62, 65],
    [25.42, 74],
    [26.57, 65],
    [32, 69],
    [32.25, 76],
    [32.5, 74],
  ]) {
    ping(at, note, 0.091);
    ping(at + 0.37, note, 0.023, 0.32);
  }
  for (const time of [0, 3.55, 9.09, 14.05, 19.09, 22.43, 25, 27.74, 31.98]) impact(time, 0.37);
  for (let i = 0; i < mix.length; i++) {
    const remaining = seconds - i / (2 * rate);
    mix[i] = 0.84 * Math.tanh(mix[i] * 1.42) * clamp(remaining / 1.55);
  }
  return mix;
}
