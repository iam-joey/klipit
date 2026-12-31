// What the Cloud website talks to: the API client and the few build settings. One place to choose between the real API and the in-page mock
// (`?mock`, development only: the mock is not part of a production build).

import { createContext, useContext, type ReactNode } from "react";
import { createCloudApi, type CloudApi } from "../bridge/cloudApi";
import { xhrTransport, type PartTransport } from "../bridge/cloudUpload";

export interface Services {
  api: CloudApi;
  /** How an upload's parts are sent. */
  transport: PartTransport;
  /** How often a running job is asked about. */
  pollMs: number;
  /** null: no bot check in this build (see Turnstile.tsx). */
  turnstileSiteKey: string | null;
  /** Called when the API says the session has ended. Returns what stops listening. */
  onSignedOut(listener: () => void): () => void;
}

export function createServices(overrides: { fetch?: typeof fetch; transport?: PartTransport; pollMs?: number } = {}): Services {
  const listeners = new Set<() => void>();
  return {
    transport: overrides.transport ?? xhrTransport,
    pollMs: overrides.pollMs ?? 2000,
    api: createCloudApi({ baseUrl: import.meta.env.VITE_API_BASE ?? "", fetch: overrides.fetch, onSignedOut: () => listeners.forEach((listener) => listener()) }),
    turnstileSiteKey: import.meta.env.VITE_TURNSTILE_SITEKEY || null,
    onSignedOut: (listener) => (listeners.add(listener), () => void listeners.delete(listener)),
  };
}

export async function detectServices(): Promise<Services> {
  if (import.meta.env.DEV && new URLSearchParams(window.location.search).has("mock")) {
    const { createMockCloud, MOCK_INVITE, MOCK_USER } = await import("../bridge/cloudMock");
    const { mockTransport } = await import("../bridge/cloudMockTransport");
    const mock = createMockCloud();
    console.info(`Mock API. Account ${MOCK_USER.email} / ${MOCK_USER.password}; invite ${MOCK_INVITE}. Email links are in window.clipkitMail.`);
    Object.assign(window, { clipkitMail: mock.mail });
    return createServices({ fetch: mock.fetch, transport: mockTransport(mock) });
  }
  return createServices();
}

const Context = createContext<Services | null>(null);

export function ServicesProvider({ services, children }: { services: Services; children: ReactNode }) {
  return <Context.Provider value={services}>{children}</Context.Provider>;
}

export function useServices(): Services {
  const services = useContext(Context);
  if (!services) throw new Error("useServices needs a ServicesProvider");
  return services;
}
