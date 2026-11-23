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
  it("offers Sonnet, Haiku and Opus for Claude Code, with Sonnet chosen to start with", async () => {
    open();
    const menu = (await screen.findByLabelText("Claude Code model")) as HTMLSelectElement;
    expect(choices(menu)).toEqual(["Sonnet", "Haiku", "Opus"]);
    expect(menu.value).toBe("sonnet");
    expect(screen.getByText("Opus uses your plan fastest.")).toBeTruthy();
  });

  it("lists every Codex choice even though Codex is not set up, starting on Codex's own default", async () => {
    open();
    const menu = (await screen.findByLabelText("Codex model")) as HTMLSelectElement;
    expect(choices(menu)).toEqual(["Codex default", "GPT-6 Luna", "GPT-6.2 Sol"]);
    expect(menu.value).toBe("");
  });

  it("saves the pick for that provider only, and keeps the others", async () => {
    const user = userEvent.setup();
    const { save } = open();
    await user.selectOptions(await screen.findByLabelText("Claude Code model"), "opus");
    await user.selectOptions(screen.getByLabelText("Codex model"), "gpt-6-luna");
    await waitFor(() => expect(save).toHaveBeenCalled());
    await waitFor(() => expect(save.mock.calls.at(-1)?.[0].thinking_models).toEqual({ claude: "opus", codex: "gpt-6-luna" }));
  });
});
