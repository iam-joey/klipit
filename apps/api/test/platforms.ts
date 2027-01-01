// Stand-ins for Google/YouTube, TikTok and Meta: enough of each to connect, upload and publish, and a record of what
// was asked of them. Nothing leaves the machine.

export interface Asked {
  method: string;
  host: string;
  path: string;
  query: URLSearchParams;
  headers: Headers;
  body: Uint8Array;
  /** The body as fields, when it is JSON or a form. */
  fields: Record<string, any>;
}

type Answer = (asked: Asked) => Response | undefined;

export const LONG_ID = "7123456789012345678";

export function makePlatforms() {
  const asked: Asked[] = [];
  const once: { when: string; answer: () => Response }[] = [];
  const state = {
    asked,
    /** What was uploaded, by platform. */
    files: { youtube: new Uint8Array(0), tiktok: new Uint8Array(0), facebook: new Uint8Array(0) },
    youtube: { scope: "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly", processing: "succeeded", upload: "uploaded", resume: 201 as 201 | 308 | 404 },
    tiktok: { privacy: ["PUBLIC_TO_EVERYONE", "SELF_ONLY"], commentOff: false, maxSeconds: 180, status: "PUBLISH_COMPLETE", refreshed: 0 },
    facebook: { publish: "published" },
    /** The next call whose "METHOD host path" contains `when` gets this instead; a thrown error is a lost connection. */
    next(when: string, answer: () => Response) {
      once.push({ when, answer });
    },
    calls: (part: string) => asked.filter((call) => `${call.method} ${call.host}${call.path}`.includes(part)),
    handle: async (request: Request): Promise<Response> => {
      const url = new URL(request.url);
      const body = new Uint8Array(await request.clone().arrayBuffer());
      let fields: Record<string, any> = {};
      const type = request.headers.get("content-type") ?? "";
      if (type.includes("application/json")) fields = JSON.parse(new TextDecoder().decode(body));
      if (type.includes("x-www-form-urlencoded")) fields = Object.fromEntries(new URLSearchParams(new TextDecoder().decode(body)));
      if (type.includes("multipart/form-data")) for (const [name, value] of await request.formData()) fields[name] = typeof value === "string" ? value : "[file]";
      const call: Asked = { method: request.method, host: url.host, path: url.pathname, query: url.searchParams, headers: request.headers, body, fields };
      asked.push(call);
      const at = once.findIndex((one) => `${call.method} ${call.host}${call.path}`.includes(one.when));
      if (at >= 0) return once.splice(at, 1)[0]!.answer();
      const answer = (call.host.endsWith("googleapis.com") ? google : call.host.endsWith("tiktokapis.com") ? tiktok : meta)(call);
      if (!answer) throw new Error(`the fake has no answer for ${call.method} ${call.host}${call.path}`);
      return answer;
    },
  };

  const join = (before: Uint8Array, more: Uint8Array) => {
    const all = new Uint8Array(before.length + more.length);
    all.set(before);
    all.set(more, before.length);
    return all;
  };

  const google: Answer = ({ method, host, path, query, headers, body, fields }) => {
    if (host === "oauth2.googleapis.com") {
      if (path === "/revoke") return new Response("{}");
      const refreshing = fields.grant_type === "refresh_token";
      return Response.json({ access_token: refreshing ? "yt-access-2" : "yt-access-1", refresh_token: refreshing ? undefined : "yt-refresh-1", expires_in: 3600, scope: state.youtube.scope });
    }
    if (path === "/youtube/v3/channels") return Response.json({ items: [{ id: "UCchannel", snippet: { title: "My Channel" } }] });
    if (path === "/upload/youtube/v3/videos" && method === "POST") {
      state.files.youtube = new Uint8Array(0);
      return new Response(null, { headers: { location: "https://www.googleapis.com/upload/youtube/v3/videos?upload_id=session-1" } });
    }
    if (path === "/upload/youtube/v3/videos" && method === "PUT") {
      if (headers.get("content-range")?.startsWith("bytes */")) {
        if (state.youtube.resume === 404) return new Response(null, { status: 404 });
        if (state.youtube.resume === 201) return Response.json({ id: "video-abc1" }, { status: 201 });
        return new Response(null, { status: 308, headers: { range: `bytes=0-${state.files.youtube.length - 1}` } });
      }
      state.files.youtube = join(state.files.youtube, body);
      return Response.json({ id: "video-abc1" }, { status: 201 });
    }
    if (path === "/youtube/v3/videos") {
      return Response.json({ items: [{ id: query.get("id"), status: { uploadStatus: state.youtube.upload }, processingDetails: { processingStatus: state.youtube.processing } }] });
    }
    if (path === "/upload/youtube/v3/thumbnails/set") return Response.json({});
    return undefined;
  };

  const ok = (data: object) => Response.json({ data, error: { code: "ok" } });

  const tiktok: Answer = ({ host, path, body, fields }) => {
    if (path === "/v2/oauth/token/") {
      if (fields.grant_type === "refresh_token") state.tiktok.refreshed++;
      const n = state.tiktok.refreshed + 1;
      return Response.json({ access_token: `tt-access-${n}`, refresh_token: `tt-refresh-${n}`, expires_in: 86400, open_id: "open-1", scope: "user.info.basic,video.publish" });
    }
    if (path === "/v2/oauth/revoke/") return new Response("{}");
    if (path === "/v2/post/publish/creator_info/query/") {
      const { privacy, commentOff, maxSeconds } = state.tiktok;
      return ok({ creator_nickname: "Tik Person", creator_username: "tik.person", privacy_level_options: privacy, comment_disabled: commentOff, duet_disabled: false, stitch_disabled: false, max_video_post_duration_sec: maxSeconds });
    }
    if (path === "/v2/post/publish/video/init/") {
      state.files.tiktok = new Uint8Array(0);
      return ok({ publish_id: "publish-1", upload_url: "https://open-upload.tiktokapis.com/video/?upload_id=1" });
    }
    if (host === "open-upload.tiktokapis.com") {
      state.files.tiktok = join(state.files.tiktok, body);
      return new Response(null, { status: 201 });
    }
    if (path === "/v2/post/publish/status/fetch/") {
      const id = state.tiktok.status === "PUBLISH_COMPLETE" ? `,"publicaly_available_post_id":[${LONG_ID}]` : "";
      return new Response(`{"data":{"status":"${state.tiktok.status}","fail_reason":"duration_check"${id}},"error":{"code":"ok"}}`);
    }
    return undefined;
  };

  const meta: Answer = ({ method, host, path, query, fields, body }) => {
    if (host === "rupload.facebook.com") {
      state.files.facebook = join(state.files.facebook, body);
      return Response.json({ success: true });
    }
    if (path === "/v27.0/oauth/access_token") return Response.json({ access_token: query.get("grant_type") ? "fb-long-user" : "fb-short-user", expires_in: 3600 });
    if (path === "/v27.0/me/accounts") {
      return Response.json({
        data: [
          { id: "111", name: "Podcast Page", access_token: "fb-page-111", tasks: ["CREATE_CONTENT"] },
          { id: "222", name: "Only Moderate", access_token: "fb-page-222", tasks: ["MODERATE"] },
        ],
      });
    }
    if (path === "/v27.0/111/video_reels") {
      if (fields.upload_phase === "start") return Response.json({ video_id: "900", upload_url: "https://rupload.facebook.com/video-upload/v27.0/900" });
      return Response.json({ success: true });
    }
    if (path === "/v27.0/900" && method === "GET") {
      return Response.json({ status: { video_status: "ready", uploading_phase: { status: "in_progress", bytes_transfered: 0 }, publishing_phase: { status: state.facebook.publish === "published" ? "complete" : "not_started", publish_status: state.facebook.publish } } });
    }
    if (path === "/v27.0/900/thumbnails") return Response.json({ success: true });
    if (path === "/v27.0/111") return Response.json({ name: "Podcast Page" });
    return undefined;
  };

  return state;
}
