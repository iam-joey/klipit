# Bundled fonts

The first four families are under the SIL Open Font Licence 1.1 (licence texts in `licences/`).
Each file is one weight, cut from the family's variable font and trimmed to Latin
(Basic Latin, Latin-1 and common punctuation). `fonts.json` gives each file the name a
style file uses for it.

| Prototype font (macOS) | Bundled look-alike | Used for |
|---|---|---|
| Helvetica Neue | Inter (Bold, Medium) | plain title, minimal captions |
| Avenir Next | Nunito Sans (SemiBold, Bold, ExtraBold) | speaker_colour, plain, glow |
| Futura Condensed | League Gothic | bold |
| Georgia | Gelasio (Bold) | minimal title |
| Georgia Italic | Gelasio (SemiBold Italic) | serif |

To cut another weight: `fonttools varLib.instancer <variable font> wght=700 -o out.ttf`, then
`pyftsubset` to the Latin range, add it to `fonts.json` and name it in a style file.

## Fonts of the reel looks

Four more families, each one file, all under the SIL Open Font Licence 1.1 (licence texts in `licences/`). Great Vibes, Barlow Condensed and
Noto Serif are trimmed to Latin like the first four (`pyftsubset` with `--layout-features='*'`, the same ranges); none of the three has a
reserved font name, so the trimmed files keep their names. Quicksand has one ("Quicksand"), and a trimmed copy could not keep it, so its file is
bundled whole, as its authors publish it:

| Font | File | Used for |
|---|---|---|
| Great Vibes | GreatVibes-Regular.ttf | the handwritten word of `script_accent` and `floating` |
| Barlow Condensed (Light) | BarlowCondensed-Light.ttf | `thin_beside` |
| Quicksand (Light) | Quicksand-Light.ttf | `scatter` |
| Anton | Anton-Regular.ttf | `clean`, the captions of the clean look |
| Noto Serif (Condensed Bold) | NotoSerif-CondensedBold.ttf | the two-line serif title (`serif_two` in `src/animations.ts`) |
