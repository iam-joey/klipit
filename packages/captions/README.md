# @clipkit/captions

Draws a clip's captions and hook title on a transparent Canvas2D. One piece of code serves two uses, so
what you see in the editor's live preview is what the export draws:

- **in a window** (`src/browser.ts`): the editor's preview draws into a browser canvas;
- **headless** (`src/node.ts`, `src/cli.ts`): the export draws with `@napi-rs/canvas` (Skia) and writes a
  transparent PNG each time the text on screen changes, and a list of times.

The library takes a clip file (see `crates/engine/src/clips`) and a moment and draws that moment. It reads
nothing else: no video, no scan. Words, the hook title, the caption style and keywords, the parts (their
layout and who is talking), the kept parts and the safe zones that `clipkit layouts` planned are all in the
clip file.

## Use

```ts
import { createScene, readClipFile } from '@clipkit/captions';
import { loadFonts, loadStyles } from '@clipkit/captions/browser'; // a window: FontFace and fetch

await loadFonts('/dist');
const scene = createScene(readClipFile(clipJson), await loadStyles('/dist'), { fps: 30 });
scene.draw(canvas.getContext('2d'), seconds); // clears the canvas, draws that moment of the clip
```

`scene.changes()` lists the stretches of the clip in which the picture does not change; `scene.shown` lists
every group of caption words and piece of title with the zone it sits in; `scene.keyAt(t)` says what is on
screen (the same text for two moments exactly when their pictures are). Time is seconds of the clip: the kept
parts of the source laid end to end.

From the command line (the engine's `clipkit captions <video>` runs this over every clip of a video):

```sh
npm install
node src/cli.ts --out <folder> [--style <name>] [--fps 30] [--styles <folder>] <clip file>...
```

For each clip it writes `<folder>/<clip id>/`: `0000.png`, `0001.png`, … (1080 x 1920, transparent),
`blank.png` (for when nothing is on screen) and `list.json`:

```json
{ "clip": "…", "style": "bold", "width": 1080, "height": 1920, "fps": 30, "duration": 41.4,
  "frames": [ { "start": 0, "end": 0.1333, "file": "blank.png" }, { "start": 0.1333, "end": 0.2, "file": "0000.png" } ] }
```

Problems come back as one line of JSON on stderr with the fields of the engine's `Problem`, and exit code 1.

## Styles

A style is one JSON file in `styles/`; a new style is a new file (and `npm run build` to put it into
`dist/styles.json` for the window). The files are checked when read, and a mistake names the file and the
setting. Files in the engine's `CLIPKIT_HOME/caption-styles/` add styles or replace ones of the same name.

| Style | Look |
|---|---|
| `speaker_colour` | Bold rounded type with a dark outline, white for the left speaker and yellow for the right; up to 4 words at a time, popping in. Title in a white label. |
| `plain` (was `band_plain`) | White, a few words at a time, no animation. Title in plain white. |
| `bold` (was `bold_keyword`, `gaming_bold`) | Capitals in a condensed face with one yellow keyword; shrunk to fit the zone's width. Title in a yellow label. |
| `minimal` | Small and quiet. Title in a serif face. |
| `glow` | Small words with one big glowing keyword, revealed word by word. Title glows. |

Each file sets, for `caption` and for `title`: the font, size, case, colours, outline, drop shadow, background
box, glow, line gap, where it sits in its zone (`anchor`, 0 top to 1 bottom) and the pop; for captions also how
many words and characters a group holds, the pause that ends a group, whether lines wrap or shrink, speaker
colours, the keyword look and the word-by-word reveal. See `src/styles.ts` for every field.

Text that is too big for its zone is shrunk to fit it, so it never leaves the safe zones that were planned
to keep it off faces.

### Grouping

A group ends when it has as many words or characters as the style allows, after punctuation (`.?!,`), at a
pause longer than the style's, when the speaker changes, and where the picture changes: at a new part of the
clip (a camera cut or a new crop) or a jump cut where kept parts meet. A group appears 0.04 s before its
first word and stays 0.4 s after its last, but never past the next group or the picture changing.

### Hook title

On screen from the style's `start` (0.12 s) until `until` (4 s). It follows the clip's parts: when the layout
changes, it moves to the title zone of the new layout. Each line of `hook.lines` is wrapped to the zone; the
numbers in `hook.highlight` count words over all the lines.

### Style presets (recipes)

A clip file can carry a `recipe` (written by the engine's `clipkit style`), which changes how it is drawn without a new style file:
`captions.mode` (`word`: the word being said and the `words - 1` before it, swapped at once with each spoken word and never two groups
together; `phrase`: as before), `captions.words`, `captions.position` (`middle` of the picture, `top`, `bottom` as the layout planned, or `beside` the
face, with `side` and `offset`; see `src/position.ts`), `title` (`off`, or a `bar` on screen for the whole clip, with the hook or its own text, one
word in the highlight colour and an optional emoji sticker) and `ending.card.text` (drawn into `endcard.png` beside the caption pictures for the render to
lay over black). A style may say `mode` itself (`one_word`, `thin_word`, `neon_phrase` do). A clip with no recipe is drawn exactly as before.

#### Options beside the style (the Style Studio's)

The style is the look (`bold`, `serif`, `box`, ...). Three more things are picked beside it, in the same recipe, and drawn the same in the export and in the
editor's preview. The numbers behind them are rows in `src/animations.ts`.

* `captions.anim`: how the words come. `onebyone` (one word at a time), `twoatatime` (two words that move on with each spoken word, each popping in: what Podcast Punch always drew), `popin` (a group of about 3 words, each word popping in as it is said),
  `popline` (the whole group popping in together), `buildup` (a line of up to about 6 words that builds word by word), `highlight` (the group is there
  whole and the word being said is lit: in the style's `highlight.colour`, or on a box when the style has a `highlight.box`; a keyword is not coloured
  then, the lit word is what stands out) and `fullline` (a line of up to about 6 words, shown whole). It sets `mode`, `words` and how words appear itself,
  over a preset's `captions.mode` and `words`. Leave it out and the style's own way (and the preset's) holds.
* `captions.place`: `below` (the default: the room the layout planned for them), `over` (over the lower part of the picture) or `middle` (in the middle of
  the picture). The room moves along the frame and keeps its size; it keeps clear of the title's room unless the title is `off`, and a layout that does not
  say where its picture is keeps the planned room.
* `title: { "mode": "sub", "text": "..." }`: the style's own title with a smaller second line under it (the style's `title.sub` says how small and what colour).

* `captions.off: true`: no captions at all (the title stays unless it is `off` too).
* `template`: a card or sticker the title goes on, in place of the headline (`src/template.ts`). `{kind: "post", dark, name, handle}` (a social post card:
  avatar with initials, name and handle, the title as the post, the picture in a rounded window, a quiet row of icons, no counts and no tick),
  `{kind: "news"}` (red banner, the title as a headline block, a ticker with the title that moves one step every frame, captions in news yellow),
  `{kind: "hook"}` (a white rounded box with the title), `{kind: "poll", question, a, b}` (two answers, no numbers) and `{kind: "comment", text}`.
  A card is the whole frame: the page, the card and a hole where the picture shows through. The clip must be planned with the card's layout
  (`post_card`, `news_card`, `crates/engine/src/layouts/kinds/cards.rs`), which says where the window, the title zone and the captions' room are. The
  captions on a card are below it, in colours that read on its page; a sticker goes in the title zone, over the picture. A 1:1 or 4:5 clip (`recipe.size`)
  gets a shorter page.

A style file may leave out `caption.highlight` and `title.sub` (older files do).

## Fonts

Bundled look-alikes under the SIL Open Font Licence (`fonts/`, licences in `fonts/licences/`): Inter for
Helvetica Neue, Nunito Sans for Avenir Next, League Gothic for Futura Condensed, Gelasio (Bold, and SemiBold Italic for `serif`) for Georgia. See
`fonts/README.md`.

## Tests and checks

```sh
npm test                   # unit tests, picture tests, and the Chrome comparison when Chrome is there
UPDATE_GOLDEN=1 npm test   # after changing a look on purpose: look at test/golden/ and keep it
npm run dev                # a dev page: http://127.0.0.1:5173/ draws a clip in a window
npm run compare:browser    # Chrome against the export: how close are they (numbers)
npm run compare:prototype  # our frames against the prototype's: numbers and a side-by-side picture
```

The picture tests (`test/golden/`) compare frames drawn now with stored ones for every style, on a podcast
clip and a gaming clip (`test/fixtures/`, clip files with their layouts planned).
`compare:browser` needs Chrome: set `CHROME_PATH`, or `npx puppeteer browsers install chrome`.
`compare:prototype` runs the prototype's own drawing (`../../prototype`, with `uv`) on the same clip.
