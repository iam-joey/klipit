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
 * The zone for the captions of a group in `part`. `layout` is the zone the layout planned (used for `bottom`, and when the recipe says
 * nothing); `title` is the zone of the title when a bar is on screen all the time, so that captions at the top stay under it.
 */
export function captionZone(clip: ClipFile, part: number, layout: Rect, title: Rect | null, recipe: RecipeCaptions | undefined): Rect {
  const picture = pictureOf(clip, part);
  const centre = picture.y + picture.height * (0.5 + (recipe?.offset ?? 0));
  const middle = Math.min(CANVAS.height - HEIGHT / 2, Math.max(HEIGHT / 2, centre));
  switch (recipe?.position) {
    case 'middle':
      return { x: SIDE, y: middle - HEIGHT / 2, width: CANVAS.width - 2 * SIDE, height: HEIGHT };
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
