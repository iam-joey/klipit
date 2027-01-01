import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createCloudApi } from "../../bridge/cloudApi";
import { createMockCloud, MOCK_USER, type MockOptions } from "../../bridge/cloudMock";
import { goTo } from "../goTo";
import { cleanAddress } from "../scrub";
import { renderCloud } from "../testing";

vi.mock("../goTo", () => ({ goTo: vi.fn() }));
beforeEach(() => vi.mocked(goTo).mockClear());

const button = (name: string | RegExp) => screen.getByRole("button", { name }) as HTMLButtonElement;
const choose = (label: string, value: string) => userEvent.selectOptions(screen.getByRole("combobox", { name: label }), value);

/** A mock with a finished video and the named accounts connected, and the video's page open on it. */
async function jobPage(platforms: string[], options: MockOptions = {}) {
  const mock = createMockCloud({ posting: true, queueMs: 0, stepMs: 20, ...options });
  const api = createCloudApi({ fetch: mock.fetch });
  await api.signin(MOCK_USER.email, MOCK_USER.password);
  for (const platform of platforms) await mock.fetch(`/api/social/${platform}/connect`, { method: "POST" });
  const { jobId } = await api.createJob({ source: { type: "youtube", url: "https://youtu.be/abc" }, options: { contentType: "auto", language: "auto", maxClips: 1 } });
  await waitFor(async () => expect((await api.job(jobId)).status).toBe("done"));
  const view = await renderCloud(`/jobs/${jobId}`, { mock, signedIn: true });
  const create = vi.spyOn(view.services.posting!, "create");
  return { ...view, jobId, create };
}

async function openDialog(account: string) {
  await userEvent.click(await screen.findByRole("button", { name: "Post…" }));
  const dialog = await screen.findByRole("dialog", { name: "Post this clip" });
  await waitFor(() => within(dialog).getByRole("option", { name: new RegExp(account) }));
  return dialog;
}

describe("posting clips", () => {
  it("is not there while the API does not offer it", async () => {
    await jobPage([], { posting: false });
    await screen.findByRole("link", { name: "Download" });
    expect(screen.queryByRole("button", { name: "Post…" })).toBeNull();
    await userEvent.click(screen.getByRole("link", { name: "Account" }));
    await screen.findByRole("heading", { name: "Account" });
    expect(screen.queryByRole("heading", { name: "Posting" })).toBeNull();
  });

  it("connects an account on the Account page, says how it went, and disconnects", async () => {
    const { mock } = await renderCloud("/account", { signedIn: true, posting: true });
    await userEvent.click(await screen.findByRole("button", { name: "Connect YouTube" }));
    await waitFor(() => expect(goTo).toHaveBeenCalledWith("/account?social=connected"));
    expect(screen.getByRole("link", { name: "YouTube Terms of Service" }).getAttribute("href")).toBe("https://www.youtube.com/t/terms");

    await renderCloud("/account?social=connected", { mock });
    await screen.findByText("The account is connected.");
    await userEvent.click((await screen.findAllByRole("button", { name: "Disconnect My Channel" })).at(-1)!);
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Disconnect" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("with posting switched off, shows only what is connected, so that it can be disconnected", async () => {
    const options: MockOptions = { posting: true };
    const mock = createMockCloud(options);
    await createCloudApi({ fetch: mock.fetch }).signin(MOCK_USER.email, MOCK_USER.password);
    await mock.fetch("/api/social/youtube/connect", { method: "POST" });
    options.posting = false;
    await renderCloud("/account", { mock, signedIn: true });
    await screen.findByText("Posting is switched off for now. You can still disconnect an account.");
    expect(screen.queryByRole("button", { name: /^Connect / })).toBeNull();
    await userEvent.click(button("Disconnect My Channel"));
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Disconnect" }));
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Posting" })).toBeNull());
  });

  it("uploads to YouTube only once the person chose who sees it and whether it is for kids", async () => {
    const { create, jobId } = await jobPage(["youtube"]);
    const dialog = await openDialog("My Channel");
    const privacy = (await within(dialog).findByRole("combobox", { name: "Who can see it" })) as HTMLSelectElement;
    expect(privacy.value).toBe("");
    expect(button("Upload to YouTube").disabled).toBe(true);
    within(dialog).getByText("To go on, choose “Who can see it” and “Is it made for kids?”.");
    await choose("Who can see it", "unlisted");
    expect(button("Upload to YouTube").disabled).toBe(true);
    within(dialog).getByText("To go on, choose “Is it made for kids?”.");
    await choose("Is it made for kids?", "no");
    expect(within(dialog).queryByText(/^To go on, choose/)).toBeNull();
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Description" }), "Worth a watch.");
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Hashtags" }), "#sleep health");
    await userEvent.click(button("Upload to YouTube"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(create).toHaveBeenCalledWith(expect.objectContaining({ jobId, clip: 1, text: "Worth a watch.", hashtags: "#sleep health", privacy: "unlisted", madeForKids: false, cover: true, ai: false }));
    expect(create.mock.calls[0][0]).not.toHaveProperty("at");
    const open = await screen.findByRole("link", { name: "Open" });
    expect(open.getAttribute("href")).toMatch(/^https:\/\/example\.com\/youtube\//);
    screen.getByText("YouTube, My Channel", { exact: false });
  });

  it("shows TikTok's choices empty, keeps branded content from being private, and asks for the consent", async () => {
    const { create } = await jobPage(["tiktok"]);
    const dialog = await openDialog("Tik Person");
    await within(dialog).findByText("Posting as Tik Person.");
    within(dialog).getByRole("link", { name: "Music Usage Confirmation" });
    for (const name of ["Comment", "Duet", "Stitch", "This post promotes a brand, product or service"]) {
      expect((within(dialog).getByRole("checkbox", { name }) as HTMLInputElement).checked).toBe(false);
    }
    expect((within(dialog).getByRole("checkbox", { name: "Duet" }) as HTMLInputElement).disabled).toBe(true);
    within(dialog).getByText("To go on, choose “Who can see it”.");
    await choose("Who can see it", "SELF_ONLY");
    expect(button("Post to TikTok").disabled).toBe(false);
    await userEvent.click(within(dialog).getByRole("checkbox", { name: "This post promotes a brand, product or service" }));
    expect(button("Post to TikTok").disabled).toBe(true);
    await userEvent.click(within(dialog).getByRole("checkbox", { name: /Branded content/ }));
    expect((within(dialog).getByRole("combobox", { name: "Who can see it" }) as HTMLSelectElement).value).toBe("");
    expect((within(dialog).getByRole("option", { name: "Only me" }) as HTMLOptionElement).disabled).toBe(true);
    within(dialog).getByRole("link", { name: "Branded Content Policy" });
    await choose("Who can see it", "PUBLIC_TO_EVERYONE");
    await userEvent.click(within(dialog).getByRole("checkbox", { name: "Comment" }));
    await userEvent.click(button("Post to TikTok"));
    await waitFor(() => expect(create).toHaveBeenCalled());
    expect(create.mock.calls[0][0]).toMatchObject({ title: "", privacy: "PUBLIC_TO_EVERYONE", comment: true, duet: false, branded: true, yourBrand: false, coverSecond: 0 });
  });

  it("does not let a box ticked for TikTok hold back a post to another account", async () => {
    await jobPage(["tiktok", "youtube"]);
    const dialog = await openDialog("Tik Person");
    await choose("Account", "TikTok: Tik Person");
    await userEvent.click(await within(dialog).findByRole("checkbox", { name: "This post promotes a brand, product or service" }));
    within(dialog).getByText("Choose one or both to go on.");
    await choose("Account", "YouTube: My Channel");
    await within(dialog).findByRole("combobox", { name: "Is it made for kids?" });
    await choose("Who can see it", "public");
    await choose("Is it made for kids?", "no");
    expect(button("Upload to YouTube").disabled).toBe(false);
  });

  it("schedules, and a scheduled post can be taken back", async () => {
    const { create } = await jobPage(["facebook"]);
    const dialog = await openDialog("Podcast Page");
    await within(dialog).findByText("Facebook chooses the cover picture.");
    await choose("When", "later");
    expect(button("Post to Facebook").disabled).toBe(true);
    const soon = new Date(Date.now() + 2 * 86400_000);
    const local = new Date(soon.getTime() - soon.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
    await userEvent.type(within(dialog).getByLabelText("Date and time"), local);
    await userEvent.click(button("Post to Facebook"));
    await screen.findByText(/Scheduled for/);
    expect(Math.abs(Date.parse(create.mock.calls[0][0].at!) - soon.getTime())).toBeLessThan(61_000);
    await userEvent.click(button("Cancel: Facebook, Podcast Page"));
    await waitFor(() => expect(screen.queryByText(/Scheduled for/)).toBeNull());
  });

  it("offers to try a failed post again, and asks the person about an unsure one", async () => {
    await jobPage(["youtube"]);
    const post = async (description: string) => {
      const dialog = await openDialog("My Channel");
      await within(dialog).findByRole("combobox", { name: "Who can see it" });
      await choose("Who can see it", "public");
      await choose("Is it made for kids?", "no");
      await userEvent.type(within(dialog).getByRole("textbox", { name: "Description" }), description);
      await userEvent.click(button("Upload to YouTube"));
    };
    await post("lost");
    await screen.findByText("Not sure it was posted", { exact: false });
    await userEvent.click(button("It is there: YouTube, My Channel"));
    await screen.findByRole("link", { name: "Open" });
    await userEvent.click(button("Remove: YouTube, My Channel"));
    await waitFor(() => expect(screen.queryByRole("link", { name: "Open" })).toBeNull());

    await post("fail");
    await screen.findByText("Not posted", { exact: false });
    screen.getByText("The platform refused it.");
    await userEvent.click(button("Try again: YouTube, My Channel"));
    await screen.findByRole("link", { name: "Open" });
  });

  it("keeps the ids of posts and accounts out of analytics", () => {
    const clean = cleanAddress(`${location.origin}/api/posts/abc123/retry?x=1`);
    expect(clean).toBe(`${location.origin}/api/posts/:id/retry`);
    expect(cleanAddress(`${location.origin}/api/social/accounts/abc123/options`)).toBe(`${location.origin}/api/social/accounts/:id/options`);
  });
});
