// For the Cloud website's component tests: the whole app over the mock API, at an address.

import { render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { createMockCloud, MOCK_USER, type MockCloud, type MockOptions } from "../bridge/cloudMock";
import { mockTransport } from "../bridge/cloudMockTransport";
import type { BrandApi } from "./brand/api";
import { createMockBrand } from "./brand/mock";
import { CloudApp } from "./CloudApp";
import type { EditsApi } from "./editor/edits";
import { createMockEdits, type MockEditsOptions } from "./editor/mockEdits";
import { createServices, ServicesProvider, type Services } from "./services";
import { SessionProvider } from "./session";

export async function renderCloud(path = "/", options: MockOptions & { signedIn?: boolean; /** A mock that already has something in it. */ mock?: MockCloud; /** The build has the editor, over its stand-in. */ editor?: MockEditsOptions; /** Changes the stand-in before the screen has it, or answers another in its place. */ edits?: (edits: EditsApi) => EditsApi | void; /** Puts something in the brand kit before the screen asks for it. */ brand?: (brand: BrandApi) => Promise<unknown>; /** Services made by the test itself, over the mock. */ services?: Services } = {}) {
  const mock = options.mock ?? createMockCloud(options);
  const services = options.services ?? createServices({ fetch: mock.fetch, transport: mockTransport(mock), pollMs: 20 });
  services.edits = options.editor ? createMockEdits(services.api, options.editor) : null;
  if (services.edits) services.edits = options.edits?.(services.edits) || services.edits;
  services.brand = options.editor ? createMockBrand() : null;
  if (services.brand) await options.brand?.(services.brand);
  if (options.signedIn) await services.api.signin(MOCK_USER.email, MOCK_USER.password);
  const view = render(
    <ServicesProvider services={services}>
      <MemoryRouter initialEntries={[path]}>
        <SessionProvider>
          <CloudApp />
        </SessionProvider>
      </MemoryRouter>
    </ServicesProvider>,
  );
  return { mock, services, ...view };
}
