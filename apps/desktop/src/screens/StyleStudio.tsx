import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import openingsFile from "../../../../crates/engine/src/recipes/openings.json";
import type { Card, JobView, Problem, ReadyMadeStyle, StudioLook, StudioPicture, StyleBlocked, StyleCatalog, StyleChoice, StyleGroup, StyleKind } from "../bridge/types";
import { useBridge } from "../context";
import { StopUsingIt, useMyStyle } from "../lib/myStyle";
import { toProblem } from "../lib/problem";
import { backgroundOf, choiceOfClip, choiceOfStyle, clipSeconds, frameHeightOf, inputsFor, moveStart, previewClip, sectionsFor, stylesOfKind, styleOfChoice, summaryOf, pickedWith, unavailableFor, withStarts, type Opening, type TypedInput } from "../lib/studio";
import { neighbour } from "../lib/results";
import { useShortcuts } from "../lib/shortcuts";
import { Button, ErrorNotice, Spinner } from "../ui";
import { ShortcutsDialog, ShortcutsLink } from "../ui/Shortcuts";
import { MusicNumbers, OptionGroup, Typed } from "./studio/Options";
import { StudioPreview, type PreviewHandle } from "./studio/Preview";

const OPENINGS = openingsFile as Record<string, Opening>;
const COMPACT_BELOW = 760;
/** How long the preview waits after the last key of a typed word, colour or file before it is drawn from it (the boxes themselves answer at once). */
const TYPING_MS = 150;
/** The music's three numbers: kept apart from the rest of the choice, so that dragging one touches nothing else on the screen. */
type Music = Pick<StyleChoice, "musicVolume" | "musicPeak" | "musicRise">;
const musicOf = ({ musicVolume, musicPeak, musicRise }: StyleChoice): Music => ({ musicVolume, musicPeak, musicRise });
/** What the preview's clip is made from besides the picks of the groups. */
const CLIP_FIELDS = ["handle", "subLine", "logo", "name", "pollQuestion", "pollA", "pollB", "commentText"] as const;
const FILTER_NAMES: Record<string, string> = { hindi: "Hindi", cards: "Cards", raw: "Raw" };

/** The ready-made styles, filtered by tag. A style that has an option not built yet is shown switched off. */
const ReadyMade = memo(function ReadyMade({ styles, tags, current, onPick }: { styles: ReadyMadeStyle[]; tags: string[]; current: ReadyMadeStyle | null; onPick: (style: ReadyMadeStyle) => void }) {
  const [filter, setFilter] = useState("all");
  const shown = styles.filter((style) => filter === "all" || style.tags.includes(filter));
  return (
    <section className="studio-panel" data-tab="styles" aria-label="Ready-made styles">
      <h2>Ready-made styles</h2>
      <p className="muted">One click sets every section below. Change anything after.</p>
      {tags.length > 0 ? (
        <div className="studio-chips" role="group" aria-label="Filter ready-made styles">
          {["all", ...tags].map((tag) => (
            <button key={tag} type="button" className="studio-chip" aria-pressed={filter === tag} onClick={() => setFilter(tag)}>
              {tag === "all" ? "All" : (FILTER_NAMES[tag] ?? tag.charAt(0).toUpperCase() + tag.slice(1))}
            </button>
          ))}
        </div>
      ) : null}
      <div className="studio-presets">
        {shown.map((style) => (
          <button key={style.id} type="button" className="studio-preset" aria-pressed={current?.id === style.id} disabled={style.status !== "ready"} onClick={() => onPick(style)}>
            <b>{style.label}</b>
            <small>{style.description}</small>
            {style.status === "ready" ? null : <span className="studio-soon">Coming soon</span>}
          </button>
        ))}
        {shown.length === 0 ? <p className="muted small">No ready-made styles here.</p> : null}
      </div>
    </section>
  );
});

/** A function that stays the same from one render to the next and always runs the latest one given: what a memoised child can be handed. */
function useLatestCallback<A extends unknown[], R>(fn: (...args: A) => R): (...args: A) => R {
  const ref = useRef(fn);
  ref.current = fn;
  return useCallback((...args: A) => ref.current(...args), []);
}

/**
 * The Style Studio for one clip: a live preview that stays in view, ready-made styles, and the six sections of options. Nothing is made until
 * one of the three buttons is pressed; the preview is drawn here from the clip itself, so choices show at once.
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
  const [tab, setTab] = useState("styles");
  /** Where the window can show each picture the person chose (a background): asked for when it is chosen. */
  const [shown, setShown] = useState<Record<string, string>>({});
  const [compact, setCompact] = useState(false);
  const [help, setHelp] = useState(false);
  const preview = useRef<PreviewHandle>(null);
  const latest = useRef<StyleChoice | null>(null);
  latest.current = picks;
  const onLook = useRef<StudioLook | null>(null);
  onLook.current = look;
  const settle = useRef(0);
  const root = useRef<HTMLDivElement>(null);

  const sections = useMemo(() => (catalog ? sectionsFor(catalog) : []), [catalog]);
  const groupIds = useMemo(() => sections.flatMap((section) => section.groups.map((group) => group.id)), [sections]);
  /** The whole choice, as the engine takes it. */
  const full = useMemo(() => (picks && music ? { ...picks, ...music } : null), [picks, music]);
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
    bridge.studioLook(videoKey, clip).then(
      (loaded) => {
        if (!current) return;
        setLook(loaded);
        setLoading(false);
        if (!latest.current) {
          const first = choiceOfClip(catalog, loaded.clip, OPENINGS);
          latest.current = first;
          setPicks(first);
          setSeen(first);
          setMusic(musicOf(first));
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
    for (const file of [picks?.logo, picks?.bgImage]) {
      if (!file || shown[file] !== undefined) continue;
      setShown((now) => ({ ...now, [file]: "" }));
      bridge.showPicture(file).then(
        (address) => setShown((now) => ({ ...now, [file]: address })),
        () => {},
      );
    }
  }, [bridge, picks?.logo, picks?.bgImage, shown]);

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
  const made = useMemo(() => (look && catalog && seen ? previewClip(look, catalog, seen, OPENINGS) : null), [look, catalog, clipKey]);
  const styles = useMemo(() => (catalog ? stylesOfKind(catalog) : null), [catalog]);
  const current = useMemo(() => (catalog && picks && styles ? styleOfChoice(catalog, picks, styles.styles) : null), [catalog, picks, styles]);
  const picture = look?.picture?.playable ? look.picture : typeof copy === "object" ? copy : null;
  const videoUrl = picture ? bridge.assetUrl(picture.file) : null;
  const shownLook = useMemo(() => (look ? { ...look, picture } : null), [look, picture]);
  const wanted = useMemo(() => (catalog && seen ? backgroundOf(catalog, seen) : null), [catalog, seen]);
  const behind = useMemo(() => (wanted?.kind === "image" ? (shown[wanted.file] ? { kind: "image" as const, file: shown[wanted.file]! } : null) : wanted), [wanted, shown]);
  const unplanned = made?.layout ? look?.unplanned[made.layout] : null;
  // What this clip cannot have (a gaming frame with the face in it, when the clip has no camera) is switched off beside what does not go with the choice.
  const switchedOff = useMemo(() => [...blocked, ...(catalog && look ? unavailableFor(catalog, look) : [])], [blocked, catalog, look]);
  const summary = useMemo(() => (catalog && picks ? summaryOf(catalog, picks, ["frame", "capLook", "capAnim", "template", "music"]) : ""), [catalog, picks]);
  const seconds = useMemo(() => (made ? clipSeconds(made.clip.kept) : undefined), [made]);
  const inputsOfGroup = useMemo(() => new Map<string, TypedInput[]>(catalog && picks ? inputsFor(catalog, picks).map((entry) => [entry.group, entry.inputs]) : []), [catalog, picks]);

  /** What the person did: `typing` for a word, a colour or a file, which reaches the preview a moment later. */
  const change = useLatestCallback((patch: Partial<StyleChoice>, played?: { group: Parameters<typeof moveStart>[0] }, typing = false) => {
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
    if (played) preview.current?.playFrom(moveStart(played.group, previewClip(look, catalog, next, OPENINGS).clip));
  });
  // An option brings what it needs of the rest with it (a card, the frame and size it is made for), so that it can be picked from the usual choice.
  const pick = useLatestCallback((group: StyleGroup, option: string) => change({ [group.id]: option, ...pickedWith(catalog?.picks ?? [], group.id, option) }, group.play ? { group: group.id } : undefined));
  const type = useLatestCallback((patch: Partial<StyleChoice>) => change(patch, undefined, true));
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
    const next = withStarts(catalog, choiceOfStyle(catalog, style, full));
    window.clearTimeout(settle.current);
    latest.current = next;
    setPicks(next);
    setSeen(next);
    setMusic(musicOf(next));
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
        onStarted(await (which === "clip" ? bridge.applyStyle(videoKey, clip, full) : bridge.applyStyleToAll(videoKey, full)));
      }
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      setBusy(null);
    }
  }

  /** Shows a section: the tab in a narrow window, else the section scrolled to the top. */
  function jumpTo(id: string) {
    setTab(id);
    requestAnimationFrame(() => {
      const element = document.getElementById(`studio-section-${id}`);
      element?.scrollIntoView({ block: "start", behavior: "smooth" });
      element?.focus({ preventScroll: true });
    });
  }
  /** The clip `by` places on in the list, when there is one. */
  const moveClip = (by: number) => {
    const next = neighbour(cards.map((one) => one.id), clip, by);
    if (next && !loading) setClip(next);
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
    ...Object.fromEntries(sections.slice(0, 6).map((one, index) => [`section${index + 1}`, () => jumpTo(one.id)])),
    applyToClip: () => apply("clip"),
    saveAsMine: () => apply("mine"),
    close: onClose,
  });

  const tabs: [string, string][] = [["styles", "Styles"], ...sections.map((section): [string, string] => [section.id, section.title])];
  const showing = (id: string) => !compact || tab === id;

  return (
    <div className={`studio ${compact ? "compact" : ""}`} ref={root}>
      <header className="studio-head">
        <Button variant="plain" className="back" onClick={onClose}>
          ← Back to clips
        </Button>
        <h1>Style Studio</h1>
        <ShortcutsLink onClick={() => setHelp(true)} />
        {mine ? (
          <p className="small">
            You are using your own style for new videos. <StopUsingIt onClick={stopMine} />
          </p>
        ) : null}
      </header>
      {lookProblem ? <ErrorNotice problem={lookProblem} /> : null}
      {!look || !catalog || !picks || !seen || !full || !made || !styles ? (
        lookProblem ? null : (
          <div className="row" role="status">
            <Spinner />
            <span className="muted">Getting the clip ready…</span>
          </div>
        )
      ) : (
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
            {unplanned ? <p className="small" style={{ color: "var(--warn)" }}>{unplanned}</p> : null}
          </aside>
          <div className="studio-controls">
            {compact ? (
              <div className="studio-tabs" role="group" aria-label="Sections">
                {tabs.map(([id, label]) => (
                  <button key={id} type="button" className="studio-chip" aria-pressed={tab === id} onClick={() => setTab(id)}>
                    {label}
                  </button>
                ))}
              </div>
            ) : null}
            {showing("styles") ? <ReadyMade styles={styles.styles} tags={styles.tags} current={current} onPick={resetTo} /> : null}
            {sections.map((section) =>
              showing(section.id) ? (
                <section key={section.id} id={`studio-section-${section.id}`} tabIndex={-1} className="studio-panel" aria-label={section.title}>
                  <h2>
                    <span className="studio-num">{section.number}</span>
                    {section.title}
                  </h2>
                  <p className="muted">{(kind === "gaming" && section.gaming_sub) || section.sub}</p>
                  {section.groups.map((group) => (
                    <OptionGroup key={group.id} group={group} choice={groupPicks!} labelled={section.groups.length > 1 && group.label !== section.title} kind={kind} blocked={switchedOff} onPick={pick} extra={extras.get(group.id)} />
                  ))}
                  <MusicNumbers section={section} choice={full} onChange={(next) => setMusic(musicOf(next))} seconds={seconds} />
                </section>
              ) : null,
            )}
          </div>
        </div>
      )}
      <div className="export-bar studio-bar">
        <div className="studio-message" role="status" aria-live="polite">
          {problem ? <ErrorNotice problem={problem} /> : saidSaved ? <span>Saved. New videos you make will use this style.</span> : <span className="muted small">The picture shows your choice as you make it. Nothing is made until you press a button.</span>}
        </div>
        <div className="row studio-buttons">
          {kind === "podcast" ? (
            <Button busy={busy === "mine"} disabled={!full || busy !== null} onClick={() => void run("mine")}>
              Save as my style
            </Button>
          ) : null}
          <Button busy={busy === "all"} disabled={!full || busy !== null} onClick={() => void run("all")}>
            Apply to all clips
          </Button>
          <Button variant="primary" busy={busy === "clip"} disabled={!full || busy !== null} onClick={() => void run("clip")}>
            Apply to this clip
          </Button>
        </div>
      </div>
      {help ? <ShortcutsDialog screen="studio" onClose={() => setHelp(false)} /> : null}
    </div>
  );
}
