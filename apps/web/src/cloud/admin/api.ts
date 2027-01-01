// The admin page's questions to the API (apps/api/src/adminWeb.ts). To an account that is not an admin every one of them
// answers 404, as an address that does not exist does.

import type { ApiRequest } from "../../bridge/cloudApi";

export interface Numbers {
  signups: number;
  confirmed: number;
  active: number;
  jobs: { kind: string; made: number; done: number; failed: number }[];
  failures: { code: string; reason: string; whose: string; n: number }[];
  spend: { service: string; what: string; usd: number }[];
  credits: { sold: number; welcome: number; given: number; used: number; refunded: number; received: { currency: string; cents: number; refundedCents: number }[] };
  money: { usedUsd: number; costUsd: number };
}

export interface Overview {
  today: Numbers;
  week: Numbers;
  now: { running: number; waiting: number };
  caps: { spentUsd: number; capUsd: number; userCapUsd: number; newUserCapUsd: number; mails: number; mailCap: number; linkLooks: number; welcomeCap: number };
  margin: number;
  /** Newest first, with masked addresses. */
  signups: { userId: string; email: string; at: number; confirmed: boolean }[];
  failures: { userId: string; email: string; at: number; kind: string; reason: string }[];
}

export interface Person {
  user: { id: string; email: string; createdAt: number; confirmed: boolean; disabled: boolean };
  credits: { balance: number; held: number; owed: number };
  jobs: { id: string; kind: string; status: string; createdAt: number; title: string | null; problem: string | null; charged: number; refunded: number; costUsd: number }[];
  history: { at: number; credits: number; kind: string; why: string | null }[];
  payments: { at: number; credits: number; cents: number; refundedCents: number; currency: string }[];
}

/** `ref` makes a thing happen once however often it is sent. */
export interface Change {
  user: string;
  reason: string;
  ref: string;
}

export interface AdminApi {
  overview(): Promise<Overview>;
  /** `user`: an email address, or the id a list gave. */
  lookup(user: string): Promise<Person>;
  grant(change: Change & { credits: number }): Promise<{ balance: number; already: boolean }>;
  resetUnpaid(change: Change): Promise<{ already: boolean }>;
}

export function createHttpAdmin(request: ApiRequest): AdminApi {
  return {
    overview: async () => (await request("GET", "/api/admin/overview")) as unknown as Overview,
    lookup: async (user) => (await request("POST", "/api/admin/lookup", { user })) as unknown as Person,
    grant: async (change) => (await request("POST", "/api/admin/grant", change)) as unknown as { balance: number; already: boolean },
    resetUnpaid: async (change) => (await request("POST", "/api/admin/unpaid", change)) as unknown as { already: boolean },
  };
}
