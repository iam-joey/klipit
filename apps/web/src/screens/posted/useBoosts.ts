import { useCallback, useEffect, useState } from "react";
import type { Boost } from "../../bridge/boost";
import type { Problem } from "../../bridge/types";
import { useBridge } from "../../context";
import { toProblem } from "../../lib/problem";

/** The boosts are read again from the saved list this often while the screen is open (the app itself asks Meta at most every 30 minutes). */
const LOOK_AGAIN = 60_000;

export interface BoostApi {
  boosts: Boost[];
  problem: Problem | null;
  /** Takes a boost that just changed (started, paused...) into the list. */
  put: (boost: Boost) => void;
  /** Asks Meta about the boosts that are due (the engine never asks one more than every 30 minutes), then reads the list. */
  refresh: () => Promise<void>;
  fail: (thrown: unknown) => void;
}

/** Every boost of every reel, kept up to date for the Posted screen. */
export function useBoosts(): BoostApi {
  const bridge = useBridge();
  const [boosts, setBoosts] = useState<Boost[]>([]);
  const [problem, setProblem] = useState<Problem | null>(null);
  const fail = useCallback((thrown: unknown) => setProblem(toProblem(thrown)), []);

  const look = useCallback(async () => {
    try {
      setBoosts(await bridge.instagramBoosts());
    } catch (thrown) {
      fail(thrown);
    }
  }, [bridge, fail]);

  useEffect(() => {
    void look();
    const timer = setInterval(() => void look(), LOOK_AGAIN);
    return () => clearInterval(timer);
  }, [look]);

  const put = useCallback((boost: Boost) => setBoosts((have) => (have.some((item) => item.id === boost.id) ? have.map((item) => (item.id === boost.id ? boost : item)) : [...have, boost])), []);

  const refresh = useCallback(async () => {
    try {
      setProblem(null);
      setBoosts(await bridge.instagramBoostRefresh());
    } catch (thrown) {
      fail(thrown);
    }
  }, [bridge, fail]);

  return { boosts, problem, put, refresh, fail };
}
