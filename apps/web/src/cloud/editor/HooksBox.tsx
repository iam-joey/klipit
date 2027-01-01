// Hooks, title and thumbnail: the words on the first two seconds, opening with the best moment, a title, and a picture for the video page. What the model
// suggests is only offered: each choice is an ordinary change of the clip, and the thumbnail is drawn and saved here in the browser.

import type { Canvas2D } from "@captions/canvas.ts";
import { drawThumbnail, THUMBNAILS, type ThumbnailShape } from "@captions/thumbnail.ts";
import { HOOK_TEXT, hookPatch, hookSeconds, hookText, openingPatch, type EditDoc, type Patch } from "@editdoc/index.ts";
import { useEffect, useRef, useState } from "react";
import { CloudError } from "../../bridge/cloudApi";
import { loadCaptionFonts } from "../../screens/studio/captionsKit";
import { Button, Card, Spinner, Switch } from "../../ui";
import { creditsChanged } from "../credits";
import type { Edit, HooksApi, HooksOptions, ThumbnailFrame } from "./edits";
import { clock, setTitle } from "./model";

const said = (error: unknown) => (error instanceof CloudError ? [error.message, error.fix].filter(Boolean).join(" ") : "That did not work. Try again.");

interface Picture extends ThumbnailFrame {
  image: ImageBitmap;
}

/** Draws on `canvas`, where the browser can. */
function context(canvas: HTMLCanvasElement | null): CanvasRenderingContext2D | null {
  try {
    return canvas?.getContext("2d") ?? null;
  } catch {
    return null;
  }
}

function Frame({ image }: { image: ImageBitmap }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => context(canvas.current)?.drawImage(image, 0, 0, canvas.current!.width, canvas.current!.height), [image]);
  return <canvas ref={canvas} width={192} height={Math.round((192 * image.height) / image.width)} />;
}

function Thumbnail({ api, editId, suggested, brand }: { api: HooksApi; editId: string; suggested: string[]; brand: EditDoc["brand"] }) {
  const [pictures, setPictures] = useState<Picture[] | null>(null);
  const [fault, setFault] = useState("");
  const [chosen, setChosen] = useState(0);
  const [shape, setShape] = useState<ThumbnailShape>("16:9");
  const [typed, setTyped] = useState<string | null>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const words = typed ?? suggested[0] ?? "";
  const picture = pictures?.[chosen];

  useEffect(() => {
    let gone = false;
    void (async () => {
      const frames = await api.frames(editId);
      const loaded = await Promise.all(frames.map(async (frame, index) => ({ ...frame, image: await createImageBitmap(await api.picture(editId, index + 1)) })));
      if (!gone) setPictures(loaded);
    })().catch((error) => {
      if (!gone) setFault(said(error));
    });
    return () => {
      gone = true;
    };
  }, [api, editId]);

  const { font, text, accent } = brand ?? {};
  useEffect(() => {
    let gone = false;
    void loadCaptionFonts().then(() => {
      const ctx = context(canvas.current);
      if (gone || !ctx || !picture) return;
      const { image, face } = picture;
      drawThumbnail(ctx as unknown as Canvas2D, { shape, picture: image, width: image.width, height: image.height, face, words, font, colour: text, accent });
    });
    return () => {
      gone = true;
    };
  }, [picture, shape, words, font, text, accent]);

  function download() {
    canvas.current?.toBlob((png) => {
      if (!png) return setFault("The picture could not be saved.");
      const link = document.createElement("a");
      link.href = URL.createObjectURL(png);
      link.download = `thumbnail-${THUMBNAILS[shape].width}x${THUMBNAILS[shape].height}.png`;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
    }, "image/png");
  }

  if (fault && !pictures) return <p role="alert">{fault}</p>;
  if (!pictures) return <Spinner />;
  if (!picture) return <p className="muted small">There are no pictures of this clip to make a thumbnail from. Clips made from now on have them.</p>;
  return (
    <>
      <div className="row" role="group" aria-label="Frame">
        {pictures.map((one, index) => (
          <button type="button" key={index} className="hooks-frame" aria-pressed={index === chosen} aria-label={`Frame ${index + 1}`} onClick={() => setChosen(index)}>
            <Frame image={one.image} />
          </button>
        ))}
      </div>
      <label className="labelled">
        <span>Words on the picture</span>
        <input className="field" maxLength={40} value={words} onChange={(event) => setTyped(event.target.value)} />
      </label>
      {suggested.length > 1 ? (
        <div className="row">
          {suggested.map((one) => (
            <Button type="button" key={one} aria-pressed={one === words} onClick={() => setTyped(one)}>
              {one}
            </Button>
          ))}
        </div>
      ) : null}
      <div className="row" role="group" aria-label="Size">
        {(Object.keys(THUMBNAILS) as ThumbnailShape[]).map((each) => (
          <Button type="button" key={each} aria-pressed={each === shape} onClick={() => setShape(each)}>
            {each === "16:9" ? "Wide (16:9)" : "Tall (9:16)"}
          </Button>
        ))}
      </div>
      <canvas ref={canvas} className="hooks-picture" data-shape={shape} width={THUMBNAILS[shape].width} height={THUMBNAILS[shape].height} aria-label="Thumbnail" role="img" />
      <div className="row">
        <Button type="button" onClick={download}>
          Download PNG
        </Button>
      </div>
      {fault ? <p role="alert">{fault}</p> : null}
    </>
  );
}

export function HooksBox({
  api,
  edit,
  inert,
  settled,
  onChange,
  onSeek,
}: {
  api: HooksApi;
  edit: Edit;
  inert: boolean;
  /** The clip once everything on its way is saved. */
  settled: () => Promise<Edit>;
  onChange: (label: string, make: (doc: EditDoc) => Patch | null) => void;
  onSeek: (t: number) => void;
}) {
  const [options, setOptions] = useState<HooksOptions | null>(null);
  const [working, setWorking] = useState(false);
  const [fault, setFault] = useState("");
  const [thumbnail, setThumbnail] = useState(false);
  const control = useRef<AbortController | null>(null);
  const shown = edit.doc.texts?.[HOOK_TEXT]?.text ?? "";
  const title = edit.doc.title?.lines.join(" ") ?? "";

  useEffect(() => {
    void api.get(edit.id).then((had) => setOptions((now) => now ?? had), () => {});
    // Leaving the editor stops the job: its answer is read again from the server another time.
    return () => control.current?.abort();
  }, [api, edit.id]);

  async function suggest() {
    const stop = (control.current = new AbortController());
    setWorking(true);
    setFault("");
    try {
      const before = await settled();
      const made = await api.find(before.id, stop.signal);
      if (!stop.signal.aborted) setOptions(made);
    } catch (error) {
      if (!stop.signal.aborted) setFault(said(error));
    } finally {
      if (control.current === stop) setWorking(false);
      creditsChanged();
    }
  }

  /** Puts `words` on the first two seconds ("" takes them off), and shows them. */
  function open(words: string) {
    if (hookText(words) === shown) return;
    onSeek(0);
    onChange("Opening words", (doc) => {
      const patch = hookPatch(doc, words);
      return Object.keys(patch).length ? patch : null;
    });
  }

  return (
    <Card inert={inert}>
      <div className="stack">
        <h2>Hooks, title and thumbnail</h2>
        {working ? (
          <div className="row spread">
            <span className="row" role="status">
              <Spinner /> Writing hooks…
            </span>
            <Button
              type="button"
              onClick={() => {
                control.current?.abort();
                setWorking(false);
              }}
            >
              Stop
            </Button>
          </div>
        ) : (
          <div className="row">
            <Button type="button" variant="primary" onClick={() => void suggest()}>
              Suggest hooks and titles
            </Button>
          </div>
        )}
        {fault ? <p role="alert">{fault}</p> : null}

        <label className="labelled">
          <span>Words on the first {hookSeconds(edit.doc)} seconds (at most 8)</span>
          <input
            key={shown}
            className="field"
            maxLength={60}
            placeholder="None"
            defaultValue={shown}
            onBlur={(event) => open(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") event.currentTarget.blur();
            }}
          />
        </label>
        {options?.openings.length ? (
          <ul className="stack hooks-list" aria-label="Opening lines">
            {options.openings.map((one) => (
              <li key={one.words} className="row spread">
                <span>
                  <strong>{one.words}</strong>
                  <span className="muted small">
                    {" "}
                    At {clock(one.at)}: “{one.line}”
                  </span>
                </span>
                <Button type="button" aria-pressed={shown === one.words} onClick={() => open(shown === one.words ? "" : one.words)}>
                  {shown === one.words ? "Take off" : "Use"}
                </Button>
              </li>
            ))}
          </ul>
        ) : null}
        {edit.doc.opening ? (
          <div className="row spread">
            <span>Open with the best moment</span>
            <Switch
              label="Open with the best moment"
              checked={!!edit.doc.opening.first}
              onChange={(first) => {
                onSeek(0);
                onChange("Best moment first", (doc) => (!!doc.opening?.first === first ? null : openingPatch(doc, first)));
              }}
            />
          </div>
        ) : null}

        {options?.titles.length ? (
          <>
            <h3>Titles</h3>
            <ul className="stack hooks-list" aria-label="Titles">
              {options.titles.map((one) => (
                <li key={one} className="row spread">
                  <span>{one}</span>
                  <Button type="button" aria-pressed={title === one} onClick={() => onChange("Title", (doc) => setTitle(doc, one))}>
                    Use
                  </Button>
                </li>
              ))}
            </ul>
            <p className="muted small">The title is on the video, and you can change its words under Captions and title.</p>
          </>
        ) : null}

        <h3>Thumbnail</h3>
        {thumbnail ? (
          <Thumbnail api={api} editId={edit.id} suggested={options?.thumbnails.length ? options.thumbnails : [title]} brand={edit.doc.brand} />
        ) : (
          // Asked for first: the frames are full-size pictures.
          <div className="row">
            <Button type="button" onClick={() => setThumbnail(true)}>
              Make a thumbnail
            </Button>
          </div>
        )}
      </div>
    </Card>
  );
}
