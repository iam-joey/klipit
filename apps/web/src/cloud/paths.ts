// The addresses of the Cloud website's pages. The API's emails link to `verify` and `reset` with `?token=…`.
export const paths = {
  home: "/",
  job: (id: string) => `/jobs/${encodeURIComponent(id)}`,
  edit: (jobId: string, clip: number) => `/edit/${encodeURIComponent(jobId)}/${clip}`,
  account: "/account",
  templates: "/templates",
  admin: "/admin",
  /** A video from an idea: the idea, then (by its script job) the script. */
  faceless: "/faceless",
  script: (id: string) => `/faceless/${encodeURIComponent(id)}`,
  signin: "/signin",
  signup: "/signup",
  checkEmail: "/check-email",
  verify: "/verify",
  forgot: "/forgot",
  reset: "/reset",
  unsubscribe: "/unsubscribe",
  privacy: "/privacy",
  terms: "/terms",
} as const;
