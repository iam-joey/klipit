import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { detectBridge } from "./bridge";
import { BridgeProvider } from "./context";
import { installWindowLogging } from "./lib/log";
import { ErrorBoundary } from "./ui/ErrorBoundary";
import { CloudGate } from "./ui/cloud";
import { PathDialog, TokenGate } from "./ui/web";
import { detectCloud } from "./lib/auth";
import { has } from "./lib/cloud";
import { isWeb } from "./lib/platform";
import { setToken } from "./lib/token";
import type { Screen } from "./bridge/types";
import { AppRouter } from "./router";
import { screenPath, videoPath } from "./routes";
import "./ui/styles.css";

// ?screen=library opens a page directly, for developing in a browser (the pages have addresses of their own now: /library).
const params = new URLSearchParams(window.location.search);
const requested = params.get("screen") as Screen | null;
// ?video=<key> opens a video's clips (/videos/<key>).
const video = params.get("video");
const open = video ? videoPath({ key: video, jobId: null }) : requested ? screenPath(requested) : undefined;

// A page opened as /?token=… gets its cookie from the server; the token is also kept for this tab's requests, and taken out of the address.
const opened = params.get("token");
if (opened) {
  setToken(opened);
  params.delete("token");
  window.history.replaceState(null, "", `${window.location.pathname}${params.toString() ? `?${params}` : ""}${window.location.hash}`);
}

void (async () => {
  const bridge = await detectBridge();
  // The web build asks the gateway who is signed in; a self-hosted server has no /auth and the page goes on as it always did.
  if (isWeb()) await detectCloud();
  // Errors nobody caught go to the debug log, which is how they are found later.
  installWindowLogging(bridge);

  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <BridgeProvider bridge={bridge}>
        <ErrorBoundary>
          <AppRouter>
            <CloudGate>
              <TokenGate>
                <App open={open} />
              </TokenGate>
              {isWeb() && has("localPaths") ? <PathDialog /> : null}
            </CloudGate>
          </AppRouter>
        </ErrorBoundary>
      </BridgeProvider>
    </StrictMode>,
  );
})();
