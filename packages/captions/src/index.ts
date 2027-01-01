// Draws a clip's captions and hook title on a transparent Canvas2D. Nothing here touches files
// or a browser, so the editor's live preview and the export run exactly the same code.

export type { Canvas2D } from './canvas.ts';
export { ANIMATIONS, PLACES } from './animations.ts';
export type { Animation, Place, Plan } from './animations.ts';
export { drawThumbnail, THUMBNAILS } from './thumbnail.ts';
export type { ThumbnailOptions, ThumbnailShape } from './thumbnail.ts';
export { CANVAS, canvasOf, heightOf, readClipFile } from './clipfile.ts';
export type { BestMoment, ClipFile, ClipWord, EndCard, Effect, FollowBadge, Part, Recipe, RecipeCaptions, RecipeTemplate, RecipeTitle, Rect, Motion, Shape, Watermark, Zones } from './clipfile.ts';
export { INSTAGRAM, MOTION_KINDS, safeArea } from './motion.ts';
export { FONT_PAIRS, MOTION_LOOKS } from './pairs.ts';
export type { MotionStyle } from './pairs.ts';
export { FOLLOW_SECONDS, FOLLOW_TEXT } from './moves.ts';
export type { Frame } from './moves.ts';
export { leadOf, played } from './played.ts';
export type { Lead } from './played.ts';
export { stickerNames } from './effects.ts';
export type { StickerArt, StickerIndex, Stickers } from './effects.ts';
export { Problem } from './problem.ts';
export type { Code } from './problem.ts';
export { createScene } from './scene.ts';
export type { Layer, Scene, SceneOptions, Shown } from './scene.ts';
export { parseStyle, StyleSet } from './styles.ts';
export type { CaptionStyle, Highlight, Style, SubLine, TitleStyle } from './styles.ts';
