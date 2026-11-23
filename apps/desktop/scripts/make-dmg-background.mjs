// Draws the picture behind the icons in the installer's window (src-tauri/dmg/background.png, 660 x 400 pixels, the size of
// the window; the bundler does not know a Retina picture): an arrow from where the app sits to where the Applications shortcut sits.
// It says no name, so renaming the product does not touch it. Run again only to change how it looks.
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { dmgLayout } from "./lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const { createCanvas } = createRequire(join(here, "../../../packages/captions/package.json"))("@napi-rs/canvas");
const { width, height } = dmgLayout;
const canvas = createCanvas(width, height);
const ctx = canvas.getContext("2d");

ctx.fillStyle = "#f6f5fb";
ctx.fillRect(0, 0, width, height);
// The same two colours as the app's icon, as a quiet band along the top.
const band = ctx.createLinearGradient(0, 0, width, 0);
band.addColorStop(0, "#6e5bff");
band.addColorStop(1, "#ff5fa2");
ctx.fillStyle = band;
ctx.fillRect(0, 0, width, 6);

ctx.fillStyle = "#2a2740";
ctx.font = "600 22px 'Helvetica Neue', Helvetica, Arial, sans-serif";
ctx.textAlign = "center";
ctx.fillText("Drag the app onto Applications", width / 2, 70);
ctx.fillStyle = "#7a7690";
ctx.font = "15px 'Helvetica Neue', Helvetica, Arial, sans-serif";
ctx.fillText("Then open it from Applications.", width / 2, 98);

// The arrow, between the two icons.
const [[appX, y], [applicationsX]] = [dmgLayout.app, dmgLayout.applications];
const [from, to] = [appX + 80, applicationsX - 70];
ctx.strokeStyle = "#6e5bff";
ctx.fillStyle = "#6e5bff";
ctx.lineWidth = 6;
ctx.lineCap = "round";
ctx.beginPath();
ctx.moveTo(from, y);
ctx.lineTo(to - 28, y);
ctx.stroke();
ctx.beginPath();
ctx.moveTo(to, y);
ctx.lineTo(to - 28, y - 20);
ctx.lineTo(to - 28, y + 20);
ctx.closePath();
ctx.fill();

const file = join(here, "../src-tauri/dmg/background.png");
mkdirSync(dirname(file), { recursive: true });
writeFileSync(file, canvas.toBuffer("image/png"));
console.log(file);
