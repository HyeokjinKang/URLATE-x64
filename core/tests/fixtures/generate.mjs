// Expected values for parity.rs, taken from the web game's modules.
// node core/tests/fixtures/generate.mjs <folder of the URLATE repository>

import fs from "node:fs";
import { createHash } from "node:crypto";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const modules = pathToFileURL(resolve(process.argv[2] ?? "../URLATE", "public/modules") + "/");
const load = (name) => import(new URL(name, modules));
const { parsePattern, Timing } = await load("pattern.js");
const { default: Updater } = await load("updater.js");
const { CursorSweep, firstHit } = await load("sweep.js");
const { createGameAutoPlay } = await load("autoplay.js");
const utils = await load("utils.js");

const here = new URL("./", import.meta.url);
let seed = 7;
const random = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
const between = (min, max) => Math.round((min + random() * (max - min)) * 100) / 100;

/* ---- Chart -------------------------------------------------------------- */

const patterns = [];
for (let beat = 4; beat < 68; beat += random() < 0.3 ? 0.5 : 1) {
  const value = Math.floor(random() * 3);
  const duration = value == 2 ? between(0.5, 4) : 0;
  patterns.push({
    beat,
    x: between(-80, 80),
    y: between(-80, 80),
    value,
    direction: random() < 0.5 ? 1 : -1,
    duration,
  });
}
const bullets = [];
for (let beat = 2; beat < 66; beat += 0.25) {
  const direction = random() < 0.5 ? "L" : "R";
  bullets.push({ beat, direction, location: between(-90, 90), angle: between(-40, 40), speed: between(0.5, 3) });
}
const chart = {
  information: { version: "1.1", track: "Parity", producer: "-", author: "-", bpm: 150, speed: 2, offset: 40 },
  patterns,
  bullets,
  triggers: [
    { beat: 8, value: 2, bpm: 180, duration: 4 },
    { beat: 10, value: 4, speed: 3.5, duration: 2 },
    { beat: 11, value: 4, speed: 1 },
    { beat: 12, value: 0, num: 3 },
    { beat: 16, value: 3, opacity: 0.4, duration: 3 },
    { beat: 20, value: 2, bpm: 90, duration: 0 },
    { beat: 24, value: 1 },
    { beat: 28, value: 4, speed: -1, duration: 1 },
    { beat: 29.5, value: 4, speed: 2, duration: null },
    {
      beat: 30,
      value: 5,
      text: "Hello",
      x: 0,
      y: 20,
      size: "4",
      weight: "700",
      align: "center",
      valign: "middle",
      duration: 4,
    },
    { beat: 32, value: 2, bpm: 200, duration: 8 },
    { beat: 72, value: 6 },
  ],
};
const text = JSON.stringify(chart);
fs.writeFileSync(new URL("chart.json", here), text);

/* ---- Timing and positions ------------------------------------------------ */

const pattern = parsePattern(text);
const timing = new Timing(pattern);
const beats = Array.from({ length: 160 }, (_, i) => i * 0.46 - 1);
const timings = beats.map((beat) => [
  beat,
  timing.bpmAt(beat),
  timing.opacityAt(beat),
  timing.speedAt(beat),
  timing.msAt(beat),
  timing.beatAt(beat * 400),
]);
const changes = beats.slice(1).map((beat, i) => timing.speedChanges(beats[i], beat));
const positions = bullets.map((bullet, i) => {
  const beat = bullet.beat + (i % 32);
  const { x, y, angle } = Updater.bulletPos(bullet, beat, timing);
  return [beat, x, y, angle];
});
const progress = patterns.map((note, i) => {
  const beat = note.beat - 2 + (i % 9) * 0.5;
  const { progress, endProgress } = Updater.noteProgress(note, beat, 2);
  return [beat, progress, endProgress];
});

/* ---- Judging ------------------------------------------------------------- */

const judges = [];
for (let frames = -20; frames <= 20; frames += 0.5) {
  const names = [utils.judgeTiming, utils.judgeWheelTiming, utils.judgeReleaseTiming].map((judge) => judge(frames));
  judges.push([frames, ...names]);
}

/* ---- Sweep --------------------------------------------------------------- */

const sweep = new CursorSweep();
const steps = [];
let t = 0;
for (let i = 0; i < 60; i++) {
  const moves = [];
  for (let k = Math.floor(random() * 4); k > 0; k--)
    moves.push([t + random() * 20, between(-30, 30), between(-30, 30)]);
  moves.sort((a, b) => a[0] - b[0]);
  for (const move of moves) sweep.move(...move);
  t += i % 13 == 12 ? 150 : 8 + random() * 12;
  const cursor = { x: between(-30, 30), y: between(-30, 30) };
  const path = sweep.advance(t, t * 1.2, cursor);
  const span = {
    u0: 0,
    u1: i % 3 ? 1 : 0.6,
    from: { x: between(-40, 40), y: between(-40, 40) },
    to: { x: between(-40, 40), y: between(-40, 40) },
  };
  const hit = path && firstHit(path.points, span, 2.5, 0.5625);
  steps.push({ moves, t, cursor, path, span, hit });
}

/* ---- Auto play ------------------------------------------------------------- */

const WIDTH = 1920;
const HEIGHT = 1080;
const FRAME_MS = 1000 / 60;
let songMs = 0;
let cursor = { x: 0, y: 0 };
const beatsAt = (ms) => Number(timing.beatAt(ms - pattern.information.offset).toPrecision(10));
const game = {
  pattern,
  timing,
  rate: 1,
  noteMaxDuration: Math.max(...patterns.map((note) => note.duration)) + 4,
  destroyedNotes: new Set(),
  destroyedBullets: new Set(),
  calcBeats: () => beatsAt(songMs),
  framesFrom: (target, now) => utils.msToFrames(timing.msAt(now) - timing.msAt(target)),
  release: () => {},
  press: (i) => game.destroyedNotes.add(i),
  moveCursor: (to) => (cursor = to),
};
const pilot = createGameAutoPlay(game);
pilot.setScale({ sx: WIDTH / 200, sy: HEIGHT / 200, bulletRadius: WIDTH / 80, noteRadius: WIDTH / 40 });
const track = [];
for (let frame = 0; frame < 900; frame++) {
  songMs = frame * FRAME_MS;
  const now = beatsAt(songMs);
  pilot.step(now, cursor);
  if (now >= 12) game.destroyedBullets.add(3);
  if (now >= 24) for (let i = 0; i < utils.upperBound(bullets, 24); i++) game.destroyedBullets.add(i);
  if (frame % 5 == 0) track.push([cursor.x, cursor.y]);
}

const numbers = [1.005, 1.45, 2.675, 0.125, -0.125, 99.95, 97.25, 1e-7, 123456.789].map((n) => [
  n,
  Number(n.toFixed(1)),
  Number(n.toFixed(2)),
  Number(n.toPrecision(3)),
  Math.round(n),
]);

const hash = createHash("sha256").update(text).digest("hex");
const expected = { hash, timings, changes, positions, progress, judges, steps, track, numbers };
fs.writeFileSync(new URL("expected.json", here), JSON.stringify(expected));
