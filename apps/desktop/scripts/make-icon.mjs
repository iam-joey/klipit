// Draws the placeholder app icon (icon-source.png), which `tauri icon` turns into every size the Mac needs.
// A real icon replaces icon-source.png later; nothing else depends on how it looks.
import { createRequire } from "node:module";
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
// The drawing library is the one the captions package already uses.
const { createCanvas } = createRequire(join(here, "../../../packages/captions/package.json"))("@napi-rs/canvas");

const size = 1024;
const canvas = createCanvas(size, size);
const ctx = canvas.getContext("2d");

// The Mac's icon shape: a rounded square with a margin around it.
const margin = 100;
const box = size - margin * 2;
ctx.beginPath();
ctx.roundRect(margin, margin, box, box, 185);
ctx.clip();
const sky = ctx.createLinearGradient(0, margin, size, size - margin);
sky.addColorStop(0, "#6e5bff");
sky.addColorStop(1, "#ff5fa2");
ctx.fillStyle = sky;
ctx.fillRect(0, 0, size, size);

// A tall clip frame with a play mark: a short vertical video.
ctx.fillStyle = "rgba(255,255,255,0.96)";
ctx.beginPath();
ctx.roundRect(size / 2 - 150, size / 2 - 250, 300, 500, 52);
ctx.fill();
ctx.fillStyle = "#6e5bff";
ctx.beginPath();
ctx.moveTo(size / 2 - 52, size / 2 - 90);
ctx.lineTo(size / 2 + 88, size / 2);
ctx.lineTo(size / 2 - 52, size / 2 + 90);
ctx.closePath();
ctx.fill();

writeFileSync(join(here, "../src-tauri/icon-source.png"), canvas.toBuffer("image/png"));
