import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import type { InstagramScenario } from "../bridge/mockInstagram";
import { BridgeProvider } from "../context";
import { setCloud } from "../lib/cloud";
import { InstagramCard } from "./InstagramCard";

function open(instagram: InstagramScenario) {
  const bridge = createMockBridge("ready", { fast: true, freeze: true, instagram });
  const copy = vi.spyOn(bridge, "copyText");
  render(
    <BridgeProvider bridge={bridge}>
      <InstagramCard />
    </BridgeProvider>,
  );
  return { bridge, copy };
}

describe("Settings → Instagram", () => {
  it("shows the address to paste into the Meta app with a Copy button, and the four steps", async () => {
    const user = userEvent.setup();
    const { copy } = open("empty");
    expect(await screen.findByLabelText("Redirect address")).toHaveProperty("textContent", "http://localhost:47813/instagram/callback");
    await user.click(screen.getByRole("button", { name: "Copy the redirect address" }));
    expect(copy).toHaveBeenCalledWith("http://localhost:47813/instagram/callback");
    expect(await screen.findByText("Copied")).toBeTruthy();
    const steps = screen.getAllByRole("listitem").filter((item) => item.closest("ol"));
    expect(steps).toHaveLength(4);
    expect(steps[1].textContent).toContain("pages_manage_posts");
    expect(screen.getByText("No Instagram account is connected")).toBeTruthy();
  });

  it("cannot connect until the App ID and App Secret are saved, and the secret is never shown back", async () => {
    const user = userEvent.setup();
    const { bridge } = open("empty");
    const connect = await screen.findByRole("button", { name: "Connect Instagram" });
    expect((connect as HTMLButtonElement).disabled).toBe(true);
    await user.type(screen.getByLabelText("App ID"), "1234567890123456");
    await user.type(screen.getByLabelText("App Secret"), "0123456789abcdef0123456789abcdef");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect((screen.getByRole("button", { name: "Connect Instagram" }) as HTMLButtonElement).disabled).toBe(false));
    expect((screen.getByLabelText("App Secret") as HTMLInputElement).value).toBe("");
    expect((screen.getByLabelText("App Secret") as HTMLInputElement).placeholder).toBe("Saved on the server, encrypted");
    expect((await bridge.instagramStatus()).has_secret).toBe(true);
  });

  it("says in plain words when an App ID is not a number", async () => {
    const user = userEvent.setup();
    open("empty");
    await user.type(await screen.findByLabelText("App ID"), "abc");
    await user.type(screen.getByLabelText("App Secret"), "0123456789abcdef0123456789abcdef");
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("That does not look like an App ID.")).toBeTruthy();
  });

  it("connects, lists the accounts it found, and removes one only after the person confirms", async () => {
    const user = userEvent.setup();
    open("keys");
    await user.click(await screen.findByRole("button", { name: "Connect Instagram" }));
    const list = await screen.findByRole("list", { name: "Connected Instagram accounts" });
    expect(within(list).getAllByRole("listitem").map((item) => item.textContent)).toEqual([expect.stringContaining("@podcastpage"), expect.stringContaining("@gamingpage")]);
    expect(screen.getByText("2 accounts connected")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Remove @gamingpage" }));
    expect(screen.getByText("Remove @gamingpage?")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Keep" }));
    expect(screen.getByText("2 accounts connected")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Remove @gamingpage" }));
    await user.click(screen.getByRole("button", { name: "Yes, remove" }));
    await waitFor(() => expect(screen.getByText("1 account connected")).toBeTruthy());
  });

  it("offers Reconnect for an account whose login stopped working", async () => {
    open("reconnect");
    expect(await screen.findByText("Needs reconnecting")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Reconnect" })).toBeTruthy();
  });

  it("can stop a login that is waiting for Facebook", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("ready", { freeze: true, instagram: "keys" });
    render(
      <BridgeProvider bridge={bridge}>
        <InstagramCard />
      </BridgeProvider>,
    );
    await user.click(await screen.findByRole("button", { name: "Connect Instagram" }));
    expect(await screen.findByText(/Waiting for Facebook/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Stop" }));
    expect(await screen.findByText("Stopped. Nothing was connected.")).toBeTruthy();
  });

  it("says which account needs connecting again for stats, and lists the stats permission among the ones to add", async () => {
    open("statsreconnect");
    expect(await screen.findByText("Reconnect to see stats")).toBeTruthy();
    expect(screen.queryByText("Needs reconnecting")).toBeNull();
    const steps = screen.getAllByRole("listitem").filter((item) => item.closest("ol"));
    expect(steps[1].textContent).toContain("instagram_manage_insights");
  });

  it("on a web server that is not on https, says so, shows the address to fix, and does not offer Connect", async () => {
    open("http");
    expect(await screen.findByLabelText("Redirect address")).toHaveProperty("textContent", "http://macmini.tail1234.ts.net:47820/instagram/callback");
    const notice = screen.getByRole("alert", { name: "Redirect address problem" });
    expect(notice.textContent).toContain("only accepts https");
    expect(notice.textContent).toContain("--public-url");
    expect((screen.getByRole("button", { name: "Connect Instagram" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows no address warning when the address is fine", async () => {
    open("keys");
    await screen.findByLabelText("Redirect address");
    expect(screen.queryByRole("alert", { name: "Redirect address problem" })).toBeNull();
  });

  it("looks at the accounts again when the login page in the other tab says it is done", async () => {
    const { bridge } = open("keys");
    expect(await screen.findByText("No Instagram account is connected")).toBeTruthy();
    await bridge.instagramConnect();
    expect(screen.queryByText("2 accounts connected")).toBeNull();
    window.dispatchEvent(new MessageEvent("message", { data: { type: "instagram-login", ok: true }, origin: window.location.origin }));
    expect(await screen.findByText("2 accounts connected")).toBeTruthy();
  });

  it("ignores a message from another site", async () => {
    const { bridge } = open("keys");
    expect(await screen.findByText("No Instagram account is connected")).toBeTruthy();
    await bridge.instagramConnect();
    window.dispatchEvent(new MessageEvent("message", { data: { type: "instagram-login", ok: true }, origin: "https://evil.example" }));
    await new Promise((done) => setTimeout(done, 50));
    expect(screen.queryByText("2 accounts connected")).toBeNull();
  });
});

describe("Instagram card wording in Clipkit Cloud", () => {
  it("says the keys are stored encrypted on the server, not in a Mac Keychain", async () => {
    setCloud(true);
    try {
      open("empty");
      expect(await screen.findByText(/stored encrypted on the server/)).toBeTruthy();
      expect(screen.queryByText(/Keychain/)).toBeNull();
    } finally {
      setCloud(false);
    }
  });
});
