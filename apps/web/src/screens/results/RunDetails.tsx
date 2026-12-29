import { useEffect, useState } from "react";
import { useBridge } from "../../context";

/** Small print about how a finished video was made (time, memory, heat), as the engine words it. Nothing when it has none. */
export function RunDetails({ videoKey }: { videoKey: string }) {
  const bridge = useBridge();
  const [lines, setLines] = useState<string[]>([]);

  useEffect(() => {
    let current = true;
    setLines([]);
    bridge.runDetails(videoKey).then((found) => current && setLines(found), () => {});
    return () => {
      current = false;
    };
  }, [bridge, videoKey]);

  if (lines.length === 0) return null;
  return (
    <details className="run-details muted small">
      <summary>Run details</summary>
      <ul style={{ margin: "6px 0 0", paddingLeft: 18 }}>
        {lines.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </details>
  );
}
