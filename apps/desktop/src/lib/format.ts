/** A size in plain words: "574 MB", "1.2 GB". */
export function formatBytes(bytes: number): string {
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  if (bytes >= 1_000) return `${Math.round(bytes / 1_000)} KB`;
  return `${bytes} bytes`;
}

/** A model's download size in the words the Setup screen uses: "about 0.6 GB". */
export function approxSize(mb: number): string {
  return mb >= 500 ? `about ${(mb / 1000).toFixed(1)} GB` : `about ${mb} MB`;
}

export interface Sample {
  at: number;
  done: number;
}

const WINDOW_MS = 10_000;

/** Adds a reading of how much has arrived, keeping only the last few seconds, which is what the speed is judged from. */
export function addSample(samples: Sample[], sample: Sample): Sample[] {
  return [...samples.filter((s) => sample.at - s.at <= WINDOW_MS && s.done <= sample.done), sample];
}

/** Whole minutes left for a download, from its recent speed; null until there is enough to judge by. */
export function minutesLeft(samples: Sample[], done: number, total: number): number | null {
  if (samples.length < 2 || total <= done) return null;
  const first = samples[0];
  const last = samples[samples.length - 1];
  const seconds = (last.at - first.at) / 1000;
  const bytes = last.done - first.done;
  if (seconds < 1 || bytes <= 0) return null;
  return Math.max(1, Math.ceil((total - done) / (bytes / seconds) / 60));
}

/** "About 12 minutes left", "About 1 minute left", "Less than a minute left" (0). */
export function minutesLeftText(minutes: number | null): string {
  if (minutes === null) return "Working out the time left…";
  if (minutes <= 0) return "Less than a minute left";
  return `About ${minutes} ${minutes === 1 ? "minute" : "minutes"} left`;
}

export function percent(done: number, total: number): number {
  return total > 0 ? Math.min(100, Math.floor((done / total) * 100)) : 0;
}

/** The last part of a path, for showing where a file is kept without the whole address. */
export function folderName(path: string): string {
  return path.split("/").filter(Boolean).pop() ?? path;
}

/** A long path with its middle left out ("/Users/you/Mov…/How to get a deeper voice"), so that both where it is and its own name can be read. */
export function shortPath(path: string, most = 56): string {
  if (path.length <= most) return path;
  const head = Math.floor((most - 1) * 0.4);
  return `${path.slice(0, head)}…${path.slice(path.length - (most - 1 - head))}`;
}

/** "Took 12 min", "Took 1 h 5 min", "Took under a minute": how long finding the clips took, in seconds. */
export function tookText(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  if (minutes < 1) return "Took under a minute";
  if (minutes < 60) return `Took ${minutes} min`;
  const rest = minutes % 60;
  return rest === 0 ? `Took ${Math.floor(minutes / 60)} h` : `Took ${Math.floor(minutes / 60)} h ${rest} min`;
}

/** "2nd", "3rd", "4th", "11th", "21st": a place in line. */
export function ordinal(n: number): string {
  const lastTwo = n % 100;
  if (lastTwo >= 11 && lastTwo <= 13) return `${n}th`;
  return `${n}${({ 1: "st", 2: "nd", 3: "rd" } as Record<number, string>)[n % 10] ?? "th"}`;
}
