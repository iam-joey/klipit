import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import { BridgeProvider, DownloadsProvider } from "../context";
import { Settings } from "./Settings";

function open() {
  const bridge = createMockBridge("ready", { fast: true, freeze: true });
  const save = vi.spyOn(bridge, "saveSettings");
  render(
    <BridgeProvider bridge={bridge}>
      <DownloadsProvider>
        <Settings onOpenSetup={vi.fn()} />
      </DownloadsProvider>
    </BridgeProvider>,
  );
  return { bridge, save };
}

const choices = (menu: HTMLElement) => within(menu).getAllByRole("option").map((option) => option.textContent);

describe("Settings: swear words", () => {
  it("shows swear words as said until the person chooses otherwise, and saves the choice", async () => {
    const user = userEvent.setup();
    const { save } = open();
    const menu = (await screen.findByLabelText("Swear words")) as HTMLSelectElement;
    expect(menu.value).toBe("show");
    expect(choices(menu)).toEqual(["Show as said", "Star them in captions (f***)", "Star them and mute the word", "Star them and bleep the word"]);
    await user.selectOptions(menu, "star_bleep");
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].swears).toBe("star_bleep"));
  });
});

describe("Settings: the chat editing model", () => {
  it("is Sonnet until the person picks Haiku, and the choice is saved", async () => {
    const user = userEvent.setup();
    const { save } = open();
    const menu = (await screen.findByLabelText("Chat editing model")) as HTMLSelectElement;
    await waitFor(() => expect(choices(menu)).toEqual(["Sonnet", "Haiku"]));
    expect(menu.value).toBe("claude-sonnet-5-5");
    await user.selectOptions(menu, "claude-haiku-5-5");
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].chat_model).toBe("claude-haiku-5-5"));
  });
});

describe("Settings: the speech and thinking model menus", () => {
  it("list every model, with the ones that are not set up marked and not pickable (the menus used to look stuck)", async () => {
    const bridge = createMockBridge("fresh", { fast: true, freeze: true });
    render(
      <BridgeProvider bridge={bridge}>
        <DownloadsProvider>
          <Settings onOpenSetup={vi.fn()} />
        </DownloadsProvider>
      </BridgeProvider>,
    );
    const speech = (await screen.findByLabelText("Speech model")) as HTMLSelectElement;
    await waitFor(() => expect(within(speech).getAllByRole("option").length).toBeGreaterThan(1));
    const unready = within(speech).getAllByRole("option").filter((option) => option.textContent?.includes("(not set up)"));
    expect(unready.length).toBeGreaterThan(0);
    expect(unready.every((option) => (option as HTMLOptionElement).disabled)).toBe(true);
    const thinking = screen.getByLabelText("Thinking model");
    expect(within(thinking).getAllByRole("option").length).toBeGreaterThan(1);
  });
});

describe("Settings: the thinking model", () => {
  it("offers the four current Claude models with their prices, Sonnet chosen to start with, marked default and cheapest", async () => {
    open();
    const menu = (await screen.findByLabelText("Claude Code model")) as HTMLSelectElement;
    expect(choices(menu)).toEqual([
      "Sonnet 5.5: $2 in / $10 out per 1M tokens (default)",
      "Haiku 5.5: $0.10 in / $0.50 out per 1M tokens (cheapest)",
      "Opus 5.5: $4 in / $20 out per 1M tokens",
      "Fable 5.2: $8 in / $40 out per 1M tokens",
    ]);
    expect(menu.value).toBe("claude-sonnet-5-5");
    expect(screen.getByText("Opus uses your plan fastest.")).toBeTruthy();
  });

  it("keeps the older models behind Show older models", async () => {
    const user = userEvent.setup();
    open();
    const menu = (await screen.findByLabelText("Claude Code model")) as HTMLSelectElement;
    await user.click(screen.getAllByRole("button", { name: "Show older models" })[0]);
    expect(choices(menu).map((line) => line?.split(":")[0])).toEqual([
      "Sonnet 5.5", "Haiku 5.5", "Opus 5.5", "Fable 5.2", "Fable 5.1", "Fable 5", "Opus 5", "Opus 4.8", "Opus 4.7", "Opus 4.6", "Sonnet 5", "Sonnet 4.6", "Haiku 4.5",
    ]);
    expect(choices(menu)).toContain("Sonnet 4.6: $3 in / $15 out per 1M tokens");
    await user.click(screen.getAllByRole("button", { name: "Hide older models" })[0]);
    expect(choices(menu).length).toBe(4);
  });

  it("lists every Codex choice with its price not known, even though Codex is not set up, starting on Codex's own default", async () => {
    open();
    const menu = (await screen.findByLabelText("Codex model")) as HTMLSelectElement;
    expect(choices(menu)).toEqual(["Codex default: price not known", "GPT-6 Luna: price not known", "GPT-6.2 Sol: price not known"]);
    expect(menu.value).toBe("");
  });

  it("saves the pick for that provider only, and keeps the others", async () => {
    const user = userEvent.setup();
    const { save } = open();
    await user.selectOptions(await screen.findByLabelText("Claude Code model"), "claude-opus-5-5");
    await user.selectOptions(screen.getByLabelText("Codex model"), "gpt-6-luna");
    await waitFor(() => expect(save).toHaveBeenCalled());
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].thinking_models).toEqual({ claude: "claude-opus-5-5", codex: "gpt-6-luna" }));
  });
});

describe("Settings: usage", () => {
  it("shows tokens and the API-price cost for the last day, the last week and all time, split by model, and says the plan covers it", async () => {
    open();
    expect(await screen.findByText(/Your Claude plan covers this when you use Claude Code; this is what it would cost at API prices\./)).toBeTruthy();
    for (const title of ["Last 24 hours", "Last 7 days", "All time"]) expect(await screen.findByText(title)).toBeTruthy();
    expect(screen.getByText("$0.42 · 158k in (120k cached), 6k out")).toBeTruthy();
    expect(screen.getAllByText("Sonnet 5.5").length).toBe(3);
  });
});

describe("Settings: my music folder", () => {
  it("says there is no music until a folder is chosen, then saves it and says how many songs it found and for which moods", async () => {
    const user = userEvent.setup();
    const { save } = open();
    expect(await screen.findByText(/No folder is chosen, so clips have no music/)).toBeTruthy();
    await user.click(within(screen.getByText("My music folder").closest(".setting") as HTMLElement).getByRole("button", { name: "Choose…" }));
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].music_folder).toBe("/Users/you/Desktop/Clips"));
    expect(await screen.findByText(/16 songs found: hype 10, inspiring 10, emotional 1, serious 1, chill 3\./)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].music_folder).toBeNull());
    expect(await screen.findByText(/No folder is chosen/)).toBeTruthy();
  });
});

describe("Settings: videos made at the same time", () => {
  const choice = (name: string) => screen.getByRole("button", { name });

  it("starts on Auto, says what this Mac is and what Auto means, and shows no warning", async () => {
    open();
    await screen.findByText(/MacBook Air · 24 GB · 8 cores/);
    expect(choice("Auto").getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByText(/Auto means 1 here\. No fan, so Auto makes one video at a time\./)).toBeTruthy();
    expect(screen.getByText(/This only limits how many videos are being rendered at once\./)).toBeTruthy();
    expect(screen.queryByText(/Your MacBook Air has no fan/)).toBeNull();
  });

  it("saves the choice, and warns only while 2 is chosen", async () => {
    const user = userEvent.setup();
    const { save } = open();
    await screen.findByText(/MacBook Air/);
    await user.click(choice("2"));
    expect(await screen.findByText(/Your MacBook Air has no fan: two at once/)).toBeTruthy();
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].videos_at_once).toBe("2"));
    await user.click(choice("1"));
    expect(screen.queryByText(/Your MacBook Air has no fan/)).toBeNull();
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].videos_at_once).toBe("1"));
    await user.click(choice("Auto"));
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].videos_at_once).toBe("auto"));
  });

  it("shows no warning for 2 when the Mac does not give one", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("ready", { fast: true, freeze: true });
    bridge.thisMac = async () => ({ line: "Mac Studio · 64 GB · 24 cores", auto: 2, auto_why: "Plenty of room, so Auto makes two at a time.", warn_two: null });
    render(
      <BridgeProvider bridge={bridge}>
        <DownloadsProvider>
          <Settings onOpenSetup={vi.fn()} />
        </DownloadsProvider>
      </BridgeProvider>,
    );
    await screen.findByText(/Mac Studio/);
    await user.click(choice("2"));
    expect(choice("2").getAttribute("aria-pressed")).toBe("true");
    expect(document.querySelector(".notice")).toBeNull();
  });
});

describe("Settings: checklist and report", () => {
  it("opens the checklist, and has a Send report button that says what the file is for", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("ready", { fast: true, freeze: true });
    const onOpenSetup = vi.fn();
    render(
      <BridgeProvider bridge={bridge}>
        <DownloadsProvider>
          <Settings onOpenSetup={onOpenSetup} />
        </DownloadsProvider>
      </BridgeProvider>,
    );
    await user.click(await screen.findByRole("button", { name: "Open checklist" }));
    expect(onOpenSetup).toHaveBeenCalledOnce();
    expect(screen.getByText(/makes one file you can download, with the recent log/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Send report…" }));
    expect(screen.getByRole("dialog", { name: "Send a report" })).toBeTruthy();
  });
});

describe("Settings: an API key typed here", () => {
  const apiOption = (state: "ready" | "not_signed_in") => ({
    id: "anthropic", label: "Anthropic API", state, plan: null, model: "claude-sonnet-5-5", model_label: "Sonnet 5.5", problem: null, sign_in: null, key_here: true,
    models: [
      { id: "claude-sonnet-5-5", label: "Sonnet 5.5", note: "Recommended.", price: null, older: false, cost: "$$", jobs: ["pick", "chat", "vision"] },
      { id: "claude-haiku-5-5", label: "Haiku 5.5", note: "Cheap.", price: null, older: false, cost: "$", jobs: ["chat"] },
    ],
  });

  it("is saved after the service accepts it, and the menus then offer the service's models with their cost marks", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("ready", { fast: true, freeze: true });
    let state: "ready" | "not_signed_in" = "not_signed_in";
    vi.spyOn(bridge, "checkThinking").mockImplementation(async () => ({ options: [apiOption(state)], using: null, fix: null }));
    const saveKey = vi.spyOn(bridge, "saveAiKey").mockImplementation(async () => void (state = "ready"));
    vi.spyOn(bridge, "chatModels").mockImplementation(async () => (state === "ready" ? [{ id: "anthropic:claude-sonnet-5-5", label: "Sonnet 5.5", note: "n", provider: "anthropic", cost: "$$" }] : []));
    render(<BridgeProvider bridge={bridge}><DownloadsProvider><Settings onOpenSetup={vi.fn()} /></DownloadsProvider></BridgeProvider>);
    await user.type(await screen.findByLabelText("Anthropic API key"), "sk-ant-abc");
    await user.click(screen.getByRole("button", { name: "Save key" }));
    await waitFor(() => expect(saveKey).toHaveBeenCalledWith("anthropic", "sk-ant-abc"));
    expect(await screen.findByRole("button", { name: "Remove key" })).toBeTruthy();
    // Only the models made for picking clips are in the thinking model menu; the chat menu names the service and the cost.
    const pick = screen.getByLabelText("Anthropic API model") as HTMLSelectElement;
    expect(choices(pick).map((line) => line?.split(":")[0])).toEqual(["Sonnet 5.5 $$"]);
    const chat = (await screen.findByLabelText("Chat editing model")) as HTMLSelectElement;
    await waitFor(() => expect(choices(chat)).toEqual(["Sonnet 5.5 via Anthropic · $$"]));
  });

  it("says why when the service refuses the key, and keeps nothing", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("ready", { fast: true, freeze: true });
    vi.spyOn(bridge, "checkThinking").mockResolvedValue({ options: [apiOption("not_signed_in")], using: null, fix: null });
    render(<BridgeProvider bridge={bridge}><DownloadsProvider><Settings onOpenSetup={vi.fn()} /></DownloadsProvider></BridgeProvider>);
    await user.type(await screen.findByLabelText("Anthropic API key"), "bad-key");
    await user.click(screen.getByRole("button", { name: "Save key" }));
    expect(await screen.findByText(/did not accept the key/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Remove key" })).toBeNull();
  });
});
