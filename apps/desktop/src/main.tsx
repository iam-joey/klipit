import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { defaultBridge } from "./bridge";
import { BridgeProvider } from "./context";
import { installWindowLogging } from "./lib/log";
import { ErrorBoundary } from "./ui/ErrorBoundary";
import type { Screen } from "./bridge/types";
import "./ui/styles.css";

// ?screen=library opens a screen directly, for developing in a browser.
const params = new URLSearchParams(window.location.search);
const requested = params.get("screen") as Screen | null;
// ?video=<key> opens a video's clips.
const video = params.get("video");

const bridge = defaultBridge();
// Errors nobody caught go to the debug log, which is how they are found later.
installWindowLogging(bridge);

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <BridgeProvider bridge={bridge}>
      <ErrorBoundary>
        <App initial={requested ?? (video ? "home" : undefined)} video={video ?? undefined} />
      </ErrorBoundary>
    </BridgeProvider>
  </StrictMode>,
);
