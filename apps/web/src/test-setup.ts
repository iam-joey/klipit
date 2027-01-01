import { afterEach } from "vitest";
import { cleanup, configure } from "@testing-library/react";

afterEach(cleanup);

// How long `findBy…` and `waitFor` wait, here for every test. The library's own second is not enough on a busy machine, where a page's code alone can take
// longer to load, and tests then failed at random. A test that passes waits no longer for it; set no shorter one on a single wait.
configure({ asyncUtilTimeout: 15_000 });

// jsdom has no ResizeObserver; the screens that measure themselves only need it not to be missing.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
