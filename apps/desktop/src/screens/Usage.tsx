import { useEffect, useState } from "react";
import type { Problem, UsageReport } from "../bridge/types";
import { useBridge } from "../context";
import { usageLine } from "../lib/cost";
import { toProblem } from "../lib/problem";
import { Card, ErrorNotice, Setting } from "../ui";

const PERIODS = [
  ["last_24_hours", "Last 24 hours"],
  ["last_7_days", "Last 7 days"],
  ["all_time", "All time"],
] as const;

/** Settings → Usage: what the thinking model has used (tokens) and what that would cost at API prices, split by model. */
export function UsageCard() {
  const bridge = useBridge();
  const [report, setReport] = useState<UsageReport | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  useEffect(() => {
    void bridge.usageReport().then(setReport, (thrown) => setProblem(toProblem(thrown)));
  }, [bridge]);

  return (
    <Card>
      <h3 style={{ marginBottom: 10 }}>Usage</h3>
      <p className="muted small" style={{ marginBottom: 10 }}>
        Your Claude plan covers this when you use Claude Code; this is what it would cost at API prices.
      </p>
      {problem ? <ErrorNotice problem={problem} /> : null}
      {report
        ? PERIODS.map(([key, title]) => {
            const period = report[key];
            return (
              <Setting key={key} title={title} help={period.calls === 0 ? "Nothing yet." : usageLine(period)}>
                {period.by_model.length > 0 ? (
                  <ul className="muted small selectable" style={{ listStyle: "none", margin: 0, padding: 0, textAlign: "right" }}>
                    {period.by_model.map((model) => (
                      <li key={model.model}>
                        <strong>{model.model}</strong>: {usageLine(model)}
                      </li>
                    ))}
                  </ul>
                ) : null}
              </Setting>
            );
          })
        : null}
    </Card>
  );
}
