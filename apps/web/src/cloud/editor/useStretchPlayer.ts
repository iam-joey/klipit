// Plays stretches of a recording one after another, to judge a cut by ear. The sound is the preview's small video of the source, which holds what was cut
// as well; nothing of it is shown.

import { useCallback, useEffect, useRef, useState } from "react";

/** How often the place is looked at: a browser's own word of it comes too seldom to stop at a cut. */
const LOOK_MS = 20;

export function useStretchPlayer(url: string | null, /** The moment of the source at the file's time zero. */ start: number) {
  /** Made at the first press and never put on the page. */
  const audio = useRef<HTMLAudioElement | null>(null);
  /** What is playing, by the name it was started with. */
  const [playing, setPlaying] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const run = useRef({ n: 0, timer: 0 });

  const stop = useCallback(() => {
    run.current.n += 1;
    window.clearInterval(run.current.timer);
    audio.current?.pause();
    setPlaying(null);
  }, []);
  useEffect(() => stop, [stop]);

  /** `stretches` are in seconds of the source. To be called from the person's press, which browsers ask before a sound. */
  const play = useCallback(
    (name: string, stretches: [number, number][]) => {
      if (!url || !stretches.length) return;
      stop();
      const element = (audio.current ??= new Audio());
      // (A link is signed afresh now and then: the newest is taken when something new is played.)
      if (element.getAttribute("src") !== url) element.src = url;
      const fail = () => {
        stop();
        setFailed(true);
        // (An element keeps its error while its source stays the same: left without one, the next press asks for the file again.)
        element.removeAttribute("src");
      };
      element.onerror = fail;
      const mine = run.current.n;
      const times = stretches.map(([from, to]) => [Math.max(0, from - start), Math.max(0, to - start)] as const);
      let at = 0;
      const go = () => {
        element.currentTime = times[at]![0];
        void element.play()?.catch(() => {
          // (One that was given up for another is not a failure.)
          if (run.current.n === mine) fail();
        });
      };
      setFailed(false);
      setPlaying(name);
      go();
      run.current.timer = window.setInterval(() => {
        if (element.seeking || element.readyState < 1) return;
        const [from, to] = times[at]!;
        // A browser that was not ready to be told where to start is told again.
        if (element.currentTime < from - 0.3) return go();
        if (element.currentTime < to - LOOK_MS / 2000 && !element.ended) return;
        at += 1;
        if (at === times.length) stop();
        else go();
      }, LOOK_MS);
    },
    [url, start, stop],
  );

  return { playing, failed, play, stop };
}
