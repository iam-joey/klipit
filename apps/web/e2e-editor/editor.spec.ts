import { expect, test } from "@playwright/test";
import { drawn, fitsAcross, hearsACut, makeMedia, openEditor as open, signInHome, sourceTime, uploadToResult } from "./shared";

let video = false;

test.beforeAll(({ browserName }) => {
  video = makeMedia(browserName);
});

const openEditor = (page: import("@playwright/test").Page, browser: string) => open(page, browser, video);

test("open a finished clip, cut it, fix a word, undo, and export", async ({ page, browserName }) => {
  const errors = await openEditor(page, browserName);
  const parts = page.getByRole("button", { name: /^Part \d/ });
  await expect(parts).toHaveCount(2);
  const picture = page.getByRole("img", { name: /^The clip/ });
  await expect(picture).toBeVisible();
  if (video) {
    // The video is really drawn: the middle of the picture is no longer black.
    await expect
      .poll(() => picture.evaluate((canvas: HTMLCanvasElement) => canvas.getContext("2d")!.getImageData(canvas.width / 2, canvas.height / 3, 1, 1).data.slice(0, 3).reduce((sum, value) => sum + value, 0)))
      .toBeGreaterThan(30);
  }
  // The captions' own fonts are loaded.
  await expect.poll(() => page.evaluate(() => [...document.fonts].filter((font) => font.status === "loaded").length)).toBeGreaterThan(3);

  // It waits for Play, then moves.
  const time = page.getByText(/of 0:19\.0$/);
  await expect(time).toHaveText("0:00.0 of 0:19.0");
  await page.keyboard.press(" ");
  await expect(time).not.toHaveText("0:00.0 of 0:19.0");
  await page.keyboard.press(" ");

  // The keys: steps, the sound, the list of keys.
  await page.getByRole("button", { name: "Part 1," }).press("Enter");
  await expect(time).toHaveText("0:00.0 of 0:19.0");
  await page.keyboard.press("ArrowRight");
  await expect(time).toHaveText(/^0:02\.0 /);
  // The title and the words are drawn over the picture.
  await expect.poll(() => drawn(page, "canvas.studio-captions")).toBeGreaterThan(1000);
  await page.keyboard.press("Shift+ArrowRight");
  await expect(time).toHaveText(/^0:12\.0 /);
  // (Across the pause that was taken out: 12 seconds of the clip are 22.8 of the source.)
  if (video) await expect.poll(async () => Math.abs((await sourceTime(page)) - 22.8)).toBeLessThan(0.15);
  await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await expect(time).toHaveText(/^0:00\.0 /);
  if (video) {
    await page.keyboard.press("m");
    await expect(page.getByRole("button", { name: "Sound on" })).toBeVisible();
    await page.keyboard.press("m");
  }
  await page.keyboard.press("?");
  await expect(page.getByRole("dialog")).toContainText("Cut in two here");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);

  // A click on the bar goes there, and the video with it; cut in two, delete the second half of the first part.
  const bar = page.locator(".timeline");
  const box = (await bar.boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.25, box.y + 6);
  await expect(time).toHaveText(/^0:0[45]\./);
  if (video) await expect.poll(async () => Math.abs((await sourceTime(page)) - 14.75)).toBeLessThan(0.3);
  await page.keyboard.press("s");
  await expect(parts).toHaveCount(3);
  await page.screenshot({ path: `test-results/editor-media/${browserName}-cut.png` });
  await page.keyboard.press("Delete");
  await expect(parts).toHaveCount(2);

  // Drag the end of the part the player is in.
  await page.mouse.click(box.x + box.width * 0.05, box.y + 6);
  const end = page.getByRole("slider", { name: "End of part 1" });
  const before = Number(await end.getAttribute("aria-valuenow"));
  const handle = (await end.boundingBox())!;
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x - box.width * 0.1, handle.y + handle.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect.poll(async () => Number(await end.getAttribute("aria-valuenow"))).toBeLessThan(before);

  await page.getByRole("button", { name: "Most", exact: true }).dblclick();
  await page.getByLabel('Caption for "Most"').fill("Many");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("button", { name: "Many", exact: true })).toBeVisible();
  await page.keyboard.press("ControlOrMeta+z");
  await expect(page.getByRole("button", { name: "Most", exact: true })).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+z");
  await expect(page.getByRole("button", { name: "Many", exact: true })).toBeVisible();

  // By the words: drag over two of them, cut them with the key, bring them back, and cut harder.
  const word = (name: string) => page.getByRole("button", { name, exact: true });
  await word("two").scrollIntoViewIfNeeded();
  const from = (await word("Do").boundingBox())!;
  const to = (await word("two").boundingBox())!;
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect(page.locator(".word[aria-pressed=true]")).toHaveText(["Do", "two"]);
  await page.screenshot({ path: `test-results/editor-media/${browserName}-words-chosen.png` });
  await page.keyboard.press("Delete");
  await expect(word("Do")).toHaveCount(0);
  const cuts = page.getByRole("group", { name: "Cuts" });
  await cuts.getByRole("listitem").filter({ hasText: "Cut by you" }).getByRole("button", { name: "Bring back" }).click();
  await expect(word("Do")).toBeVisible();
  await page.getByRole("radio", { name: "Cut more" }).check();
  await expect(word("Only")).toHaveCount(0);
  await expect(cuts).toContainText("Repeated take");
  if (video) await hearsACut(page);
  await page.screenshot({ path: `test-results/editor-media/${browserName}-what-was-cut.png`, fullPage: true });
  await page.getByRole("radio", { name: "Normal" }).check();
  await expect(word("Only")).toBeVisible();

  // The AI box (the stand-in's): working, a suggestion shown and discarded, then asked again, applied and undone.
  await page.getByLabel("What should the AI change?").fill("remove the last part");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Working…")).toBeVisible();
  await expect(page.getByText("Suggestion: Removed the last part.")).toBeVisible();
  await expect(parts).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Export video" })).toBeDisabled();
  await page.screenshot({ path: `test-results/editor-media/${browserName}-suggestion.png` });
  await page.getByRole("button", { name: "Discard" }).click();
  await expect(parts).toHaveCount(2);
  await page.getByRole("button", { name: "Ask", exact: true }).click();
  await page.getByRole("button", { name: "Apply" }).click();
  await expect(page.getByText("Applied: Removed the last part.")).toBeVisible();
  await expect(parts).toHaveCount(1);
  await page.getByRole("button", { name: "Undo this" }).click();
  await expect(parts).toHaveCount(2);
  await page.screenshot({ path: `test-results/editor-media/${browserName}-editor.png`, fullPage: true });

  await page.getByRole("button", { name: "Export video" }).click();
  await page.getByRole("button", { name: "Export", exact: true }).click();
  await expect(page).toHaveURL(/\/jobs\//);
  expect(errors).toEqual([]);
});

test.describe("on a tablet held upright", () => {
  test.use({ viewport: { width: 820, height: 1180 }, hasTouch: true });

  test("has everything in one column, with the picture kept in sight", async ({ page, browserName }) => {
    const errors = await openEditor(page, browserName);
    await expect(page.getByRole("button", { name: "Cut in two here" })).toBeVisible();
    await expect(page.getByLabel("What should the AI change?")).toBeAttached();
    expect(await fitsAcross(page)).toBe(true);
    await page.screenshot({ path: `test-results/editor-media/${browserName}-tablet.png` });
    // Scrolled down to the words, the picture is still on the screen.
    await page.getByRole("button", { name: "started." }).scrollIntoViewIfNeeded();
    await expect(page.getByRole("img", { name: /^The clip/ })).toBeInViewport({ ratio: 0.9 });
    await page.getByRole("button", { name: "Most", exact: true }).tap();
    await page.getByRole("button", { name: "Fix word" }).tap();
    await expect(page.getByLabel('Caption for "Most"')).toBeVisible();
    await page.screenshot({ path: `test-results/editor-media/${browserName}-tablet-words.png` });
    expect(errors).toEqual([]);
  });
});

// The sample clip is the source's 10 to 19.4 seconds, then 20.2 to 29.8. Moved, the second part plays first: the video has to go back for the other.
test("parts are moved, and the preview plays them in the new order", async ({ page, browserName }) => {
  const errors = await openEditor(page, browserName);
  const bar = page.locator(".timeline");
  const parts = page.getByRole("button", { name: /^Part \d/ });
  const time = page.getByText(/^\d+:\d\d\.\d of \d+:\d\d\.\d$/);
  await expect(parts.first()).toHaveAccessibleName("Part 1, 9.4 seconds");
  // The second part, dragged to the front.
  const box = (await bar.boundingBox())!;
  await page.mouse.move(box.x + box.width * 0.75, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.1, box.y + box.height / 2, { steps: 8 });
  await expect(page.locator(".timeline-drop")).toBeVisible();
  await page.screenshot({ path: `test-results/editor-media/${browserName}-moving.png` });
  await page.mouse.up();
  await expect(parts.first()).toHaveAccessibleName("Part 1, 9.6 seconds");
  await expect(page.getByRole("status").filter({ hasText: "Saved" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Words of part 1" }).getByRole("button", { name: "Do", exact: true })).toBeVisible();
  // The player went with the part: its start is the start of the video.
  await expect(time).toHaveText(/^0:00\.0 /);
  // The words follow: two seconds in, they are drawn.
  await page.getByRole("button", { name: "Part 1," }).press("Enter");
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => drawn(page, "canvas.studio-captions")).toBeGreaterThan(1000);
  await page.screenshot({ path: `test-results/editor-media/${browserName}-moved.png` });
  await page.keyboard.press("ArrowLeft");
  if (video) {
    await expect.poll(async () => Math.abs((await sourceTime(page)) - 20.2)).toBeLessThan(0.15);
    // Near the end of what now plays first, then play: on to the source's 10 seconds, and the clock goes on.
    await page.getByRole("button", { name: "Part 1," }).press("Enter");
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("ArrowLeft");
    await expect(time).toHaveText(/^0:08\.0 /);
    await expect.poll(async () => Math.abs((await sourceTime(page)) - 28.2)).toBeLessThan(0.15);
    await page.getByRole("button", { name: "Play", exact: true }).click();
    // (-1 while the video is on its way there, so both ends are asked at once.)
    await expect.poll(() => sourceTime(page).then((at) => at > 9.9 && at < 19.4), { intervals: [100] }).toBe(true);
    await expect(time).toHaveText(/^0:(09|1\d)\./);
    await page.getByRole("button", { name: "Pause", exact: true }).click();
    // Past the last part, it starts again from the first.
    await page.getByRole("button", { name: "Part 2," }).press("Enter");
    for (let n = 0; n < 4; n++) await page.keyboard.press("ArrowRight");
    await expect.poll(async () => Math.abs((await sourceTime(page)) - 18)).toBeLessThan(0.15);
    await page.getByRole("button", { name: "Play", exact: true }).click();
    await expect.poll(() => sourceTime(page), { intervals: [100] }).toBeGreaterThan(20.1);
    await expect(time).toHaveText(/^0:0[0-4]\./);
    await page.getByRole("button", { name: "Pause", exact: true }).click();
  }
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(parts.first()).toHaveAccessibleName("Part 1, 9.4 seconds");
  expect(errors).toEqual([]);
});

test("a colour look is chosen from pictures of the clip, over all of it or a part", async ({ page, browserName }) => {
  const errors = await openEditor(page, browserName);
  const tiles = page.getByRole("group", { name: "Colour looks" });
  await tiles.scrollIntoViewIfNeeded();
  await expect(tiles.locator("canvas.skeleton")).toHaveCount(0);
  if (video) {
    // The looks really differ from the plain picture, in the tiles themselves.
    const shot = (name: string) => tiles.getByRole("button", { name }).locator("canvas").screenshot();
    const plain = await shot("None");
    for (const name of ["Black and white", "Teal and orange"]) expect(Buffer.compare(await shot(name), plain), name).not.toBe(0);
  }
  await page.screenshot({ path: `test-results/editor-media/looks-${browserName}.png`, fullPage: true });
  const picture = page.locator("canvas.studio-picture");
  const filter = () => picture.evaluate((one: HTMLElement) => one.style.filter);
  // On a part: from where the player is, for five seconds, and not after.
  await page.getByRole("button", { name: "Part of the video" }).click();
  await tiles.getByRole("button", { name: "Black and white" }).click();
  await expect(page.getByRole("list", { name: "Looks on parts of the video" })).toContainText("0:00.0 to 0:05.0: Black and white");
  await expect.poll(filter).toContain("studio-look-mono");
  await page.getByRole("button", { name: "Part 2," }).press("Enter");
  await expect.poll(filter).toBe("");
  await page.getByRole("button", { name: "Whole video" }).click();
  await tiles.getByRole("button", { name: "Vintage" }).click();
  await expect.poll(filter).toContain("studio-look-vintage");
  await expect(page.getByRole("list", { name: "Looks on parts of the video" })).toHaveCount(0);
  await page.screenshot({ path: `test-results/editor-media/look-on-${browserName}.png` });
  expect(errors).toEqual([]);
});

test("a motion graphic is added over words, drawn on the picture, marked on the bar, moved and all taken off", async ({ page, browserName }) => {
  const errors = await openEditor(page, browserName);
  const marks = page.getByRole("button", { name: /^Motion graphic at/ });
  await expect(marks).toHaveCount(0);
  await page.getByRole("button", { name: "motivation", exact: true }).click();
  await page.getByRole("button", { name: "Add motion" }).click();
  await expect(marks).toHaveCount(1);
  await expect(page.getByRole("combobox", { name: "Show as" })).toBeInViewport();
  await expect.poll(() => drawn(page, "canvas.studio-captions")).toBeGreaterThan(1000);
  await page.screenshot({ path: `test-results/editor-media/motion-${browserName}.png` });
  const ends = page.getByText(/^Ends \d/);
  const was = await ends.textContent();
  await page.getByRole("button", { name: "End later" }).click();
  await expect(ends).not.toHaveText(was!);
  await page.getByRole("combobox", { name: "Show as" }).selectOption("quote");
  await page.getByRole("textbox", { name: "Quote" }).fill("Start before you are ready");
  await page.getByRole("textbox", { name: "Quote" }).blur();
  await expect(page.getByRole("button", { name: /^Motion graphic at .*Start before/ })).toBeVisible();
  await page.screenshot({ path: `test-results/editor-media/motion-quote-${browserName}.png` });
  await page.getByRole("button", { name: "Remove all motion" }).click();
  await expect(marks).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(marks).toHaveCount(1);
  expect(await fitsAcross(page)).toBe(true);
  expect(errors).toEqual([]);
});

test("from Home: a video is uploaded, edited and ready to download or open", async ({ page, browserName }) => {
  const errors = await signInHome(page);
  await uploadToResult(page, (name) => page.screenshot({ path: `test-results/editor-media/${name}-${browserName}.png`, fullPage: true }));
  expect(errors).toEqual([]);
});

// Security review (SECURITY-REVIEW-reorder-phone.md, L1). States what must hold; it fails until fixed.
// Android's on-screen keyboard makes the page itself lower (`interactive-widget=resizes-content`), which is what the change of height here stands for.
test.describe("review: on a tablet held sideways, with a finger", () => {
  test.use({ viewport: { width: 1180, height: 820 }, hasTouch: true });

  test("what is being typed stays when the keyboard opens", async ({ page, browserName }) => {
    await openEditor(page, browserName);
    const box = page.getByLabel("What should the AI change?");
    await box.click();
    await page.keyboard.type("Cut the pauses");
    await page.setViewportSize({ width: 1180, height: 430 });
    // (Time for the layout to be chosen again.)
    await page.waitForTimeout(1000);
    await expect(box).toHaveValue("Cut the pauses", { timeout: 2000 });
    await expect(box).toBeFocused({ timeout: 2000 });
  });
});
