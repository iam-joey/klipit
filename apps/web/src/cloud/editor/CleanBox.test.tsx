import { applyPatch, type EditDoc, type Patch } from "@editdoc/index.ts";
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { OpeningWords, Punches } from "./CleanBox";
import { sampleDoc } from "./sample";

/** The two controls over a document that their changes are made to. */
function open() {
  const made = applyPatch(sampleDoc("a-clip"), { motionStyle: { look: "clean", accent: "#ffe23d", fonts: "bold" } });
  if (!made.ok) throw new Error("the sample cannot be made clean");
  const held: { doc: EditDoc } = { doc: made.doc };
  const controls = () => (
    <>
      <OpeningWords doc={held.doc} onChange={change} />
      <Punches doc={held.doc} time={4} onChange={change} onSeek={() => {}} />
    </>
  );
  function change(_label: string, make: (doc: EditDoc) => Patch | null) {
    const patch = make(held.doc);
    if (!patch) return;
    const next = applyPatch(held.doc, patch);
    if (!next.ok) throw new Error(JSON.stringify(next.errors));
    held.doc = next.doc;
    view.rerender(controls());
  }
  const view = render(controls());
  return held;
}

describe("the clean look's controls", () => {
  it("write the opening words, and add and remove punch-ins", () => {
    const held = open();
    const words = screen.getByRole("textbox", { name: "Words on the first 3 seconds (at most 8)" });
    fireEvent.change(words, { target: { value: "Start before you are ready" } });
    fireEvent.blur(words);
    expect(held.doc.texts?.hook).toMatchObject({ text: "Start before you are ready", to: { t: 3 } });
    fireEvent.click(screen.getByRole("button", { name: "Punch in here" }));
    expect(Object.values(held.doc.zooms ?? {})).toHaveLength(1);
    expect((screen.getByRole("button", { name: "Punch in here" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /^Remove the punch-in at/ }));
    expect(Object.values(held.doc.zooms ?? {})).toHaveLength(0);
  });
});
