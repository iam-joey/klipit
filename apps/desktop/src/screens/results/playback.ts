/** The preview video of a clip's card, when it has one: the keyboard shortcuts act on it like its own controls do. */
export function videoOf(id: string): HTMLVideoElement | null {
  const card = [...document.querySelectorAll<HTMLElement>("[data-clip-id]")].find((one) => one.dataset.clipId === id);
  return card?.querySelector("video") ?? null;
}

/** Plays the clip, or pauses it when it plays. Starting one stops any other, so that two never talk at once. */
export function togglePlay(id: string) {
  const video = videoOf(id);
  if (!video) return;
  if (!video.paused) return video.pause();
  for (const other of document.querySelectorAll("[data-clip-id] video")) if (other !== video) (other as HTMLVideoElement).pause();
  void video.play().catch(() => {});
}

/** Moves the clip's playing position back (negative) or forward, staying inside it. */
export function stepBy(id: string, seconds: number) {
  const video = videoOf(id);
  if (!video) return;
  const end = Number.isFinite(video.duration) ? video.duration : Infinity;
  video.currentTime = Math.min(Math.max(0, video.currentTime + seconds), end);
}

export function toggleSound(id: string) {
  const video = videoOf(id);
  if (video) video.muted = !video.muted;
}

/** Which clip comes `by` places after `id` in `ids` (stopping at the ends), or null when there are none. */
export function neighbour(ids: string[], id: string | null, by: number): string | null {
  if (ids.length === 0) return null;
  const at = id === null ? -1 : ids.indexOf(id);
  return ids[Math.min(ids.length - 1, Math.max(0, (at === -1 ? (by > 0 ? -1 : ids.length) : at) + by))] ?? null;
}
