// Templates in the editor: put a saved one on the clip, or save the clip's look as one.

import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { styleOf, stylePatch, type EditDoc, type Patch } from "@editdoc/index.ts";
import { Button, Card } from "../../ui";
import type { BrandApi, Templates } from "../brand/api";
import { Field, FormError, formProblem, useSubmit } from "../form";
import { paths } from "../paths";

export function TemplateBox({ api, doc, inert, onApply }: { api: BrandApi; doc: EditDoc; inert: boolean; onApply: (label: string, make: (now: EditDoc) => Patch | null) => void }) {
  const [saved, setSaved] = useState<Templates | null>();
  const [chosen, setChosen] = useState("");
  const [name, setName] = useState("");
  const [done, setDone] = useState("");
  useEffect(() => {
    // Without them the editor works as it did.
    void api.templates().then(setSaved, () => setSaved(null));
  }, [api]);
  const save = useSubmit(async () => {
    setDone("");
    if (!name.trim()) throw formProblem("Give the template a name.");
    setSaved(await api.createTemplate({ name, style: styleOf(doc) }));
    setDone(`Saved as ${name.trim()}.`);
    setName("");
  });
  if (saved === null) return null;
  if (!saved) {
    return (
      <Card>
        <div className="stack" role="status" aria-label="Loading your templates">
          <h2>Templates</h2>
          <div className="skeleton skeleton-line" />
        </div>
      </Card>
    );
  }
  const template = saved.templates.find((one) => one.id === chosen) ?? saved.templates[0];
  return (
    <Card inert={inert}>
      <div className="stack">
        <h2>Templates</h2>
        <p className="muted small">A saved look for captions, colour and zoom, put on in one tap.</p>
        {template ? null : <p className="small">You have no templates yet. Save this clip's look below to use it on your next one.</p>}
        {template ? (
          <div className="row">
            <select className="field" aria-label="Template" value={template.id} onChange={(event) => setChosen(event.target.value)}>
              {saved.templates.map((one) => (
                <option key={one.id} value={one.id}>
                  {one.name}
                </option>
              ))}
            </select>
            <Button
              onClick={() =>
                onApply(`Template: ${template.name}`, (now) => {
                  const patch = stylePatch(now, template.style);
                  return Object.keys(patch).length ? patch : null;
                })
              }
            >
              Use template
            </Button>
          </div>
        ) : null}
        <form className="stack" onSubmit={(event) => void save.submit(event)}>
          <Field label="Save this clip's look as" value={name} maxLength={40} placeholder="Name" onChange={(event) => setName(event.target.value)} />
          <FormError problem={save.problem} />
          <div className="row">
            <Button type="submit" busy={save.busy}>
              Save as template
            </Button>
            {done ? <span className="muted small">{done}</span> : null}
          </div>
        </form>
        <Link to={paths.templates} className="small">
          Manage templates
        </Link>
      </div>
    </Card>
  );
}
