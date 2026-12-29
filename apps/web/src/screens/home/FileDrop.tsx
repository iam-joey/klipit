import { useState } from "react";
import type { Problem } from "../../bridge/types";
import { useBridge, useSubscription } from "../../context";
import { isWeb } from "../../lib/platform";
import { toProblem } from "../../lib/problem";
import { Button } from "../../ui";
import { UploadProgress } from "../../ui/web";

/** The area to drop a video file on, with a button for choosing one instead. Both give the file's full path. */
export function FileDrop({ onFile, onProblem, label = "Drop a video file here" }: { onFile: (path: string) => void; onProblem?: (problem: Problem) => void; label?: string }) {
  const bridge = useBridge();
  const [over, setOver] = useState(false);

  // The real window tells the app the path of a dropped file; the web app uploads the dropped file and gives the path it has on the server; the mock-up page only highlights.
  useSubscription(bridge.onFileDrop, (path) => {
    setOver(false);
    onFile(path);
  });

  async function choose() {
    try {
      const path = await bridge.chooseFile();
      if (path) onFile(path);
    } catch (thrown) {
      onProblem?.(toProblem(thrown));
    }
  }

  return (
    <>
      <div className={`drop ${over ? "over" : ""}`} onDragOver={(event) => (event.preventDefault(), setOver(true))} onDragLeave={() => setOver(false)} onDrop={(event) => (event.preventDefault(), setOver(false))}>
        <span>{label}, or</span>
        <Button onClick={() => void choose()}>Choose a file…</Button>
      </div>
      {isWeb() ? <UploadProgress /> : null}
    </>
  );
}
