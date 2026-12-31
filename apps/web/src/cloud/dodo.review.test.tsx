// Security review of the payments work (SECURITY-REVIEW-dodo.md). It states what must hold; it fails until L2 is fixed.
import { screen, waitFor } from "@testing-library/react";
import { render } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { describe, expect, it } from "vitest";
import { createMockCloud, MOCK_USER } from "../bridge/cloudMock";
import { mockTransport } from "../bridge/cloudMockTransport";
import { CloudApp } from "./CloudApp";
import { createServices, ServicesProvider } from "./services";
import { SessionProvider } from "./session";

let search = "";
function Address() {
  search = useLocation().search;
  return null;
}

describe("coming back from the payment page", () => {
  it("L2: does not keep the email address Dodo puts on the way back", async () => {
    const mock = createMockCloud({ selling: true });
    const services = createServices({ fetch: mock.fetch, transport: mockTransport(mock), pollMs: 20 });
    await services.api.signin(MOCK_USER.email, MOCK_USER.password);
    // What Dodo appends to `return_url` (developer-resources/checkout-session).
    render(
      <ServicesProvider services={services}>
        <MemoryRouter initialEntries={["/account?checkout=returned&payment_id=pay_1&status=succeeded&email=me%40example.com"]}>
          <SessionProvider>
            <CloudApp />
            <Address />
          </SessionProvider>
        </MemoryRouter>
      </ServicesProvider>,
    );
    await screen.findByRole("status");
    await waitFor(() => expect(search).not.toContain("example.com"));
  });
});
