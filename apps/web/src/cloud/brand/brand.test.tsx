import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createRequest } from "../../bridge/cloudApi";
import { createMockEdits } from "../editor/mockEdits";
import { renderCloud } from "../testing";
import { createHttpBrand } from "./api";
import { createMockBrand } from "./mock";

const storage = () => {
  const kept = new Map<string, string>();
  return { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) };
};
const open = (path: string) => renderCloud(path, { signedIn: true, editor: { storage: storage() } });
const choose = async (label: string, option: string) => userEvent.selectOptions(screen.getByLabelText(label), option);

describe("the Templates page", () => {
  it("is in the sidebar, and makes, edits, marks and deletes a template", async () => {
    const { services } = await open("/");
    await userEvent.click(await screen.findByRole("link", { name: "Templates" }));
    await screen.findByText("No templates yet.");

    await userEvent.click(screen.getByRole("button", { name: "New template" }));
    await userEvent.click(screen.getByRole("button", { name: "Save template" }));
    expect((await screen.findByRole("alert")).textContent).toContain("name");
    await userEvent.type(screen.getByLabelText("Name"), "Loud");
    await choose("Colour look", "bw");
    await choose("Ending", "follow");
    await choose("Close-ups", "1.2");
    await userEvent.click(screen.getByRole("button", { name: "Save template" }));
    await screen.findByText("Black and white look · Close-ups 1.2x · Follow line");

    await userEvent.click(screen.getByRole("button", { name: "Use Loud for new videos" }));
    await screen.findByText("For new videos");

    await userEvent.click(screen.getByRole("button", { name: "Edit Loud" }));
    await choose("Colour look", "keep");
    await choose("Title", "off");
    await userEvent.click(screen.getByRole("button", { name: "Save template" }));
    await screen.findByText("Close-ups 1.2x · Follow line · No title");
    expect((await services.brand!.templates()).templates).toMatchObject([{ name: "Loud", isDefault: true, style: { zoom: 1.2, title: "off" } }]);

    await userEvent.click(screen.getByRole("button", { name: "Delete Loud" }));
    await userEvent.click(screen.getByRole("button", { name: "Delete template" }));
    await screen.findByText("No templates yet.");
  });

  it("makes an end card in a brand colour, with or without words", async () => {
    const { services } = await open("/templates");
    await screen.findByText("No templates yet.");
    await services.brand!.save({ colours: ["#ff8800"] });
    await userEvent.click(screen.getByRole("link", { name: "Home" }));
    await userEvent.click(screen.getByRole("link", { name: "Templates" }));
    await userEvent.click(await screen.findByRole("button", { name: "New template" }));
    await userEvent.type(screen.getByLabelText("Name"), "Card");
    await choose("Ending", "card");
    await userEvent.type(screen.getByLabelText("Card text"), "hi");
    await userEvent.clear(screen.getByLabelText("Card text"));
    await userEvent.click(screen.getByRole("button", { name: "Save template" }));
    await screen.findByText("End card");
    expect((await services.brand!.templates()).templates[0]!.style).toEqual({ ending: { card: { seconds: 2, colour: "#ff8800" } } });
  });

  it("keeps a logo, colours and a font, and says where each shows", async () => {
    const { services } = await open("/templates");
    await screen.findByText(/Put it on a video from its editor, under “Your logo”/);
    screen.getByText(/^The font is not shown on videos yet/);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(screen.getByLabelText(/Picture/), new File(["<svg/>"], "a.svg", { type: "image/svg+xml" }));
    await user.click(screen.getByRole("button", { name: "Upload logo" }));
    expect((await screen.findByRole("alert")).textContent).toContain("PNG, JPEG or WebP");
    await user.upload(screen.getByLabelText(/Picture/), new File([new Uint8Array(100)], "a.png", { type: "image/png" }));
    await user.click(screen.getByRole("button", { name: "Upload logo" }));
    await screen.findByRole("img", { name: "Your logo" });
    await user.click(screen.getByRole("button", { name: "Add colour" }));
    await user.selectOptions(screen.getByLabelText("Font"), "Anton");
    await user.click(screen.getByRole("button", { name: "Save colours and font" }));
    await screen.findByText("Saved.");
    expect(await services.brand!.kit()).toMatchObject({ colours: ["#ffffff"], font: "Anton" });
    await user.click(screen.getByRole("button", { name: "Remove logo" }));
    await waitFor(() => expect(screen.queryByRole("img", { name: "Your logo" })).toBeNull());
  });

  it("is not offered when editing is off", async () => {
    await renderCloud("/", { signedIn: true, editable: false, editor: { storage: storage() } });
    await screen.findByRole("link", { name: "Account" });
    expect(screen.queryByRole("link", { name: "Templates" })).toBeNull();
  });
});

describe("templates in the editor", () => {
  it("saves a clip's look and puts a template on it, as one step to undo", async () => {
    const kept = storage();
    const view = await renderCloud("/edit/job1/1", { signedIn: true, editor: { storage: kept } });
    await screen.findByRole("heading", { name: "Edit clip 1" });
    const stored = async () => (await createMockEdits(view.services.api, { storage: kept }).open("job1", 1)).doc;
    const box = (await screen.findByRole("heading", { name: "Templates" })).closest("section")!;

    await userEvent.type(within(box).getByLabelText("Save this clip's look as"), "Mine");
    await userEvent.click(within(box).getByRole("button", { name: "Save as template" }));
    await within(box).findByText("Saved as Mine.");
    const [mine] = (await view.services.brand!.templates()).templates;
    expect(mine!.style.captions!.style).toBe((await stored()).captions.style);

    await view.services.brand!.updateTemplate(mine!.id, { style: { look: { name: "warm" }, title: "off" } });
    // Saving another is what reads the list again.
    await userEvent.type(within(box).getByLabelText("Save this clip's look as"), "Two");
    await userEvent.click(within(box).getByRole("button", { name: "Save as template" }));
    await within(box).findByText("Saved as Two.");
    await userEvent.selectOptions(within(box).getByLabelText("Template"), "Mine");
    await userEvent.click(within(box).getByRole("button", { name: "Use template" }));
    await waitFor(async () => expect((await stored()).look).toEqual({ name: "warm" }));
    expect((await stored()).title).toBeUndefined();
    await userEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(async () => expect((await stored()).title).toBeDefined());
    expect((await stored()).look).toBeUndefined();
  });
});

describe("the brand client", () => {
  const answer = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });
  const kit = { colours: ["#ff0000", "red"], font: null, fonts: ["Anton"], logo: { url: "javascript:1", width: 1, height: 1 } };

  it("sends the logo to storage without the cookie, then asks for it to be looked at", async () => {
    const sent = vi.fn<typeof fetch>(async (input, init) => {
      const url = String(input);
      if (url === "/api/brand/logo") return answer({ url: "https://files.example/put", headers: { "content-type": "image/png" } });
      if (init?.method === "PUT") return new Response(null, { status: 200 });
      return answer(kit);
    });
    const api = createHttpBrand(createRequest({ fetch: sent }), sent);
    const file = new File([new Uint8Array(10)], "a.png", { type: "image/png" });
    // A link that is no web address is not shown, and a colour that is none is dropped.
    expect(await api.setLogo(file)).toEqual({ colours: ["#ff0000"], font: null, fonts: ["Anton"], logo: null });
    expect(sent.mock.calls.map(([url]) => String(url))).toEqual(["/api/brand/logo", "https://files.example/put", "/api/brand/logo/complete"]);
    expect(sent.mock.calls[1]![1]).toMatchObject({ method: "PUT", credentials: "omit", headers: { "content-type": "image/png" }, body: file });
  });

  it("drops a template it cannot read", async () => {
    const api = createHttpBrand(createRequest({ fetch: async () => answer({ limit: 20, templates: [{ id: "a", name: "A", style: { title: "off" } }, { id: "b", name: "B", style: { words: {} } }] }) }));
    expect((await api.templates()).templates.map((one) => one.id)).toEqual(["a"]);
  });

  it("has a stand-in that keeps one default", async () => {
    const api = createMockBrand();
    await api.createTemplate({ name: "a", style: { title: "off" }, isDefault: true });
    const { templates } = await api.createTemplate({ name: "b", style: { title: "off" }, isDefault: true });
    expect(templates.map((one) => one.isDefault)).toEqual([false, true]);
  });
});
