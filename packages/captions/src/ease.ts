// The three small curves the library and the editor's preview share: a clamp, the smooth step (slow, quick, slow) and the cubic ease-out.

/** `value` held between `low` and `high` (0 and 1 when they are not given). */
export const clamp = (value: number, low = 0, high = 1): number => Math.min(high, Math.max(low, value));

/** 0 to 1 slow at both ends: the smooth step of `x` held to 0..1. */
export const smoothstep = (x: number): number => {
  const c = clamp(x);
  return c * c * (3 - 2 * c);
};

/** 0 to 1 quick at first, then slowing down to a stop: `1 - (1 - x)^3`. */
export const easeOutCubic = (x: number): number => 1 - (1 - x) ** 3;
