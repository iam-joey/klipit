import { useState } from "react";
import type { FacecamAsk, Rect } from "../../bridge/types";
import { Badge, Button, Card } from "../../ui";
import { FacecamPicker } from "./FacecamPicker";

/** The facecam question. Open while the clips are being made; afterwards a small line that can be opened to move the box. */
export function FacecamBlock({ ask, startOpen, onBox, onBlur }: { ask: FacecamAsk; startOpen: boolean; onBox: (box: Rect) => void; onBlur: () => void }) {
  const [open, setOpen] = useState(startOpen && !ask.confirmed);
  return (
    <Card>
      <div className="stack">
        <div className="row spread">
          <div className="row">
            <h2>Facecam</h2>
            {ask.confirmed ? <Badge tone="good">Confirmed</Badge> : null}
          </div>
          <Button variant="plain" onClick={() => setOpen(!open)} aria-expanded={open}>
            {open ? "Close" : ask.confirmed ? "Move it" : "Check the facecam"}
          </Button>
        </div>
        {open ? (
          <FacecamPicker
            key={`${ask.box?.x}-${ask.box?.y}-${ask.confirmed}`}
            ask={ask}
            onConfirm={(box) => (setOpen(false), onBox(box))}
            onBlur={() => (setOpen(false), onBlur())}
          />
        ) : null}
      </div>
    </Card>
  );
}
