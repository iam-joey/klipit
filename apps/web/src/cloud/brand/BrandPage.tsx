// The brand kit and the saved templates.

import { useCallback, useEffect, useState } from "react";
import type { Problem } from "../../bridge/types";
import { toProblem } from "../../lib/problem";
import { Badge, Button, Card, ErrorNotice, PageHeader, Spinner } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import { FormError, formProblem, useSubmit } from "../form";
import { useServices } from "../services";
import { LOGO_TYPES, MOST_COLOURS, MOST_LOGO_BYTES, type BrandApi, type BrandKit, type SavedTemplate, type Templates } from "./api";
import { TemplateForm } from "./TemplateForm";
import { summary } from "./words";

function Logo({ api, kit, onChange }: { api: BrandApi; kit: BrandKit; onChange: (kit: BrandKit) => void }) {
  const [file, setFile] = useState<File | null>(null);
  const upload = useSubmit(async () => {
    if (!file) throw formProblem("Choose a picture first.");
    if (!LOGO_TYPES.includes(file.type) || file.size > MOST_LOGO_BYTES) throw formProblem("Choose a PNG, JPEG or WebP picture of at most 2 MB.");
    onChange(await api.setLogo(file));
  });
  const remove = useSubmit(async () => onChange(await api.removeLogo()));
  return (
    <form className="stack" onSubmit={(event) => void upload.submit(event)}>
      <h2 className="card-title">Logo</h2>
      {kit.logo ? (
        <div className="row">
          <img className="brand-logo" src={kit.logo.url} alt="Your logo" />
          <Button busy={remove.busy} onClick={() => void remove.submit()}>
            Remove logo
          </Button>
        </div>
      ) : null}
      <label className="labelled">
        <span>{kit.logo ? "Replace it" : "Picture"}</span>
        <input type="file" accept={LOGO_TYPES.join(",")} onChange={(event) => setFile(event.target.files?.[0] ?? null)} />
        <small className="muted">PNG, JPEG or WebP, at most 2 MB. Put it on a video from its editor, under “Your logo”.</small>
      </label>
      <FormError problem={upload.problem ?? remove.problem} />
      <div className="row">
        <Button type="submit" busy={upload.busy}>
          Upload logo
        </Button>
      </div>
    </form>
  );
}

function ColoursAndFont({ api, kit, onChange }: { api: BrandApi; kit: BrandKit; onChange: (kit: BrandKit) => void }) {
  const [colours, setColours] = useState(kit.colours);
  const [font, setFont] = useState(kit.font ?? "");
  const [done, setDone] = useState(false);
  const save = useSubmit(async () => {
    setDone(false);
    const next = await api.save({ colours, font: font || null });
    setColours(next.colours);
    onChange(next);
    setDone(true);
  });
  return (
    <form className="stack" onSubmit={(event) => void save.submit(event)}>
      <h2 className="card-title">Colours and font</h2>
      <div className="row brand-colours">
        {colours.map((colour, i) => (
          <span className="row" key={i}>
            <input type="color" aria-label={`Colour ${i + 1}`} value={colour} onChange={(event) => setColours(colours.map((was, j) => (j === i ? event.target.value : was)))} />
            <Button variant="plain" aria-label={`Remove colour ${i + 1}`} onClick={() => setColours(colours.filter((_, j) => j !== i))}>
              Remove
            </Button>
          </span>
        ))}
        {colours.length < MOST_COLOURS ? <Button onClick={() => setColours([...colours, "#ffffff"])}>Add colour</Button> : null}
      </div>
      <label className="labelled">
        <span>Font</span>
        <select className="field" value={font} onChange={(event) => setFont(event.target.value)}>
          <option value="">No choice</option>
          {kit.fonts.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </select>
      </label>
      <p className="muted small">The font is not shown on videos yet. Your colours can be picked for a template's end card.</p>
      <FormError problem={save.problem} />
      <div className="row">
        <Button type="submit" busy={save.busy}>
          Save colours and font
        </Button>
        {done ? <span className="muted small">Saved.</span> : null}
      </div>
    </form>
  );
}

function TemplateList({ api, saved, colours, onChange }: { api: BrandApi; saved: Templates; colours: string[]; onChange: (saved: Templates) => void }) {
  // The one being written: a saved one, "new", or none.
  const [open, setOpen] = useState<SavedTemplate | "new" | null>(null);
  const [asking, setAsking] = useState<SavedTemplate | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const act = (work: () => Promise<Templates>) => {
    setBusy(true);
    setProblem(null);
    void work()
      .then(onChange, (thrown) => setProblem(toProblem(thrown)))
      .finally(() => setBusy(false));
  };
  return (
    <div className="stack">
      <h2 className="card-title">Templates</h2>
      <p className="muted small">A template is a look you can put on any clip in the editor. The one set for new videos is put on their clips when you first open them there.</p>
      {saved.templates.length ? (
        <ul className="stack brand-templates" aria-label="Your templates">
          {saved.templates.map((template) => (
            <li key={template.id} className="stack">
              <div className="row spread">
                <strong>{template.name}</strong>
                {template.isDefault ? <Badge tone="good">For new videos</Badge> : null}
              </div>
              <span className="muted small">{summary(template.style)}</span>
              <div className="row">
                <Button disabled={busy} aria-label={`${template.isDefault ? "Stop using" : "Use"} ${template.name} for new videos`} onClick={() => act(() => api.updateTemplate(template.id, { isDefault: !template.isDefault }))}>
                  {template.isDefault ? "Stop using for new videos" : "Use for new videos"}
                </Button>
                <Button aria-label={`Edit ${template.name}`} onClick={() => setOpen(template)}>
                  Edit
                </Button>
                <Button variant="plain" aria-label={`Delete ${template.name}`} onClick={() => setAsking(template)}>
                  Delete
                </Button>
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <p>No templates yet.</p>
      )}
      {problem ? <FormError problem={problem} /> : null}
      {open ? (
        <TemplateForm
          key={open === "new" ? "new" : open.id}
          start={open === "new" ? { name: "", style: {} } : open}
          colours={colours}
          onCancel={() => setOpen(null)}
          onSave={async (template) => {
            onChange(await (open === "new" ? api.createTemplate(template) : api.updateTemplate(open.id, template)));
            setOpen(null);
          }}
        />
      ) : (
        <div className="row">
          <Button variant="primary" disabled={saved.templates.length >= saved.limit} onClick={() => setOpen("new")}>
            New template
          </Button>
          <span className="muted small">
            {saved.templates.length} of {saved.limit}
          </span>
        </div>
      )}
      {asking ? (
        <Dialog title={`Delete ${asking.name}?`} onClose={() => setAsking(null)}>
          <p>Clips that already use it stay as they are.</p>
          <div className="dialog-actions">
            <Button onClick={() => setAsking(null)}>Keep it</Button>
            <Button
              variant="danger"
              onClick={() => {
                setAsking(null);
                if (open !== "new" && open?.id === asking.id) setOpen(null);
                act(() => api.deleteTemplate(asking.id));
              }}
            >
              Delete template
            </Button>
          </div>
        </Dialog>
      ) : null}
    </div>
  );
}

function Brand({ api }: { api: BrandApi }) {
  const [kit, setKit] = useState<BrandKit | null>(null);
  const [saved, setSaved] = useState<Templates | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const load = useCallback(() => {
    setProblem(null);
    Promise.all([api.kit(), api.templates()]).then(
      ([kit, templates]) => (setKit(kit), setSaved(templates)),
      (thrown) => setProblem(toProblem(thrown)),
    );
  }, [api]);
  useEffect(load, [load]);

  if (problem?.code === "not_yet") return <NotOpen />;
  return (
    <div className="page">
      <PageHeader title="Templates">Save a look once and use it again.</PageHeader>
      {problem ? (
        <>
          <ErrorNotice problem={problem} />
          <div className="row">
            <Button onClick={load}>Try again</Button>
          </div>
        </>
      ) : null}
      {kit && saved ? (
        <>
          <Card>
            <TemplateList api={api} saved={saved} colours={kit.colours} onChange={setSaved} />
          </Card>
          <Card>
            <div className="stack">
              <h2>Brand kit</h2>
              <Logo api={api} kit={kit} onChange={setKit} />
              <ColoursAndFont api={api} kit={kit} onChange={setKit} />
            </div>
          </Card>
        </>
      ) : problem ? null : (
        <Spinner />
      )}
    </div>
  );
}

function NotOpen() {
  return (
    <div className="page">
      <PageHeader title="Templates are not open yet">They come with the editor.</PageHeader>
    </div>
  );
}

export function BrandPage() {
  const { brand } = useServices();
  return brand ? <Brand api={brand} /> : <NotOpen />;
}
