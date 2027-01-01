// The person's own logo (from the brand kit) on the clip: put it in a corner, move it, take it off.

import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import type { EditDoc, LogoPlace } from "@editdoc/index.ts";
import { Button, Card } from "../../ui";
import type { BrandApi, BrandKit } from "../brand/api";
import { paths } from "../paths";

const PLACES: [LogoPlace, string][] = [
  ["top_right", "Top right"],
  ["top_left", "Top left"],
  ["bottom_right", "Bottom right"],
  ["bottom_left", "Bottom left"],
  ["bottom_centre", "Bottom middle"],
];

/** Which of the places the logo on the clip is nearest; null when there is none. */
export function logoPlace(doc: EditDoc): LogoPlace | null {
  const rect = doc.overlays?.brand_logo?.rect;
  if (!rect) return null;
  const across = (rect.x + rect.width / 2) / doc.canvas.width;
  const down = rect.y + rect.height / 2 < doc.canvas.height / 2 ? "top" : "bottom";
  if (down === "bottom" && across > 0.4 && across < 0.6) return "bottom_centre";
  return `${down}_${across < 0.5 ? "left" : "right"}`;
}

export function LogoBox({ api, doc, inert, onPut, onRemove }: { api: BrandApi; doc: EditDoc; inert: boolean; onPut: (place: LogoPlace) => void; onRemove: () => void }) {
  // undefined: still being asked for. null: it could not be had, and nothing is shown (the editor works without it).
  const [kit, setKit] = useState<BrandKit | null>();
  const [picked, setPicked] = useState<LogoPlace>("top_right");
  useEffect(() => {
    void api.kit().then(setKit, () => setKit(null));
  }, [api]);
  const on = logoPlace(doc);
  if (kit === null && !on) return null;

  return (
    <Card inert={inert}>
      <div className="stack">
        <h2>Your logo</h2>
        <p className="muted small">Shown in a corner for the whole video.</p>
        {kit === undefined ? <div className="skeleton skeleton-line" role="status" aria-label="Loading your logo" /> : null}
        {kit?.logo || on ? (
          <>
            <div className="row">
              {kit?.logo ? <img className="logo-thumb" src={kit.logo.url} alt="Your logo" /> : null}
              <select
                className="field"
                aria-label="Where the logo goes"
                value={on ?? picked}
                onChange={(event) => {
                  const place = event.target.value as LogoPlace;
                  setPicked(place);
                  if (on) onPut(place);
                }}
              >
                {PLACES.map(([value, label]) => (
                  <option key={value} value={value}>
                    {label}
                  </option>
                ))}
              </select>
            </div>
            <div className="row">{on ? <Button onClick={onRemove}>Take logo off</Button> : <Button onClick={() => onPut(picked)}>Put logo on video</Button>}</div>
          </>
        ) : kit ? (
          <p className="small">
            You have not added a logo yet. <Link to={paths.templates}>Add your logo</Link>, then come back.
          </p>
        ) : null}
      </div>
    </Card>
  );
}
