import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import openingsFile from "../../../../crates/engine/src/recipes/openings.json";
import type { Card, JobView, Problem, ReadyMadeStyle, StudioLook, StudioPicture, StyleBlocked, StyleCatalog, StyleChoice, StyleGroup, StyleGroupId, StyleKind, StyleSection } from "../bridge/types";
import { useBridge } from "../context";
import { StopUsingIt, useMyStyle } from "../lib/myStyle";
import { describeError } from "../lib/log";
import { toProblem } from "../lib/problem";
import { ART, backgroundOf, carriedTo, cutoutNotes, choiceOfClip, choiceWith, choiceOfStyle, endingStart, frameNotes, groupIsFor, groupMatters, groupMoment, groupsOf, keepingMoves, leadNotes, notPlanned, ownOf, plansNeeded, stepMissing, withPlans, frameHeightOf, inputsFor, previewClip, previewCutoutNote, sectionsFor, stillMoment, stylesOfKind, styleOfChoice, summaryOf, unavailableFor, toSource, withStarts, type Behind, type Opening, type TypedInput } from "../lib/studio";
import { neighbour } from "../lib/results";
import { useShortcuts } from "../lib/shortcuts";
import { Button, ErrorNotice, Spinner } from "../ui";
import { ShortcutsDialog, ShortcutsLink } from "../ui/Shortcuts";
import { Numbers, OptionGroup, SongSource, Typed } from "./studio/Options";
import { StudioPreview, type PreviewHandle } from "./studio/Preview";
import { StillsContext, Tile } from "./studio/Still";
import type { PictureSource } from "./studio/draw";
import { Stills, captureFrame, pictureFrame } from "./studio/stills";

const OPENINGS = openingsFile as Record<string, Opening>;
const COMPACT_BELOW = 760;
/** How long the preview waits after the last key of a typed word, colour or file before it is drawn from it (the boxes themselves answer at once). */
const TYPING_MS = 150;
/** The music's three numbers: kept apart from the rest of the choice, so that dragging one touches nothing else on the screen. */
type Music = Pick<StyleChoice, "musicVolume" | "musicPeak" | "musicRise">;
const musicOf = ({ musicVolume, musicPeak, musicRise }: StyleChoice): Music => ({ musicVolume, musicPeak, musicRise });
/** What the preview's clip is made from besides the picks of the groups. */
const CLIP_FIELDS = ["handle", "subLine", "logo", "name", "pollQuestion", "pollA", "pollB", "commentText"] as const;
/** The shortcuts a gaming video has no use for: a saved style is the one new podcasts get. */
const NOT_FOR_GAMING = ["saveAsMine"] as const;
/** How long after a step change the button that was "Next" does not apply (milliseconds): a second click or a held Return meant for "Next" lands on it. */
const JUST_STEPPED_MS = 500;
/** How long the engine may take to hand over a frame for the stills (milliseconds) before the video the window plays is tried instead. */
const FRAME_MS = 8000;
/** The chips over the templates, in the order they are shown: by how the picture sits, and the cards. */
const FILTER_NAMES: Record<string, string> = { full: "Full screen", window: "Window", whole: "Whole shot", cards: "Cards" };
const FILTER_ORDER = Object.keys(FILTER_NAMES);
/** A tag the list above does not name goes after the named ones. */
const filterRank = (tag: string) => (FILTER_ORDER.indexOf(tag) + 1 || FILTER_ORDER.length + 1);
/** The two ways to choose: a whole look at once, or one thing at a time. */
type Mode = "templates" | "manual";

/** The width, in pixels, the still of a ready-made look is drawn at (a tile is about half as wide on screen). */
const LOOK_STILL = 360;

/**
 * The templates, in the page: each a picture of the person's clip in that look with its name under it, filtered by tag. The first is "None", a plain clip.
 * Picking one sets everything. A look that has an option not built yet is shown switched off. `words`: what the chosen template needs typed (a post card's
 * name), shown above the tiles.
 */
const Gallery = memo(function Gallery({ styles, tags, current, choiceOf, onPick, words }: { styles: ReadyMadeStyle[]; tags: string[]; current: ReadyMadeStyle | null; choiceOf: (style: ReadyMadeStyle) => StyleChoice; onPick: (style: ReadyMadeStyle) => void; words?: ReactNode }) {
  const [filter, setFilter] = useState("all");
  const shown = styles.filter((style) => filter === "all" || style.tags.includes(filter));
  return (
    <>
      {tags.length > 0 ? (
        <div className="studio-chips" role="group" aria-label="Filter the templates">
          {["all", ...[...tags].sort((a, b) => filterRank(a) - filterRank(b))].map((tag) => (
            <button key={tag} type="button" className="studio-chip" aria-pressed={filter === tag} onClick={() => setFilter(tag)}>
              {tag === "all" ? "All" : (FILTER_NAMES[tag] ?? tag.charAt(0).toUpperCase() + tag.slice(1))}
            </button>
          ))}
        </div>
      ) : null}
      {words}
      <div className="studio-gallery" role="group" aria-label="Templates">
        <div className="studio-tiles">
          {shown.map((style) => (
            <Tile key={style.id} label={style.label} title={style.description} choice={choiceOf(style)} width={LOOK_STILL} eager pressed={current?.id === style.id} disabled={style.status !== "ready"} note={style.status === "ready" ? null : "Coming soon"} onClick={() => onPick(style)} />
          ))}
        </div>
        {shown.length === 0 ? <p className="muted small">No templates here.</p> : null}
      </div>
    </>
  );
});

/** The steps in a line: all of them, the one on screen marked and those already gone through ticked. Any can be pressed. */
function StepLine({ sections, step, done, onStep }: { sections: StyleSection[]; step: number; done: ReadonlySet<string>; onStep: (index: number) => void }) {
  return (
    <ol className="studio-steps" aria-label="Steps">
      {sections.map((section, index) => {
        const ticked = index !== step && done.has(section.id);
        return (
          <li key={section.id}>
            <button type="button" className="studio-step" aria-current={index === step ? "step" : undefined} data-done={ticked || undefined} onClick={() => onStep(index)}>
              <span className="studio-step-num" aria-hidden>
                {ticked ? "✓" : index + 1}
              </span>
              <span>{section.title}</span>
              {ticked ? <span className="visually-hidden"> (done)</span> : null}
            </button>
          </li>
        );
      })}
    </ol>
  );
}

/** A function that stays the same from one render to the next and always runs the latest one given: what a memoised child can be handed. */
function useLatestCallback<A extends unknown[], R>(fn: (...args: A) => R): (...args: A) => R {
  const ref = useRef(fn);
  ref.current = fn;
  return useCallback((...args: A) => ref.current(...args), []);
}

/**
 * The Style Studio for one clip: a live preview that stays in view, and two ways to choose beside it. Templates (where it opens): the ready-made looks as
 * pictures of the clip itself, the first of them "None", a plain clip; picking one sets everything. Manual: the sections the list offers as steps, one at a
 * time (Frame, Captions, Title...), with Back and Next under them, showing whatever a template set; the options a still can show are small pictures too.
 * What the list keeps but does not offer (the cards, the moves) stays as the clip or the template has it. Nothing is made until one of the apply buttons is
 * pressed; the preview is drawn here from the clip itself, so choices show at once.
 *
 * The choice is kept in parts so that a change touches only what it should: `picks` (everything but the music's numbers, at once), `music` (the numbers,
 * which the preview does not draw), and `seen`, which the preview and the engine's check are made from: the same as `picks`, but a word being typed
 * arrives a moment after the last key.
 */
export function StyleStudio({ videoKey, kind = "podcast", cards, clipId, onClose, onStarted }: { videoKey: string; kind?: StyleKind; cards: Card[]; clipId: string; onClose: () => void; onStarted: (job: JobView) => void }) {
  const bridge = useBridge();
  const [catalog, setCatalog] = useState<StyleCatalog | null>(null);
  const [clip, setClip] = useState(clipId);
  const [look, setLook] = useState<StudioLook | null>(null);
  /** The data of another clip is on its way: the last one stays on screen, dimmed, until it is here. */
  const [loading, setLoading] = useState(false);
  /** The small copy of the picture that the window can play, for a video it cannot play as it is: `"making"` until it is there, `"failed"` when it cannot be made. */
  const [copy, setCopy] = useState<StudioPicture | "making" | "failed" | null>(null);
  const [picks, setPicks] = useState<StyleChoice | null>(null);
  const [seen, setSeen] = useState<StyleChoice | null>(null);
  const [music, setMusic] = useState<Music | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [lookProblem, setLookProblem] = useState<Problem | null>(null);
  const { mine, setMine, stop: stopMine } = useMyStyle(setProblem);
  /** The options that do not go with the choice now (a card with another frame...), asked of the engine each time the picks of the groups change. */
  const [blocked, setBlocked] = useState<StyleBlocked[]>([]);
  const [saidSaved, setSaidSaved] = useState(false);
  const [busy, setBusy] = useState<"clip" | "all" | "mine" | null>(null);
  /** The step on screen (a place in `sections`), and the steps the person has been on. */
  const [step, setStep] = useState(0);
  const [done, setDone] = useState<ReadonlySet<string>>(() => new Set());
  const [mode, setMode] = useState<Mode>("templates");
  /** The person's song folder (the settings'): undefined until it is read, null when none is set. */
  const [songFolder, setSongFolder] = useState<string | null | undefined>(undefined);
  /** Where the window can show each picture the person chose (a background): asked for when it is chosen. */
  const [shown, setShown] = useState<Record<string, string>>({});
  const [compact, setCompact] = useState(false);
  const [help, setHelp] = useState(false);
  const preview = useRef<PreviewHandle>(null);
  const latest = useRef<StyleChoice | null>(null);
  latest.current = picks;
  /** The plan keys asked of the engine for the clip on screen. */
  const asked = useRef(new Set<string>());
  const onLook = useRef<StudioLook | null>(null);
  onLook.current = look;
  const settle = useRef(0);
  const root = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLElement>(null);
  /** When the step last changed (the window's clock). */
  const stepped = useRef(-Infinity);
  const shownRef = useRef(shown);
  shownRef.current = shown;
  /** Whether a template was picked: it sets the groups the screen does not offer on purpose, so they go with the choice to other clips. */
  const templated = useRef(false);
  /** The frames of the clip on screen that the stills are drawn from, by moment: asked for once each, forgotten with the clip. */
  const frames = useRef(new Map<string, Promise<PictureSource | null>>());
  useEffect(() => () => frames.current.clear(), [videoKey, clip]);

  const sections = useMemo(() => (catalog ? sectionsFor(catalog) : []), [catalog]);
  // Every group of the list, offered as a step or not: all of them are part of the choice.
  const groupIds = useMemo(() => (catalog ? groupsOf(catalog).map((group) => group.id) : []), [catalog]);
  /** The whole choice, as the engine takes it. */
  // (A song that gets louder at the end has to end louder than it sits, or the engine refuses it: the end, which the screen does not show, is sent a
  // little above the volume when the volume was moved past it. The number itself stays as the clip had it.)
  const full = useMemo(() => {
    if (!picks || !music) return null;
    const peak = sections.flatMap((section) => section.numbers ?? []).find((spec) => spec.id === "peak");
    const rises = !!peak && peak.used_by.includes(picks.music) && music.musicPeak <= music.musicVolume;
    return { ...picks, ...music, ...(rises ? { musicPeak: Math.min(peak.max, music.musicVolume + 3) } : {}) };
  }, [picks, music, sections]);
  const fullRef = useRef(full);
  fullRef.current = full;
  const groupKey = picks ? groupIds.map((id) => picks[id]).join("|") : "";
  // What the option groups read of the choice is the pick of each group: the same object until one changes, so that typing does not draw them again.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const groupPicks = useMemo(() => picks, [groupKey]);

  useEffect(() => {
    void bridge.styleCatalog(kind).then(setCatalog, (thrown) => setLookProblem(toProblem(thrown)));
  }, [bridge, kind]);
  useEffect(() => () => window.clearTimeout(settle.current), []);
  useEffect(() => void bridge.getSettings().then((saved) => setSongFolder(saved.music_folder ?? null), () => setSongFolder(null)), [bridge]);

  // The clip's own data. The first time, the choice is the clip's own look where it can be told, else the list's defaults; after that it is the person's.
  // The last clip stays on screen until this one is here. A picture the window cannot play (AV1, a video file outside Clipkit's folder) is played from a
  // small copy, made the first time: the engine says at once (before the look is made) whether one is needed, and the copy is started then.
  useEffect(() => {
    if (!catalog) return;
    let current = true;
    setLookProblem(null);
    setLoading(true);
    // Where the picture is could not be told (it is told again with the look): no copy is started yet. A copy that fails is said when the look is here.
    const early = bridge.studioPicture(videoKey, clip).then(
      (found) => (found.picture && !found.picture.playable ? bridge.studioPreviewCopy(videoKey, clip) : null),
      () => null,
    );
    early.catch(() => {});
    asked.current = new Set();
    bridge.studioLook(videoKey, clip).then(
      (loaded) => {
        if (!current) return;
        setLook(loaded);
        setLoading(false);
        const own = choiceOfClip(catalog, loaded.clip, OPENINGS);
        if (!latest.current) {
          latest.current = own;
          setPicks(own);
          setSeen(own);
          setMusic(musicOf(own));
        } else if (!templated.current && loaded.clip.id !== onLook.current?.clip.id) {
          // Another clip: what the person sees stays, and what the screen does not show (its card, its opening, its big moments, its cuts) is this clip's
          // own, so that applying to it does not put the last clip's there.
          const carried = carriedTo(catalog, latest.current, own);
          window.clearTimeout(settle.current);
          latest.current = carried;
          setPicks(carried);
          setSeen(carried);
        }
        if (!loaded.picture || loaded.picture.playable) {
          setCopy(null);
          return;
        }
        setCopy("making");
        void early.then((made) => made ?? bridge.studioPreviewCopy(videoKey, clip)).then(
          (made) => current && setCopy(made),
          () => current && setCopy("failed"),
        );
      },
      (thrown) => {
        if (!current) return;
        setLook(null);
        setLoading(false);
        setLookProblem(toProblem(thrown));
      },
    );
    return () => {
      current = false;
    };
  }, [bridge, catalog, videoKey, clip]);

  // A logo or background picture the clip already has (chosen when it was last styled) is made showable too, so that the preview draws it.
  useEffect(() => {
    for (const file of [picks?.logo, picks?.bgImage, ...Object.values(look?.art ?? {})]) {
      if (!file || shown[file] !== undefined) continue;
      setShown((now) => ({ ...now, [file]: "" }));
      bridge.showPicture(file).then(
        (address) => setShown((now) => ({ ...now, [file]: address })),
        () => {},
      );
    }
  }, [bridge, picks?.logo, picks?.bgImage, look?.art, shown]);

  // What does not go with the choice depends on the groups' picks alone: asked again only when one of them changes.
  useEffect(() => {
    if (!groupKey || !fullRef.current) return;
    let current = true;
    bridge.styleBlocked(fullRef.current, kind).then(
      (found) => current && setBlocked(found),
      () => current && setBlocked([]),
    );
    return () => {
      current = false;
    };
  }, [bridge, groupKey, kind]);

  useEffect(() => {
    const element = root.current;
    if (!element) return;
    // A width of 0 is a window that has not been laid out (a test); not narrow.
    const measure = () => setCompact(element.clientWidth > 0 && element.clientWidth < COMPACT_BELOW);
    measure();
    const watcher = new ResizeObserver(measure);
    watcher.observe(element);
    return () => watcher.disconnect();
  }, []);

  // The preview's clip and everything made from it change only with what feeds them: the groups' picks and the typed words, not the music's numbers.
  const clipKey = seen ? JSON.stringify([groupIds.map((id) => seen[id]), CLIP_FIELDS.map((field) => seen[field])]) : "";
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const drawn = useMemo(() => (look && catalog && seen ? previewClip(look, catalog, seen, OPENINGS) : null), [look, catalog, clipKey]);
  // A frame picked for the first time is planned by the engine now (a moment): the picture before it stays until its plan is here, so that no wrong frame flashes.
  const lastMade = useRef<typeof drawn>(null);
  const planning = !!(drawn && look && !drawn.plan && notPlanned(look, drawn.key));
  const made = planning && lastMade.current?.clip.id === drawn?.clip.id ? lastMade.current : drawn;
  if (!planning) lastMade.current = drawn;
  const styles = useMemo(() => (catalog ? stylesOfKind(catalog) : null), [catalog]);
  // The plans the screen shows that the engine has not made yet (a frame picked now, the option tiles round it, the ready-made looks): asked for once each,
  // and put with the rest when they come.
  useEffect(() => {
    if (!look || !catalog || !seen || !styles) return;
    const looks = styles.styles.map((style) => choiceOfStyle(catalog, style, {}));
    const missing = plansNeeded(catalog, seen, look, looks).filter((key) => notPlanned(look, key) && !asked.current.has(key));
    if (missing.length === 0) return;
    for (const key of missing) asked.current.add(key);
    const id = look.clip.id;
    bridge.studioLook(videoKey, clip, missing).then(
      (more) => setLook((now) => (now && now.clip.id === id && more.clip.id === id ? withPlans(now, more) : now)),
      // A plan that could not be fetched leaves its frame as it is drawn now; the engine says what is wrong when the choice is applied.
      () => {},
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [look, catalog, styles, clipKey, bridge, videoKey, clip]);
  const current = useMemo(() => (catalog && picks && styles ? styleOfChoice(catalog, picks, styles.styles) : null), [catalog, picks, styles]);
  const picture = look?.picture?.playable ? look.picture : typeof copy === "object" ? copy : null;
  const videoUrl = picture ? bridge.assetUrl(picture.file) : null;
  const shownLook = useMemo(() => (look ? { ...look, picture } : null), [look, picture]);
  const behind = useMemo(() => (catalog && seen ? behindOf(catalog, seen, shown, look?.art) : null), [catalog, seen, shown, look?.art]);
  const unplanned = made ? (look?.unplanned[made.key] ?? null) : null;
  // What is not for this clip (a frame for two people when no shot has two) is switched off with the rest; and what the clip could not be cut for is said.
  // (And what this clip cannot have: a gaming frame with the face in it, when the clip has no camera.)
  const allBlocked = useMemo(() => [...blocked, ...(look?.blocked ?? []), ...(catalog && look ? unavailableFor(catalog, look) : [])], [blocked, look, catalog]);
  const cutoutLine = useMemo(() => (catalog && seen ? previewCutoutNote(catalog, seen) : null), [catalog, seen]);
  const notes = useMemo(() => new Map([...frameNotes(made?.plan), ...(catalog && seen ? cutoutNotes(catalog, seen, look?.matte_poor) : []), ...(seen ? leadNotes(seen, look) : [])].map((entry) => [entry.group, entry.note])), [made, catalog, seen, look?.matte_poor, look?.no_lead]);
  const summary = useMemo(() => (catalog && picks ? summaryOf(catalog, picks, ["frame", "capLook", "headline", ...(picks.template === "none" ? [] : (["template"] as const)), "music"]) : ""), [catalog, picks]);
  // The stills of this clip: one frame of its picture, at a moment a caption is on screen, drawn again for each choice a tile shows. Made again for another
  // clip or another picture; what is typed (a handle, a colour) or chosen as a picture is part of what tells two stills apart.
  const stills = useMemo(() => {
    // While the copy the window can play is being made there is no picture to take a frame of: the stills wait for it, so that none is drawn twice.
    if (!look || !catalog || copy === "making") return null;
    const t = stillMoment(look.clip);
    const { kept } = look.clip;
    const start = picture?.source_start ?? 0;
    return new Stills<StyleChoice>({
      // The engine's picture file of the moment first: a frame taken from a video element comes out empty in the app's window. Then the video the
      // window plays (the mock-up in a browser has nothing else); then none, and the stills are drawn plain. Why is put in the log.
      frame: (moment) => {
        // Asked for and decoded once for a clip and a moment, however often the stills are made again (they are whenever a plan arrives): kept here, outside them.
        const at = toSource(kept, moment);
        const key = `${videoKey}|${clip}|${at.toFixed(3)}|${videoUrl ?? ""}`;
        let found = frames.current.get(key);
        if (!found) {
          found = (async () => {
            const why: string[] = [];
            // The engine has a moment to make the picture; a call that never answers must not hold every still up.
            const late = new Promise<null>((resolve) => window.setTimeout(() => resolve(null), FRAME_MS));
            const answer = await Promise.race([bridge.studioFrame(videoKey, clip, at).catch((thrown) => `!${describeError(thrown)}`), late.then(() => "!no answer in time")]);
            const refused = typeof answer === "string" ? answer.slice(1) : null;
            if (refused) why.push(`the engine made no picture (${refused})`);
            const frame = typeof answer === "string" ? null : answer;
            // The frame's matte comes with it when somebody can be cut out of it; with none, the stills are drawn as the look falls back.
            const made = frame ? await pictureFrame(bridge.assetUrl(frame.file), frame.matte ? bridge.assetUrl(frame.matte) : undefined) : null;
            if (made) return made;
            if (frame) why.push("the window could not show the engine's picture");
            const taken = videoUrl ? await captureFrame(videoUrl, Math.max(0, at - start), (problem) => why.push(`the video gave no frame (${problem})`)) : null;
            // Said only where the engine was asked and the stills are worse for it: the mock-up has no engine picture and says nothing.
            if (why.length > 0) void bridge.logFromWindow(taken ? "info" : "warn", "studio", `Stills: ${taken ? "frame taken from the video" : "drawn without the clip's picture"}: ${why.join("; ")}`);
            // A frame that could not be had is asked for again the next time, not remembered as missing.
            if (!taken) frames.current.delete(key);
            return taken;
          })();
          frames.current.set(key, found);
        }
        return found;
      },
      t,
      inputOf: (choice) => ({ clip: plannedClip(look, catalog, choice), frameHeight: frameHeightOf(choice), behind: behindOf(catalog, choice, shownRef.current, look.art), logoUrl: choice.logo ? shownRef.current[choice.logo] || null : null }),
      keyOf: (choice) => JSON.stringify([groupIds.map((id) => choice[id]), CLIP_FIELDS.map((field) => choice[field]), choice.bgColour, choice.bgFrom, choice.bgTo, choice.bgImage && shownRef.current[choice.bgImage], choice.logo && shownRef.current[choice.logo]]),
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [look, catalog, videoUrl, groupIds, copy === "making"]);
  useEffect(() => () => stills?.clear(), [stills]);
  // What the option tiles are drawn from: the choice the preview shows. A new one when a picture the person chose becomes showable, so that its tiles are drawn.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const stillsFrom = useMemo(() => (catalog && seen ? { catalog, base: seen } : null), [catalog, seen, shown]);
  // What the person typed or chose as a picture stays theirs when a template is picked.
  const ownKey = JSON.stringify(ownOf(seen));
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const keep = useMemo(() => ownOf(seen), [ownKey]);
  const styleChoice = useCallback((style: ReadyMadeStyle) => withStarts(catalog!, choiceOfStyle(catalog!, style, keep)), [catalog, keep]);
  const inputsOfGroup = useMemo(() => new Map<string, TypedInput[]>(catalog && picks ? inputsFor(catalog, picks).map((entry) => [entry.group, entry.inputs]) : []), [catalog, picks]);

  /** What the person did: `typing` for a word, a colour or a file, which reaches the preview a moment later. */
  const change = useLatestCallback((patch: Partial<StyleChoice>, played: StyleGroupId | false = false, typing = false) => {
    if (!picks || !catalog || !look) return;
    // Built on what was chosen last, even before the screen has drawn again (two presses in one moment both count).
    const next = withStarts(catalog, { ...(latest.current ?? picks), ...patch });
    latest.current = next;
    setPicks(next);
    window.clearTimeout(settle.current);
    if (typing) settle.current = window.setTimeout(() => setSeen(latest.current), TYPING_MS);
    else setSeen(next);
    setSaidSaved(false);
    setProblem(null);
    // An ending is played from a little before it, so that it is the first thing seen; how the clip starts is played from the start.
    if (played) preview.current?.playFrom(played === "bestFirst" ? 0 : endingStart(previewClip(look, catalog, next, OPENINGS).clip));
  });
  // An option brings what it needs of the rest with it (a card, the frame and size it is made for), so that it can be picked from the usual choice.
  // The same formula the option's tile is drawn from (`choiceWith`), so that a press makes what the tile showed.
  const pick = useLatestCallback((group: StyleGroup, option: string) => catalog && picks && change(choiceWith(catalog, latest.current ?? picks, group.id, option), group.play ? group.id : false));
  const type = useLatestCallback((patch: Partial<StyleChoice>) => change(patch, false, true));
  const pickImage = useLatestCallback(async (key: TypedInput["key"]) => {
    try {
      const file = await bridge.chooseImage();
      if (!file) return;
      setShown((now) => ({ ...now, [file]: "" }));
      const address = await bridge.showPicture(file);
      setShown((now) => ({ ...now, [file]: address }));
      change({ [key]: file });
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  });
  const resetTo = useLatestCallback((style: ReadyMadeStyle) => {
    if (!catalog || !full || !look) return;
    // The person's own words and pictures stay, as they are now (a word typed a moment ago too).
    const next = withStarts(catalog, choiceOfStyle(catalog, style, ownOf(latest.current ?? picks)));
    window.clearTimeout(settle.current);
    latest.current = next;
    setPicks(next);
    setSeen(next);
    templated.current = true;
    setProblem(null);
    setSaidSaved(false);
    preview.current?.playFrom(0);
  });
  // The typed things of each group, under it.
  const extras = useMemo(() => {
    const found = new Map<string, ReactNode>();
    if (picks) for (const [group, inputs] of inputsOfGroup) found.set(group, <Typed inputs={inputs} choice={picks} onChange={type} onPickImage={(key) => void pickImage(key)} />);
    return found;
  }, [inputsOfGroup, picks, type, pickImage]);

  async function run(which: "clip" | "all" | "mine") {
    if (!full) return;
    setBusy(which);
    setProblem(null);
    setSaidSaved(false);
    try {
      if (which === "mine") {
        setMine(await bridge.saveMyStyle(full));
        setSaidSaved(true);
      } else {
        // To all the clips goes what the person can see; each clip's own opening, big moments and cuts stay, unless a template set them on purpose.
        onStarted(await (which === "clip" ? bridge.applyStyle(videoKey, clip, full) : bridge.applyStyleToAll(videoKey, templated.current ? full : keepingMoves(full))));
      }
    } catch (thrown) {
      setProblem(toProblem(thrown));
      // What the engine refused for want of something (a logo, a handle, a card's words) is asked for on its own step: the person is taken there.
      const missing = catalog ? stepMissing(catalog, full) : null;
      const at = sections.findIndex((section) => section.id === missing);
      if (missing === "templates") show("templates");
      else if (at >= 0 && (mode !== "manual" || at !== step)) {
        setMode("manual");
        goTo(at, true);
      }
    } finally {
      setBusy(null);
    }
  }

  /** Shows a step, from its top. `focus`: the keyboard goes to it too (a number key); a press on Back or Next keeps the keyboard on that button, so that Return goes on. */
  function goTo(index: number, focus = false) {
    if (index < 0 || index >= sections.length) return;
    const leaving = sections[step]?.id;
    if (leaving && index !== step) setDone((now) => new Set(now).add(leaving));
    if (index !== step) stepped.current = performance.now();
    setStep(index);
    requestAnimationFrame(() => {
      root.current?.scrollIntoView?.({ block: "start" });
      if (focus) panel.current?.focus({ preventScroll: true });
    });
  }
  /** The clip `by` places on in the list, when there is one. */
  const moveClip = (by: number) => {
    const next = neighbour(cards.map((one) => one.id), clip, by);
    if (next && !loading) setClip(next);
  };
  /** The last step's main button: it stands where "Next" stood, so a press that comes right after a step change was meant for "Next" and is let go (and the wait starts again, so a held key never applies). */
  const applyAfterSteps = () => {
    const now = performance.now();
    if (now - stepped.current < JUST_STEPPED_MS) stepped.current = now;
    else void run("clip");
  };
  /** Shows the templates or the steps. */
  const show = (next: Mode) => {
    setMode(next);
    // The keyboard goes to what is shown: the button or tile that was pressed may be gone with the other mode.
    requestAnimationFrame(() => {
      root.current?.scrollIntoView?.({ block: "start" });
      panel.current?.focus({ preventScroll: true });
    });
  };
  const chooseSongFolder = async () => {
    try {
      const chosen = await bridge.chooseFolder(null);
      if (!chosen) return;
      await bridge.saveSettings({ ...(await bridge.getSettings()), music_folder: chosen });
      setSongFolder(chosen);
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  };
  // A saved style is the one new podcasts get: there is none to save for a gaming video.
  const apply = (which: "clip" | "mine") => full && busy === null && (which === "clip" || kind === "podcast") && void run(which);
  useShortcuts("studio", {
    help: () => setHelp(true),
    play: () => preview.current?.togglePlay(),
    step: (seconds) => preview.current?.step(seconds),
    sound: () => preview.current?.toggleSound(),
    previousClip: () => moveClip(-1),
    nextClip: () => moveClip(1),
    // A number key is a step of Manual, from either mode.
    ...Object.fromEntries(sections.slice(0, 6).map((_, index) => [`section${index + 1}`, () => { setMode("manual"); goTo(index, true); }])),
    mode: () => show(mode === "templates" ? "manual" : "templates"),
    applyToClip: () => apply("clip"),
    saveAsMine: () => apply("mine"),
    close: onClose,
  });

  const section = sections[Math.min(step, sections.length - 1)];
  const manual = mode === "manual";
  const next = manual ? sections[step + 1] : undefined;
  // The card or sticker a template put the clip in: Manual has no step for it, and says it in one line with the button that takes it off.
  const cardGroup = catalog ? groupsOf(catalog).find((group) => group.id === "template") : undefined;
  const card = cardGroup && picks && picks.template !== "none" ? cardGroup.options.find((option) => option.id === picks.template) : undefined;
  const waiting = !full || busy !== null;

  return (
    <div className={`studio ${compact ? "compact" : ""}`} ref={root}>
      <header className="studio-head">
        <Button variant="plain" className="back" onClick={onClose}>
          ← Back to clips
        </Button>
        <h1>Style Studio</h1>
        <ShortcutsLink onClick={() => setHelp(true)} />
        {mine && kind === "podcast" ? (
          <p className="small">
            You are using your own style for new videos. <StopUsingIt onClick={stopMine} />
          </p>
        ) : null}
      </header>
      {lookProblem ? <ErrorNotice problem={lookProblem} /> : null}
      {!look || !catalog || !picks || !seen || !full || !made || !styles || !section ? (
        lookProblem ? null : (
          <div className="row" role="status">
            <Spinner />
            <span className="muted">Getting the clip ready…</span>
          </div>
        )
      ) : (
        <StillsContext.Provider value={stills}>
          <div className="studio-main">
            <aside className="studio-side" aria-label="Preview" aria-busy={loading} style={loading ? { opacity: 0.6 } : undefined}>
              <label className="studio-clips">
                <span>Clip</span>
                <select className="field" value={clip} onChange={(e) => setClip(e.target.value)} aria-label="Choose a clip">
                  {cards.map((one, index) => (
                    <option key={one.id} value={one.id}>
                      {index + 1}. {one.title}
                    </option>
                  ))}
                </select>
              </label>
              {loading ? <p className="muted small" role="status">Loading the clip…</p> : null}
              <StudioPreview ref={preview} look={shownLook ?? look} clip={made.clip} videoUrl={videoUrl} preparing={copy === "making"} frameHeight={frameHeightOf(seen)} behind={behind} logoUrl={seen.logo ? shown[seen.logo] || null : null} />
              <p className="studio-summary muted small">{summary}</p>
              {cutoutLine ? <p className="muted small" role="note">{cutoutLine}</p> : null}
              {unplanned ? <p className="small" style={{ color: "var(--warn)" }}>{unplanned}</p> : null}
            </aside>
            <div className="studio-controls">
              <div className="studio-mode" role="group" aria-label="How to choose">
                <button type="button" aria-pressed={!manual} onClick={() => show("templates")}>
                  Templates
                </button>
                <button type="button" aria-pressed={manual} onClick={() => show("manual")}>
                  Manual
                </button>
              </div>
              {manual ? (
                <>
                  <StepLine sections={sections} step={step} done={done} onStep={goTo} />
                  <section ref={panel} id={`studio-section-${section.id}`} tabIndex={-1} className="studio-panel" aria-label={section.title}>
                    <div className="studio-panel-head">
                      <h2>
                        <span className="studio-num">{section.number}</span>
                        {section.title}
                      </h2>
                    </div>
                    {card && cardGroup ? (
                      <div className="studio-card-line" role="status">
                        <span>
                          This clip is in a card: <strong>{card.label}</strong>. It decides the frame and where the captions sit.
                        </span>
                        <Button onClick={() => pick(cardGroup, "none")}>Remove card</Button>
                      </div>
                    ) : null}
                    {section.groups
                      .filter((group) => groupIsFor(look, group.id) && groupMatters(group, picks) && (group.id !== "bestFirst" || kind === "gaming"))
                      .map((group) => (
                        <OptionGroup key={group.id} group={group} kind={kind} choice={groupPicks!} blocked={allBlocked} said={notes.get(group.id)} moment={look ? groupMoment(look, group.id) : undefined} onPick={pick} extra={extras.get(group.id)} stills={stillsFrom} />
                      ))}
                    <Numbers section={section} choice={full} onChange={(changed) => setMusic(musicOf(changed))} />
                    {section.numbers?.length ? <SongSource folder={songFolder} onChoose={() => void chooseSongFolder()} /> : null}
                  </section>
                </>
              ) : (
                <section ref={panel} id="studio-section-templates" tabIndex={-1} className="studio-panel" aria-label="Templates">
                  <div className="studio-panel-head">
                    <h2>Templates</h2>
                    <p className="muted small" style={{ margin: 0 }}>
                      Want to change one thing?{" "}
                      <button type="button" className="studio-link" onClick={() => show("manual")}>
                        Switch to Manual.
                      </button>
                    </p>
                  </div>
                  <Gallery styles={styles.styles} tags={styles.tags} current={current} choiceOf={styleChoice} onPick={resetTo} words={extras.get("template")} />
                </section>
              )}
            </div>
          </div>
        </StillsContext.Provider>
      )}
      <div className="export-bar studio-bar">
        {problem || saidSaved ? (
          <div className="studio-message" role="status" aria-live="polite">
            {problem ? <ErrorNotice problem={problem} /> : <span>Saved. New videos you make will use this style.</span>}
          </div>
        ) : null}
        <div className="studio-bar-row">
          <div className="row studio-buttons">
            {kind === "podcast" ? (
              <Button busy={busy === "mine"} disabled={waiting} onClick={() => void run("mine")}>
                Save as my style
              </Button>
            ) : null}
            <Button busy={busy === "all"} disabled={waiting} onClick={() => void run("all")}>
              Apply to all clips
            </Button>
            {next ? (
              <Button busy={busy === "clip"} disabled={waiting} onClick={() => void run("clip")}>
                Apply to this clip
              </Button>
            ) : null}
          </div>
          <div className="row studio-stepnav">
            {manual ? (
              <Button disabled={step === 0} onClick={() => goTo(step - 1)}>
                Back
              </Button>
            ) : null}
            {!manual ? (
              <Button variant="primary" busy={busy === "clip"} disabled={waiting} onClick={() => void run("clip")}>
                Apply to this clip
              </Button>
            ) : next ? (
              <Button variant="primary" disabled={!full} onClick={() => goTo(step + 1)}>
                Next: {next.title}
              </Button>
            ) : (
              <Button variant="primary" busy={busy === "clip"} disabled={waiting} onClick={applyAfterSteps}>
                Apply to this clip
              </Button>
            )}
          </div>
        </div>
      </div>
      {help ? <ShortcutsDialog screen="studio" without={kind === "podcast" ? undefined : NOT_FOR_GAMING} onClose={() => setHelp(false)} /> : null}
    </div>
  );
}

/** The clip a still is drawn from. A frame the engine has not planned yet has no still (the tile shows its name until the plan is here). */
function plannedClip(look: StudioLook, catalog: StyleCatalog, choice: StyleChoice) {
  const made = previewClip(look, catalog, choice, OPENINGS);
  if (!made.plan && notPlanned(look, made.key)) throw new Error("not planned yet");
  return made.clip;
}

/** What is behind the picture for a choice, with a picture of the person's own as the address the window can show it from (null until it can). */
function behindOf(catalog: StyleCatalog, choice: StyleChoice, shown: Record<string, string>, art?: Record<string, string>): Behind | null {
  const wanted = backgroundOf(catalog, choice);
  if (wanted?.kind !== "image") return wanted;
  // A picture of the app's own is a file the engine names for the clip.
  const file = wanted.file.startsWith(ART) ? art?.[wanted.file.slice(ART.length)] : wanted.file;
  return file && shown[file] ? { kind: "image", file: shown[file]! } : null;
}
