// "Clean voice": how much background noise is taken out of the clip's voice, whether loud and quiet parts are evened out, and
// hearing it before and after.

import type { EditDoc, Patch } from "@editdoc/index.ts";
import { Button, Card, Switch } from "../../ui";
import type { EditMedia } from "./edits";

export type Heard = "before" | "after";
type Clean = "off" | "light" | "strong";

/** The cleaned sound the preview can play for the document as it is; null when there is none for it. */
export function cleanedUrl(doc: EditDoc, media: EditMedia): string | null {
  const clean = doc.audio?.voice?.clean ?? "off";
  return clean === "off" ? null : (media.voice?.[clean] ?? null);
}

export function VoiceBox({ doc, media, heard, onHear, onChange, inert }: {
  doc: EditDoc;
  media: EditMedia;
  heard: Heard;
  onHear: (heard: Heard) => void;
  onChange: (label: string, make: (now: EditDoc) => Patch | null) => void;
  inert?: boolean;
}) {
  const clean = doc.audio?.voice?.clean ?? "off";
  const level = !!doc.audio?.voice?.level;
  const url = cleanedUrl(doc, media);
  return (
    <Card inert={inert}>
      <div className="stack">
        <h2>Clean voice</h2>
        <label className="labelled">
          <span>Background noise</span>
          <select className="field" value={clean} onChange={(event) => {
            const chosen = event.target.value as Clean;
            onChange("Background noise", (now) => ((now.audio?.voice?.clean ?? "off") === chosen ? null : { audio: { voice: { clean: chosen === "off" ? null : chosen } } }));
          }}>
            <option value="off">Leave it</option>
            <option value="light">Reduce (light)</option>
            <option value="strong">Reduce (strong)</option>
          </select>
        </label>
        <div className="row spread">
          <span>Even out loud and quiet parts</span>
          <Switch label="Even out loud and quiet parts" checked={level} onChange={(on) => onChange("Even out volume", (now) => (!!now.audio?.voice?.level === on ? null : { audio: { voice: { level: on ? true : null } } }))} />
        </div>
        {url ? (
          <>
            <div className="row" role="group" aria-label="Listen before and after">
              {(["before", "after"] as const).map((which) => (
                <Button key={which} aria-pressed={heard === which} onClick={() => onHear(which)}>
                  {which === "before" ? "Hear before" : "Hear after"}
                </Button>
              ))}
            </div>
            <p className="muted small">
              Both play equally loud, so you hear only the difference.{level ? "" : " This preview also evens out the volume; your video will not."}
            </p>
          </>
        ) : clean !== "off" || level ? (
          <p className="muted small">There is no preview of this. You hear it in the exported video.</p>
        ) : null}
        <p className="muted small">Takes out steady noise such as fans, hum and traffic. Other people talking in the room stay.</p>
      </div>
    </Card>
  );
}
