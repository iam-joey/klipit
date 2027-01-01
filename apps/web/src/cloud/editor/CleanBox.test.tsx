import { applyPatch, type EditDoc, type Patch } from "@editdoc/index.ts";
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { OpeningWords, Punches, type Switched } from "./CleanBox";
import { sampleDoc } from "./sample";

/** The two controls over a document that their changes are made to. */
function open(patch: Patch = {}) {
  const made = applyPatch(sampleDoc("a-clip"), { motionStyle: { look: "clean", accent: "#ffe23d", fonts: "bold" }, ...patch });
  if (!made.ok) throw new Error("the sample cannot be made clean");
  const held: { doc: EditDoc } = { doc: made.doc };
  const switched: Switched = {};
  const controls = () => (
    <>
      <OpeningWords doc={held.doc} switched={switched} onChange={change} />
      <Punches doc={held.doc} time={4} length={19} switched={switched} onChange={change} onSeek={() => {}} />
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
  it("write the opening words, and add and remove zooms", () => {
    const held = open();
    const words = screen.getByRole("textbox", { name: "Words on the first 3 seconds (at most 8)" });
    fireEvent.change(words, { target: { value: "Start before you are ready" } });
    fireEvent.blur(words);
    expect(held.doc.texts?.hook).toMatchObject({ text: "Start before you are ready", to: { t: 3 } });
    fireEvent.click(screen.getByRole("button", { name: "Zoom in here" }));
    expect(Object.values(held.doc.zooms ?? {})).toHaveLength(1);
    expect((screen.getByRole("button", { name: "Zoom in here" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /^Remove the zoom at/ }));
    expect(Object.values(held.doc.zooms ?? {})).toHaveLength(0);
  });

  const words = () => screen.getByRole("switch", { name: "Show words at the start" });
  const zooms = () => screen.getByRole("switch", { name: "Zoom in now and then" });

  it("switch the opening words off and on, and bring back what was there", () => {
    const held = open();
    // With nothing written yet, the title.
    fireEvent.click(words());
    expect(held.doc.texts?.hook).toMatchObject({ text: "Start before you are ready", to: { t: 3 } });
    const box = screen.getByRole("textbox", { name: /^Words on the first/ });
    fireEvent.change(box, { target: { value: "Do it today" } });
    fireEvent.blur(box);
    fireEvent.click(words());
    expect(held.doc.texts?.hook).toBeUndefined();
    expect(words().getAttribute("aria-checked")).toBe("false");
    fireEvent.click(words());
    expect(held.doc.texts?.hook).toMatchObject({ text: "Do it today" });
  });

  /** The sample with no title and the words of these numbers hidden. */
  const untitled = (hidden: number[]): Patch => ({ title: null, captions: { words: Object.fromEntries(hidden.map((n) => [`w${n}`, { hidden: true }])) } });

  it("do not bring a hidden word back as an opening word", () => {
    const held = open(untitled([1]));
    fireEvent.click(words());
    expect(held.doc.texts?.hook).toMatchObject({ text: expect.stringMatching(/^people think /) });
  });

  it("say why the opening words cannot be switched on where the first part has none", () => {
    const first = Object.entries(sampleDoc("a-clip").captions.words).flatMap(([id, word]) => (word.s < 19.4 ? [Number(id.slice(1))] : []));
    open(untitled(first));
    expect((words() as HTMLButtonElement).disabled).toBe(true);
    screen.getByText("There are no words to start with here. Type some below.");
    const box = screen.getByRole("textbox", { name: /^Words on the first/ });
    fireEvent.change(box, { target: { value: "Do it today" } });
    fireEvent.blur(box);
    expect((words() as HTMLButtonElement).disabled).toBe(false);
    expect(screen.queryByText(/There are no words/)).toBeNull();
  });

  it("switch zooms on, off and back to the same ones", () => {
    const held = open();
    fireEvent.click(zooms());
    const made = held.doc.zooms;
    // One every ten seconds or so of a video of nineteen.
    expect(Object.values(made ?? {})).toHaveLength(2);
    expect(zooms().getAttribute("aria-checked")).toBe("true");
    fireEvent.click(zooms());
    expect(held.doc.zooms).toBeUndefined();
    fireEvent.click(zooms());
    expect(held.doc.zooms).toEqual(made);
  });
});
