// Calling the engine on Modal (`start_job`, `probe`). While the token is being changed the engine may still know only the
// one before: it is tried too, so that either side can be deployed first.
import { secretIsGood, type Env } from "./env";

/** The engine does not know our token: not a refusal of the video, and it passes once both sides are deployed. */
export const unknownToEngine = (status: number) => status === 401 || status === 403;

export async function callEngine(env: Env, url: string, body: unknown, timeoutMs: number): Promise<Response> {
  const post = (token: string) =>
    fetch(url, {
      method: "POST",
      headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(timeoutMs),
    });
  const response = await post(env.MODAL_START_TOKEN);
  const previous = env.MODAL_START_TOKEN_PREVIOUS;
  if (!unknownToEngine(response.status) || !secretIsGood(previous)) return response;
  await response.body?.cancel();
  return post(previous);
}
