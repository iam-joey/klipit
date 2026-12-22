// The words of the thinking-model fix steps, in one place. They name the app from the one config place.

export const APP_NAME: string = typeof __APP_NAME__ === "string" ? __APP_NAME__ : "Clipkit";

export const text = {
  needModel: `${APP_NAME} needs a thinking model. Pick the one you already pay for.`,
  signedOut: "Claude Code is installed but not signed in.",
  atLimit: "Your Claude plan is at its limit.",
  atLimitHelp: "Try Codex or an API key, or come back later when the limit has reset.",
};

export type Choice = "claude" | "codex" | "api";

export interface Step {
  text: string;
  /** A button on this step. */
  action?: { label: string; kind: "url" | "sign-in" | "api-form"; url?: string; provider?: string };
}

export const INSTALL_CLAUDE = "https://claude.com/product/claude-code";
export const INSTALL_CODEX = "https://developers.openai.com/codex/cli";

/** Three steps for each model, as the design has them. */
export function stepsFor(choice: Choice): Step[] {
  switch (choice) {
    case "claude":
      return [
        { text: "Install Claude Code.", action: { label: "Open install steps", kind: "url", url: INSTALL_CLAUDE } },
        { text: "Sign in with your Claude plan.", action: { label: "Open sign-in", kind: "sign-in", provider: "claude" } },
        { text: "Come back here and press Check again." },
      ];
    case "codex":
      return [
        { text: "Install Codex.", action: { label: "Open install steps", kind: "url", url: INSTALL_CODEX } },
        { text: "Sign in with your ChatGPT plan.", action: { label: "Open sign-in", kind: "sign-in", provider: "codex" } },
        { text: "Come back here and press Check again." },
      ];
    case "api":
      return [
        { text: "Get an API key from the service you use." },
        { text: "Choose the service and paste the key.", action: { label: "Add key", kind: "api-form" } },
        { text: "Press Check again." },
      ];
  }
}

export const CHOICE_TITLES: Record<Choice, { title: string; note: string }> = {
  claude: { title: "Claude", note: "Claude Code, with your Claude plan" },
  codex: { title: "ChatGPT", note: "Codex, with your ChatGPT plan" },
  api: { title: "API key", note: "Anthropic, OpenAI, DeepSeek or OpenRouter" },
};
