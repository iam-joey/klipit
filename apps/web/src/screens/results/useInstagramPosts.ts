import { useEffect, useState } from "react";
import type { InstagramPost } from "../../bridge/types";
import { useBridge, useEngineEvents } from "../../context";
import { withPost } from "../../lib/instagram";

/** The posts to Instagram of one video, as the engine has them, kept up to date as each goes a step further. */
export function useInstagramPosts(videoKey: string | null) {
  const bridge = useBridge();
  const [posts, setPosts] = useState<InstagramPost[]>([]);
  useEffect(() => {
    if (!videoKey) return;
    let current = true;
    void bridge.instagramPosts(videoKey).then((found) => current && setPosts(found), () => {});
    return () => {
      current = false;
    };
  }, [bridge, videoKey]);
  useEngineEvents((event) => {
    if (event.type === "instagram" && event.post.video_key === videoKey) setPosts((now) => withPost(now, event.post));
  });
  const changed = (post: InstagramPost) => setPosts((now) => withPost(now, post));
  const forget = (id: string) => setPosts((now) => now.filter((post) => post.id !== id));
  return { posts, changed, forget };
}
