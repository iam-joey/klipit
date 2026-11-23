// One shape for every failure a person can be shown: the same fields as the engine's `Problem`
// (crates/engine/src/problem.rs), so a failure here can be passed on as it is.

export type Code = 'bad_input' | 'bad_file' | 'no_layouts' | 'not_installed' | 'unexpected';

export class Problem extends Error {
  readonly code: Code;
  readonly fix: string | null;
  readonly subject: string | null;
  readonly detail: string | null;

  constructor(code: Code, message: string, extra: { fix?: string; subject?: string; detail?: string } = {}) {
    super(message);
    this.name = 'Problem';
    this.code = code;
    this.fix = extra.fix ?? null;
    this.subject = extra.subject ?? null;
    this.detail = extra.detail ?? null;
  }

  toJSON(): Record<string, string | null> {
    return { code: this.code, message: this.message, fix: this.fix, subject: this.subject, detail: this.detail };
  }

  /** The problem inside any error: one that was not written as a problem becomes `unexpected`. */
  static of(error: unknown): Problem {
    if (error instanceof Problem) return error;
    const text = error instanceof Error ? error.message : String(error);
    return new Problem('unexpected', text);
  }
}
