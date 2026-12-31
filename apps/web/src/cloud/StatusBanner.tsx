// A word at the foot of every page while Clipkit is not doing well (`GET /api/health`), so that a slow or refused video is
// not a surprise.

import { useEffect, useState } from "react";
import type { ServiceStatus } from "../bridge/cloudApi";
import { useServices } from "./services";

/** How often an open page asks again. */
const ASK_EVERY_MS = 2 * 60 * 1000;

const WORDS: Record<Exclude<ServiceStatus, "ok">, string> = {
  degraded: "Clipkit is not at its best right now. New videos may take longer or be turned away.",
  down: "Clipkit is having trouble right now. Some things will not work. Please try again in a little while.",
};

export function StatusBanner() {
  const { api } = useServices();
  const [status, setStatus] = useState<ServiceStatus>("ok");
  useEffect(() => {
    let gone = false;
    const ask = () => void api.health().then((found) => gone || setStatus(found));
    ask();
    const timer = setInterval(ask, ASK_EVERY_MS);
    return () => {
      gone = true;
      clearInterval(timer);
    };
  }, [api]);
  if (status === "ok") return null;
  return (
    <div className="notice status-banner" role="status">
      {WORDS[status]}
    </div>
  );
}
