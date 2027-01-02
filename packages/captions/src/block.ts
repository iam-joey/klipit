// A block of text: laid out in lines, then drawn with the outline, shadow, box and glow of a style.

import type { Canvas2D } from './canvas.ts';
import type { Box, Glow, Outline, Shadow } from './styles.ts';

/** A piece of a line in one font and colour: a word. */
export interface Run {
  text: string;
  font: string;
  size: number;
  colour: string;
  /** Whether the glow of the block applies to this word. */
  glows: boolean;
  /** A picture (an emoji) instead of text: it is `size` tall and a little wider, in line with the text round it. */
  image?: unknown;
  /** The most times its size the word is drawn at (an emphasised one grows to this and eases back): the room it needs is kept round it, from the first picture, so that it does not run into its neighbours. */
  peak?: number;
  /** Room kept at each side of the word, for the box it may be put on (see `Emphasis.box`). */
  pad?: number;
  /** The word keeps its own colour in a block whose letters are a blend of two. */
  plain?: boolean;
  /** Only its outline is drawn, in its colour, over a little shade. */
  hollow?: boolean;
}

/** How the whole block is dressed. */
export interface Look {
  outline: Outline | null;
  shadow: Shadow | null;
  box: Box | null;
  glow: Glow | null;
  lineGap: number;
  /** The block leans to the right by this many degrees, about its middle. */
  slant?: number;
  /** The letters are filled with a blend of two colours from the left of the block to its right (words that stand out keep their own colour). */
  gradient?: [string, string];
  /** The words of a line are spread to the block's width. */
  justify?: boolean;
  /** The lines start at the left of the block. */
  align?: 'left';
  /** A paragraph that is broken into lines is broken so that they are as even as they can be, and no word is left on a line by itself for want of room on the one before. */
  balance?: boolean;
}

interface Placed {
  run: Run;
  /** Where the word starts on its line, and the index of the run in the block, for per-word opacity. */
  x: number;
  index: number;
  advance: number;
}

interface Line {
  placed: Placed[];
  width: number;
  ascent: number;
  descent: number;
}

export interface Laid {
  lines: Line[];
  /** The size of the text itself, with the box padding but without the outline's reach. */
  width: number;
  height: number;
  /** The reach of the outline and glow beyond that. */
  reach: number;
}

/** How far the outline and glow reach beyond the text. */
export const reachOf = (look: Look): number => (look.outline?.width ?? 0) + (look.glow ? look.glow.blur * 2 : 0);

export const fontOf = (run: Pick<Run, 'font' | 'size'>): string => `${run.size}px "${run.font}"`;

/** How much wider than tall a picture in the text is. */
const IMAGE_WIDTH = 1.1;

/** The text a run is measured by: a picture is measured by a letter of its font, for the height of the line. */
const measured = (run: Run): string => (run.image ? 'x' : run.text);

/** The width of a run on its line. */
function widthOf(ctx: Canvas2D, run: Run): number {
  ctx.font = fontOf(run);
  return run.image ? run.size * IMAGE_WIDTH : ctx.measureText(run.text).width;
}

/** The room a word needs beyond its own width, half at each side: for growing to its `peak` (about its middle, outline and all) and for the box it may be put on. */
const growth = (run: Run, width: number, look: Look): number => ((run.peak ?? 1) - 1) * (width + 2 * (look.outline?.width ?? 0)) + 2 * (run.pad ?? 0);

/** What is inside a hollow word, and its line. */
const HOLLOW_SHADE = 'rgba(12,14,22,0.4)';
function hollowLine(ctx: Canvas2D, run: Run, x: number, y: number, colour: string | CanvasGradient): void {
  ctx.lineWidth = Math.max(2, run.size * 0.035);
  ctx.strokeStyle = colour;
  ctx.strokeText(run.text, x, y);
}

const spaces = new WeakMap<Canvas2D, Map<string, number>>();

/** The width of a space in a run's font. */
function space(ctx: Canvas2D, run: Run): number {
  let known = spaces.get(ctx);
  if (!known) spaces.set(ctx, (known = new Map()));
  const key = fontOf(run);
  let width = known.get(key);
  if (width === undefined) {
    ctx.font = key;
    width = ctx.measureText('a a').width - ctx.measureText('aa').width;
    known.set(key, width);
  }
  return width;
}

/** The lines of a paragraph, broken at spaces so that none is wider than `maxWidth`. */
function wrap(ctx: Canvas2D, line: Run[], look: Look, maxWidth: number): Run[][] {
  const lines: Run[][] = [];
  let current: Run[] = [];
  let width = 0;
  for (const run of line) {
    const own = widthOf(ctx, run);
    const advance = own + growth(run, own, look);
    const gap = current.length ? space(ctx, current[current.length - 1]!) : 0;
    if (current.length && width + gap + advance > maxWidth) {
      lines.push(current);
      current = [];
      width = 0;
    }
    width += (current.length ? gap : 0) + advance;
    current.push(run);
  }
  if (current.length) lines.push(current);
  return lines;
}

/** `wrap`, then broken again at the narrowest width that takes no more lines. */
function balanced(ctx: Canvas2D, line: Run[], look: Look, maxWidth: number): Run[][] {
  let best = wrap(ctx, line, look, maxWidth);
  let [narrow, wide] = [0, maxWidth];
  while (best.length > 1 && wide - narrow > 1) {
    const middle = (narrow + wide) / 2;
    const lines = wrap(ctx, line, look, middle);
    if (lines.length > best.length) narrow = middle;
    else [best, wide] = [lines, middle];
  }
  return best;
}

/**
 * Measures `paragraphs` (each a line of runs) and breaks them to `maxWidth` when it is given.
 * Runs are numbered in reading order, so that a word's opacity can be given by its number.
 */
export function layout(ctx: Canvas2D, paragraphs: Run[][], look: Look, maxWidth: number | null): Laid {
  const padX = look.box?.padX ?? 0;
  const padY = look.box?.padY ?? 0;
  const lines: Line[] = [];
  let index = 0;
  for (const paragraph of paragraphs) {
    for (const runs of maxWidth === null ? [paragraph] : (look.balance ? balanced : wrap)(ctx, paragraph, look, maxWidth - 2 * padX)) {
      let x = 0;
      let ascent = 0;
      let descent = 0;
      const placed: Placed[] = [];
      for (const [position, run] of runs.entries()) {
        const own = widthOf(ctx, run);
        const font = ctx.measureText(measured(run));
        const advance = own + (position < runs.length - 1 ? space(ctx, run) : 0);
        const extra = growth(run, own, look);
        placed.push({ run, x: x + extra / 2, index: index++, advance: advance + extra });
        x += advance + extra;
        ascent = Math.max(ascent, font.fontBoundingBoxAscent);
        descent = Math.max(descent, font.fontBoundingBoxDescent);
      }
      lines.push({ placed, width: x, ascent, descent });
    }
  }
  const width = Math.max(...lines.map((line) => line.width)) + 2 * padX;
  // One box round all the lines has its padding once, at the top and the bottom; a box for each line has it on every line.
  const height = lines.reduce((sum, line) => sum + line.ascent + line.descent + (look.box?.unified ? 0 : 2 * padY), 0) + look.lineGap * (lines.length - 1) + (look.box?.unified ? 2 * padY : 0);
  return { lines, width, height, reach: reachOf(look) };
}

/** The width and height of the block with the outline and glow, which is the room it needs. */
export const inkSize = (laid: Laid): { width: number; height: number } => ({
  width: laid.width + 2 * laid.reach,
  height: laid.height + 2 * laid.reach,
});

/**
 * How one word stands out: it is drawn `scale` times its size about its own middle, and in `colour` when there is one.
 * With a `box` it is drawn on a box of its own (the box's colour, its text in `colour`), without the outline, shadow and glow of the others.
 */
export interface Emphasis {
  scale: number;
  colour: string | null;
  box?: Box | null;
}

/**
 * Draws the block with its middle at (`cx`, `cy`), `scale` times its size. `opacity(i)` is the
 * opacity of the i-th word (0 hides it, but it keeps its place). `emphasis(i)` makes words stand out.
 */
export function draw(ctx: Canvas2D, laid: Laid, look: Look, cx: number, cy: number, scale: number, opacity: (index: number) => number, emphasis?: (index: number) => Emphasis | null): void {
  const padX = look.box?.padX ?? 0;
  const padY = look.box?.padY ?? 0;
  ctx.save();
  ctx.translate(cx, cy);
  ctx.scale(scale, scale);
  if (look.slant) ctx.transform(1, 0, -Math.tan((look.slant * Math.PI) / 180), 1, 0, 0);
  ctx.translate(-laid.width / 2, -laid.height / 2);
  ctx.lineJoin = 'round';
  ctx.textAlign = 'left';
  ctx.textBaseline = 'alphabetic';

  const baselines: number[] = [];
  const unified = look.box?.unified === true;
  if (look.box && unified) {
    ctx.fillStyle = look.box.colour;
    ctx.beginPath();
    ctx.roundRect(0, 0, laid.width, laid.height, look.box.radius);
    ctx.fill();
  }
  let top = unified ? padY : 0;
  for (const line of laid.lines) {
    baselines.push(top + (unified ? 0 : padY) + line.ascent);
    if (look.box && !unified) {
      ctx.fillStyle = look.box.colour;
      ctx.beginPath();
      ctx.roundRect((laid.width - line.width) / 2 - padX, top, line.width + 2 * padX, line.ascent + line.descent + 2 * padY, look.box.radius);
      ctx.fill();
    }
    top += line.ascent + line.descent + (unified ? 0 : 2 * padY) + look.lineGap;
  }

  // A line that is spread has the room it is short of shared out between its words; else it is centred, or starts at the left.
  const spread = (line: Line) => (look.justify && line.placed.length > 1 ? (laid.width - 2 * padX - line.width) / (line.placed.length - 1) : 0);
  const blend = look.gradient ? ctx.createLinearGradient(0, 0, laid.width, 0) : null;
  if (blend && look.gradient) {
    blend.addColorStop(0, look.gradient[0]);
    blend.addColorStop(1, look.gradient[1]);
  }
  const eachWord = (paint: (placed: Placed, x: number, y: number, alpha: number, line: Line) => void) => {
    for (const [row, line] of laid.lines.entries()) {
      const gap = spread(line);
      const left = gap || look.align === 'left' ? padX : (laid.width - line.width) / 2;
      for (const [position, placed] of line.placed.entries()) {
        const alpha = opacity(placed.index);
        if (alpha <= 0) continue;
        ctx.font = fontOf(placed.run);
        const x = left + placed.x + gap * position;
        const stand = emphasis?.(placed.index);
        if (stand && stand.scale !== 1) {
          // The word grows about its own middle.
          const mx = x + widthOf(ctx, placed.run) / 2;
          const my = baselines[row]! - placed.run.size * 0.3;
          ctx.save();
          ctx.translate(mx, my);
          ctx.scale(stand.scale, stand.scale);
          ctx.translate(-mx, -my);
          paint(placed, x, baselines[row]!, alpha, line);
          ctx.restore();
        } else {
          paint(placed, x, baselines[row]!, alpha, line);
        }
      }
    }
  };
  const stroked = (placed: Placed, x: number, y: number) => {
    if (!look.outline || placed.run.image || placed.run.hollow) return;
    ctx.lineWidth = 2 * look.outline.width;
    ctx.strokeStyle = look.outline.colour;
    ctx.strokeText(placed.run.text, x, y);
  };

  // The glow comes first, so that the word is drawn over its own halo; the shadow goes under everything.
  if (look.shadow && !look.box) {
    const { dx, dy, blur, colour } = look.shadow;
    eachWord((placed, x, y, alpha) => {
      if (placed.run.image || emphasis?.(placed.index)?.box) return;
      ctx.save();
      ctx.globalAlpha = alpha;
      ctx.shadowColor = colour;
      ctx.shadowBlur = blur;
      ctx.shadowOffsetX = dx;
      ctx.shadowOffsetY = dy;
      ctx.fillStyle = look.outline?.colour ?? '#000000';
      // A hollow word casts only its own line's shadow, so that it stays see-through.
      if (placed.run.hollow) hollowLine(ctx, placed.run, x, y, placed.run.colour);
      else {
        stroked(placed, x, y);
        // Under a thin outline the word's own body casts the shadow too.
        if ((look.outline?.width ?? 0) < 3) ctx.fillText(placed.run.text, x, y);
      }
      ctx.restore();
    });
  }
  if (look.glow) {
    const glow = look.glow;
    eachWord((placed, x, y, alpha) => {
      if (!placed.run.glows || emphasis?.(placed.index)?.box) return;
      ctx.save();
      ctx.globalAlpha = alpha;
      const colour = emphasis?.(placed.index)?.colour ?? placed.run.colour;
      ctx.shadowColor = glow.colour ?? colour;
      ctx.shadowBlur = glow.blur * 2;
      ctx.fillStyle = colour;
      for (let pass = 0; pass < (glow.passes ?? 2); pass++) ctx.fillText(placed.run.text, x, y);
      ctx.restore();
    });
  }
  eachWord((placed, x, y, alpha, line) => {
    ctx.globalAlpha = alpha;
    if (placed.run.image) {
      ctx.drawImage(placed.run.image, x, y - placed.run.size * 0.82, placed.run.size * IMAGE_WIDTH, placed.run.size * 0.98);
      return;
    }
    const stand = emphasis?.(placed.index);
    if (stand?.box) {
      const { padX, padY, radius } = stand.box;
      ctx.fillStyle = stand.box.colour;
      ctx.beginPath();
      ctx.roundRect(x - padX, y - line.ascent - padY, widthOf(ctx, placed.run) + 2 * padX, line.ascent + line.descent + 2 * padY, radius);
      ctx.fill();
    } else {
      stroked(placed, x, y);
    }
    const ink = stand?.colour ?? (blend && !placed.run.plain ? blend : placed.run.colour);
    if (placed.run.hollow) {
      ctx.fillStyle = HOLLOW_SHADE;
      ctx.fillText(placed.run.text, x, y);
      hollowLine(ctx, placed.run, x, y, ink);
      return;
    }
    ctx.fillStyle = ink;
    ctx.fillText(placed.run.text, x, y);
  });
  ctx.restore();
}
