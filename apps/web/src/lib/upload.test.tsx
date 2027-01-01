import { act, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { clearUpload, uploadFile } from "./upload";
import { resetToken, setToken } from "./token";
import { UploadProgress } from "../ui/web";

class FakeXhr {
  headers: Record<string, string> = {};
  upload: { onprogress: ((event: { lengthComputable: boolean; loaded: number; total: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  status = 200;
  responseText = "";
  method = "";
  url = "";
  sent: FormData | null = null;
  open(method: string, url: string) {
    this.method = method;
    this.url = url;
  }
  setRequestHeader(name: string, value: string) {
    this.headers[name] = value;
  }
  send(body: FormData) {
    this.sent = body;
  }
}

const file = new File(["abc"], "talk.mp4", { type: "video/mp4" });
beforeEach(() => {
  clearUpload();
  resetToken();
});

describe("upload", () => {
  it("posts the file as field `file`, shows progress, and resolves with the server's path", async () => {
    const xhr = new FakeXhr();
    render(<UploadProgress />);
    const done = uploadFile(file, () => xhr as unknown as XMLHttpRequest);
    expect(xhr.method).toBe("POST");
    expect(xhr.url).toBe("/api/upload");
    expect((xhr.sent as FormData).get("file")).toBe(file);
    await screen.findByText(/Uploading talk.mp4/);
    act(() => xhr.upload.onprogress?.({ lengthComputable: true, loaded: 50, total: 200 }));
    expect(screen.getByRole("progressbar", { name: "Uploading talk.mp4" }).getAttribute("aria-valuenow")).toBe("25");
    xhr.responseText = JSON.stringify({ path: "/data/uploads/talk.mp4" });
    act(() => xhr.onload?.());
    await expect(done).resolves.toBe("/data/uploads/talk.mp4");
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("sends the token, and shows a failure as a problem", async () => {
    setToken("t0k");
    const xhr = new FakeXhr();
    render(<UploadProgress />);
    const done = uploadFile(file, () => xhr as unknown as XMLHttpRequest);
    expect(xhr.headers.Authorization).toBe("Bearer t0k");
    xhr.status = 413;
    act(() => xhr.onload?.());
    await expect(done).rejects.toMatchObject({ code: "upload_failed" });
    expect(await screen.findByText(/too big/)).toBeTruthy();
  });

  it("a dropped connection is a Problem", async () => {
    const xhr = new FakeXhr();
    const done = uploadFile(file, () => xhr as unknown as XMLHttpRequest);
    xhr.onerror?.();
    await expect(done).rejects.toMatchObject({ code: "server_unreachable" });
  });
});

// The picker and the drop go through the same upload.
describe("upload: choosing and dropping", () => {
  it("a file dropped on the page is uploaded and its server path handed on", async () => {
    const { listenForDrops } = await import("./upload");
    const xhr = new FakeXhr();
    vi.stubGlobal("XMLHttpRequest", function () { return xhr; });
    const listener = vi.fn();
    const stop = listenForDrops(listener);
    const event = new Event("drop", { cancelable: true }) as Event & { dataTransfer: unknown };
    event.dataTransfer = { types: ["Files"], files: [file] };
    window.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    xhr.responseText = JSON.stringify({ path: "/data/up/x.mp4" });
    xhr.onload?.();
    await waitFor(() => expect(listener).toHaveBeenCalledWith("/data/up/x.mp4"));
    stop();
    vi.unstubAllGlobals();
  });
});
