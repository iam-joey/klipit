// The Cloud website's entry (`npm run dev:cloud`, `npm run build:cloud`: vite.config.ts puts this in place of ../main.tsx).

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import { CloudApp } from "./CloudApp";
import { ErrorBoundary } from "./ErrorBoundary";
import { detectServices, ServicesProvider } from "./services";
import { SessionProvider } from "./session";
import "../ui/styles.css";
import "./cloud.css";

void detectServices().then((services) =>
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <ErrorBoundary>
        <ServicesProvider services={services}>
          <BrowserRouter>
            <SessionProvider>
              <CloudApp />
            </SessionProvider>
          </BrowserRouter>
        </ServicesProvider>
      </ErrorBoundary>
    </StrictMode>,
  ),
);
