import { cloudflareTest, readD1Migrations } from "@cloudflare/vitest-plugin";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [
    cloudflareTest(async () => ({
      wrangler: { configPath: "./wrangler.toml" },
      miniflare: {
        // Made-up values: every outside service is faked (test/fakes.ts).
        bindings: {
          TEST_MIGRATIONS: await readD1Migrations(fileURLToPath(new URL("./migrations", import.meta.url))),
          APP_URL: "https://app.test",
          API_URL: "https://api.test",
          MODAL_START_URL: "https://modal.test/start_job",
          MODAL_PROBE_URL: "https://modal.test/probe",
          R2_S3_ENDPOINT: "https://r2.test",
          RESEND_API_URL: "https://resend.test",
          TURNSTILE_VERIFY_URL: "https://turnstile.test/siteverify",
          R2_ACCESS_KEY_ID: "test-key",
          R2_SECRET_ACCESS_KEY: "test-secret",
          MODAL_START_TOKEN: "test-modal-token-0123456789abcdef",
          ENGINE_EVENTS_SECRET: "test-events-secret-0123456789abcdef",
          SIGNUP_HASH_SECRET: "test-signup-secret-0123456789abcdef",
          DELETION_NOTE_KEY: "test-deletion-note-key-0123456789ab",
          TURNSTILE_SECRET_KEY: "test-turnstile",
          RESEND_API_KEY: "test-resend",
          EDITOR_ENABLED: "true",
          AI_EDIT_ENABLED: "true",
          BROLL_ENABLED: "true",
          FACELESS_ENABLED: "true",
          HOOKS_ENABLED: "true",
        },
      },
    })),
  ],
  test: {
    include: ["test/**/*.test.ts"],
    setupFiles: ["./test/setup.ts"],
    // workerd and scrypt are slow on a busy machine.
    testTimeout: 60_000,
  },
});
