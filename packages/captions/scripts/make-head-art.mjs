// Draws the background of the "Head window" look: a head in profile made of thin pale lines on black, with a glow at the back of the skull and a dark
// box where the picture goes. Our own drawing, made from numbers here (run: node scripts/make-head-art.mjs <out.png>), so that it can be made again.
import { writeFileSync } from 'node:fs';
import { createCanvas } from '@napi-rs/canvas';

const [W, H] = [1080, 1920];
/** The dark box the picture and its one small word sit in (the layout's own numbers: `layouts/settings.json`, `head`). */
const BOX = { x: 114, y: 690, width: 852, height: 650 };

// A small generator of the same "random" numbers every run.
let seed = 20261129;
const rand = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296);
const jitter = (amount) => (rand() - 0.5) * 2 * amount;

// The outline of a head facing right, from the back of the neck up over the skull and down the face to the chest: shares of the frame.
const OUTLINE = [
  [0, 1920], [40, 1700], [110, 1520], [200, 1400], [180, 1330], [90, 1240], [40, 1100], [25, 950], [45, 800], [110, 690], [230, 615], [400, 580], [580, 575], [760, 600],
  [900, 650], [985, 720], [1010, 800], [1005, 860], [1040, 930], [1068, 1000], [1045, 1020], [1015, 1035], [1030, 1070], [1012, 1090], [1028, 1115], [1000, 1150],
  [995, 1210], [960, 1265], [900, 1300], [780, 1330], [700, 1360], [680, 1450], [720, 1560], [830, 1680], [1000, 1800], [1080, 1840],
];

/** A smooth line through points, each moved a little. */
function strand(ctx, points, wobble) {
  const moved = points.map(([x, y]) => [x + jitter(wobble), y + jitter(wobble)]);
  ctx.beginPath();
  ctx.moveTo(moved[0][0], moved[0][1]);
  for (let i = 1; i < moved.length - 1; i++) {
    const [mx, my] = [(moved[i][0] + moved[i + 1][0]) / 2, (moved[i][1] + moved[i + 1][1]) / 2];
    ctx.quadraticCurveTo(moved[i][0], moved[i][1], mx, my);
  }
  ctx.lineTo(moved.at(-1)[0], moved.at(-1)[1]);
  ctx.stroke();
}

/** The outline pulled toward a point inside the head by `by` (0 is the outline itself). */
const pulled = (by, [cx, cy] = [0.5 * W, 0.52 * H]) => OUTLINE.map(([x, y]) => [x + (cx - x) * by, y + (cy - y) * by]);

const canvas = createCanvas(W, H);
const ctx = canvas.getContext('2d');
ctx.fillStyle = '#000';
ctx.fillRect(0, 0, W, H);

// The glow at the back of the skull: violet into blue.
const glow = ctx.createRadialGradient(0.07 * W, 0.5 * H, 10, 0.07 * W, 0.5 * H, 0.22 * W);
glow.addColorStop(0, 'rgba(70,60,255,0.95)');
glow.addColorStop(0.45, 'rgba(120,40,200,0.5)');
glow.addColorStop(1, 'rgba(0,0,0,0)');
ctx.save();
ctx.beginPath();
ctx.moveTo(OUTLINE[0][0], OUTLINE[0][1]);
for (const [x, y] of OUTLINE) ctx.lineTo(x, y);
ctx.closePath();
ctx.clip();
ctx.fillStyle = glow;
ctx.fillRect(0, 0, W, H);
ctx.restore();

ctx.lineCap = 'round';
ctx.lineJoin = 'round';
// The outline itself, many times over, each a little off the last.
for (let n = 0; n < 70; n++) {
  ctx.strokeStyle = `rgba(${200 + Math.round(rand() * 40)},${210 + Math.round(rand() * 35)},255,${0.16 + rand() * 0.3})`;
  ctx.lineWidth = 0.7 + rand() * 0.8;
  strand(ctx, pulled(rand() * 0.11 - 0.02), 16);
}
// Lines that run inside the head and the neck, thinner as they go in.
for (let n = 0; n < 90; n++) {
  const by = 0.02 + rand() * 0.3;
  ctx.strokeStyle = `rgba(190,205,255,${0.1 + rand() * 0.22})`;
  ctx.lineWidth = 0.6 + rand() * 0.7;
  strand(ctx, pulled(by, [(0.3 + rand() * 0.25) * W, (0.5 + rand() * 0.35) * H]), 9);
}
// The tangle of the neck and the chest.
for (let n = 0; n < 170; n++) {
  const from = [(0.1 + rand() * 0.65) * W, (0.68 + rand() * 0.3) * H];
  const points = [from];
  for (let k = 0; k < 5; k++) points.push([points.at(-1)[0] + jitter(150), points.at(-1)[1] + 30 + rand() * 90]);
  ctx.strokeStyle = `rgba(200,212,255,${0.12 + rand() * 0.25})`;
  ctx.lineWidth = 0.6 + rand() * 0.9;
  strand(ctx, points, 6);
}
// The box for the picture.
ctx.fillStyle = '#000';
ctx.fillRect(BOX.x, BOX.y, BOX.width, BOX.height);
writeFileSync(process.argv[2], canvas.toBuffer('image/png'));
