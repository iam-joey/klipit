import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { defaultBridge } from "./bridge";
import { BridgeProvider } from "./context";
import type { Screen } from "./bridge/types";
import "./ui/styles.css";

// ?screen=library opens a screen directly, for developing in a browser.
const requested = new URLSearchParams(window.location.search).get("screen") as Screen | null;

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <BridgeProvider bridge={defaultBridge()}>
      <App initial={requested ?? undefined} />
    </BridgeProvider>
  </StrictMode>,
);
