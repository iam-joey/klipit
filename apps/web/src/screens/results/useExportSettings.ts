import { useEffect, useState } from "react";
import type { ExportSongs, Problem } from "../../bridge/types";
import { useBridge } from "../../context";
import { toProblem } from "../../lib/problem";

/**
 * What the export window and the Music switch need from the settings: what the last export had (the window starts from it), whether a music
 * folder is set, and the way to ask for one. Shared by the video page and the clip page.
 */
export function useExportSettings(onProblem: (problem: Problem) => void) {
  const bridge = useBridge();
  const [songs, setSongs] = useState<ExportSongs>("with");
  const [hasMusicFolder, setHasMusicFolder] = useState(true);
  useEffect(() => void bridge.getSettings().then((saved) => { setSongs(saved.export_songs); setHasMusicFolder(saved.music_folder !== null); }, () => {}), [bridge]);
  /** Asks for a folder of songs and keeps it as the music folder; the export window and the Music switch both offer it when none is set. */
  const chooseMusicFolder = () => void (async () => {
    try {
      const chosen = await bridge.chooseFolder(null);
      if (!chosen) return;
      await bridge.saveSettings({ ...(await bridge.getSettings()), music_folder: chosen });
      setHasMusicFolder(true);
    } catch (thrown) {
      onProblem(toProblem(thrown));
    }
  })();
  return { songs, setSongs, hasMusicFolder, chooseMusicFolder };
}
