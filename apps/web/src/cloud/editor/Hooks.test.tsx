import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderCloud } from "../testing";
import type { EditsApi } from "./edits";
import { createHttpEdits } from "./httpEdits";
import { createMockEdits } from "./mockEdits";
import { sampleDoc } from "./sample";

const storage = () => {
  const kept = new Map<string, string>();
  return { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) };
};

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function open(change?: (edits: EditsApi) => void) {
  // No picture can be decoded here: only the size of one is needed.
  vi.stubGlobal("createImageBitmap", async () => ({ width: 1280, height: 720 }));
  const kept = storage();
  const view = await renderCloud("/edit/job1/1", { signedIn: true, editor: { storage: kept }, ...(change ? { edits: change } : {}) });
  await screen.findByRole("heading", { name: "Edit clip 1" }, { timeout: 5000 });
  const other = createMockEdits(view.services.api, { storage: kept });
  return { ...view, stored: () => other.open("job1", 1) };
}

const box = () => screen.getByRole("heading", { name: "Hooks, title and thumbnail" }).closest("section")!;

describe("hooks, title and thumbnail", () => {
  it("offers opening words, the best moment and titles, and each choice is an ordinary change", async () => {
    const { stored } = await open();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Suggest hooks and titles" }));
    const lines = await screen.findByRole("list", { name: "Opening lines" });
    const uses = () => within(lines).getAllByRole("button");
    expect(uses()).toHaveLength(3);
    await user.click(uses()[0]!);
    await waitFor(async () => expect((await stored()).doc.texts?.hook).toMatchObject({ kind: "text", text: "Most people think that motivation", to: { t: 2 } }));
    await waitFor(() => expect(uses()[0]!.textContent).toBe("Take off"));
    await user.click(uses()[0]!);
    await waitFor(async () => expect((await stored()).doc.texts?.hook).toBeUndefined());

    // Words of one's own, held to eight.
    const own = screen.getByRole("textbox", { name: "Words on the first 2 seconds (at most 8)" });
    fireEvent.change(own, { target: { value: "one two three four five six seven eight nine" } });
    fireEvent.blur(own);
    await waitFor(async () => expect((await stored()).doc.texts?.hook?.text).toBe("one two three four five six seven eight"));

    await user.click(screen.getByRole("switch", { name: "Open with the best moment" }));
    await waitFor(async () => expect((await stored()).doc.opening).toEqual({ start: 20.4, end: 24.8, first: true }));

    await user.click(within(screen.getByRole("list", { name: "Titles" })).getAllByRole("button")[1]!);
    await waitFor(async () => expect((await stored()).doc.title?.lines).toEqual(["The two minute rule"]));
  });

  it("makes a thumbnail of a chosen frame and words, in either size, and saves it as PNG", async () => {
    await open();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Make a thumbnail" }));
    const frames = await within(box()).findByRole("group", { name: "Frame" });
    expect(within(frames).getAllByRole("button")).toHaveLength(3);
    const words = screen.getByRole("textbox", { name: "Words on the picture" }) as HTMLInputElement;
    // Before anything is suggested, the title.
    expect(words.value).toBe("Start before you are ready");
    await user.clear(words);
    await user.type(words, "Do it now");
    expect(words.value).toBe("Do it now");
    const picture = screen.getByRole("img", { name: "Thumbnail" }) as HTMLCanvasElement;
    expect([picture.width, picture.height]).toEqual([1280, 720]);
    await user.click(screen.getByRole("button", { name: "Tall (9:16)" }));
    expect([picture.width, picture.height]).toEqual([1080, 1920]);

    const saved: string[] = [];
    vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation(function (done) {
      done(new Blob(["png"], { type: "image/png" }));
    });
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      saved.push(this.download);
    });
    Object.assign(URL, { createObjectURL: () => "blob:x", revokeObjectURL: () => {} });
    await user.click(screen.getByRole("button", { name: "Download PNG" }));
    expect(saved).toEqual(["thumbnail-1080x1920.png"]);
  });

  it("says so for a clip with no saved frames", async () => {
    await open((edits) => void (edits.hooks!.frames = async () => []));
    await userEvent.setup().click(screen.getByRole("button", { name: "Make a thumbnail" }));
    await screen.findByText(/no pictures of this clip/);
  });

  it.each([true, false])("asks the API as documented (HOOKS_ENABLED %s)", async (on) => {
    const sent: [string, string, unknown?][] = [];
    const fetched: [string, RequestInit?][] = [];
    const doc = sampleDoc("e1");
    const now = { id: "e1", jobId: "job1", clip: 1, rev: 3, doc: { ...doc, rev: 3 }, canUndo: false, canRedo: false, hooks: on };
    const nothing = { openings: [], titles: [], thumbnails: [] };
    vi.stubGlobal("createImageBitmap", async () => ({ width: 1280, height: 720 }));
    await renderCloud("/edit/job1/1", {
      signedIn: true,
      editor: {},
      edits: () =>
        createHttpEdits(
          async (method, path, body) => {
            sent.push([method, path, body]);
            if (path.endsWith("/media")) return { videoUrl: null, start: 0, words: [] };
            if (path.endsWith("/thumbs")) return { frames: [{ face: null }] };
            if (method === "POST" && path.endsWith("/hooks")) return { jobId: "j9", credits: 9, rev: 3 };
            if (path.endsWith("/hooks/j9")) return { jobId: "j9", status: "ready", rev: 3, openings: [{ words: "Start now", line: "start now", at: 1 }], titles: ["A"], thumbnails: ["GO"] };
            if (path.endsWith("/hooks")) return nothing;
            return now;
          },
          async () => {},
          async (address, init) => {
            fetched.push([String(address), init]);
            return new Response("jpeg");
          },
          "https://api.example",
        ),
    });
    await screen.findByRole("heading", { name: "Edit clip 1" }, { timeout: 5000 });
    if (!on) return void expect(screen.queryByRole("button", { name: "Suggest hooks and titles" })).toBeNull();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Suggest hooks and titles" }));
    await screen.findByRole("list", { name: "Opening lines" });
    expect(fetched).toEqual([]);
    await user.click(screen.getByRole("button", { name: "Make a thumbnail" }));
    await screen.findByRole("group", { name: "Frame" });
    expect(fetched).toEqual([["https://api.example/api/edits/e1/thumbs/1", { credentials: "include" }]]);
    expect(sent.filter(([, path]) => path.includes("/hooks"))).toEqual([
      ["GET", "/api/edits/e1/hooks", undefined],
      ["POST", "/api/edits/e1/hooks", { rev: 3 }],
      ["GET", "/api/edits/e1/hooks/j9", undefined],
    ]);
  });
});
