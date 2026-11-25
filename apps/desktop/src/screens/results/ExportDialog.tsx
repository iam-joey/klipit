import { useState } from "react";
import type { SizeOption } from "../../bridge/types";
import { SIZE_NOTES, plural } from "../../lib/results";
import { Button } from "../../ui";
import { Dialog } from "../../ui/Dialog";

/** Which size to export at. Only the sizes the video can really fill are offered. */
export function ExportDialog({ sizes, count, folder, onExport, onClose }: { sizes: SizeOption[]; count: number; folder: string; onExport: (size: SizeOption["id"]) => void; onClose: () => void }) {
  const [size, setSize] = useState<SizeOption["id"]>((sizes.find((s) => s.is_default) ?? sizes[sizes.length - 1]).id);
  return (
    <Dialog title={`Export ${plural(count, "clip")}`} onClose={onClose}>
      <p className="muted small">Pick a size. {sizes.length === 1 ? "This video is small, so only the smallest size is possible." : "Only sizes this video can fill without looking blurry are listed."}</p>
      <div className="sizes" role="radiogroup" aria-label="Export size">
        {sizes.map((option) => (
          <button key={option.id} type="button" role="radio" aria-checked={size === option.id} className="size" onClick={() => setSize(option.id)}>
            <strong>{option.label}</strong>
            <span className="muted small">{SIZE_NOTES[option.id]}</span>
          </button>
        ))}
      </div>
      <p className="muted small selectable">The files go in {folder}.</p>
      <p className="muted small">The videos have no music. Next to each is a small text file with the song to add in Instagram, where to start it and how loud.</p>
      <div className="dialog-actions">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="primary" onClick={() => onExport(size)}>
          Export
        </Button>
      </div>
    </Dialog>
  );
}
