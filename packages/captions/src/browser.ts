// The window side: what the editor's live preview (and the dev page) uses. Same drawing as the export,
// with fonts from FontFace and styles fetched, since a window has no folders to read.

import { StyleSet, parseStyle } from './styles.ts';

export * from './index.ts';

/** Where the build puts the fonts and `styles.json`: `<base>/fonts/fonts.json` and `<base>/styles.json`. */
export async function loadFonts(base: string): Promise<void> {
  const fonts: Record<string, string> = await (await fetch(`${base}/fonts/fonts.json`)).json();
  await Promise.all(
    Object.entries(fonts).map(async ([family, file]) => {
      const face = new FontFace(family, `url(${base}/fonts/${file})`);
      document.fonts.add(await face.load());
    }),
  );
}

/** The styles the build gathered from `styles/*.json`. */
export async function loadStyles(base: string): Promise<StyleSet> {
  const styles: unknown[] = await (await fetch(`${base}/styles.json`)).json();
  return new StyleSet(styles.map((style, index) => parseStyle(style, `#${index + 1} in ${base}/styles.json`)));
}
