import { useEffect, useRef } from "react";
import { Card } from "../../ui";

/** The transcript as it is written. It follows the newest words until the person scrolls up to read. */
export function Transcript({ text }: { text: string }) {
  const box = useRef<HTMLDivElement>(null);
  const following = useRef(true);

  useEffect(() => {
    const element = box.current;
    if (element && following.current) element.scrollTop = element.scrollHeight;
  }, [text]);

  return (
    <Card>
      <div className="stack" style={{ gap: 8 }}>
        <h3>Transcript</h3>
        <div
          ref={box}
          className="transcript"
          aria-label="Transcript"
          onScroll={(event) => {
            const el = event.currentTarget;
            following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
          }}
        >
          {text || <span className="muted">The words appear here as they are written.</span>}
        </div>
      </div>
    </Card>
  );
}
