import { useEffect, type RefObject } from "react";

/** How far the sound may run from the picture before it is put right, in seconds. */
const DRIFT = 0.15;
const MOVES = ["play", "playing", "pause", "waiting", "seeking", "seeked", "timeupdate", "ended"];

/**
 * Keeps an `<audio>` that holds another sound for the same times of the same video (the cleaned voice) in step with it: it plays,
 * waits and jumps with the video. Which of the two is heard is the caller's to say, by muting.
 */
export function useSecondSound(video: RefObject<HTMLVideoElement | null>, audio: RefObject<HTMLAudioElement | null>, url: string | null) {
  useEffect(() => {
    const picture = video.current;
    const sound = audio.current;
    if (!url || !picture || !sound) return;
    const follow = () => {
      // Not while it is still on its way to where it was last sent, unless the picture has jumped again.
      if ((!sound.seeking || picture.seeking) && Math.abs(sound.currentTime - picture.currentTime) > DRIFT) sound.currentTime = picture.currentTime;
      if (picture.paused || picture.seeking || picture.ended || picture.readyState < 3) sound.pause();
      else if (sound.paused) void sound.play()?.catch(() => {});
    };
    MOVES.forEach((name) => picture.addEventListener(name, follow));
    sound.addEventListener("loadeddata", follow);
    follow();
    return () => {
      MOVES.forEach((name) => picture.removeEventListener(name, follow));
      sound.removeEventListener("loadeddata", follow);
      sound.pause();
    };
  }, [video, audio, url]);
}
