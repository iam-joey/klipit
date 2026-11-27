# Bundled fonts

All four families are under the SIL Open Font Licence 1.1 (licence texts in `licences/`).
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
