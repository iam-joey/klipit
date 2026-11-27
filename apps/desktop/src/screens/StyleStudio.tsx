import { useEffect, useMemo, useRef, useState } from "react";
import openingsFile from "../../../../crates/engine/src/recipes/openings.json";
import type { Card, JobView, Problem, ReadyMadeStyle, StudioLook, StudioPicture, StyleBlocked, StyleCatalog, StyleChoice } from "../bridge/types";
import { useBridge } from "../context";
import { toProblem } from "../lib/problem";
import { backgroundOf, choiceOfClip, choiceOfStyle, clipSeconds, forEngine, frameHeightOf, inputsFor, kindIsOpen, moveStart, previewClip, sectionsFor, stylesOfKind, styleOfChoice, summaryOf, pickNeeds, withStarts, type Opening, type TypedInput } from "../lib/studio";
import { Button, ErrorNotice, Spinner } from "../ui";
import { MusicNumbers, OptionGroup, Typed } from "./studio/Options";
import { StudioPreview, type PreviewHandle } from "./studio/Preview";

const OPENINGS = openingsFile as Record<string, Opening>;
const COMPACT_BELOW = 760;
const FILTER_NAMES: Record<string, string> = { hindi: "Hindi", cards: "Cards", raw: "Raw" };

/** The ready-made styles, filtered by tag. A style that has an option not built yet is shown switched off. */
function ReadyMade({ styles, tags, current, onPick }: { styles: ReadyMadeStyle[]; tags: string[]; current: ReadyMadeStyle | null; onPick: (style: ReadyMadeStyle) => void }) {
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
}

/**
 * The Style Studio for one clip: a live preview that stays in view, ready-made styles, and the six sections of options. Nothing is made until
 * one of the three buttons is pressed; the preview is drawn here from the clip itself, so choices show at once.
 */
export function StyleStudio({ videoKey, cards, clipId, onClose, onStarted }: { videoKey: string; cards: Card[]; clipId: string; onClose: () => void; onStarted: (job: JobView) => void }) {
  const bridge = useBridge();
  const [catalog, setCatalog] = useState<StyleCatalog | null>(null);
  const [clip, setClip] = useState(clipId);
  const [look, setLook] = useState<StudioLook | null>(null);
  /** The small copy of the picture that the window can play, for a video it cannot play as it is: `"making"` until it is there, `"failed"` when it cannot be made. */
  const [copy, setCopy] = useState<StudioPicture | "making" | "failed" | null>(null);
  const [choice, setChoice] = useState<StyleChoice | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [lookProblem, setLookProblem] = useState<Problem | null>(null);
  const [mine, setMine] = useState<StyleChoice | null>(null);
  /** The options that do not go with the choice now (a card with another frame...), asked of the engine each time the choice changes. */
  const [blocked, setBlocked] = useState<StyleBlocked[]>([]);
  const [saidSaved, setSaidSaved] = useState(false);
  const [busy, setBusy] = useState<"clip" | "all" | "mine" | null>(null);
  const [tab, setTab] = useState("styles");
  /** Where the window can show each picture the person chose (a background): asked for when it is chosen. */
  const [shown, setShown] = useState<Record<string, string>>({});
  const [compact, setCompact] = useState(false);
  const preview = useRef<PreviewHandle>(null);
  const latest = useRef<StyleChoice | null>(null);
  latest.current = choice;
  const root = useRef<HTMLDivElement>(null);
  const kind = "podcast" as const;

  useEffect(() => {
    void bridge.styleCatalog().then(setCatalog, (thrown) => setLookProblem(toProblem(thrown)));
    void bridge.myStyle().then(setMine, () => {});
  }, [bridge]);

  // The clip's own data. The first time, the choice is the clip's own look where it can be told, else the list's defaults; after that it is the person's.
  useEffect(() => {
    if (!catalog) return;
    let current = true;
    setLook(null);
    setLookProblem(null);
    bridge.studioLook(videoKey, clip).then(
      (loaded) => {
        if (!current) return;
        setLook(loaded);
        setChoice((now) => now ?? choiceOfClip(catalog, loaded.clip, OPENINGS, kind));
      },
      (thrown) => current && setLookProblem(toProblem(thrown)),
    );
    return () => {
      current = false;
    };
  }, [bridge, catalog, videoKey, clip]);

  // A picture the window cannot play (AV1, a video file outside Clipkit's folder) is played from a small copy, made the first time.
  useEffect(() => {
    setCopy(null);
    if (!look?.picture || look.picture.playable) return;
    let current = true;
    setCopy("making");
    bridge.studioPreviewCopy(videoKey, clip).then(
      (made) => current && setCopy(made),
      () => current && setCopy("failed"),
    );
    return () => {
      current = false;
    };
  }, [bridge, look, videoKey, clip]);

  // A logo or background picture the clip already has (chosen when it was last styled) is made showable too, so that the preview draws it.
  useEffect(() => {
    for (const file of [choice?.logo, choice?.bgImage]) {
      if (!file || shown[file] !== undefined) continue;
      setShown((now) => ({ ...now, [file]: "" }));
      bridge.showPicture(file).then(
        (address) => setShown((now) => ({ ...now, [file]: address })),
        () => {},
      );
    }
  }, [bridge, choice?.logo, choice?.bgImage, shown]);

  useEffect(() => {
    if (!choice) return;
    let current = true;
    bridge.styleBlocked(forEngine(choice)).then(
      (found) => current && setBlocked(found),
      () => current && setBlocked([]),
    );
    return () => {
      current = false;
    };
  }, [bridge, choice]);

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

  const made = useMemo(() => (look && catalog && choice ? previewClip(look, catalog, choice, OPENINGS) : null), [look, catalog, choice]);
  const styles = useMemo(() => (catalog ? stylesOfKind(catalog, kind) : null), [catalog]);
  const current = catalog && choice && styles ? styleOfChoice(catalog, choice, styles.styles) : null;
  const picture = look?.picture?.playable ? look.picture : typeof copy === "object" ? copy : null;
  const videoUrl = picture ? bridge.assetUrl(picture.file) : null;
  const shownLook = useMemo(() => (look ? { ...look, picture } : null), [look, picture]);
  const wanted = catalog && choice ? backgroundOf(catalog, choice) : null;
  const behind = wanted?.kind === "image" ? (shown[wanted.file] ? { kind: "image" as const, file: shown[wanted.file]! } : null) : wanted;
  const unplanned = made?.layout ? look?.unplanned[made.layout] : null;

  if (catalog && !kindIsOpen(catalog, kind)) {
    return (
      <div className="studio">
        <Button variant="plain" className="back" onClick={onClose}>← Back to clips</Button>
        <p className="muted">Style Studio is not open for this kind of video yet. Its clips keep the look they were made with.</p>
      </div>
    );
  }

  const change = (patch: Partial<StyleChoice>, played?: { group: Parameters<typeof moveStart>[0] }) => {
    if (!choice || !catalog || !look) return;
    // Built on what was chosen last, even before the screen has drawn again (two presses in one moment both count).
    const next = withStarts(catalog, { ...(latest.current ?? choice), ...patch });
    latest.current = next;
    setChoice(next);
    setSaidSaved(false);
    setProblem(null);
    if (played) preview.current?.playFrom(moveStart(played.group, previewClip(look, catalog, next, OPENINGS).clip));
  };

  async function run(which: "clip" | "all" | "mine") {
    if (!choice) return;
    setBusy(which);
    setProblem(null);
    setSaidSaved(false);
    try {
      if (which === "mine") {
        setMine(await bridge.saveMyStyle(forEngine(choice)));
        setSaidSaved(true);
      } else {
        onStarted(await (which === "clip" ? bridge.applyStyle(videoKey, clip, forEngine(choice)) : bridge.applyStyleToAll(videoKey, forEngine(choice))));
      }
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      setBusy(null);
    }
  }

  const sections = catalog ? sectionsFor(catalog, kind) : [];
  const inputs = new Map<string, TypedInput[]>(catalog && choice ? inputsFor(catalog, choice).map((entry) => [entry.group, entry.inputs]) : []);
  async function pickImage(key: TypedInput["key"]) {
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
  }
  const tabs: [string, string][] = [["styles", "Styles"], ...sections.map((section): [string, string] => [section.id, section.title])];
  const showing = (id: string) => !compact || tab === id;
  const resetTo = (style: ReadyMadeStyle) => {
    if (!catalog || !choice || !look) return;
    const next = withStarts(catalog, choiceOfStyle(catalog, style, choice));
    setChoice(next);
    setProblem(null);
    setSaidSaved(false);
    preview.current?.playFrom(0);
  };

  return (
    <div className={`studio ${compact ? "compact" : ""}`} ref={root}>
      <header className="studio-head">
        <Button variant="plain" className="back" onClick={onClose}>
          ← Back to clips
        </Button>
        <h1>Style Studio</h1>
        {mine ? (
          <p className="small">
            You are using your own style for new videos.{" "}
            <button type="button" className="link small" onClick={() => void bridge.clearMyStyle().then(() => setMine(null), (thrown) => setProblem(toProblem(thrown)))}>
              Stop using it
            </button>
          </p>
        ) : null}
      </header>
      {lookProblem ? <ErrorNotice problem={lookProblem} /> : null}
      {!look || !catalog || !choice || !made || !styles ? (
        lookProblem ? null : (
          <div className="row" role="status">
            <Spinner />
            <span className="muted">Getting the clip ready…</span>
          </div>
        )
      ) : (
        <div className="studio-main">
          <aside className="studio-side" aria-label="Preview">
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
            <StudioPreview ref={preview} look={shownLook ?? look} clip={made.clip} videoUrl={videoUrl} preparing={copy === "making"} frameHeight={frameHeightOf(choice)} behind={behind} logoUrl={choice.logo ? shown[choice.logo] || null : null} />
            <p className="studio-summary muted small">{summaryOf(catalog, choice, ["frame", "capLook", "capAnim", "template", "music"])}</p>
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
                <section key={section.id} className="studio-panel" aria-label={section.title}>
                  <h2>
                    <span className="studio-num">{section.number}</span>
                    {section.title}
                  </h2>
                  <p className="muted">{section.sub}</p>
                  {section.groups.map((group) => (
                    <OptionGroup
                      key={group.id}
                      group={group}
                      kind={kind}
                      choice={choice}
                      labelled={section.groups.length > 1 && group.label !== section.title}
                      blocked={blocked}
                      // An option brings what it needs of the rest with it (a card, the frame and size it is made for), so that it can be picked from the usual choice.
                      onPick={(option) => change({ [group.id]: option, ...pickNeeds(catalog, group.id, option) }, group.play ? { group: group.id } : undefined)}
                      extra={<Typed inputs={inputs.get(group.id) ?? []} choice={choice} onChange={(patch) => change(patch)} onPickImage={(key) => void pickImage(key)} />}
                    />
                  ))}
                  <MusicNumbers section={section} choice={choice} onChange={setChoice} seconds={made ? clipSeconds(made.clip.kept) : undefined} />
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
          <Button busy={busy === "mine"} disabled={!choice || busy !== null} onClick={() => void run("mine")}>
            Save as my style
          </Button>
          <Button busy={busy === "all"} disabled={!choice || busy !== null} onClick={() => void run("all")}>
            Apply to all clips
          </Button>
          <Button variant="primary" busy={busy === "clip"} disabled={!choice || busy !== null} onClick={() => void run("clip")}>
            Apply to this clip
          </Button>
        </div>
      </div>
    </div>
  );
}
