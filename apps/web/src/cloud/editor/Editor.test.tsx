import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CloudError } from "../../bridge/cloudApi";
import { CloudApp } from "../CloudApp";
import { ServicesProvider } from "../services";
import { SessionProvider } from "../session";
import type { EditsApi } from "./edits";
import { createHttpEdits } from "./httpEdits";
import { createMockEdits } from "./mockEdits";
import { sampleDoc } from "./sample";
import tightened from "./fixtures/tightened.json";
import type { EditDoc } from "@editdoc/index.ts";
import { renderCloud } from "../testing";

/** The moments a scene says have no room. The tests' browser has no canvas to lay a real one out on (packages/captions tests that). */
const crowd = vi.hoisted(() => ({ places: null as number[] | null }));
vi.mock("../../screens/studio/captionsKit", async (original) => {
  const real = await original<typeof import("../../screens/studio/captionsKit")>();
  const stub = () => ({ scene: { crowded: crowd.places, shown: [], keyAt: () => "", draw: () => {} } as never, problem: null });
  return { ...real, sceneOf: (...given: Parameters<typeof real.sceneOf>) => (crowd.places ? stub() : real.sceneOf(...given)) };
});

const storage = () => {
  const kept = new Map<string, string>();
  return { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) };
};

/** The editor of a clip, over a stand-in whose documents the test can reach too. */
async function open(change?: (edits: EditsApi) => void, brand?: NonNullable<Parameters<typeof renderCloud>[1]>["brand"]) {
  const kept = storage();
  const view = await renderCloud("/edit/job1/1", { signedIn: true, editor: { storage: kept }, ...(change ? { edits: change } : {}), ...(brand ? { brand } : {}) });
  await screen.findByRole("heading", { name: "Edit clip 1" });
  const other = createMockEdits(view.services.api, { storage: kept });
  return { ...view, stored: () => other.open("job1", 1), other };
}

const partButtons = () => screen.queryAllByRole("button", { name: /^Part \d/ });
const saved = async () => waitFor(() => expect(screen.getByRole("status", { name: "" }).textContent).toBe("Saved"));
const button = (name: string, row?: RegExp) => {
  if (!row) return screen.getByRole("button", { name });
  const item = screen.getAllByRole("listitem").find((one) => row.test(one.textContent ?? ""))!;
  return within(item).getByRole("button", { name });
};

describe("the editor", () => {
  it("shows the clip's parts, words and title", async () => {
    await open();
    expect(partButtons().map((part) => part.getAttribute("aria-label"))).toEqual(["Part 1, 9.4 seconds", "Part 2, 9.6 seconds"]);
    expect(screen.getByRole("button", { name: "motivation" })).toBeTruthy();
    expect((screen.getByRole("textbox", { name: "Title" }) as HTMLTextAreaElement).value).toBe("Start before you are ready");
    expect(screen.getByRole("button", { name: "Play" })).toBeTruthy();
    expect((button("Undo") as HTMLButtonElement).disabled).toBe(true);
  });

  it("lets the keyboard go past the transcript's words in one press", async () => {
    await open();
    await userEvent.click(button("Skip the words"));
    expect(document.activeElement?.className).toBe("skip-end");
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
    await user.click(button("Fix word"));
    const box = screen.getByRole("textbox", { name: 'Caption for "Most"' });
    await user.clear(box);
    // Letters that are also shortcuts are only letters while typing.
    await user.type(box, "Some so{Enter}");
    await screen.findByRole("button", { name: "Some so" });
    expect(partButtons()).toHaveLength(2);
    await user.click(button("people"));
    await user.click(button("Hide from captions"));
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

  it("keeps to the clip's own seconds when the video opens with the best moment", async () => {
    // A clip long enough to be opened with six seconds of its second part: the player's own seconds start with those.
    const { stored } = await open((edits) => {
      const load = edits.open;
      edits.open = async (...asked) => {
        const made = await load(...asked);
        return edits.patch(made.id, made.rev, { video: { segments: { s2: { out: 40 } } }, opening: { start: 24, end: 30, first: true } }, "Open with the best moment");
      };
    });
    const user = userEvent.setup();
    // The second part's start, by the keyboard on the bar, then two seconds on.
    partButtons()[1]!.focus();
    await user.keyboard("{Enter}{ArrowRight}");
    expect(document.body.textContent).toContain("0:11.4 of 0:29.2");
    // The picture is at that moment: after the six seconds of the best moment, in a video of 35.2.
    const picture = screen.getByRole("slider", { name: "Position in the clip" }) as HTMLInputElement;
    await waitFor(() => expect(Math.round(Number(picture.value))).toBe(Math.round(((6 + 11.4) / 35.2) * 1000)));
    await user.keyboard("s");
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    expect((await stored()).doc.video.segments.s2).toMatchObject({ in: 20.2, out: 22.2 });
  });

  it("acts on the picture that is seen while the best moment plays", async () => {
    const { stored } = await open((edits) => {
      const load = edits.open;
      edits.open = async (...asked) => {
        const made = await load(...asked);
        return edits.patch(made.id, made.rev, { video: { segments: { s2: { out: 40 } } }, opening: { start: 24, end: 30, first: true } }, "Open with the best moment");
      };
    });
    const user = userEvent.setup();
    // The video's very start shows the best moment: the second 24 of the recording. One step of two seconds on, "here" is 26.
    await user.keyboard("{ArrowRight}s");
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    const { segments } = (await stored()).doc.video;
    expect(segments.s2!.out).toBeCloseTo(26);
  });

  const style = () => (screen.getByRole("combobox", { name: "Caption style" }) as HTMLSelectElement).value;
  /** Changed in another window, and then cut here, on what was on the screen. */
  async function conflict() {
    const view = await open();
    const { id } = await view.stored();
    await view.other.patch(id, 0, { captions: { style: "soft" } }, "elsewhere");
    await userEvent.click(button("Cut in two here"));
    await userEvent.keyboard("{ArrowRight}s");
    // The first try at a cut was at the very start, which is no cut; the second is refused as stale.
    const asked = await screen.findByRole("dialog", { name: "This clip was changed somewhere else" });
    expect(asked.textContent).toContain("Cut in two");
    await waitFor(() => expect(style()).toBe("soft"));
    expect(partButtons()).toHaveLength(2);
    return view;
  }

  it("shows the other change when the clip was changed somewhere else, and can keep it", async () => {
    const { stored } = await conflict();
    await userEvent.click(button("Keep the newer version"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect((await stored()).rev).toBe(1);
  });

  it("makes the change again on the newer version when asked to", async () => {
    const { stored } = await conflict();
    await userEvent.click(button("Make my change again"));
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    expect((await stored()).doc.captions.style).toBe("soft");
    await saved();
  });

  it("never takes back another's change with an undo that came too late", async () => {
    const { stored, other } = await open();
    const { id } = await stored();
    await userEvent.keyboard("{ArrowRight}s");
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    await other.patch(id, 1, { captions: { style: "soft" } }, "elsewhere");
    await userEvent.click(button("Undo"));
    await screen.findByRole("dialog", { name: "This clip was changed somewhere else" });
    expect(screen.queryByRole("button", { name: "Make my change again" })).toBeNull();
    expect((await stored()).rev).toBe(2);
  });

  it("does not start over a newer version from a page that has not seen it", async () => {
    const { stored, other } = await open();
    const { id } = await stored();
    await other.patch(id, 0, { captions: { style: "soft" } }, "elsewhere");
    const user = userEvent.setup();
    await user.click(button("Start over"));
    await user.click(screen.getAllByRole("button", { name: "Start over" }).at(-1)!);
    const asked = await screen.findByRole("dialog", { name: "This clip was changed somewhere else" });
    expect(asked.textContent).toContain("Start over");
    expect(screen.queryByRole("button", { name: "Make my change again" })).toBeNull();
    expect((await stored()).rev).toBe(1);
    await user.click(button("Keep the newer version"));
    await waitFor(() => expect(style()).toBe("soft"));
    // Seen now: asked again, it starts over.
    await user.click(button("Start over"));
    await user.click(screen.getAllByRole("button", { name: "Start over" }).at(-1)!);
    await waitFor(() => expect(style()).toBe("bold"));
    expect((await stored()).rev).toBe(0);
  });

  it("keeps a change made while offline, and sends it when the connection is back", async () => {
    const view = await open();
    const edits = view.services.edits!;
    const real = edits.patch;
    edits.patch = () => Promise.reject(new CloudError(0, "offline", "Cannot reach Clipkit."));
    await userEvent.keyboard("{ArrowRight}s");
    expect((await screen.findByRole("alert")).textContent).toContain("not saved yet");
    expect((button("Export video") as HTMLButtonElement).disabled).toBe(true);
    expect((await view.stored()).rev).toBe(0);
    // Another change waits behind the first.
    await userEvent.click(screen.getByRole("switch", { name: "Show captions" }));
    edits.patch = real;
    fireEvent(window, new Event("online"));
    await waitFor(async () => expect((await view.stored()).rev).toBe(2));
    expect((await view.stored()).doc.captions.off).toBe(true);
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    expect(screen.queryByRole("alert")).toBeNull();
    await saved();
  });

  it("asks before sending again when the server has moved on since the connection was lost", async () => {
    const view = await open();
    const edits = view.services.edits!;
    const real = edits.patch;
    // The change is saved, but its answer never arrives.
    edits.patch = async (...change) => {
      await real(...change);
      throw new CloudError(0, "offline", "Cannot reach Clipkit.");
    };
    await userEvent.keyboard("{ArrowRight}s");
    await screen.findByRole("alert");
    edits.patch = real;
    await userEvent.click(button("Try again"));
    await screen.findByRole("dialog", { name: "This clip was changed somewhere else" });
    await waitFor(() => expect(partButtons()).toHaveLength(3));
    await userEvent.click(button("Keep the newer version"));
    expect((await view.stored()).rev).toBe(1);
  });

  it("says it is not open yet when the API says so", async () => {
    const view = await renderCloud("/", { signedIn: true, editor: { storage: storage() } });
    view.services.edits!.open = () => Promise.reject(new CloudError(503, "not_yet", "Editing is not open yet."));
    view.unmount();
    render(
      <ServicesProvider services={view.services}>
        <MemoryRouter initialEntries={["/edit/job1/1"]}>
          <SessionProvider>
            <CloudApp />
          </SessionProvider>
        </MemoryRouter>
      </ServicesProvider>,
    );
    await screen.findByRole("heading", { name: "Editing is not open yet" });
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

  it("is not offered on a clip the API does not call editable", async () => {
    await renderCloud("/", { signedIn: true, queueMs: 0, stepMs: 20, editable: false, editor: { storage: storage() } });
    await userEvent.type(await screen.findByLabelText("YouTube link"), "https://youtu.be/abcdefghijk");
    const make = screen.getByRole("button", { name: "Make clips" }) as HTMLButtonElement;
    await waitFor(() => expect(make.disabled).toBe(false));
    await userEvent.click(make);
    await screen.findAllByRole("link", { name: "Download" });
    expect(screen.queryByRole("link", { name: "Edit" })).toBeNull();
  });

  it("is reached from a finished clip", async () => {
    const view = await renderCloud("/", { signedIn: true, queueMs: 0, stepMs: 20, editor: { storage: storage() } });
    await userEvent.type(await screen.findByLabelText("YouTube link"), "https://youtu.be/abcdefghijk");
    const make = screen.getByRole("button", { name: "Make clips" }) as HTMLButtonElement;
    await waitFor(() => expect(make.disabled).toBe(false));
    await userEvent.click(make);
    const links = await screen.findAllByRole("link", { name: "Edit" });
    await userEvent.click(links[0]!);
    await screen.findByRole("heading", { name: "Edit clip 1" });
    view.unmount();
  });

  it("cleans the voice, and plays the cleaned sound in place of the video's or not", async () => {
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue();
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    const { stored, container } = await open((edits) => {
      edits.media = async () => ({ videoUrl: "/v.mp4", start: 0, voice: { light: "/light.m4a", strong: "/strong.m4a" } });
    });
    const user = userEvent.setup();
    expect(screen.queryByRole("button", { name: "Hear after" })).toBeNull();
    await user.selectOptions(screen.getByRole("combobox", { name: "Background noise" }), "strong");
    await user.click(screen.getByRole("switch", { name: "Even out loud and quiet parts" }));
    await saved();
    expect((await stored()).doc.audio?.voice).toEqual({ clean: "strong", level: true });
    const video = container.querySelector("video")!;
    const audio = container.querySelector("audio")!;
    expect(audio.getAttribute("src")).toBe("/strong.m4a");
    await user.click(button("Hear after"));
    expect([video.muted, audio.muted]).toEqual([true, false]);
    await user.click(button("Hear before"));
    expect([video.muted, audio.muted]).toEqual([false, true]);
    await user.selectOptions(screen.getByRole("combobox", { name: "Background noise" }), "off");
    await saved();
    expect(container.querySelector("audio")).toBeNull();
    expect((await stored()).doc.audio?.voice).toEqual({ level: true });
  });

  it("captions what a part grows by with the words the preview answers", async () => {
    const { stored } = await open((edits) => {
      edits.media = async () => ({ videoUrl: null, start: 0, words: [{ s: 9.92, e: 9.99, text: "listen" }] });
    });
    const user = userEvent.setup();
    screen.getByRole("slider", { name: "Start of part 1" }).focus();
    await user.keyboard("{ArrowLeft}");
    await screen.findByRole("button", { name: "listen" });
    expect((await stored()).doc.captions.words.h9920).toMatchObject({ text: "listen" });
    await user.click(button("Undo"));
    await waitFor(() => expect(screen.queryByRole("button", { name: "listen" })).toBeNull());
  });

  const ask = async (user: ReturnType<typeof userEvent.setup>, what: string) => {
    const box = screen.getByRole("textbox", { name: "What should the AI change?" });
    await user.clear(box);
    await user.type(box, what);
    await user.click(button("Ask"));
  };
  /** A stand-in whose AI answers only when the test lets it. */
  const slow = () => {
    let answer!: () => void;
    const held = new Promise<void>((resolve) => (answer = resolve));
    const change = (edits: EditsApi) => {
      const aiEdit = edits.aiEdit!;
      edits.aiEdit = async (...sent) => {
        const made = await aiEdit(...sent);
        await held;
        return made;
      };
    };
    return { change, answer: () => answer() };
  };

  it("shows what the AI suggests before it is applied, applies it, and takes it back", async () => {
    const { change, answer } = slow();
    const { stored } = await open(change);
    const user = userEvent.setup();
    await ask(user, "Remove the last part");
    expect((await screen.findByText("Working…")).textContent).toContain("Working");
    expect(screen.queryByRole("button", { name: "Ask" })).toBeNull();
    answer();
    // The screen shows the clip as it would be, nothing is saved, and nothing else can change it.
    await screen.findByText("Suggestion: Removed the last part.");
    expect(partButtons()).toHaveLength(1);
    expect((await stored()).rev).toBe(0);
    expect((button("Export video") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByRole("switch", { name: "Show captions" }).closest("section")!.hasAttribute("inert")).toBe(true);
    await user.keyboard("{Delete}s{Control>}z{/Control}");
    expect((await stored()).rev).toBe(0);

    await user.click(button("Apply"));
    await screen.findByText("Applied: Removed the last part.");
    expect((await stored()).doc.video.order).toEqual(["s1"]);
    expect((button("Export video") as HTMLButtonElement).disabled).toBe(false);
    await user.click(button("Undo this"));
    await waitFor(() => expect(partButtons()).toHaveLength(2));
    expect(screen.queryByText("Applied: Removed the last part.")).toBeNull();
  });

  it("drops a suggestion that is discarded, and says why there is none", async () => {
    let dropped = "";
    const { stored } = await open((edits) => {
      edits.discardAi = async (_id, jobId) => void (dropped = jobId);
    });
    const user = userEvent.setup();
    await ask(user, "title: A new one");
    await screen.findByText(/^Suggestion:/);
    expect((screen.getByRole("textbox", { name: "Title" }) as HTMLTextAreaElement).value).toBe("A new one");
    await user.click(button("Discard"));
    expect((screen.getByRole("textbox", { name: "Title" }) as HTMLTextAreaElement).value).toBe("Start before you are ready");
    expect(dropped).toBe("ai-0");
    expect((await stored()).rev).toBe(0);
    await ask(user, "make it sing");
    expect((await screen.findByRole("alert")).textContent).toContain("did not understand");
  });

  it("can be stopped while it works", async () => {
    const { change, answer } = slow();
    const { stored } = await open(change);
    const user = userEvent.setup();
    await ask(user, "remove the last part");
    await user.click(button("Stop"));
    answer();
    await waitFor(() => expect(button("Ask")).toBeTruthy());
    expect(screen.queryByText(/^Suggestion:/)).toBeNull();
    expect((await stored()).rev).toBe(0);
  });

  it("does not offer an AI change made on a version that has changed since", async () => {
    const { change, answer } = slow();
    const { stored } = await open(change);
    const user = userEvent.setup();
    await ask(user, "remove the last part");
    await user.click(screen.getByRole("switch", { name: "Show captions" }));
    answer();
    expect((await screen.findByRole("alert")).textContent).toContain("changed while the AI was working");
    expect((await stored()).doc.video.order).toEqual(["s1", "s2"]);
  });

  it("has no box for the AI where the server does not do it", async () => {
    await open((edits) => {
      delete edits.aiEdit;
    });
    expect(screen.queryByRole("textbox", { name: "What should the AI change?" })).toBeNull();
  });

  // The real adapter, over a server played by hand: what is sent is what the API is documented to take.
  it.each([true, false])("asks the API for a change as documented (AI_EDIT_ENABLED %s)", async (on) => {
    const sent: [string, string, unknown?][] = [];
    const patch = { title: { lines: ["From the AI"], highlight: [] } };
    const doc = sampleDoc("e1");
    let now = { id: "e1", jobId: "job1", clip: 1, rev: 3, doc: { ...doc, rev: 3 }, canUndo: false, canRedo: false, ai: on };
    await renderCloud("/edit/job1/1", {
      signedIn: true,
      editor: {},
      edits: () =>
        createHttpEdits(
          async (method, path, body) => {
            sent.push([method, path, body]);
            if (path.endsWith("/media")) return { videoUrl: null, start: 0, words: [] };
            if (method === "POST" && path.endsWith("/ai")) return { jobId: "j9", credits: 15, rev: 3 };
            if (path.endsWith("/ai/j9")) return { jobId: "j9", status: "ready", rev: 3, patch, summary: "Wrote a title." };
            if (method === "PATCH") now = { ...now, rev: 4, canUndo: true, doc: { ...now.doc, rev: 4, title: patch.title } };
            return now;
          },
          async () => {},
        ),
    });
    await screen.findByRole("heading", { name: "Edit clip 1" });
    if (!on) return void expect(screen.queryByRole("textbox", { name: "What should the AI change?" })).toBeNull();
    const user = userEvent.setup();
    await ask(user, "a better title");
    await user.click(await screen.findByRole("button", { name: "Apply" }));
    await screen.findByText("Applied: Wrote a title.");
    expect(sent.filter(([, path]) => !path.endsWith("/media")).slice(1)).toEqual([
      ["POST", "/api/edits/e1/ai", { instruction: "a better title", rev: 3 }],
      ["GET", "/api/edits/e1/ai/j9", undefined],
      ["PATCH", "/api/edits/e1", { rev: 3, patch, label: "AI: a better title" }],
    ]);
  });

  it("highlights chosen words and lets them go, and keeps the clean look's controls to clean videos", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    /** Chooses the word, unless it is chosen already. */
    const choose = async () => {
      if (!screen.queryByRole("button", { name: "Highlight" })) await user.click(button("motivation"));
    };
    await choose();
    expect(button("Highlight").getAttribute("aria-pressed")).toBe("true");
    await user.click(button("Highlight"));
    await waitFor(async () => expect((await stored()).doc.captions.keywords).toEqual(["started"]));
    await choose();
    await user.click(button("Highlight"));
    await waitFor(async () => expect((await stored()).doc.captions.keywords).toEqual(["started", "motivation"]));
    expect(screen.queryByRole("heading", { name: "Zooms" })).toBeNull();
  });

  /** Chooses one word of the transcript and puts a graphic over it. */
  const addMotionAt = async (user: ReturnType<typeof userEvent.setup>, word: string) => {
    await user.click(button(word));
    await user.click(button("Add motion"));
  };

  it("adds a motion graphic over chosen words, changes it, moves its start and end, and deletes it", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    const made = async () => (await stored()).doc.motion ?? {};
    expect(screen.queryByRole("button", { name: /^Motion graphic at/ })).toBeNull();
    await addMotionAt(user, "motivation");
    await waitFor(async () => expect((await made()).m1).toMatchObject({ kind: "side_text", text: "motivation" }));
    // It is marked on the bar, and open with its fields.
    expect((await screen.findByRole("button", { name: /^Motion graphic at .*motivation/ })).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("combobox", { name: "Show as" })).toBeTruthy();
    // There is one at those words now.
    await addMotionAt(user, "motivation");
    expect((await screen.findByRole("alert")).textContent).toContain("already a graphic");
    const first = (await made()).m1!;
    await user.click(button("End later"));
    await waitFor(async () => expect((await made()).m1!.to).not.toEqual(first.to));
    await user.click(button("Start later"));
    await waitFor(async () => expect((await made()).m1!.from).not.toEqual(first.from));
    await user.selectOptions(screen.getByRole("combobox", { name: "Show as" }), "count");
    await waitFor(async () => expect((await made()).m1).toMatchObject({ kind: "count", value: 100 }));
    const target = await screen.findByRole("textbox", { name: "Count up to" });
    await user.clear(target);
    await user.type(target, "99,000");
    await user.tab();
    await waitFor(async () => expect((await made()).m1!.value).toBe(99000));
    await user.selectOptions(screen.getByRole("combobox", { name: "After" }), "+");
    await waitFor(async () => expect((await made()).m1!.suffix).toBe("+"));
    expect(screen.getByRole("button", { name: /^Motion graphic at .*99,000\+/ })).toBeTruthy();
    // A tap on its row closes it, and one on its mark opens it again.
    const row = within(screen.getByRole("list", { name: "Motion graphics in this video" })).getByRole("button", { name: /99,000/ });
    await user.click(row);
    expect(screen.queryByRole("combobox", { name: "Show as" })).toBeNull();
    await user.click(screen.getByRole("button", { name: /^Motion graphic at/ }));
    expect(screen.getByRole("combobox", { name: "Show as" })).toBeTruthy();
    await user.click(button("Delete this graphic"));
    await waitFor(async () => expect(await made()).toEqual({}));
    expect(screen.queryByRole("button", { name: /^Motion graphic at/ })).toBeNull();
  });

  it("takes every motion graphic off at once, which Undo brings back, and switches them on when they are off", async () => {
    const { stored, other } = await open();
    const user = userEvent.setup();
    const made = async () => Object.keys((await stored()).doc.motion ?? {});
    await addMotionAt(user, "motivation");
    await screen.findByRole("button", { name: /^Motion graphic at/ });
    await user.click(button("Remove all motion"));
    await waitFor(async () => expect(await made()).toEqual([]));
    expect(screen.queryByRole("button", { name: "Remove all motion" })).toBeNull();
    await user.click(button("Undo"));
    await waitFor(async () => expect(await made()).toEqual(["m1"]));

    // Switched off by someone else (the upload's choice, or the AI).
    const now = await other.open("job1", 1);
    await other.patch(now.id, now.rev, { motionOff: true }, "Motion off");
    await user.click(await screen.findByRole("button", { name: /^Motion graphic at/ }));
    await user.click(button("Start later"));
    await user.click(await screen.findByRole("button", { name: "Keep the newer version" }));
    await user.click(await screen.findByRole("button", { name: "Switch on" }));
    await waitFor(async () => expect((await stored()).doc.motionOff).toBeUndefined());
    expect(screen.queryByRole("button", { name: "Switch on" })).toBeNull();
  });

  it("says why a motion graphic with no room is not shown", async () => {
    crowd.places = [0];
    const { stored } = await open();
    expect(screen.queryByText(/Not shown: there is no room/)).toBeNull();
    await addMotionAt(userEvent.setup(), "motivation");
    await screen.findByText(/Not shown: there is no room for it/);
    expect(screen.getByRole("button", { name: /^Motion graphic at/ }).hasAttribute("data-off")).toBe(true);
    await waitFor(async () => expect(Object.keys((await stored()).doc.motion ?? {})).toEqual(["m1"]));
    crowd.places = null;
  });

  it("asks the AI for motion graphics, and puts them on only on Apply", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    await user.click(button("Suggest from what is said"));
    await screen.findByText("Suggestion: Added 1 motion graphic.");
    expect((await stored()).doc.motion).toBeUndefined();
    await user.click(button("Apply"));
    await waitFor(async () => expect(Object.keys((await stored()).doc.motion ?? {})).toEqual(["m1"]));
  });

  it("has no motion graphics box where the server does not do it", async () => {
    await open((edits) => {
      const first = edits.open;
      edits.open = async (...sent) => ({ ...(await first(...sent)), motion: false });
    });
    expect(screen.queryByRole("heading", { name: "Motion graphics" })).toBeNull();
    await userEvent.click(button("motivation"));
    expect(screen.queryByRole("button", { name: "Add motion" })).toBeNull();
  });

  it("searches for footage, puts it in at the word the player is at, swaps it and takes it off", async () => {
    // Every insert's footage has a link, so that the preview draws it.
    const linked = (edit: Awaited<ReturnType<EditsApi["get"]>>) => ({ ...edit, files: Object.fromEntries(Object.keys(edit.doc.assets).map((asset) => [asset, "https://files.example/b.mp4"])) });
    const { stored, container } = await open((edits) => {
      const { insert } = edits.broll!;
      edits.broll!.insert = async (...sent) => linked(await insert(...sent));
    });
    const user = userEvent.setup();
    await user.type(screen.getByRole("searchbox", { name: "Search footage" }), "city at night");
    await user.click(button("Search"));
    const results = await screen.findByRole("group", { name: "Search results" });
    await user.click(within(results).getAllByRole("button", { name: "Add to video" })[0]!);
    await waitFor(async () => expect(Object.keys((await stored()).doc.overlays ?? {})).toEqual(["ins1"]));
    expect((await stored()).doc.overlays!.ins1).toMatchObject({ asset: "broll_pixabay_1", volume: 0, fit: "cover" });
    // Nothing before its word; at its start the preview shows it.
    const list = await screen.findByRole("list", { name: "B-roll in this clip" });
    // Who made it is said beside it, with the link.
    expect((await within(list).findByRole("link", { name: "Video by A stand-in on Pixabay" })).getAttribute("href")).toBe("https://pixabay.com/videos/");
    await user.click(within(list).getByRole("button", { name: / to / }));
    const video = await waitFor(() => {
      const found = container.querySelector<HTMLVideoElement>("video.studio-insert");
      expect(found?.style.visibility).toBe("visible");
      return found!;
    });
    expect(video.muted).toBe(true);
    await user.click(within(list).getByRole("button", { name: "Change footage" }));
    await user.click(within(screen.getByRole("group", { name: "Search results" })).getAllByRole("button", { name: "Use this one" })[1]!);
    await waitFor(async () => expect((await stored()).doc.overlays!.ins1!.asset).toBe("broll_pixabay_2"));
    await user.click(await within(list).findByRole("button", { name: "Remove" }));
    await waitFor(async () => expect((await stored()).doc.overlays ?? {}).toEqual({}));
    expect(screen.queryByRole("list", { name: "B-roll in this clip" })).toBeNull();
  });

  it("applies the footage that was found only when asked to", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    await user.click(button("Find b-roll for me"));
    await screen.findByText("Found 1 b-roll insert.");
    expect((await stored()).rev).toBe(0);
    await user.click(button("Apply"));
    await waitFor(async () => expect((await stored()).doc.overlays!.ins1!.asset).toBe("broll_pixabay_9"));
    await user.click(button("Undo"));
    await waitFor(async () => expect((await stored()).doc.overlays ?? {}).toEqual({}));
  });

  it("puts a colour look over the whole video or a stretch of it, with its strength", async () => {
    const { stored, container } = await open();
    const user = userEvent.setup();
    const tile = (name: string) => within(screen.getByRole("group", { name: "Colour looks" })).getByRole("button", { name });
    expect(tile("None").getAttribute("aria-pressed")).toBe("true");
    await user.click(tile("Vintage"));
    await waitFor(async () => expect((await stored()).doc.look).toEqual({ name: "vintage" }));
    await waitFor(() => expect(tile("Vintage").getAttribute("aria-pressed")).toBe("true"));
    const slider = screen.getByRole("slider", { name: "Strength of the colour look" });
    fireEvent.change(slider, { target: { value: "60" } });
    expect((await stored()).doc.look).toEqual({ name: "vintage" });
    fireEvent.pointerUp(slider);
    await waitFor(async () => expect((await stored()).doc.look).toEqual({ name: "vintage", strength: 0.6 }));
    // The preview has the filter for that strength.
    expect(container.querySelector("#studio-look-vintage-60")).not.toBeNull();

    await user.click(button("Part of the video"));
    await user.click(tile("Black and white"));
    await waitFor(async () => expect(Object.values((await stored()).doc.effects ?? {})).toMatchObject([{ kind: "look", strength: 0.6, params: { name: "mono" } }]));
    expect((await stored()).doc.look).toBeUndefined();
    const list = await screen.findByRole("list", { name: "Looks on parts of the video" });
    expect(list.textContent).toContain("0:00.0 to 0:05.0: Black and white");
    await user.click(within(list).getByRole("button", { name: /^Remove/ }));
    await waitFor(async () => expect((await stored()).doc.effects ?? {}).toEqual({}));
  });

  it("puts the person's logo on the video, moves it and takes it off", async () => {
    const { stored, container } = await open(undefined, (brand) => brand.setLogo(new File(["x"], "logo.png", { type: "image/png" })));
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Put logo on video" }));
    await waitFor(async () => expect((await stored()).doc.overlays!.brand_logo).toMatchObject({ asset: "brand_logo" }));
    expect(container.querySelector("img.studio-insert")).not.toBeNull();
    const corner = (await stored()).doc.overlays!.brand_logo!.rect!;
    await user.selectOptions(screen.getByRole("combobox", { name: "Where the logo goes" }), "bottom_left");
    await waitFor(async () => expect((await stored()).doc.overlays!.brand_logo!.rect!.y).toBeGreaterThan(corner.y));
    await waitFor(() => expect((screen.getByRole("combobox", { name: "Where the logo goes" }) as HTMLSelectElement).value).toBe("bottom_left"));
    await user.click(button("Take logo off"));
    await waitFor(async () => expect((await stored()).doc.overlays?.brand_logo).toBeUndefined());
  });

  it("says how to add a logo when there is none", async () => {
    await open();
    expect(await screen.findByRole("link", { name: "Add your logo" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Put logo on video" })).toBeNull();
  });

  it("has no b-roll box where the server does not do it", async () => {
    await open((edits) => {
      delete edits.broll;
    });
    expect(screen.queryByRole("button", { name: "Find b-roll for me" })).toBeNull();
  });

  describe("by the words", () => {
    const words = (...names: string[]) => names.map((name) => screen.queryByRole("button", { name }) !== null);
    const chosen = () => screen.queryAllByRole("button", { pressed: true }).filter((one) => one.classList.contains("word")).map((one) => one.textContent);

    it("cuts the chosen words out of the video, and brings them back with one tap", async () => {
      const { stored } = await open();
      const user = userEvent.setup();
      await user.click(button("Most"));
      await user.keyboard("{Shift>}");
      await user.click(button("people"));
      await user.keyboard("{/Shift}");
      expect(chosen()).toEqual(["Most", "people"]);
      await user.keyboard("{Delete}");
      await waitFor(() => expect(words("Most", "people")).toEqual([false, false]));
      const { doc } = await stored();
      expect(Object.values(doc.cuts!).filter((cut) => cut.reason === "hand")).toHaveLength(1);
      // The part itself is not deleted by the key while words are chosen.
      expect(doc.video.order.length).toBeGreaterThanOrEqual(2);
      await saved();
      await user.click(button("Bring back", /Cut by you/));
      await waitFor(() => expect(words("Most", "people")).toEqual([true, true]));
      const back = await stored();
      expect(back.doc.video.segments).toEqual(sampleDoc("e1").video.segments);
      expect(Object.values(back.doc.cuts!).find((cut) => cut.reason === "hand")!.keep).toBe(true);
      expect(screen.getByRole("button", { name: "Cut again" })).toBeTruthy();
      await saved();
    });

    it("cuts with the button, and a click on the chosen word lets go of it", async () => {
      await open();
      const user = userEvent.setup();
      await user.click(button("Most"));
      await user.click(button("Most"));
      expect(screen.queryByRole("button", { name: "Cut from video" })).toBeNull();
      await user.click(button("Most"));
      await user.click(button("Select several"));
      await user.click(button("people"));
      expect(chosen()).toEqual(["Most", "people"]);
      await user.click(button("Cut from video"));
      await waitFor(() => expect(words("Most", "people")).toEqual([false, false]));
      expect(screen.queryByRole("button", { name: "Cut from video" })).toBeNull();
      await saved();
    });

    it("cuts harder and more gently with the switch", async () => {
      const { stored } = await open();
      const user = userEvent.setup();
      expect(words("Only", "two.")).toEqual([true, true]);
      expect((screen.getByRole("radio", { name: "Normal" }) as HTMLInputElement).checked).toBe(true);
      await user.click(screen.getByRole("radio", { name: "Cut more" }));
      await waitFor(() => expect(words("Only", "two.")).toEqual([false, false]));
      expect((await stored()).doc.cutStrength).toBe("strong");
      await saved();
      expect(screen.getByRole("group", { name: "Cuts" }).textContent).toContain("Repeated take");
      await user.click(screen.getByRole("radio", { name: "Normal" }));
      await waitFor(() => expect(words("Only", "two.")).toEqual([true, true]));
      expect((await stored()).doc.video.segments).toEqual(sampleDoc("e1").video.segments);
    });

    it("works on a document as the engine writes it for a whole recording", async () => {
      await renderCloud("/edit/job1/1", { signedIn: true, editor: { seed: (id) => ({ ...(structuredClone(tightened.normal) as EditDoc), id }) } });
      await screen.findByRole("heading", { name: "Edit clip 1" });
      const user = userEvent.setup();
      const cuts = () => screen.getByRole("group", { name: "Cuts" }).textContent;
      expect(cuts()).toContain("False start");
      expect(cuts()).toContain("Repeated take");
      expect(cuts()).not.toContain("like,");
      expect(words("like,")).toEqual([true]);
      await user.click(screen.getByRole("radio", { name: "Cut more" }));
      await waitFor(() => expect(words("like,")).toEqual([false]));
      await saved();
      await user.click(button("Bring back", /like,/));
      await waitFor(() => expect(words("like,")).toEqual([true]));
      await saved();
      await user.click(screen.getByRole("radio", { name: "Cut less" }));
      // The false starts come back; what was brought back stays.
      await waitFor(() => expect(screen.getAllByRole("button", { name: "What" }).length).toBe(2));
      expect(words("like,")).toEqual([true]);
      await saved();
    });

    it("sums up the cuts, groups them by kind, and brings a whole kind back as one step", async () => {
      await renderCloud("/edit/job1/1", { signedIn: true, editor: { seed: (id) => ({ ...(structuredClone(tightened.normal) as EditDoc), id }) } });
      await screen.findByRole("heading", { name: "Edit clip 1" });
      const summary = () => document.querySelector(".cut-summary")!.textContent!;
      expect(summary()).toMatch(/^Removed .*false start.*\. Saved \d+:\d\d\.$/);
      const kind = screen.getByRole("button", { name: /^False starts \d+$/ });
      expect(kind.getAttribute("aria-expanded")).toBe("true");
      await userEvent.click(kind);
      expect(screen.queryByRole("list", { name: "False starts" })).toBeNull();
      await userEvent.click(screen.getByRole("button", { name: "Bring back all: False starts" }));
      await waitFor(() => expect(summary()).not.toContain("false start"));
      await saved();
      expect(screen.queryByRole("button", { name: "Bring back all: False starts" })).toBeNull();
      await userEvent.click(button("Undo"));
      await waitFor(() => expect(summary()).toContain("false start"));
    });

    it("plays a place with its cut, jumping over it, and as it was said", async () => {
      const sounds: Sound[] = [];
      class Sound {
        currentTime = 0;
        readyState = 4;
        seeking = false;
        ended = false;
        paused = true;
        src = "";
        onerror: unknown = null;
        constructor() {
          sounds.push(this);
        }
        getAttribute = () => this.src;
        play = () => ((this.paused = false), Promise.resolve());
        pause = () => void (this.paused = true);
      }
      vi.stubGlobal("Audio", Sound);
      await open((edits) => {
        edits.media = async () => ({ videoUrl: "/v.mp4", start: 10 });
      });
      const user = userEvent.setup();
      // The pause from 19.4 to 20.2 of the source, whose file starts at 10.
      await user.click(screen.getByRole("button", { name: /^Hear it with the cut: 0\.8 s of silence/ }));
      const [sound] = sounds;
      expect([sound!.src, sound!.paused, Math.round(sound!.currentTime * 10) / 10]).toEqual(["/v.mp4", false, 8.4]);
      sound!.currentTime = 9.4;
      await waitFor(() => expect(Math.round(sound!.currentTime * 10) / 10).toBe(10.2));
      sound!.currentTime = 11.2;
      await waitFor(() => expect(sound!.paused).toBe(true));
      expect(screen.queryByRole("button", { name: /^Stop:/ })).toBeNull();

      await user.click(screen.getByRole("button", { name: /^Hear the original: 0\.8 s of silence/ }));
      expect(Math.round(sound!.currentTime * 10) / 10).toBe(8.4);
      sound!.currentTime = 9.5;
      await new Promise((resolve) => setTimeout(resolve, 60));
      // Straight through the cut.
      expect([sound!.currentTime, sound!.paused]).toEqual([9.5, false]);
      await user.click(screen.getByRole("button", { name: /^Stop: 0\.8 s of silence/ }));
      expect(sound!.paused).toBe(true);
      vi.unstubAllGlobals();
    });

    it("asks for the sound again after it could not be loaded", async () => {
      const asked: string[] = [];
      let broken = true;
      let at = "";
      class Sound {
        currentTime = 0;
        readyState = 0;
        seeking = false;
        ended = false;
        onerror: unknown = null;
        get src() {
          return at;
        }
        set src(url: string) {
          asked.push((at = url));
        }
        getAttribute = () => at || null;
        removeAttribute = () => void (at = "");
        play = () => (broken ? Promise.reject(new Error("no such file")) : Promise.resolve());
        pause = () => {};
      }
      vi.stubGlobal("Audio", Sound);
      await open((edits) => {
        edits.media = async () => ({ videoUrl: "/v.mp4", start: 10 });
      });
      const press = () => userEvent.click(screen.getByRole("button", { name: /^Hear it with the cut: 0\.8 s of silence/ }));
      await press();
      await screen.findByText("That could not be played. Try again.");
      broken = false;
      await press();
      expect(asked).toEqual(["/v.mp4", "/v.mp4"]);
      expect(screen.queryByText("That could not be played. Try again.")).toBeNull();
      vi.unstubAllGlobals();
    });

    it("says why when bringing cuts back would make more parts than a video may have", async () => {
      // A video in 500 parts, and a filler word alone between two pauses: brought back, it would be the 501st.
      const full = (id: string): EditDoc => {
        const doc = sampleDoc(id);
        const segments = Object.fromEntries(Array.from({ length: 500 }, (_, n) => [`s${n + 1}`, { asset: "main", in: n ? 2 + n * 0.5 : 0, out: n ? 2.3 + n * 0.5 : 0.3 }]));
        const cut = (from: number, to: number, reason: "pause" | "filler") => ({ in: from, out: to, reason, level: "light" as const });
        return { ...doc, assets: { main: { ...doc.assets.main!, duration: 600 } }, video: { order: Object.keys(segments), segments }, title: undefined, opening: undefined, captions: { ...doc.captions, keywords: [], words: {} }, cuts: { c1: cut(0.3, 1, "pause"), c2: cut(1, 1.3, "filler"), c3: cut(1.3, 2.5, "pause") } };
      };
      await renderCloud("/edit/job1/1", { signedIn: true, editor: { storage: storage(), seed: full } });
      await screen.findByRole("heading", { name: "Edit clip 1" });
      await userEvent.click(screen.getByRole("button", { name: "Bring back all: Filler words" }));
      await screen.findByText(/Nothing was brought back: the video would be in more than 500 pieces/);
      screen.getByRole("button", { name: "Bring back all: Filler words" });
    });

    it("shows how hard it was asked to cut before the server has answered", async () => {
      let answer!: () => void;
      const held = new Promise<void>((resolve) => (answer = resolve));
      const { stored } = await open((edits) => {
        const patch = edits.patch;
        edits.patch = async (...sent) => {
          await held;
          return patch(...sent);
        };
      });
      const radio = () => screen.getByRole("radio", { name: "Cut more" }) as HTMLInputElement;
      await userEvent.click(radio());
      expect(radio().checked).toBe(true);
      answer();
      await waitFor(async () => expect((await stored()).doc.cutStrength).toBe("strong"));
      await saved();
      expect(radio().checked).toBe(true);
    });

    it("holds the words and the cuts still while a suggestion of the AI is looked at", async () => {
      await open();
      const user = userEvent.setup();
      await ask(user, "remove the last part");
      await screen.findByText(/^Suggestion:/);
      expect(screen.getByRole("radio", { name: "Cut more" }).closest("[inert]")).not.toBeNull();
      expect(screen.getByRole("button", { name: "Most" }).closest("[inert]")).not.toBeNull();
    });
  });

  describe("on a phone", () => {
    it("goes to the AI's tool when it is asked from another", async () => {
      vi.stubGlobal("matchMedia", (query: string) => ({ matches: query.startsWith("(max-width: 640px)"), addEventListener() {}, removeEventListener() {} }));
      await open();
      const user = userEvent.setup();
      await user.click(screen.getByRole("tab", { name: "Motion" }));
      await user.click(button("Suggest from what is said"));
      await waitFor(() => expect(screen.getByRole("tab", { name: "Ask AI" }).getAttribute("aria-selected")).toBe("true"));
      expect(await screen.findByText("Suggestion: Added 1 motion graphic.")).toBeTruthy();
    });

    afterEach(() => vi.unstubAllGlobals());

    const onAPhone = () => vi.stubGlobal("matchMedia", (query: string) => ({ matches: query.startsWith("(max-width: 640px)"), addEventListener() {}, removeEventListener() {} }));
    const tab = (name: string) => screen.getByRole("tab", { name });

    it("shows a motion graphic's tool when one is added from the words, or tapped on the bar", async () => {
      onAPhone();
      await open();
      const user = userEvent.setup();
      await user.click(tab("Words"));
      await user.click(button("motivation"));
      await user.click(button("Add motion"));
      await waitFor(() => expect(tab("Motion").getAttribute("aria-selected")).toBe("true"));
      expect(await screen.findByRole("combobox", { name: "Show as" })).toBeTruthy();
      await user.click(tab("Trim"));
      await user.click(screen.getByRole("button", { name: /^Motion graphic at/ }));
      expect(tab("Motion").getAttribute("aria-selected")).toBe("true");
    });

    it("is one stop of the Tab key for its tools, gone through with the arrows", async () => {
      onAPhone();
      await open();
      const user = userEvent.setup();
      expect(screen.getAllByRole("tab").filter((one) => one.tabIndex === 0)).toEqual([tab("Trim")]);
      tab("Trim").focus();
      await user.keyboard("{ArrowRight}");
      expect([tab("Words").getAttribute("aria-selected"), document.activeElement]).toEqual(["true", tab("Words")]);
      await user.keyboard("{ArrowLeft}{ArrowLeft}");
      expect(document.activeElement).toBe(tab("Ask AI"));
    });

    it("has every tool, one tab at a time", async () => {
      onAPhone();
      const { stored } = await open();
      const user = userEvent.setup();
      expect(screen.getAllByRole("tab").map((one) => one.textContent)).toEqual(["Trim", "Words", "Motion", "Cuts", "Style", "B-roll", "Hooks", "Ask AI"]);
      for (const name of ["Cut in two here", "Delete part", "Move earlier", "Move later", "Start part here", "End part here", "Export video", "Undo", "Zoom in"]) expect(button(name)).toBeTruthy();
      expect(screen.queryByRole("combobox", { name: "Caption style" })).toBeNull();
      // The keys of a keyboard plugged in do what they do elsewhere.
      await user.keyboard("{ArrowRight}{ArrowRight}s");
      await waitFor(() => expect(partButtons()).toHaveLength(3));

      await user.click(tab("Words"));
      await user.dblClick(button("motivation"));
      await user.clear(screen.getByRole("textbox", { name: 'Caption for "motivation"' }));
      await user.type(screen.getByRole("textbox", { name: 'Caption for "motivation"' }), "drive{Enter}");
      expect(await screen.findByRole("button", { name: "drive" })).toBeTruthy();

      await user.click(tab("Cuts"));
      expect(screen.getByRole("tabpanel").textContent).toMatch(/What was cut|Nothing has been cut/);
      await user.click(tab("Style"));
      expect(screen.getByRole("combobox", { name: "Caption style" })).toBeTruthy();
      expect(screen.getByRole("textbox", { name: "Title" })).toBeTruthy();
      expect(button("Start over")).toBeTruthy();
      await user.click(tab("Ask AI"));
      await user.type(screen.getByRole("textbox", { name: "What should the AI change?" }), "captions off");
      await user.click(button("Ask"));
      await user.click(await screen.findByRole("button", { name: "Apply" }));
      await waitFor(async () => expect((await stored()).doc.captions.off).toBe(true));
    });

    it("moves a part to another place", async () => {
      onAPhone();
      const { stored } = await open();
      const user = userEvent.setup();
      expect((button("Move earlier") as HTMLButtonElement).disabled).toBe(true);
      await user.click(button("Move later"));
      await waitFor(async () => expect((await stored()).doc.video.order).toEqual(["s2", "s1"]));
      expect(partButtons().map((part) => part.getAttribute("aria-label"))).toEqual(["Part 1, 9.6 seconds", "Part 2, 9.4 seconds"]);
      // The player goes with the part, which is now the second, and the transcript is in the order of the video.
      await waitFor(() => expect(partButtons()[1]!.getAttribute("aria-pressed")).toBe("true"));
      await user.click(tab("Words"));
      expect(screen.getAllByRole("region", { name: /^Words of part/ })[0]!.textContent).toContain("Do");
      // Back again with the keys.
      await user.click(tab("Trim"));
      partButtons()[1]!.focus();
      await user.keyboard("{Alt>}{ArrowLeft}{/Alt}");
      await waitFor(async () => expect((await stored()).doc.video.order).toEqual(["s1", "s2"]));
    });

    it("says in plain words why a move is refused", async () => {
      onAPhone();
      await open((edits) => {
        edits.patch = () => Promise.reject(new CloudError(400, "bad_edit", "That change cannot be made.", "Segments are moved back more than 20 times."));
      });
      await userEvent.setup().click(button("Move later"));
      expect(await screen.findByText(/moved around too much/)).toBeTruthy();
    });
  });
});

// Security review (SECURITY-REVIEW-editor2.md). Each states what must hold; it fails until fixed.
describe("review: asking the AI", () => {
  const askFor = async (user: ReturnType<typeof userEvent.setup>, what: string) => {
    await user.type(screen.getByRole("textbox", { name: "What should the AI change?" }), what);
    await user.click(button("Ask"));
  };

  it("L1. does not say a suggestion was applied, or offer to undo it, when the server refused it as stale", async () => {
    const { stored, other } = await open();
    const user = userEvent.setup();
    await askFor(user, "remove the last part");
    await screen.findByText(/^Suggestion:/);
    // Another window changes the clip, once. This one does not know.
    const now = await stored();
    await other.patch(now.id, now.rev, { captions: { off: true } }, "Captions off");
    await user.click(button("Apply"));
    await screen.findByText("This clip was changed somewhere else");
    await user.click(button("Keep the newer version"));
    expect((await stored()).doc.video.order).toEqual(["s1", "s2"]);
    expect(screen.queryByText(/^Applied:/)).toBeNull();
    // "Undo this" would take back what the other window did.
    expect(screen.queryByRole("button", { name: "Undo this" })).toBeNull();
  });

  it("L2. sends nothing to the AI once Stop was pressed while the last change was still saving", async () => {
    let answer!: () => void;
    const held = new Promise<void>((resolve) => (answer = resolve));
    let asked = 0;
    await open((edits) => {
      const patch = edits.patch;
      const aiEdit = edits.aiEdit!;
      edits.patch = async (...sent) => {
        await held;
        return patch(...sent);
      };
      edits.aiEdit = async (...sent) => {
        asked++;
        return aiEdit(...sent);
      };
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("switch", { name: "Show captions" }));
    await askFor(user, "remove the last part");
    await user.click(button("Stop"));
    answer();
    await saved();
    await new Promise((done) => setTimeout(done, 20));
    // Every request sent holds credits and starts a job, to be stopped at once.
    expect(asked).toBe(0);
  });

  it("L3. stops the job when the tab is closed or reloaded, not only on going to another screen", async () => {
    let signal: AbortSignal | undefined;
    await open((edits) => {
      edits.aiEdit = (_id, _instruction, stop) => {
        signal = stop;
        return new Promise(() => {});
      };
    });
    const user = userEvent.setup();
    await askFor(user, "remove the last part");
    await waitFor(() => expect(signal).toBeDefined());
    fireEvent(window, new Event("pagehide"));
    expect(signal!.aborted).toBe(true);
  });
});
