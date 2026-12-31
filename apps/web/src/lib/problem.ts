import type { Problem } from "../bridge/types";

/** Anything that was thrown, as the one shape of error. Engine problems pass through as they are. */
export function toProblem(thrown: unknown): Problem {
  if (typeof thrown === "object" && thrown !== null && "code" in thrown && "message" in thrown) {
    const p = thrown as Partial<Problem>;
    return {
      code: String(p.code),
      message: String(p.message),
      fix: p.fix ?? null,
      subject: p.subject ?? null,
      detail: p.detail ?? null,
      ...(p.reference && { reference: p.reference }),
    };
  }
  const detail = thrown instanceof Error ? thrown.message : String(thrown);
  return { code: "unexpected", message: "Something went wrong.", fix: "Try again. If it keeps happening, press Send report.", subject: null, detail };
}
