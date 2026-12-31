// The mock's "R2" for a page that has no server (tests, `?mock`): parts are handed to the mock instead of being sent.

import type { MockCloud } from "./cloudMock";
import { PartError, type PartTransport } from "./cloudUpload";

export const mockTransport =
  (mock: MockCloud): PartTransport =>
  async ({ url, blob, signal, onProgress }) => {
    signal.throwIfAborted();
    const [, id, n] = /parts\/([^/]+)\/(\d+)/.exec(url)!;
    const answer = mock.putPart(id, Number(n), blob.size);
    if ("status" in answer) throw new PartError(answer.status);
    onProgress(blob.size);
    return answer.etag;
  };
