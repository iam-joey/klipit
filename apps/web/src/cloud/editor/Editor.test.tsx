import { fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createMockEdits } from "./mockEdits";
import { renderCloud } from "../testing";

const storage = () => {
  const kept = new Map<string, string>();
  return { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) };
};

/** The editor of a clip, over a stand-in whose documents the test can reach too. */
async function open() {
  const kept = storage();
  const view = await renderCloud("/edit/job1/1", { signedIn: true, editor: { storage: kept } });
  await screen.findByRole("heading", { name: "Edit clip 1" });
  const other = createMockEdits(view.services.api, { storage: kept });
  return { ...view, stored: () => other.open("job1", 1), other };
}

const partButtons = () => screen.queryAllByRole("button", { name: /^Part \d/ });
const saved = async () => waitFor(() => expect(screen.getByRole("status", { name: "" }).textContent).toBe("Saved"));
const button = (name: string) => screen.getByRole("button", { name });

describe("the editor", () => {
  it("shows the clip's parts, words and title", async () => {
    await open();
    expect(partButtons().map((part) => part.getAttribute("aria-label"))).toEqual(["Part 1, 9.4 seconds", "Part 2, 9.6 seconds"]);
    expect(screen.getByRole("button", { name: "motivation" })).toBeTruthy();
    expect((screen.getByRole("textbox", { name: "Title" }) as HTMLTextAreaElement).value).toBe("Start before you are ready");
    expect(screen.getByRole("button", { name: "Play" })).toBeTruthy();
    expect((button("Undo") as HTMLButtonElement).disabled).toBe(true);
  });

  it("cuts, deletes, undoes and redoes from the keyboard", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    // Two steps of two seconds, then cut there.
    await user.keyboard("{ArrowRight}{ArrowRight}s");
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    expect((await stored()).doc.video.segments.s1).toMatchObject({ in: 10, out: 14 });
    // The player is at the start of the new part: that is the one deleted.
    await user.keyboard("{Delete}");
    await waitFor(() => expect(partButtons()).toHaveLength(2));
    expect((await stored()).doc.video.order).toEqual(["s1", "s2"]);
    expect((await stored()).doc.video.segments.s3).toBeUndefined();
    await user.keyboard("{Control>}z{/Control}");
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    await user.keyboard("{Control>}{Shift>}z{/Shift}{/Control}");
    await waitFor(() => expect(partButtons()).toHaveLength(2));
    await user.click(button("Undo"));
    await user.click(button("Undo"));
    await waitFor(() => expect(partButtons()).toHaveLength(2));
    await waitFor(async () => expect((await stored()).doc.video.segments.s1!.out).toBe(19.4));
  });

  it("deletes the second half when Delete is pressed before the cut is saved", async () => {
    const { stored, services } = await open();
    const user = userEvent.setup();
    // A slow server: nothing is saved until the test lets it be.
    const edits = services.edits!;
    const patch = edits.patch;
    let answer!: () => void;
    const held = new Promise<void>((resolve) => (answer = resolve));
    edits.patch = async (...sent) => {
      await held;
      return patch(...sent);
    };
    await user.keyboard("{ArrowRight}{ArrowRight}s{Delete}");
    expect(partButtons()).toHaveLength(2);
    answer();
    await waitFor(async () => expect((await stored()).rev).toBe(2));
    const { doc } = await stored();
    expect(doc.video.order).toEqual(["s1", "s2"]);
    expect(doc.video.segments.s1).toMatchObject({ in: 10, out: 14 });
  });

  it("trims the part the player is in, with the buttons and with its ends", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    await user.keyboard("{ArrowRight}");
    await user.click(button("Start part here"));
    await waitFor(async () => expect((await stored()).doc.video.segments.s1!.in).toBe(12));
    await user.keyboard("{ArrowRight}");
    await user.keyboard("o");
    await waitFor(async () => expect((await stored()).doc.video.segments.s1!.out).toBe(14));
    const end = await screen.findByRole("slider", { name: "End of part 1" });
    fireEvent.keyDown(end, { key: "ArrowRight" });
    await waitFor(async () => expect((await stored()).doc.video.segments.s1!.out).toBe(14.1));
  });

  it("changes a word, takes one out, and changes the look", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    await user.click(button("Most"));
    const box = screen.getByRole("textbox", { name: 'Caption for "Most"' });
    await user.clear(box);
    // Letters that are also shortcuts are only letters while typing.
    await user.type(box, "Some so{Enter}");
    await screen.findByRole("button", { name: "Some so" });
    expect(partButtons()).toHaveLength(2);
    await user.click(button("people"));
    await user.click(button("Remove from captions"));
    await waitFor(async () => expect((await stored()).doc.captions.words.w2!.hidden).toBe(true));
    await user.selectOptions(screen.getByRole("combobox", { name: "Caption style" }), "box");
    await user.click(screen.getByRole("switch", { name: "Show captions" }));
    const title = screen.getByRole("textbox", { name: "Title" });
    await user.clear(title);
    await user.type(title, "A new title");
    await user.tab();
    await waitFor(async () => {
      const { doc } = await stored();
      expect([doc.captions.style, doc.captions.off, doc.title?.lines]).toEqual(["box", true, ["A new title"]]);
    });
    await saved();
  });

  it("shows the other change when the clip was changed somewhere else", async () => {
    const { stored, other } = await open();
    const { id } = await stored();
    await other.patch(id, 0, { captions: { style: "soft" } }, "elsewhere");
    await userEvent.click(button("Cut in two here"));
    await userEvent.keyboard("{ArrowRight}s");
    // The first try at a cut was at the very start, which is no cut; the second is refused as stale.
    expect((await screen.findByRole("alert")).textContent).toContain("changed somewhere else");
    await waitFor(() => expect((screen.getByRole("combobox", { name: "Caption style" }) as HTMLSelectElement).value).toBe("soft"));
    expect(partButtons()).toHaveLength(2);
  });

  it("starts over, and exports to the job's page", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    await user.keyboard("{ArrowRight}s");
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    await user.click(button("Start over"));
    await user.click(screen.getAllByRole("button", { name: "Start over" }).at(-1)!);
    await waitFor(() => expect(partButtons()).toHaveLength(2));
    expect((await stored()).rev).toBe(0);
    await user.click(button("Export video"));
    await user.click(button("Export"));
    await screen.findByRole("heading", { name: /in line$|Making your clips|Your video/ });
  });

  it("lists its shortcuts", async () => {
    await open();
    await userEvent.keyboard("?");
    const list = await screen.findByRole("dialog", { name: "Keyboard shortcuts" });
    expect(list.textContent).toContain("Cut in two here");
    expect(list.textContent).not.toContain("Style Studio");
  });

  it("is not offered where there is no editor", async () => {
    await renderCloud("/edit/job1/1", { signedIn: true });
    await screen.findByRole("heading", { name: "Editing is not open yet" });
  });

  it("is reached from a finished clip", async () => {
    const view = await renderCloud("/", { signedIn: true, queueMs: 0, stepMs: 20, editor: { storage: storage() } });
    await userEvent.type(await screen.findByLabelText("YouTube link"), "https://youtu.be/abcdefghijk");
    const make = screen.getByRole("button", { name: "Make clips" }) as HTMLButtonElement;
    await waitFor(() => expect(make.disabled).toBe(false));
    await userEvent.click(make);
    const links = await screen.findAllByRole("link", { name: "Edit" }, { timeout: 5000 });
    await userEvent.click(links[0]!);
    await screen.findByRole("heading", { name: "Edit clip 1" }, { timeout: 5000 });
    view.unmount();
  });
});
