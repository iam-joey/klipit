import { useEffect, useState } from "react";
import type { ExportPlace, ExportSongs, SizeOption } from "../../bridge/types";
import { useBridge } from "../../context";
import { has } from "../../lib/cloud";
import { shortPath } from "../../lib/format";
import { toProblem } from "../../lib/problem";
import { plural, sizeNote } from "../../lib/results";
import { Button } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import { musicEnabled } from "../../lib/flags";

const SONGS: { id: ExportSongs; label: string; note: string }[] = [
  { id: "with", label: "With song", note: "The clip's song is mixed under the voice. Ready to post." },
  { id: "clean", label: "Clean + song card", note: "Voice only. Add the song in Instagram." },
];

/**
 * Which size to export at, whether the clip's song is in the video or only named on a card next to it, and where the files go. Only the
 * sizes the video can really fill are offered. The folder is the export folder of the settings, so one chosen here is remembered; a folder
 * that cannot be saved in is said here, before anything is made.
 */
export function ExportDialog({ videoKey, sizes, count, folder, songs: first, hasMusicFolder, onChooseMusicFolder, onExport, onFolderChanged, onClose }: { videoKey: string; sizes: SizeOption[]; count: number; folder: string; songs: ExportSongs; hasMusicFolder: boolean; onChooseMusicFolder: () => void; onExport: (size: SizeOption["id"], songs: ExportSongs) => void; onFolderChanged: () => void; onClose: () => void }) {
  const bridge = useBridge();
  const [place, setPlace] = useState<ExportPlace | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  // Nothing is exported until the folder has been tried: the answer, or in plain words that it could not be tried.
  const check = () => bridge.exportPlace(videoKey).then(
    (found) => {
      setPlace(found);
      setFailed(null);
    },
    (thrown) => {
      setPlace(null);
      setFailed(`The folder could not be checked. ${toProblem(thrown).message}`);
    },
  );
  // Clipkit Cloud has no folder to choose or check: the finished clips are offered as downloads.
  const choosesFolder = has("exportFolder");
  useEffect(() => {
    if (choosesFolder) void check();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bridge, videoKey]);
  const saveTo = place?.folder ?? folder;
  const trouble = failed ?? place?.problem ?? null;

  async function changeFolder() {
    setFailed(null);
    try {
      const chosen = await bridge.chooseFolder(place?.root ?? null);
      if (!chosen) return;
      await bridge.saveSettings({ ...(await bridge.getSettings()), export_folder: chosen });
      onFolderChanged();
    } catch (thrown) {
      setFailed(`The folder could not be changed. ${toProblem(thrown).message}`);
      return;
    }
    await check();
  }

  const [songs, setSongs] = useState<ExportSongs>(first);
  const [size, setSize] = useState<SizeOption["id"]>((sizes.find((s) => s.is_default) ?? sizes[sizes.length - 1]).id);
  const softFourK = sizes.some((s) => s.id === "2160" && !s.picture_fills);
  return (
    <Dialog title={`Export ${plural(count, "clip")}`} onClose={onClose}>
      <p className="muted small">Pick a size. {sizes.length === 1 ? "This video is small, so only the smallest size is possible." : `Only sizes this video can fill without looking blurry are listed.${softFourK ? " 4K is listed too, for sharper text." : ""}`}</p>
      <div className="sizes" role="radiogroup" aria-label="Export size">
        {sizes.map((option) => (
          <button key={option.id} type="button" role="radio" aria-checked={size === option.id} className="size" onClick={() => setSize(option.id)}>
            <strong>{option.label}</strong>
            <span className="muted small">{sizeNote(option)}</span>
          </button>
        ))}
      </div>
      {musicEnabled() ? (
        <div className="sizes" role="radiogroup" aria-label="Music">
          {SONGS.map((option) => (
            <button key={option.id} type="button" role="radio" aria-checked={songs === option.id} className="size" onClick={() => setSongs(option.id)}>
              <strong>{option.label}</strong>
              <span className="muted small">{option.note}</span>
            </button>
          ))}
        </div>
      ) : null}
      {musicEnabled() && !hasMusicFolder ? (
        <div className="row spread">
          <p className="muted small">No music folder is set, so these clips have no song: they export with the voice alone. Choose a folder of your songs to put one under each clip.</p>
          <Button onClick={onChooseMusicFolder}>Choose music folder…</Button>
        </div>
      ) : null}
      {choosesFolder ? (
        <div className="row spread">
          <div style={{ minWidth: 0, display: "flex", flexDirection: "column", gap: 2 }}>
            <strong>Save to</strong>
            <span className="path selectable" title={saveTo}>{shortPath(saveTo, 40)}</span>
          </div>
          <Button onClick={() => void changeFolder()}>Change…</Button>
        </div>
      ) : null}
      {choosesFolder && trouble ? (
        <div className="notice" role="alert">
          <div className="notice-title">Clips can’t be saved in this folder</div>
          <div>{trouble} Press Change… to choose another folder.</div>
        </div>
      ) : null}
      {choosesFolder ? (
        <p className="muted small">Each clip gets its own folder with its video, cover picture and caption{musicEnabled() ? ", and a small text file with the song, where to start it and how loud" : ""}. If you change the folder, clips you exported before stay in the old one.</p>
      ) : (
        <p className="muted small">When the clips are ready, each one has a Download button here.</p>
      )}
      <div className="dialog-actions">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="primary" disabled={choosesFolder && (place === null || trouble !== null)} onClick={() => onExport(size, songs)}>
          Export
        </Button>
      </div>
    </Dialog>
  );
}
