import { useEffect, useState } from "react";
import type { JobView, Problem, QuickLook, SizeOption } from "../bridge/types";
import { useBridge } from "../context";
import { has } from "../lib/cloud";
import { isWeb } from "../lib/platform";
import { toProblem } from "../lib/problem";
import { formatClock, isActive, plural } from "../lib/results";
import { useShortcuts } from "../lib/shortcuts";
import { Button, Card, ErrorNotice } from "../ui";
import { Reveal } from "../ui/web";
import { ProblemPanel } from "./ProblemPanel";
import { StyleStudio } from "./StyleStudio";
import { ChatPanel } from "./results/ChatPanel";
import { ClipCard } from "./results/ClipCard";
import { ExportDialog } from "./results/ExportDialog";
import { JobPanel } from "./results/JobPanel";
import { PostDialog } from "./results/PostDialog";
import { stepBy, toggleSound, togglePlay } from "./results/playback";
import { useExportSettings } from "./results/useExportSettings";
import { useInstagramPosts } from "./results/useInstagramPosts";
import { useResults } from "./results/useResults";

/**
 * One clip on a page of its own: the preview, the chat that edits it, the Style Studio, Download and Post to Instagram. The clips of the same
 * video are one page back (`onBack`). `studio` and `post` say which of the Style Studio and the Post window is open, and `onStudio` and
 * `onPost` open and close them (the page keeps them in its address, so a refresh finds them as they were).
 */
export function ClipEditor({ videoKey, clip, studio, post, onStudio, onPost, onBack }: { videoKey: string; clip: string; studio: boolean; post: boolean; onStudio: (open: boolean) => void; onPost: (open: boolean) => void; onBack: () => void }) {
  const bridge = useBridge();
  const { results, job, problem, setProblem, follow, reload } = useResults({ key: videoKey, jobId: null });
  const instagram = useInstagramPosts(videoKey);
  const { songs, setSongs, hasMusicFolder, chooseMusicFolder } = useExportSettings(setProblem);
  const [chatOpen, setChatOpen] = useState(true);
  const [exporting, setExporting] = useState(false);
  const [edited, setEdited] = useState(false);
  /** The quick look at the clip as the chat has changed it: the card plays it instead of the preview from before the edits. */
  const [look, setLook] = useState<QuickLook | undefined>();

  const card = results?.clips.find((one) => one.id === clip) ?? null;
  const active = isActive(job);
  const sizes: SizeOption[] = results?.sizes ?? [];

  useShortcuts("clips", studio ? {} : { play: () => togglePlay(clip), step: (seconds: number) => stepBy(clip, seconds), sound: () => toggleSound(clip) });

  // A job rewrites the clip files: the chat lets go of its clip first, and is not offered while one runs.
  const chatting = chatOpen && !active && card !== null;

  async function start(make: () => Promise<JobView>) {
    try {
      follow(await make());
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }

  // Not found: the video is not here (the problem says so), or it is and the clip is not (a clip that was taken away, or a wrong address).
  const failed: Problem | null = job?.state === "failed" ? (job.problem ?? { code: "unexpected", message: "Something went wrong.", fix: "Try again.", subject: null, detail: null }) : null;
  const exportedNow = job?.kind === "export" && job.state === "done";
  useEffect(() => setLook(undefined), [clip]);

  if (studio && results && card) {
    return (
      <div className="page wide studio-page">
        <StyleStudio
          videoKey={videoKey}
          kind={results.video.content_type === "gaming" ? "gaming" : "podcast"}
          cards={results.clips}
          clipId={clip}
          onClose={() => onStudio(false)}
          onStarted={(started) => {
            // The restyle job runs on this page like any other; the clip is back here when it is done.
            onStudio(false);
            follow(started);
          }}
        />
      </div>
    );
  }

  return (
    <div className={`page wide ${chatting ? "chatting" : ""}`}>
      <div className="row spread">
        <Button variant="plain" className="back" onClick={onBack}>
          ← Back to {results?.video.title ?? "the video"}
        </Button>
      </div>
      <header className="page-header">
        <h1>{card?.title ?? "Clip"}</h1>
        {results && card ? <p className="muted">{[results.video.title, formatClock(card.seconds)].join(" · ")}</p> : null}
      </header>

      {problem ? <ErrorNotice problem={problem} /> : null}
      {failed ? <ProblemPanel problem={failed} /> : null}
      {job && active ? <JobPanel job={job} background={false} onCancel={() => void bridge.cancelJob(job.id).catch((thrown) => setProblem(toProblem(thrown)))} /> : null}
      {results && !card && !active ? (
        <Card>
          <div className="stack">
            <strong>This clip is not here</strong>
            <span className="muted small">It may have been taken away when the video was found again. The clips that are here are on the video’s page.</span>
            <div>
              <Button onClick={onBack}>See the video’s clips</Button>
            </div>
          </div>
        </Card>
      ) : null}

      {exportedNow && results && card ? (
        <div className="notice" style={{ background: "var(--good-soft)", borderColor: "var(--good)" }} role="status">
          <div className="notice-title">{has("exportFolder") ? `${plural(job.clips_done, "clip")} exported to ${results.export_folder}` : "Your clip is ready to download"}</div>
          <div className="row wrap">
            {has("reveal") ? <Reveal path={results.export_folder} onProblem={setProblem} /> : null}
            {/* On the web the files stay on the server: each one is offered as a download. */}
            {isWeb() ? card.exported.map((file) => <Reveal key={`${card.id}-${file.size}`} path={file.path} kind="file" label={`Download ${card.title} (${file.size})`} />) : null}
          </div>
        </div>
      ) : null}

      {card ? (
        <>
          <div className={chatting ? "with-chat" : undefined}>
            <div className="clips">
              <ClipCard
                card={card}
                videoKey={videoKey}
                edited={edited}
                look={look}
                instagram={{ posts: instagram.posts, onChanged: instagram.changed, onGone: instagram.forget }}
                onPost={() => onPost(true)}
                onStyle={active ? undefined : () => onStudio(true)}
                onChat={active ? undefined : () => setChatOpen(!chatOpen)}
                chatting={chatting}
                current
              />
            </div>
            {chatting ? (
              <ChatPanel
                videoKey={videoKey}
                card={card}
                onClose={() => setChatOpen(false)}
                onEdited={(changed) => {
                  setEdited(true);
                  // The clip's file changed: the song card (another song, a new start) is read from it again.
                  void reload(videoKey);
                  // The chat has made this look already, so this is a join; a look that cannot be made leaves the card as it was.
                  bridge.renderPreview(videoKey, changed).then(setLook).catch(() => {});
                }}
                onExport={() => void start(() => bridge.exportClips(videoKey, [clip], (sizes.find((size) => size.is_default) ?? sizes[0])?.id ?? "1080"))}
              />
            ) : null}
          </div>
          <div className="export-bar">
            <span className="muted small">{active ? "Downloading opens when the clip is made" : `This clip, ${formatClock(card.seconds)}`}</span>
            <Button variant="primary" large disabled={active} onClick={() => setExporting(true)}>
              {has("exportFolder") ? "Export this clip" : "Download this clip"}
            </Button>
          </div>
        </>
      ) : null}

      {post && card ? <PostDialog videoKey={videoKey} card={card} onQueued={(made) => made.forEach(instagram.changed)} onClose={() => onPost(false)} /> : null}

      {exporting && results && card ? (
        <ExportDialog
          videoKey={videoKey}
          onFolderChanged={() => void reload()}
          sizes={sizes}
          count={1}
          folder={results.export_folder}
          songs={songs}
          hasMusicFolder={hasMusicFolder}
          onChooseMusicFolder={chooseMusicFolder}
          onClose={() => setExporting(false)}
          onExport={(size, choice) => {
            setExporting(false);
            setSongs(choice);
            // The choice is kept in the settings, which is where the export reads it.
            void start(async () => {
              await bridge.saveSettings({ ...(await bridge.getSettings()), export_songs: choice });
              return bridge.exportClips(videoKey, [clip], size);
            });
          }}
        />
      ) : null}
    </div>
  );
}
