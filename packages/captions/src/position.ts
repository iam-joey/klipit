// Where the captions of a clip sit when a style preset (a recipe) has chosen a place for them.
//
// A layout plans one safe zone for the captions (usually under the picture). A recipe can put them in the middle of the picture, at the
// top, or beside the face instead: those zones are worked out here, on the 1080 x 1920 frame, from where the layout put the picture.

import { CANVAS, type ClipFile, type Rect, type RecipeCaptions } from './clipfile.ts';

/** The margin at the sides, and how much of the frame the platforms' own buttons and names keep for themselves at the top. */
const SIDE = 60;
const TOP = 230;
/** The height of the zone in the middle, at the top and beside the face; the width of the one beside the face. */
const HEIGHT = 360;
const BESIDE_WIDTH = 400;
const GAP = 24;
/** What a line of captions needs on each side of its middle (the tallest is two lines of the neon style) and the air kept round a face. */
const HALF_LINE = 85;
const FACE_AIR = 16;
/** A line of captions is centred and (at most) this wide, so a face or a line of text off to the side of this stretch of the frame is not in its way. */
const CAPTION_FROM = 190;
const CAPTION_TO = 890;
/** The lowest the middle of a line may sit: the zone's bottom may not pass where the layouts keep the platforms' buttons clear. */
const BOTTOM = 140;

const WHOLE: Rect = { x: 0, y: 0, width: CANVAS.width, height: CANVAS.height };

/** Where the layout of `part` puts the picture on the frame: the whole frame when it has no one picture (a face above gameplay). */
export function pictureOf(clip: ClipFile, part: number): Rect {
  const layout = clip.parts[part]?.layout ?? 'auto';
  return clip.layout_settings[layout]?.placement?.picture ?? WHOLE;
}

/** The middle of the speaker's face on the frame, when the layout shows one picture of a source that has a face found in it. */
function faceOf(clip: ClipFile, part: number): number | null {
  const crop = clip.parts[part]?.crop;
  const shown = pictureOf(clip, part);
  if (!crop?.picture || !crop.focus || shown === WHOLE) return null;
  const inside = (crop.focus.x + crop.focus.width / 2 - crop.picture.x) / crop.picture.width;
  return shown.x + shown.width * Math.min(1, Math.max(0, inside));
}

/**
 * The middle of a line of captions that is nearest `wanted` and keeps off every face of `part` and every line of text that is part of its
 * picture: just under a chin, over a head, beside the show's own captions, or where it already was when nothing is in the way. When no
 * place clears the faces (they fill the picture) the line stays where it was wanted; when none clears text that is in the picture it is
 * null: the captions are left out, a second set drawn over the show's own cannot be read.
 * `top` is the highest the line's middle may go (under the title bar, below the buttons at the top of the frame).
 */
export function clearOfFaces(clip: ClipFile, part: number, wanted: number, top: number): number | null {
  const inTheWay = (box: Rect) => box.height > 0 && box.x < CAPTION_TO && box.x + box.width > CAPTION_FROM;
  const faces = (clip.parts[part]?.faces ?? []).filter(inTheWay);
  const burned = (clip.parts[part]?.burned ?? []).filter(inTheWay);
  if (faces.length === 0 && burned.length === 0) return wanted;
  const lo = top + HALF_LINE;
  const hi = CANVAS.height - BOTTOM - HALF_LINE;
  // The middles that put a line over a face or a line of text, one stretch for each.
  const blocked = [...faces, ...burned].map((box) => [box.y - HALF_LINE - FACE_AIR, box.y + box.height + HALF_LINE + FACE_AIR] as const);
  const free = (middle: number) => middle >= lo && middle <= hi && blocked.every(([from, to]) => middle <= from || middle >= to);
  if (free(wanted)) return wanted;
  const choices = [lo, hi, ...blocked.flat()].filter(free);
  if (choices.length === 0) return burned.length > 0 ? null : wanted;
  return choices.reduce((best, one) => (Math.abs(one - wanted) < Math.abs(best - wanted) ? one : best));
}

/**
 * The zone for the captions of a group in `part`, or null when there is nowhere for them (see `clearOfFaces`). `layout` is the zone the layout planned (used for `bottom`, and when the recipe says
 * nothing); `title` is the zone of the title when a bar is on screen all the time, so that captions at the top stay under it.
 */
export function captionZone(clip: ClipFile, part: number, layout: Rect, title: Rect | null, recipe: RecipeCaptions | undefined): Rect | null {
  const picture = pictureOf(clip, part);
  const centre = picture.y + picture.height * (0.5 + (recipe?.offset ?? 0));
  const middle = Math.min(CANVAS.height - HEIGHT / 2, Math.max(HEIGHT / 2, centre));
  switch (recipe?.position) {
    case 'middle': {
      // In the middle of the picture, nudged up or down off the faces (the recipe's own offset stays the place it starts from).
      const at = clearOfFaces(clip, part, middle, title ? title.y + title.height + GAP : TOP);
      if (at === null) return null;
      return { x: SIDE, y: at - HEIGHT / 2, width: CANVAS.width - 2 * SIDE, height: HEIGHT };
    }
    case 'top':
      return { x: SIDE, y: title ? title.y + title.height + GAP : TOP, width: CANVAS.width - 2 * SIDE, height: HEIGHT - 60 };
    case 'beside': {
      const face = faceOf(clip, part);
      // Beside the face: on the side the recipe names, or where there is more room.
      const side = recipe.side ?? (face !== null && face < CANVAS.width / 2 ? 'right' : 'left');
      const room = face === null ? BESIDE_WIDTH : Math.max(160, (side === 'left' ? face - picture.x : picture.x + picture.width - face) - SIDE - 200);
      const width = Math.min(BESIDE_WIDTH, room);
      return { x: side === 'left' ? SIDE : CANVAS.width - SIDE - width, y: middle - HEIGHT / 2, width, height: HEIGHT };
    }
    default:
      return layout;
  }
}
