import { useState } from "react";
import type { ExportSongs, SizeOption } from "../../bridge/types";
import { plural, sizeNote } from "../../lib/results";
import { Button } from "../../ui";
import { Dialog } from "../../ui/Dialog";

const SONGS: { id: ExportSongs; label: string; note: string }[] = [
  { id: "with", label: "With song", note: "The clip's song is mixed under the voice. Ready to post." },
  { id: "clean", label: "Clean + song card", note: "Voice only. Add the song in Instagram." },
];

/** Which size to export at, and whether the clip's song is in the video or only named on a card next to it. Only the sizes the video can really fill are offered. */
export function ExportDialog({ sizes, count, folder, songs: first, hasMusicFolder, onChooseMusicFolder, onExport, onClose }: { sizes: SizeOption[]; count: number; folder: string; songs: ExportSongs; hasMusicFolder: boolean; onChooseMusicFolder: () => void; onExport: (size: SizeOption["id"], songs: ExportSongs) => void; onClose: () => void }) {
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
      <div className="sizes" role="radiogroup" aria-label="Music">
        {SONGS.map((option) => (
          <button key={option.id} type="button" role="radio" aria-checked={songs === option.id} className="size" onClick={() => setSongs(option.id)}>
            <strong>{option.label}</strong>
            <span className="muted small">{option.note}</span>
          </button>
        ))}
      </div>
      {!hasMusicFolder ? (
        <div className="row spread">
          <p className="muted small">No music folder is set, so these clips have no song: they export with the voice alone. Choose a folder of your songs to put one under each clip.</p>
          <Button onClick={onChooseMusicFolder}>Choose music folder…</Button>
        </div>
      ) : null}
      <p className="muted small selectable">The files go in {folder}. Next to each video is a small text file with the song, where to start it and how loud.</p>
      <div className="dialog-actions">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="primary" onClick={() => onExport(size, songs)}>
          Export
        </Button>
      </div>
    </Dialog>
  );
}
