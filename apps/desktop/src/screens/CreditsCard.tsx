import { creditsText, lineText, useCredits } from "../lib/credits";
import { Card } from "../ui";

const when = (seconds: number) => new Date(seconds * 1000).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });

/** Settings → Credits (Clipkit Cloud only): what is left, and what each of the last 50 changes was. */
export function CreditsCard() {
  const view = useCredits();
  if (!view) return null;
  return (
    <Card>
      <div id="credits" />
      <h3 style={{ marginBottom: 6 }}>Credits</h3>
      <p style={{ marginBottom: 4 }}>
        <strong>{creditsText(Math.max(view.balance, 0))}</strong> left{view.held > 0 ? `, ${creditsText(view.held)} set aside for videos being made` : ""}.
      </p>
      <p className="muted small">
        A job uses credits for the AI, the listening and the clips it makes; one that is not finished when they run out stops and keeps what is done.
        {view.daily_cap !== null ? ` There is a limit of ${creditsText(view.daily_cap)} a day.` : ""}
      </p>
      {view.history.length === 0 ? (
        <p className="muted small">Nothing yet.</p>
      ) : (
        <ul className="credit-history" aria-label="Credit history">
          {view.history.map((line) => (
            <li key={line.id}>
              <span>
                {lineText(line)} <span className="muted small">{when(line.created_at)}</span>
              </span>
              <strong className={line.delta < 0 ? "minus" : undefined}>{line.delta > 0 ? `+${line.delta}` : line.delta}</strong>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
