import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../../bridge/mock";
import type { BoostScenario } from "../../bridge/mockBoost";
import { BOOST_SETUP_SUBJECT, type BoostRequest } from "../../bridge/boost";
import type { Bridge } from "../../bridge/types";
import { BridgeProvider } from "../../context";
import { Posted } from "../Posted";
import { BoostLimitCard } from "./BoostLimitCard";

function open(boost: BoostScenario, patch: (bridge: Bridge) => void = () => {}) {
  const bridge = createMockBridge("ready", { fast: true, freeze: true, instagram: "posted", boost });
  patch(bridge);
  render(
    <BridgeProvider bridge={bridge}>
      <Posted />
    </BridgeProvider>,
  );
  return bridge;
}

/** The Boost dialog of the newest reel. */
async function openDialog() {
  const user = userEvent.setup();
  const buttons = await screen.findAllByRole("button", { name: "Boost" });
  await user.click(buttons[0]);
  const dialog = await screen.findByRole("dialog", { name: "Boost this reel" });
  return { user, dialog };
}

const number = (dialog: HTMLElement, label: string) => within(dialog).getByRole("spinbutton", { name: label });

async function type(user: ReturnType<typeof userEvent.setup>, input: HTMLElement, text: string) {
  await user.clear(input);
  await user.type(input, text);
}

describe("the Boost dialog", () => {
  it("starts with 100 a day for 2 days in India, ages 18 to 34, and says the total in plain words", async () => {
    open("ready");
    const { dialog } = await openDialog();
    expect((number(dialog, "Daily budget") as HTMLInputElement).value).toBe("100");
    expect((number(dialog, "Days") as HTMLInputElement).value).toBe("2");
    expect((within(dialog).getByRole("combobox", { name: "Country" }) as HTMLInputElement).value).toBe("IN");
    expect((number(dialog, "Age from") as HTMLInputElement).value).toBe("18");
    expect((number(dialog, "Age to") as HTMLInputElement).value).toBe("34");
    expect((within(dialog).getByRole("radio", { name: "Profile visits" }) as HTMLInputElement).checked).toBe(true);
    expect(dialog.textContent).toContain("You'll spend at most ₹200 over 2 days.");
    expect(dialog.textContent).toContain("₹500");
  });

  it("changes the total as the amount or the days change", async () => {
    open("ready");
    const { user, dialog } = await openDialog();
    await type(user, number(dialog, "Days"), "3");
    expect(dialog.textContent).toContain("You'll spend at most ₹300 over 3 days.");
    await type(user, number(dialog, "Daily budget"), "150");
    expect(dialog.textContent).toContain("You'll spend at most ₹450 over 3 days.");
  });

  it("does not boost until the person ticks the agreement, then sends the total they were shown", async () => {
    let sent: BoostRequest | null = null;
    const bridge = open("ready", (b) => {
      const start = b.instagramBoostStart;
      b.instagramBoostStart = async (request) => {
        sent = request;
        return start(request);
      };
    });
    const { user, dialog } = await openDialog();
    const go = within(dialog).getByRole("button", { name: "Boost for up to ₹200" });
    expect((go as HTMLInputElement).disabled).toBe(true);
    await user.click(go);
    expect(sent).toBeNull();
    await user.click(within(dialog).getByRole("checkbox", { name: "I agree to spend that amount" }));
    expect((go as HTMLInputElement).disabled).toBe(false);
    await user.click(go);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(sent).toMatchObject({ daily: 100, days: 2, goal: "profile_visits", countries: ["IN"], age_min: 18, age_max: 34, confirmed_total: 200, confirmed: true });
    expect((sent as unknown as BoostRequest).key).toMatch(/^boost-/);
    // The new boost is in the list under its reel, in review, and the reel cannot be boosted again.
    const list = await screen.findByRole("list", { name: "Boosts" });
    expect(list.textContent).toContain("In review");
    expect(list.textContent).toContain("₹100 a day for 2 days");
    expect((screen.getAllByRole("button", { name: "Boost" })[0] as HTMLInputElement).disabled).toBe(true);
    expect((await bridge.instagramBoosts()).length).toBe(1);
  });

  it("forgets the agreement when the amount changes, so the person agrees to the new total", async () => {
    open("ready");
    const { user, dialog } = await openDialog();
    const tick = within(dialog).getByRole("checkbox", { name: "I agree to spend that amount" });
    await user.click(tick);
    expect((tick as HTMLInputElement).checked).toBe(true);
    await type(user, number(dialog, "Daily budget"), "120");
    expect((tick as HTMLInputElement).checked).toBe(false);
    expect((within(dialog).getByRole("button", { name: "Boost for up to ₹240" }) as HTMLInputElement).disabled).toBe(true);
  });

  it("cannot go over the limit: it says so, cannot be agreed to and sends nothing", async () => {
    const start = vi.fn();
    open("ready", (b) => {
      b.instagramBoostStart = start;
    });
    const { user, dialog } = await openDialog();
    await type(user, number(dialog, "Daily budget"), "300");
    expect(dialog.textContent).toContain("over your limit of ₹500");
    const tick = within(dialog).getByRole("checkbox", { name: "I agree to spend that amount" });
    expect((tick as HTMLInputElement).disabled).toBe(true);
    const go = within(dialog).getByRole("button", { name: "Boost" });
    expect((go as HTMLInputElement).disabled).toBe(true);
    await user.click(go);
    expect(start).not.toHaveBeenCalled();
    // Exactly the limit is fine.
    await type(user, number(dialog, "Daily budget"), "250");
    expect(dialog.textContent).not.toContain("over your limit");
    expect((tick as HTMLInputElement).disabled).toBe(false);
  });

  it("lets the person raise the limit, and then a bigger boost is allowed", async () => {
    open("ready");
    const { user, dialog } = await openDialog();
    await type(user, number(dialog, "Daily budget"), "300");
    expect(dialog.textContent).toContain("over your limit");
    await user.click(within(dialog).getByRole("button", { name: "Change" }));
    await type(user, within(dialog).getByRole("spinbutton", { name: "Most per boost" }), "1000");
    await user.click(within(dialog).getByRole("button", { name: "Save limit" }));
    await waitFor(() => expect(dialog.textContent).not.toContain("over your limit"));
    expect(dialog.textContent).toContain("₹1,000");
  });

  it("asks for a limit first when the ad account is not in rupees and none is set", async () => {
    open("ready", (b) => {
      const status = b.instagramBoostStatus;
      b.instagramBoostStatus = async () => ({ ...(await status()), cap: null, ad_account: { id: "act_9", name: "US", currency: "USD", status: 1 } });
    });
    const { dialog } = await openDialog();
    expect(dialog.textContent).toContain("Set the most you will ever spend on one boost first, in USD");
    expect((within(dialog).getByRole("checkbox", { name: "I agree to spend that amount" }) as HTMLInputElement).disabled).toBe(true);
    expect(within(dialog).getByRole("spinbutton", { name: "Most per boost" })).toBeTruthy();
  });

  it("sends one boost when Boost is pressed twice fast", async () => {
    const start = vi.fn();
    const bridge = open("ready", (b) => {
      const real = b.instagramBoostStart;
      start.mockImplementation(async (request: BoostRequest) => {
        await new Promise((done) => setTimeout(done, 30));
        return real(request);
      });
      b.instagramBoostStart = start;
    });
    const { user, dialog } = await openDialog();
    await user.click(within(dialog).getByRole("checkbox", { name: "I agree to spend that amount" }));
    const go = within(dialog).getByRole("button", { name: "Boost for up to ₹200" });
    await user.dblClick(go);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(start).toHaveBeenCalledTimes(1);
    expect((await bridge.instagramBoosts()).length).toBe(1);
  });

  it("shows Meta's refusal in plain words and stays open", async () => {
    open("ready", (b) => {
      b.instagramBoostStart = async () => {
        throw { code: "refused", message: "Meta did not accept the goal “Profile visits” for this ad account.", fix: "Pick another goal and try again. Nothing was spent.", subject: null, detail: null };
      };
    });
    const { user, dialog } = await openDialog();
    await user.click(within(dialog).getByRole("checkbox", { name: "I agree to spend that amount" }));
    await user.click(within(dialog).getByRole("button", { name: "Boost for up to ₹200" }));
    expect((await within(dialog).findByRole("alert")).textContent).toContain("Pick another goal");
    expect(screen.getByRole("dialog")).toBeTruthy();
  });
});

describe("setting up Boost", () => {
  it("shows Set up Boost first when it is not set up, with no way to boost yet", async () => {
    open("off");
    const user = userEvent.setup();
    await user.click((await screen.findAllByRole("button", { name: "Boost" }))[0]);
    const dialog = await screen.findByRole("dialog", { name: "Set up Boost" });
    expect(dialog.textContent).toContain("ads_management and ads_read");
    expect(within(dialog).queryByRole("spinbutton", { name: "Daily budget" })).toBeNull();
    // Logging in, then choosing the ad account: a disabled one cannot be chosen.
    await user.click(within(dialog).getByRole("button", { name: "Set up Boost" }));
    expect((await within(dialog).findByRole("radio", { name: "Clipkit India" }) as HTMLInputElement).checked).toBe(true);
    expect((within(dialog).getByRole("radio", { name: "Old US account" }) as HTMLInputElement).disabled).toBe(true);
    expect(dialog.textContent).toContain("Disabled by Meta");
    await user.click(within(dialog).getByRole("button", { name: "Use this ad account" }));
    const form = await screen.findByRole("dialog", { name: "Boost this reel" });
    expect(within(form).getByRole("spinbutton", { name: "Daily budget" })).toBeTruthy();
  });

  it("goes back to Set up Boost when the permission turns out to be missing while boosting", async () => {
    open("ready", (b) => {
      b.instagramBoostStart = async () => {
        throw { code: "not_signed_in", message: "Boost needs your permission to run ads.", fix: "Press Set up Boost, and tick every permission Facebook asks about.", subject: BOOST_SETUP_SUBJECT, detail: null };
      };
    });
    const { user, dialog } = await openDialog();
    await user.click(within(dialog).getByRole("checkbox", { name: "I agree to spend that amount" }));
    await user.click(within(dialog).getByRole("button", { name: "Boost for up to ₹200" }));
    const again = await screen.findByRole("dialog", { name: "Set up Boost" });
    expect(within(again).getByRole("button", { name: "Set up Boost" })).toBeTruthy();
    expect(again.textContent).toContain("Boost needs your permission");
  });

  it("asks for the agreement again after Boost had to be set up again", async () => {
    open("ready", (b) => {
      b.instagramBoostStart = async () => {
        throw { code: "not_signed_in", message: "Boost needs your permission to run ads.", fix: "Press Set up Boost, and tick every permission Facebook asks about.", subject: BOOST_SETUP_SUBJECT, detail: null };
      };
    });
    const { user, dialog } = await openDialog();
    await user.click(within(dialog).getByRole("checkbox", { name: "I agree to spend that amount" }));
    await user.click(within(dialog).getByRole("button", { name: "Boost for up to ₹200" }));
    const again = await screen.findByRole("dialog", { name: "Set up Boost" });
    await user.click(within(again).getByRole("button", { name: "Set up Boost" }));
    const form = await screen.findByRole("dialog", { name: "Boost this reel" }).catch(() => null);
    if (form) {
      expect((within(form).getByRole("checkbox", { name: "I agree to spend that amount" }) as HTMLInputElement).checked).toBe(false);
    } else {
      // The ad account has to be chosen again first: the agreement is still to be given afterwards.
      await user.click(await screen.findByRole("button", { name: "Use this ad account" }));
      const next = await screen.findByRole("dialog", { name: "Boost this reel" });
      expect((within(next).getByRole("checkbox", { name: "I agree to spend that amount" }) as HTMLInputElement).checked).toBe(false);
    }
  });
});

describe("the boosts under a reel", () => {
  it("shows each boost's status, what it has spent and got, and Meta's reason when it was rejected", async () => {
    open("boosts");
    const list = await screen.findAllByRole("list", { name: "Boosts" });
    const text = list.map((item) => item.textContent).join(" | ");
    expect(text).toContain("Finished");
    expect(text).toContain("Spent ₹199.40 of ₹200");
    expect(text).toContain("512 profile visits");
    expect(text).toContain("₹0.39 per result");
    expect(text).toContain("Running");
    expect(text).toContain("Spent ₹83.20 of ₹200");
    expect(text).toContain("188 profile visits");
    expect(text).toContain("Rejected");
    expect(text).toContain("The ad uses music Instagram cannot promote.");
  });

  it("pauses a running boost and resumes it, and stops it only after a second yes", async () => {
    open("boosts");
    const user = userEvent.setup();
    const running = (await screen.findAllByRole("listitem")).find((item) => item.classList.contains("boost-row") && item.textContent?.includes("Running"))!;
    await user.click(within(running).getByRole("button", { name: "Pause" }));
    await waitFor(() => expect(running.textContent).toContain("Paused"));
    await user.click(within(running).getByRole("button", { name: "Resume" }));
    await waitFor(() => expect(running.textContent).toContain("Running"));
    await user.click(within(running).getByRole("button", { name: "Stop" }));
    expect(running.textContent).toContain("Stop for good?");
    expect(running.textContent).toContain("Running");
    await user.click(within(running).getByRole("button", { name: "Keep going" }));
    expect(running.textContent).not.toContain("Stop for good?");
    await user.click(within(running).getByRole("button", { name: "Stop" }));
    await user.click(within(running).getByRole("button", { name: "Yes, stop it" }));
    await waitFor(() => expect(running.textContent).toContain("Stopped"));
    expect(within(running).queryByRole("button", { name: "Pause" })).toBeNull();
  });

  it("does not offer to boost a reel that has a boost that is not over", async () => {
    open("boosts");
    const buttons = await screen.findAllByRole("button", { name: "Boost" });
    // Four reels: one finished, one rejected (both over), one running, one with none.
    expect(buttons.filter((button) => (button as HTMLButtonElement).disabled)).toHaveLength(1);
  });
});

describe("the limit in Settings", () => {
  it("shows the limit and saves a new one", async () => {
    const bridge = createMockBridge("ready", { fast: true, boost: "ready" });
    render(
      <BridgeProvider bridge={bridge}>
        <BoostLimitCard />
      </BridgeProvider>,
    );
    const user = userEvent.setup();
    const box = await screen.findByRole("spinbutton", { name: "Most per boost" });
    expect((box as HTMLInputElement).value).toBe("500");
    await type(user, box, "300");
    await user.click(screen.getByRole("button", { name: "Save limit" }));
    await waitFor(async () => expect((await bridge.instagramBoostStatus()).cap).toBe(300));
  });
});
