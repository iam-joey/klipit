// A note from the browser when a video is ready and its tab is behind others. The browser is asked for leave once, when the person
// starts their first job; the job's page has a button for a browser that takes the question only from a press (Safari).

const ASKED = "clipkit.askedToNotify";

/** Android's browsers have `Notification` and take none from a page. */
const able = (): boolean => typeof window !== "undefined" && "Notification" in window && !/Android/i.test(navigator.userAgent);
export const canNotify = (): boolean => able() && Notification.permission === "granted";
export const mayAsk = (): boolean => able() && Notification.permission === "default";

export async function askToNotify(): Promise<void> {
  try {
    if (mayAsk()) await Notification.requestPermission();
  } catch {
    // Refused without a press: the button is there.
  }
}

/** When a job is started: the first time only. */
export function askToNotifyOnce(): void {
  try {
    if (localStorage.getItem(ASKED)) return;
    localStorage.setItem(ASKED, "1");
  } catch {
    return;
  }
  void askToNotify();
}

/** Says it, if the tab is out of sight and the browser lets us. Pressing it brings the tab forward. */
export function notify(title: string, tag: string): void {
  if (!canNotify() || document.visibilityState !== "hidden") return;
  try {
    const note = new Notification(title, { tag });
    note.onclick = () => {
      window.focus();
      note.close();
    };
  } catch {
    // Some browsers take notes only from a service worker.
  }
}
