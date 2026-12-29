// The mock engine's videos, jobs and results (the part of the stand-in that Phase 11 added; see mock.ts). A find job moves
// along by timers like the real one: the steps advance, the transcript is written, the cards arrive one by one, best first.
// With `freeze` nothing moves by itself, so a screenshot or a test sees exactly the state the scenario starts in.

import { FAILURES } from "./mockProblems";
import { toProblem } from "../lib/problem";
import { hasMature } from "../lib/results";
import type { AiCost, Bridge, Card, Choices, ContentType, EngineEvent, FacecamAsk, FindOptions, JobKind, JobView, Problem, Rect, Results, SizeOption, SongCard, StepId, StepView, SwearMode, VideoSummary } from "./types";

type Methods = Pick<
  Bridge,
  "choices" | "guessType" | "estimateJob" | "findClips" | "listVideos" | "openVideo" | "listClips" | "currentJob" | "jobLine" | "thisMac" | "runDetails" | "getJob" | "cancelJob" | "setTicks" | "restyle" | "showMore" | "setCamera" | "exportClips" | "transcriptText" | "renderPreview" | "makeCover" | "saveCover" | "assetUrl" | "chooseFile" | "chooseSubtitles" | "onFileDrop" | "storageUsage" | "deleteVideo" | "freeUpVideo" | "deleteOldVideos"
>;

const NOW = Math.floor(Date.now() / 1000);
const DAY = 86400;

const CHOICES: Choices = {
  layouts: [
    { id: "speaker_focus", label: "Speaker focus" },
    { id: "band_on_black", label: "Band on black" },
    { id: "facecam_above_gameplay", label: "Facecam above gameplay" },
    { id: "full_frame_on_blur", label: "Full frame on blur" },
  ],
  styles: [
    { id: "speaker_colour", label: "Speaker colours" },
    { id: "plain", label: "Plain" },
    { id: "bold", label: "Bold" },
    { id: "minimal", label: "Minimal" },
    { id: "glow", label: "Glow" },
  ],
  categories: [
    { id: "funny", label: "Funny" },
    { id: "freakout", label: "Freakout" },
    { id: "fail", label: "Fail" },
    { id: "discovery", label: "Discovery" },
    { id: "first_reaction", label: "First reaction" },
    { id: "hot_take", label: "Hot take" },
  ],
};

const SIZES: Record<string, SizeOption[]> = {
  "2160": [
    { id: "720", label: "720p", is_default: false, picture_fills: true },
    { id: "1080", label: "1080p", is_default: true, picture_fills: true },
    { id: "2160", label: "4K", is_default: false, picture_fills: true },
  ],
  // A 1080p video is offered 4K too: the text and graphics are drawn at 4K, the video is as sharp as it was.
  "1080": [
    { id: "720", label: "720p", is_default: false, picture_fills: true },
    { id: "1080", label: "1080p", is_default: true, picture_fills: true },
    { id: "2160", label: "4K", is_default: false, picture_fills: false },
  ],
  "720": [{ id: "720", label: "720p", is_default: true, picture_fills: true }],
};

const SENTENCES = [
  "So the first thing I tell every founder is to write down who the customer is.",
  "Not a market, not a persona, one actual person with a name.",
  "And honestly, nobody does that. They build for a crowd that does not exist.",
  "We made that mistake for two years, and it nearly ended us.",
  "Then one Tuesday a customer called and said the product was broken.",
  "It was not broken. She just did not understand the first screen.",
  "That was the moment we threw away the whole onboarding.",
  "You would not believe how much simpler it got after that.",
  "People ask me about hiring, and my answer is always the same.",
  "Hire slowly, and when you are wrong, fix it in a week, not a year.",
  "The worst hire I ever made was someone I liked a lot.",
  "That is the trap: you hire for the dinner, not for the job.",
  "Funding is the same. Raise when you do not need it.",
  "If you need the money, the investors can smell it from across the room.",
  "I did not expect the reaction we got when we showed the new version.",
  "Half the room clapped, the other half asked for a refund.",
  "The lesson is that you cannot please a room, you can only pick a side.",
  "So we picked a side, and it was the right one.",
  "Anyway, that is the whole story, and I would do all of it again.",
  "Except the printer. I would never buy that printer again.",
];

const poster = (hue: number): string => {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="180" height="320" viewBox="0 0 180 320"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue},70%,52%)"/><stop offset="1" stop-color="hsl(${(hue + 60) % 360},65%,28%)"/></linearGradient></defs><rect width="180" height="320" fill="url(#g)"/><circle cx="90" cy="130" r="38" fill="rgba(255,255,255,0.25)"/><rect x="40" y="200" width="100" height="10" rx="5" fill="rgba(255,255,255,0.5)"/><rect x="55" y="222" width="70" height="10" rx="5" fill="rgba(255,255,255,0.35)"/></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
};

const POSTS = [
  "One hour before bed changes your whole next day. 📵😴\n\nKill the blue light, put the phone down, and fix your sleep. Everything else gets easier.\n\nWhat time do you put your phone away? 👇\n\n🎙 Dr. Daniel Amen on The Raj Shamani Show\n\n#sleep #brainhealth #healthyhabits #productivity #podcastclips",
  "\"Don't care about money\" is the worst advice you'll ever get. 💸\n\nMoney is a resource. You're fighting a war. Go in without resources and you lose.\n\nAgree or disagree? 👇\n\n🎙 Udit Chawla on The Raj Shamani Show\n\n#money #business #entrepreneur #mindset #podcastclips",
  "Your real investor isn't a VC. It's your customer. 💡\n\nGo behind your consumer. 🎯\n\n🎙 Udit Chawla on The Raj Shamani Show\n\n#business #startup #founder #podcastclips",
  "Same tank. Same blast. Two completely different outcomes. 🧠\n\nTake care of your brain before life tests it.\n\n🎙 Dr. Daniel Amen on The Raj Shamani Show\n\n#brainhealth #resilience #podcastclips",
  "What you call a problem might actually be your solution. 🔄\n\nSave this. 🔖\n\n🎙 Dr. K on Healthy Gamer\n\n#mindset #mentalhealth #podcastclips",
];

const FRAME = (() => {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="720" viewBox="0 0 1280 720"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2b2f5a"/><stop offset="1" stop-color="#7a3f6e"/></linearGradient></defs><rect width="1280" height="720" fill="url(#g)"/><rect x="60" y="80" width="760" height="420" rx="10" fill="rgba(255,255,255,0.12)"/><circle cx="1040" cy="560" r="60" fill="rgba(255,255,255,0.35)"/><rect x="980" y="620" width="120" height="100" rx="30" fill="rgba(255,255,255,0.3)"/></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
})();

const songCard = (song: string, artist: string, backup: string, backupArtist: string, start: string, peak: string, volume: number): SongCard => ({
  song: { title: song, artist, start, start_seconds: 0, exact: true },
  backup: { title: backup, artist: backupArtist, start: "0:00", start_seconds: 0, exact: true },
  peak,
  start_line: `Start the song at ${start}, so its big moment lands on your strongest line (${peak} into the clip).`,
  volume,
  text: `Song: ${song} - ${artist}\nBackup: ${backup} - ${backupArtist} (start at 0:00)\nStart the song at ${start}, so its big moment lands on your strongest line (${peak} into the clip).\nMusic volume: about ${volume}%. Keep the original audio at 100%.`,
});

const SONG_CARDS: SongCard[] = [
  songCard("Locrian Dominant (Slowed)", "Aloboi", "CANTO DE LUNA", "h6itam, DYSMANE & ICEDMANE", "0:12", "0:09", 45),
  songCard("Love Me Not", "Ravyn Lenae", "ALL I WANT IS YOU", "The Kid LAROI", "0:08", "0:09", 30),
  songCard("On the Nature of Daylight", "Max Richter", "Interstellar - Main Theme", "Gacabe & Jecabe", "0:19", "0:10", 30),
  songCard("FUNK TAKA (SLOWED)", "ICEDMANE & DYSMANE", "BAILA LENTO (Slowed)", "sma$her & MC DA$ILVA", "0:35", "0:12", 50),
];

const PODCAST_CLIPS: [string, number, string, string][] = [
  ["The one rule that saved the company", 9.1, "discovery", "A clear, surprising rule stated in the first five seconds."],
  ["Why nobody reads the contract", 8.6, "funny", "A real laugh lands at the end and it makes sense alone."],
  ["He quit on live TV", 8.2, "freakout", "High energy and a strong payoff in under a minute."],
  ["The worst hire I ever made", 7.8, "fail", "A story with a turn: what went wrong, and what it cost."],
  ["Do this before you raise money", 7.4, "hot_take", "A bold claim that people will want to argue about."],
  ["I did not expect that reaction", 7.0, "first_reaction", "An honest first reaction, a little hard to hear in places."],
  ["A story about a broken printer", 6.4, "funny", "Funny, but it mentions a brand and a name."],
  ["Short one-liner about sleep", 5.8, "discovery", "Nice idea, but over quickly."],
  ["The thing about pricing nobody says", 6.1, "hot_take", "A fair point, but it needs context from earlier."],
  ["A tangent about coffee", 5.2, "funny", "Pleasant, but not really a clip."],
];

const GAMING_CLIPS: [string, number, string, string][] = [
  ["Nobody survives this boss", 9.0, "freakout", "A huge scream at the exact moment of the hit."],
  ["The lag that cost the run", 8.4, "fail", "A clear mistake with a big, funny reaction."],
  ["First time seeing the secret door", 7.9, "first_reaction", "Real surprise, easy to follow without context."],
  ["One health left", 7.1, "discovery", "Tense, with a clean payoff."],
  ["Chat was right again", 6.6, "funny", "A quick joke that lands."],
  ["Wrong button, again", 5.9, "fail", "A small slip with a small laugh."],
  ["Loading screen thoughts", 5.1, "discovery", "Rambling, with a few good lines."],
];

function cardsFor(content: ContentType): Card[] {
  const rows = content === "gaming" ? GAMING_CLIPS : PODCAST_CLIPS;
  return rows.map(([title, total, category, reason], index) => ({
    id: `${index + 1}-${title.toLowerCase().replace(/[^a-z0-9]+/g, "-").slice(0, 24)}`,
    title,
    total,
    // The mock rows are written as the score a person sees, so the raw total is the same number here.
    shown: total,
    label: total < 5 ? "Weak" : total < 7 ? "Good" : total < 8 ? "Strong" : "Banger",
    category,
    category_label: CHOICES.categories.find((c) => c.id === category)?.label ?? category,
    reason,
    scores: { hook: Math.min(10, Math.round(total + 1)), moment: Math.round(total), stands_alone: Math.max(3, Math.round(total - 1)), energy: Math.min(10, Math.round(total + (index % 2))), share: Math.round(total - (index % 3)) },
    adjustments: index % 3 === 2 ? [] : [{ points: 0.4, reason: "Opens with a quote, which did well in hit podcast reels" }, { points: index % 2 ? -0.3 : 0.2, reason: index % 2 ? "The liveliest moment comes only at the very end" : "Its length is the one that did best for a long clip" }],
    seconds: 28 + index * 4,
    risky: title.includes("printer"),
    doubtful_words: title.includes("reaction") ? 3 : 0,
    length_note: title.includes("sleep") ? "Only 14.2 s after cleanup, under the 20 s minimum." : null,
    preview: `/mock/previews/${index + 1}.mp4`,
    preview_version: 1,
    poster: poster(index * 47 + (content === "gaming" ? 160 : 10)),
    layout: content === "gaming" ? "facecam_above_gameplay" : "speaker_focus",
    style: content === "gaming" ? "bold" : "speaker_colour",
    sounds_on: false,
    music_on: index < 4,
    hook_on: content === "gaming",
    mature: content === "gaming" && index === 2 ? [{ start: 1302, end: 1306, kind: "nudity", reason: "A character is shown unclothed in a cutscene." }] : [],
    blur_mature: content === "gaming" && index === 2,
    swears: "show",
    ticked: total >= 7,
    exported: [],
    song: index < 4 ? SONG_CARDS[index] : null,
    cover: null,
    post: index < 5 ? POSTS[index] : null,
  }));
}

interface Video {
  summary: VideoSummary;
  content: ContentType;
  /** Every card the video can show, best first, and how many of them are shown now. */
  cards: Card[];
  shown: number;
  facecam: FacecamAsk | null;
}

/** What a past video's thinking model cost, for the mock: on a Claude plan, so it is included. */
const SAMPLE_COST: AiCost = { calls: 9, unpriced_calls: 0, usd: 0.42, input_tokens: 38_000, output_tokens: 6_000, cache_read_tokens: 0, cache_write_tokens: 0, models: ["Sonnet 5.5"], included_in_plan: true };

function summary(key: string, title: string, content: ContentType, height: number, extra: Partial<VideoSummary> = {}): VideoSummary {
  return { key, title, origin: `https://www.youtube.com/watch?v=${key}`, channel: "Mock Channel", duration: 2892, width: Math.round((height * 16) / 9), height, content_type: content, state: "ready", clips: 0, exported: 0, updated_at: NOW - DAY, poster: poster(key.length * 37), problem: null, cost: SAMPLE_COST, took_secs: null, ...extra };
}

interface Run {
  job: JobView;
  /** 0 to 1 over the whole job. */
  p: number;
  video: Video | null;
  ids: string[];
  size: string;
  options: Record<string, unknown>;
  shown: number;
}

const STEP_TABLE: [StepId, string, number, number, number][] = [
  ["download", "Download the video", 0, 0.1, 2],
  ["transcript", "Write the transcript", 0.1, 0.45, 5],
  ["picking", "Pick the best moments", 0.45, 0.6, 3],
  ["rendering", "Make the clips", 0.6, 1, 8],
];

const STEP_NOTES: Record<StepId, string> = { download: "Getting the video", transcript: "Writing down what is said", picking: "Finding the best moments", rendering: "Making a preview of each clip" };

function stepsAt(kind: JobKind, p: number): StepView[] {
  return STEP_TABLE.map(([id, label, from, to, minutes]) => {
    const rendersOnly = kind !== "find";
    const [a, b] = rendersOnly ? (id === "rendering" ? [0, 1] : [-1, -0.5]) : [from, to];
    const state = p >= b ? "done" : p > a ? "running" : "waiting";
    const fraction = state === "running" ? (p - a) / (b - a) : state === "done" ? 1 : null;
    const left = state === "running" ? Math.max(1, Math.ceil((1 - (fraction ?? 0)) * (rendersOnly ? 3 : minutes))) : null;
    return { id, label, state, fraction, minutes_left: left, note: state === "running" ? STEP_NOTES[id] : null };
  });
}

const problemOf = (code: string, message: string, fix: string | null = null, detail: string | null = null): Problem => ({ code, message, fix, subject: null, detail });

const BLOCKED = problemOf("blocked", "YouTube blocked this download.", "Drop the video file here instead, or try again later.", "ERROR: [youtube] Sign in to confirm you're not a bot");
const STALLED = problemOf("interrupted", "YouTube stopped sending the video, and did not start again.", "Check the internet connection and press Try again. A busy site often carries on a minute later.", "stalled");

export function createVideoMock({ scenario, freeze, say }: { scenario: string; freeze: boolean; say: (event: EngineEvent) => void }): Methods {
  let stalledOnce = false;
  const make = (key: string, title: string, content: ContentType, height: number, extra: Partial<VideoSummary> = {}, shown = 0): Video => ({
    summary: summary(key, title, content, height, { clips: shown, ...extra }),
    content,
    cards: cardsFor(content),
    shown,
    facecam: null,
  });
  const podcast = make("youtube-startup", "How to Build a Startup in 2026: The Full Interview", "podcast", 2160, { duration: 2892 });
  const gaming = make("youtube-eldenring", "Elden Ring, no-hit run attempt (part 3)", "gaming", 1080, { duration: 1450 });
  const small = make("file-lecture", "Lecture recording.mp4", "podcast", 720, { origin: "/Users/you/Movies/Lecture recording.mp4", channel: null, duration: 1800 });
  const past = [
    make("youtube-speed", "IShowSpeed plays GTA 6", "gaming", 1080, { exported: 5, updated_at: NOW - DAY, duration: 1320 }, 5),
    make("youtube-4k-tips", "SHOULD You Film 4K Video or is 1080 Enough?", "podcast", 2160, { exported: 2, updated_at: NOW - 3 * DAY, duration: 216 }, 5),
    make("youtube-sleep", "Why we sleep: a long conversation", "podcast", 1080, { updated_at: NOW - 9 * DAY, duration: 5410 }, 8),
    make("youtube-old-talk", "A talk from last quarter", "podcast", 1080, { updated_at: NOW - 45 * DAY, duration: 3000 }, 4),
  ];
  const videos = new Map([podcast, gaming, small, ...past].map((v) => [v.summary.key, v]));
  /** Videos deleted from this Mac, and videos whose big downloaded picture was freed up. */
  const deleted = new Set<string>();
  const freed = new Set<string>();
  const inLibrary = (v: Video) => !deleted.has(v.summary.key) && (past.includes(v) || v.shown > 0 || runs.some((r) => r.video === v));
  let ticks: Record<string, string[]> = {};
  let looks = 0;
  const runs: Run[] = [];
  let lastId = 0;
  const written = new Map<string, number>();

  const total = (video: Video) => video.cards.length - 2;
  /** As the engine's: the results open when this many of the best clips have a preview. */
  const EARLY_RESULTS = 5;
  const emit = (run: Run) => {
    run.job = { ...run.job, steps: stepsAt(run.job.kind, run.p), clips_done: run.shown, clips_total: run.job.kind === "find" && run.video ? total(run.video) : run.job.clips_total, results_ready: run.job.kind !== "find" || !run.video || run.shown >= Math.min(EARLY_RESULTS, total(run.video)) };
    say({ type: "job", job: run.job });
  };
  const show = (video: Video, count: number) => {
    video.shown = count;
    video.summary = { ...video.summary, clips: count, state: "ready" };
  };

  function newRun(kind: JobKind, video: Video | null, p = 0, extra: Partial<Run> = {}): Run {
    const run: Run = {
      job: { id: ++lastId, kind, video_key: video?.summary.key ?? null, title: video?.summary.title ?? null, state: "running", steps: stepsAt(kind, p), note: null, problem: null, clips_done: 0, clips_total: null, results_ready: kind !== "find", waiting: null, started_at: NOW, finished_at: null },
      p,
      video,
      ids: [],
      size: "1080",
      options: {},
      shown: 0,
      ...extra,
    };
    runs.push(run);
    return run;
  }

  /** The cards that exist at this point of a find job: they arrive one by one while the clips are made. */
  const shownAt = (p: number, video: Video) => (p < 0.6 ? 0 : Math.min(total(video), Math.floor(((p - 0.6) / 0.4) * (total(video) + 1))));
  const sentencesAt = (p: number) => Math.floor(Math.max(0, Math.min(1, (p - 0.1) / 0.35)) * SENTENCES.length);
  const ask = (video: Video, box: Rect | null, confirmed = false): FacecamAsk => ({ frame: FRAME, video_width: video.summary.width, video_height: video.summary.height, box, confirmed });
  const guessBox = (video: Video): Rect => ({ x: Math.round(video.summary.width * 0.72), y: Math.round(video.summary.height * 0.6), width: Math.round(video.summary.width * 0.24), height: Math.round(video.summary.height * 0.27) });
  const cameraFor = (video: Video) => (video.content === "gaming" ? ask(video, scenario === "waiting_no_cam" ? null : guessBox(video)) : null);

  function advance(run: Run) {
    if (run.job.state !== "running") return;
    const video = run.video;
    if (run.job.kind === "find" && video) {
      run.p = Math.min(1, run.p + 0.03);
      const before = run.shown;
      run.shown = shownAt(run.p, video);
      show(video, run.shown);
      if (run.p >= 0.6 && !video.facecam) {
        video.facecam = cameraFor(video);
        if (video.facecam) say({ type: "camera", video_key: video.summary.key });
      }
      const was = written.get(video.summary.key) ?? 0;
      const now = sentencesAt(run.p);
      if (now > was) {
        written.set(video.summary.key, now);
        say({ type: "transcript", video_key: video.summary.key, text: SENTENCES.slice(was, now).join(" ") + " " });
      }
      for (let n = before; n < run.shown; n++) say({ type: "clip", video_key: video.summary.key, clip_id: video.cards[n].id });
    } else {
      run.p = Math.min(1, run.p + 0.25);
    }
    if (run.p >= 1) complete(run);
    else emit(run);
  }

  function complete(run: Run) {
    const { video } = run;
    run.p = 1;
    run.job = { ...run.job, state: "done", finished_at: NOW, results_ready: true };
    if (video) {
      const key = video.summary.key;
      const options = run.options as { layout?: string; style?: string; sounds_on?: boolean; music?: boolean; hook?: boolean; blur_mature?: boolean; swears?: SwearMode; box?: Rect | null };
      switch (run.job.kind) {
        case "find":
          video.summary = { ...video.summary, took_secs: 754 };
          show(video, total(video));
          ticks[key] = video.cards.slice(0, video.shown).filter((c) => c.ticked).map((c) => c.id);
          break;
        case "more":
          show(video, Math.min(video.cards.length, video.shown + 2));
          break;
        case "camera":
          if (video.facecam) video.facecam = { ...video.facecam, box: options.box ?? null, confirmed: true };
          break;
        case "restyle":
          video.cards = video.cards.map((c) => ({ ...c, layout: options.layout ?? c.layout, style: options.style ?? c.style, sounds_on: options.sounds_on ?? c.sounds_on, swears: options.swears ?? c.swears }));
          // Music off takes the song off every clip; music on gives each clip that has none a song.
          if (options.music === false) video.cards = video.cards.map((c) => ({ ...c, music_on: false, song: null }));
          if (options.music) video.cards = video.cards.map((c, n) => (c.music_on ? c : { ...c, music_on: true, song: SONG_CARDS[n % SONG_CARDS.length] }));
          // The hook on or off for every clip.
          if (options.hook !== undefined) video.cards = video.cards.map((c) => ({ ...c, hook_on: options.hook! }));
          // The 18+ blur on or off, on the clips that have 18+ parts.
          if (options.blur_mature !== undefined) video.cards = video.cards.map((c) => (hasMature(c) ? { ...c, blur_mature: options.blur_mature! } : c));
          break;
        case "export": {
          const label = (SIZES[String(video.summary.height)] ?? SIZES["1080"]).find((s) => s.id === run.size)?.label ?? "1080p";
          video.cards = video.cards.map((c) => (run.ids.includes(c.id) ? { ...c, exported: [...c.exported.filter((e) => e.size !== label), { size: label, path: `/Users/you/Movies/Clipkit/${video.summary.title}/${c.title}/${c.title}.mp4` }] } : c));
          video.summary = { ...video.summary, exported: video.cards.filter((c) => c.exported.length).length };
          break;
        }
      }
      run.shown = run.job.kind === "export" ? run.ids.length : video.shown;
    }
    emit(run);
    if (video) say({ type: "clip", video_key: video.summary.key, clip_id: "" });
    if (run.job.kind === "find") startNext();
  }

  /** The finds that wait, in order, each behind the one just ahead of it (the first behind the one being worked on). */
  function renumber() {
    let ahead = runs.find((r) => r.job.kind === "find" && r.job.state === "running");
    let place = 2;
    for (const run of runs) {
      if (run.job.state !== "queued") continue;
      const waiting = ahead ? { place: place++, behind: ahead.job.title ?? "the video ahead" } : null;
      if (waiting?.place !== run.job.waiting?.place || waiting?.behind !== run.job.waiting?.behind) {
        run.job = { ...run.job, waiting };
        say({ type: "job", job: run.job });
      }
      ahead = run;
    }
  }

  /** When no find is running, the first queued one starts, as the engine's line does. */
  function startNext() {
    if (runs.some((r) => r.job.kind === "find" && r.job.state === "running")) return renumber();
    const run = runs.find((r) => r.job.kind === "find" && r.job.state === "queued");
    if (!run) return;
    const options = run.options as unknown as FindOptions;
    const video = options.content_type === "gaming" ? gaming : podcast;
    show(video, 0);
    video.summary = { ...video.summary, state: "working" };
    video.facecam = null;
    written.set(video.summary.key, 0);
    run.video = video;
    run.p = 0.01;
    run.job = { ...run.job, state: "running", video_key: video.summary.key, title: video.summary.title, waiting: null };
    emit(run);
    renumber();
  }

  if (!freeze) setInterval(() => runs.forEach(advance), 450);

  // ---- The scenario's starting state ----
  const startFind = (video: Video, p: number) => {
    const run = newRun("find", video, p);
    run.shown = shownAt(p, video);
    show(video, run.shown);
    written.set(video.summary.key, sentencesAt(p));
    if (p >= 0.6) video.facecam = cameraFor(video);
    emit(run);
  };
  if (scenario === "waiting") startFind(podcast, 0.3);
  else if (scenario === "waiting_gaming" || scenario === "waiting_no_cam") startFind(gaming, 0.62);
  else if (scenario === "cards" || scenario === "cards_720") {
    const video = scenario === "cards" ? podcast : small;
    const run = newRun("find", video, 1);
    run.job = { ...run.job, state: "done", finished_at: NOW, results_ready: true };
    video.summary = { ...video.summary, took_secs: 754 };
    show(video, total(video));
    ticks[video.summary.key] = video.cards.slice(0, video.shown).filter((c) => c.ticked).map((c) => c.id);
    video.cards[0] = { ...video.cards[0], exported: [{ size: "1080p", path: `/Users/you/Movies/Clipkit/${video.cards[0].title}.mp4` }] };
    video.summary = { ...video.summary, exported: 1 };
    written.set(video.summary.key, SENTENCES.length);
    emit(run);
  }
  for (const video of past) {
    video.cards = video.cards.map((c, i) => (i < video.summary.exported ? { ...c, exported: [{ size: "1080p", path: `/Users/you/Movies/Clipkit/${c.title}.mp4` }] } : c));
    written.set(video.summary.key, SENTENCES.length);
  }

  const lastRun = (video: Video) => [...runs].reverse().find((r) => r.video === video);
  const find = (key: string): Video => {
    const video = videos.get(key);
    if (!video || deleted.has(key)) throw toProblem(problemOf("bad_input", "That video is not in the library.", null, key));
    return video;
  };
  const results = (video: Video): Results => {
    const run = lastRun(video);
    const defaults = video.cards.filter((c) => c.ticked).map((c) => c.id);
    const clips = video.cards.slice(0, video.shown).map((c) => ({ ...c, ticked: (ticks[video.summary.key] ?? defaults).includes(c.id) }));
    const finding = run?.job.kind === "find" && run.job.state === "running";
    return {
      video: { ...video.summary, clips: clips.length },
      job: run?.job ?? null,
      clips: clips.sort((a, b) => b.total - a.total),
      more_available: finding || video.summary.state !== "ready" ? 0 : video.cards.length - video.shown,
      sizes: SIZES[String(Math.min(2160, video.summary.height))] ?? SIZES["1080"],
      facecam: video.facecam,
      export_folder: `/Users/you/Movies/Clipkit/${video.summary.title}`,
      picked_with: "Sonnet 5.5",
      cost: { ai: video.summary.cost, speech: video.summary.cost ? { service: "Deepgram", minutes: 48, usd: 0.21 } : null },
      picture_cleared: freed.has(video.summary.key),
    };
  };
  // About what a real one takes: the downloaded picture is most of it (a minute of video is about 35 MB).
  const bytesOf = (video: Video) => Math.round((video.summary.duration / 60) * 35_000_000 * (video.summary.clips > 0 ? 1 : 0.2)) + 30_000_000;
  const freeableOf = (video: Video) => (freed.has(video.summary.key) || video.summary.origin.startsWith("/") ? 0 : Math.round(bytesOf(video) * 0.9));
  const working = (key: string) => runs.some((r) => r.video?.summary.key === key && (r.job.state === "running" || r.job.state === "queued"));
  const stillWorking = () => toProblem(problemOf("busy", "This video is being worked on right now.", "Stop it first (Cancel), then delete it."));
  const gone = (video: Video, bytes: number) => {
    deleted.add(video.summary.key);
    return { videos: 1, bytes, skipped: 0 };
  };
  const start = (kind: JobKind, key: string, extra: Partial<Run> = {}): JobView => {
    const run = newRun(kind, find(key), 0, extra);
    emit(run);
    return run.job;
  };

  return {
    choices: async () => CHOICES,
    estimateJob: async () => ({ usd: 0, credits: 0, minutes: null, approximate: false }),
    guessType: async (input) => (/game|play|stream|elden|minecraft|fortnite|gta/i.test(input) ? "gaming" : "podcast"),
    async findClips(options) {
      if (!options.input.trim()) throw toProblem(problemOf("bad_input", "There is no video link yet.", "Paste a video link, or choose a video file."));
      // A second video waits in line behind the one being made, and starts when it finishes.
      const ahead = [...runs].reverse().find((r) => r.job.kind === "find" && (r.job.state === "running" || r.job.state === "queued"));
      if (ahead) {
        const waits = runs.filter((r) => r.job.state === "queued").length;
        const run = newRun("find", null, 0, { options: { ...options } });
        run.job = { ...run.job, state: "queued", title: options.input.trim(), waiting: { place: waits + 2, behind: ahead.job.title ?? ahead.job.video_key ?? "the video ahead" } };
        emit(run);
        return run.job;
      }
      // "stalled" fails the first link only: the second try (the Try again button) goes through.
      const refused = scenario === "blocked" ? BLOCKED : FAILURES[scenario] ?? (scenario === "stalled" && !stalledOnce ? STALLED : null);
      if (refused && /^https?:/.test(options.input)) {
        stalledOnce = scenario === "stalled";
        const run = newRun("find", null, 0.02);
        queueMicrotask(() => {
          run.job = { ...run.job, state: "failed", finished_at: NOW, problem: refused };
          say({ type: "job", job: run.job });
        });
        return run.job;
      }
      const video = options.content_type === "gaming" ? gaming : podcast;
      show(video, 0);
      video.summary = { ...video.summary, state: "working" };
      video.facecam = null;
      written.set(video.summary.key, 0);
      const run = newRun("find", video, 0.01, { options: { ...options } });
      emit(run);
      return run.job;
    },
    listVideos: async () => [...videos.values()].filter(inLibrary).map((v) => v.summary).sort((a, b) => b.updated_at - a.updated_at),
    openVideo: async (key) => results(find(key)),
    listClips: async () =>
      [...videos.values()]
        .filter(inLibrary)
        .sort((a, b) => b.summary.updated_at - a.summary.updated_at)
        .flatMap((video) =>
          results(video).clips.map((card) => ({
            video_key: video.summary.key, video_title: video.summary.title, video_updated_at: video.summary.updated_at, content_type: video.summary.content_type, id: card.id, title: card.title,
            total: card.total, shown: card.shown, label: card.label, category: card.category || null, preview: card.preview, poster: card.poster, exported: card.exported.length,
          })),
        ),
    async storageUsage() {
      const listed = [...videos.values()].filter(inLibrary);
      const use = listed.map((v) => ({ key: v.summary.key, title: v.summary.title, state: v.summary.state, updated_at: v.summary.updated_at, clips: v.summary.clips, bytes: bytesOf(v) - (freed.has(v.summary.key) ? Math.round(bytesOf(v) * 0.9) : 0), freeable_bytes: freeableOf(v) }));
      const videosBytes = use.reduce((sum, v) => sum + v.bytes, 0);
      return { total_bytes: videosBytes + 574_000_000, videos_bytes: videosBytes, videos: use.sort((a, b) => b.bytes - a.bytes) };
    },
    async deleteVideo(key) {
      const video = find(key);
      if (working(key)) throw stillWorking();
      return gone(video, bytesOf(video));
    },
    async freeUpVideo(key) {
      const video = find(key);
      if (working(key)) throw stillWorking();
      const bytes = freeableOf(video);
      freed.add(key);
      return { videos: 1, bytes, skipped: 0 };
    },
    async deleteOldVideos(days) {
      const old = [...videos.values()].filter((v) => inLibrary(v) && v.summary.updated_at < NOW - days * DAY);
      const total = { videos: 0, bytes: 0, skipped: 0 };
      for (const video of old) {
        if (working(video.summary.key)) total.skipped += 1;
        else {
          const one = gone(video, bytesOf(video));
          total.videos += one.videos;
          total.bytes += one.bytes;
        }
      }
      return total;
    },
    async currentJob() {
      return runs.find((r) => r.job.state === "running" || r.job.state === "queued")?.job ?? null;
    },
    jobLine: async () => runs.filter((r) => r.job.state === "running" || r.job.state === "queued").map((r) => r.job),
    thisMac: async () => ({
      line: "MacBook Air · 24 GB · 8 cores",
      auto: 1,
      auto_why: "No fan, so Auto makes one video at a time.",
      warn_two: "Your MacBook Air has no fan: two at once makes each one slower and the Mac warm. One at a time finishes sooner.",
    }),
    runDetails: async (key) => {
      const run = lastRun(find(key));
      return run?.job.kind === "find" && run.job.state === "done" ? ["Rendering 4m 12s · peak 3.1 GB · Mac stayed cool", "Picking clips 1m 5s"] : [];
    },
    getJob: async (id) => runs.find((r) => r.job.id === id)?.job ?? null,
    async cancelJob(id) {
      const run = runs.find((r) => r.job.id === id);
      if (!run || (run.job.state !== "running" && run.job.state !== "queued")) return false;
      run.job = { ...run.job, state: "cancelled", finished_at: NOW, waiting: null };
      if (run.video) run.video.summary = { ...run.video.summary, state: run.video.shown > 0 ? "ready" : "cancelled" };
      say({ type: "job", job: run.job });
      if (run.job.kind === "find") startNext();
      return true;
    },
    async setTicks(key, ids) {
      ticks = { ...ticks, [key]: ids };
    },
    restyle: async (key, options) => start("restyle", key, { options: { ...options } }),
    showMore: async (key) => start("more", key),
    setCamera: async (key, box) => start("camera", key, { options: { box } }),
    exportClips: async (key, ids, size) => start("export", key, { ids, size }),
    transcriptText: async (key) => SENTENCES.slice(0, written.get(key) ?? 0).join(" ") + " ",
    renderPreview: async (key, clip, size = 540) => ({
      clip,
      file: `/mock/${key}/drafts/${clip}/draft.mp4`,
      version: `${key}-${clip}-${(looks += 1)}`,
      seconds: 42.3,
      width: size,
      height: (size / 9) * 16,
      pieces: 16,
      made: 1,
      bases_made: 0,
      captions_redrawn: false,
      sound_kept: true,
      unchanged: false,
      timings: { captions: 0, sound: 0, pieces: 0.4, join: 0.1, total: 0.6 },
    }),
    makeCover: async (_key, clip) => poster(clip.length * 37),
    saveCover: async () => true,
    assetUrl: (path) => path,
    chooseFile: async () => "/Users/you/Movies/My video.mp4",
    chooseSubtitles: async () => "/Users/you/Movies/My video.srt",
    onFileDrop: async () => () => {},
  };
}
