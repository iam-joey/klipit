import { describe, expect, it, vi } from "vitest";
import { Stills, matteFileOf, type Still, type StillResult } from "./stills";

type Choice = { id: string; bad?: boolean };

/** Stills that draw nothing real: each "drawing" is noted, and the pause between two is let go by hand. */
function setup() {
  const drawn: string[] = [];
  const pauses: (() => void)[] = [];
  const stills = new Stills<Choice>({
    frame: async () => null,
    t: 1,
    inputOf: (choice) => {
      if (choice.bad) throw new Error("cannot be drawn");
      return { clip: { id: choice.id } as never, frameHeight: 1920, behind: null, logoUrl: null };
    },
    keyOf: (choice) => choice.id,
    draw: (input) => {
      drawn.push((input.clip as unknown as Choice).id);
      return { picture: document.createElement("canvas"), ticker: null, words: null, look: null, frameHeight: 1920 } as Still;
    },
    pause: (then) => void pauses.push(then),
  });
  /** Lets the work go on until it next pauses (or ends). */
  const step = async () => {
    pauses.shift()?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
  };
  return { stills, drawn, step };
}

describe("the stills of a clip", () => {
  it("draws one at a time, those in view first, and keeps each by what it shows", async () => {
    const { stills, drawn, step } = setup();
    const got: Record<string, StillResult> = {};
    stills.want({ id: "a" }, 240, false, (still) => (got.a = still));
    stills.want({ id: "b" }, 240, false, (still) => (got.b = still));
    stills.want({ id: "c" }, 240, true, (still) => (got.c = still));
    await step();
    // One is drawn, then the work waits: the one in view, though it was asked for last.
    expect(drawn).toEqual(["c"]);
    await step();
    await step();
    expect(drawn).toEqual(["c", "a", "b"]);
    expect(stills.ready(stills.keyOf({ id: "a" }, 240))).toBe(got.a);
    // The same choice at another width is another still; one that is kept is not drawn again.
    expect(stills.ready(stills.keyOf({ id: "a" }, 360))).toBeUndefined();
  });

  it("tells everyone who asked for the same still, and draws it once", async () => {
    const { stills, drawn, step } = setup();
    const first = vi.fn();
    const second = vi.fn();
    stills.want({ id: "a" }, 240, false, first);
    stills.want({ id: "a" }, 240, true, second);
    await step();
    expect(drawn).toEqual(["a"]);
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).toHaveBeenCalledWith(first.mock.calls[0]![0]);
  });

  it("does not draw a still nobody waits for any more", async () => {
    const { stills, drawn, step } = setup();
    stills.want({ id: "a" }, 240, false, () => {});
    const forget = stills.want({ id: "b" }, 240, false, () => {});
    forget();
    await step();
    await step();
    expect(drawn).toEqual(["a"]);
  });

  it("says a still that cannot be drawn has failed, and goes on to the next", async () => {
    const { stills, drawn, step } = setup();
    const bad = vi.fn();
    stills.want({ id: "a", bad: true }, 240, false, bad);
    stills.want({ id: "b" }, 240, false, () => {});
    await step();
    await step();
    expect(bad).toHaveBeenCalledWith("failed");
    expect(drawn).toEqual(["b"]);
  });

  it("asks for the clip's picture once for each moment, and draws plain when it cannot be had", async () => {
    const asked: number[] = [];
    const frames: unknown[] = [];
    const pauses: (() => void)[] = [];
    const picture = { image: document.createElement("canvas"), width: 1280 };
    const stills = new Stills<Choice>({
      frame: (t) => {
        asked.push(t);
        return t === 1 ? Promise.resolve(picture) : Promise.reject(new Error("no picture"));
      },
      t: 1,
      inputOf: (choice) => ({ clip: { id: choice.id } as never, frameHeight: 1920, behind: null, logoUrl: null }),
      keyOf: (choice) => choice.id,
      draw: (_input, frame) => {
        frames.push(frame);
        return { picture: document.createElement("canvas"), ticker: null, words: null, look: null, frameHeight: 1920 } as Still;
      },
      pause: (then) => void pauses.push(then),
    });
    const step = async () => {
      pauses.shift()?.();
      await new Promise((resolve) => setTimeout(resolve, 0));
    };
    stills.want({ id: "a" }, 240, false, () => {});
    stills.want({ id: "b" }, 240, false, () => {});
    stills.want({ id: "c" }, 240, false, () => {}, 7);
    stills.want({ id: "d" }, 240, false, () => {}, 7);
    for (let i = 0; i < 4; i += 1) await step();
    expect(asked).toEqual([1, 7]);
    expect(frames).toEqual([picture, picture, null, null]);
  });

  it("forgets everything when cleared, and can be asked again", async () => {
    const { stills, drawn, step } = setup();
    const late = vi.fn();
    stills.want({ id: "a" }, 240, false, () => {});
    await step();
    stills.want({ id: "b" }, 240, false, late);
    stills.clear();
    await step();
    expect(late).not.toHaveBeenCalled();
    expect(stills.ready(stills.keyOf({ id: "a" }, 240))).toBeUndefined();
    stills.want({ id: "a" }, 240, false, () => {});
    await step();
    expect(drawn).toEqual(["a", "a"]);
  });
});

describe("the matte of a still's frame", () => {
  it("is beside the frame under the same name, as the engine keeps it", () => {
    expect(matteFileOf("/v/studio-preview/one/frame-12500.jpg")).toBe("/v/studio-preview/one/frame-12500.matte.png");
  });
});
