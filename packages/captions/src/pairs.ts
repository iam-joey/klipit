// A video's motion design: one look, one accent colour and one pair of the bundled fonts for all of it (`motionStyle` of the edit document,
// `motion_style` of a clip file; `MotionStyle` of the engine holds the same names).

export const MOTION_LOOKS = ['clean', 'chapters', 'stage'] as const;

/** Each pair: the font of the big words (the captions and the title are written in it too), then that of the small ones. */
export const FONT_PAIRS = {
  bold: ['League Gothic', 'Inter Medium'],
  editorial: ['Gelasio Bold', 'Inter Medium'],
  rounded: ['Nunito Sans ExtraBold', 'Nunito Sans SemiBold'],
} as const;

export interface MotionStyle {
  look: (typeof MOTION_LOOKS)[number];
  /** "#rrggbb". */
  accent: string;
  fonts: keyof typeof FONT_PAIRS;
}
