# Text to speech (the voice of a faceless video)

Read on 2027-01-01 from the model pages. **Nothing was run or listened to**, and no GPU time was measured.

**Pick: Veena (Maya Research) on Modal, GPU L4.** One model for English, Hindi and mixed Hindi-English, Apache 2.0.

| | Veena | Kokoro-82M | Indic Parler-TTS |
|---|---|---|---|
| Licence | Apache 2.0 (decoder SNAC: MIT) | Apache 2.0 | Apache 2.0, files behind a click-through |
| English | yes | yes, best voice graded A (`af_heart`) | yes, Indian accents |
| Hindi | yes, native | 4 voices, all graded C by its own page | good (card's native-speaker score 83 to 85) |
| Hinglish (mixed) | yes, "code-mixed support" | not stated | not stated |
| Voices | 4 fixed (kavya, agastya, maitri, vinaya) | many | 21 for English, 4 for Hindi |
| Size | 3B (the hub says 4B) | 82M | 0.9B |
| GPU seconds per minute of speech on an L4 (**our estimate**) | about 60 (30 to 100) | under 5 (also runs on CPU) | 60 to 120 |
| Voice cost per minute at $0.000206 a second, before loading | about $0.012 | under $0.001 | $0.012 to $0.025 |

- Veena's card claims a real-time factor of 0.05 (GPU not named) and about 200 ms to first sound on an RTX 4090. One request
  makes at most 700 sound tokens (about 8 seconds), so a script is spoken line by line, and lines can be batched.
- Loading it in a new container adds an estimated 30 to 60 GPU seconds (about $0.01).
- Input: the speaker as `<spk_kavya>` before the text. Its Hindi examples are in Devanagari with English words in Latin
  letters, so the script keeps what the voice reads apart from what is shown.

## Not used

- Chatterbox (MIT, has Hindi): its page says it was retired in August 2026, and it wants a recording of a voice to copy.
- VoxCPM2 (Apache 2.0, 30 languages with Hindi, 2B, about 8 GB, real-time factor 0.3 on a 4090): the next one to try if
  Veena sounds flat. It makes a voice from a description, so keeping one voice across lines has to be tried.
- Indic-Speak (`bodhan-ai/indic-speak`): its own licence asks for written approval to host it as a service.
- IndicF5: sources disagree on whether its weights may be used commercially.
- Edge TTS: not licensed for this (docs/research/faceless-videos.md).

## To check before launch

- Listen: 20 lines each in English, Hindi and Hinglish, every voice. Numbers, names, English words inside Hindi.
- Measure GPU seconds per minute and the cold start on Modal.
- Veena's card does not name the model it is built on; if it is a Llama, Llama's licence applies too. Its training data is
  not published.

Sources: https://huggingface.co/maya-research/Veena, https://huggingface.co/hexgrad/Kokoro-82M/raw/main/VOICES.md,
https://huggingface.co/ai4bharat/indic-parler-tts, https://huggingface.co/hubertsiuzdak/snac_24khz,
https://huggingface.co/openbmb/VoxCPM2, https://github.com/resemble-ai/chatterbox,
https://huggingface.co/bodhan-ai/indic-speak, https://modal.com/pricing
