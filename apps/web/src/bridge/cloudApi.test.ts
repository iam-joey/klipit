import { describe, expect, it, vi } from "vitest";
import { CloudError, createCloudApi, readJob } from "./cloudApi";
import { createMockCloud, MOCK_INVITE, MOCK_USER } from "./cloudMock";

const json = (status: number, body: unknown) => new Response(typeof body === "string" ? body : JSON.stringify(body), { status });

describe("the Cloud API client", () => {
  it("sends the contract's requests, with the cookie", async () => {
    const send = vi.fn(async (_input: string, _init: RequestInit) => json(200, { jobId: "j1", credits: 3, etaSeconds: 60, email: "a@b.co", id: "u" }));
    const api = createCloudApi({ baseUrl: "https://api.test", fetch: send as never });
    const job = { source: { type: "youtube" as const, url: "https://youtu.be/x" }, options: { contentType: "auto" as const, language: "auto" as const, maxClips: 10 } };
    await api.signup({ email: "a@b.co", password: "p", invite: "i", turnstile: "t" });
    await api.verify("tok", "the password");
    await api.signin("a@b.co", "p");
    await api.signout();
    await api.forgot("a@b.co", "t");
    await api.reset("tok", "p2");
    await api.me();
    await api.deleteAccount("p");
    await api.createUpload({ name: "a.mp4", size: 1, type: "video/mp4" });
    await api.refreshUpload("up 1");
    await api.completeUpload("up 1", [{ n: 1, etag: "e" }]);
    await api.abortUpload("up 1");
    await api.estimate(job);
    await api.createJob(job);
    await api.jobs();
    await api.job("j1");
    await api.cancelJob("j1");
    await api.credits();
    expect(send.mock.calls.map(([url, init]) => `${init.method} ${url.replace("https://api.test", "")}`)).toEqual([
      "POST /api/auth/signup", "POST /api/auth/verify", "POST /api/auth/signin", "POST /api/auth/signout", "POST /api/auth/forgot", "POST /api/auth/reset",
      "GET /api/me", "DELETE /api/me", "POST /api/uploads", "GET /api/uploads/up%201", "POST /api/uploads/up%201/complete", "DELETE /api/uploads/up%201",
      "POST /api/jobs/estimate", "POST /api/jobs", "GET /api/jobs", "GET /api/jobs/j1", "DELETE /api/jobs/j1", "GET /api/credits",
    ]);
    expect(send.mock.calls.every(([, init]) => init.credentials === "include")).toBe(true);
    expect(JSON.parse(String(send.mock.calls[10][1].body))).toEqual({ parts: [{ n: 1, etag: "e" }] });
  });

  it("throws the contract's error shape, and says so when a signed-in request is refused", async () => {
    const onSignedOut = vi.fn();
    const answers = [json(402, { code: "no_credits", message: "Not enough credits.", fix: "Try a shorter video." }), json(502, "<html>"), json(401, { code: "not_signed_in", message: "No.", fix: "" }), json(401, { code: "bad_login", message: "Wrong.", fix: "" })];
    const api = createCloudApi({ fetch: (async () => answers.shift()!) as never, onSignedOut });
    await expect(api.credits()).rejects.toMatchObject({ status: 402, code: "no_credits", message: "Not enough credits.", fix: "Try a shorter video." });
    await expect(api.credits()).rejects.toMatchObject({ status: 502, code: "server_error" });
    await expect(api.credits()).rejects.toBeInstanceOf(CloudError);
    expect(onSignedOut).toHaveBeenCalledTimes(1);
    // A wrong password is not an ended session.
    await expect(api.signin("a@b.co", "p")).rejects.toMatchObject({ code: "bad_login" });
    expect(onSignedOut).toHaveBeenCalledTimes(1);
  });

  it("says offline when nothing answers, and nobody for a 401 from /api/me", async () => {
    const down = createCloudApi({ fetch: (async () => { throw new TypeError("failed"); }) as never });
    await expect(down.me()).rejects.toMatchObject({ status: 0, code: "offline" });
    const out = createCloudApi({ fetch: (async () => json(401, {})) as never });
    await expect(out.me()).resolves.toBeNull();
  });

  it("reads a job whatever words it uses, and keeps only clips with links", () => {
    const job = readJob({ status: "cancelled", steps: [{ step: "fetch", status: "done" }], clips: [{ n: 2, previewUrl: "/p", downloadUrl: "https://d" }, { n: 1 }, { n: 3, previewUrl: "/p", downloadUrl: "javascript:alert(1)" }] });
    expect(job.status).toBe("canceled");
    expect(job.steps).toEqual([{ name: "fetch", state: "done" }]);
    expect(job.clips.map((c) => c.n)).toEqual([2]);
    expect(job.queuePosition).toBeNull();
  });
});

describe("the mock API", () => {
  it("goes from sign-up to finished clips", async () => {
    let time = 1_000_000;
    const mock = createMockCloud({ now: () => time, queueMs: 1000, stepMs: 1000 });
    const api = createCloudApi({ fetch: mock.fetch });
    await api.signup({ email: "new@example.com", password: "a long enough one", invite: MOCK_INVITE, turnstile: "t" });
    // Signing up signs nobody in, and signing in waits for the email to be confirmed.
    expect(await api.me()).toBeNull();
    await expect(api.signin("new@example.com", "a long enough one")).rejects.toMatchObject({ status: 401, code: "not_signed_in" });
    await expect(api.verify(mock.mail[0].token, "someone else's guess")).rejects.toMatchObject({ code: "bad_input" });
    await api.verify(mock.mail[0].token, "a long enough one");
    await api.signin("new@example.com", "a long enough one");
    expect((await api.me())?.email).toBe("new@example.com");
    const request = { source: { type: "youtube" as const, url: "https://youtu.be/abc" }, options: { contentType: "auto" as const, language: "auto" as const, maxClips: 10 } };
    expect(await api.estimate(request)).toEqual({ credits: 12, etaSeconds: 180 });
    const { jobId } = await api.createJob(request);
    expect(await api.job(jobId)).toMatchObject({ status: "queued", queuePosition: 2 });
    expect(await api.credits()).toEqual({ balance: 100, held: 12, packs: [], owed: 0 });
    time += 1000 + 3000 + 1500;
    const running = await api.job(jobId);
    expect(running.status).toBe("running");
    expect(running.clips).toHaveLength(1);
    time += 60_000;
    expect(await api.job(jobId)).toMatchObject({ status: "done", clips: [{ n: 1 }, { n: 2 }, { n: 3 }] });
  });

  it("gives the credits back for a canceled job", async () => {
    const mock = createMockCloud();
    const api = createCloudApi({ fetch: mock.fetch });
    await api.signin(MOCK_USER.email, MOCK_USER.password);
    const { jobId } = await api.createJob({ source: { type: "youtube", url: "https://youtu.be/abc" }, options: { contentType: "auto", language: "auto", maxClips: 5 } });
    await api.cancelJob(jobId);
    expect((await api.job(jobId)).status).toBe("canceled");
    expect(await api.credits()).toEqual({ balance: 100, held: 0, packs: [], owed: 0 });
  });
});
