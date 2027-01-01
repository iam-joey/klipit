// The whole editor on a phone: Playwright's iPhone SE, iPhone 14 (Safari's engine) and Pixel 7 (Chromium), with the stand-in API. Every tool is used by
// touch. The gestures of two fingers and of a held finger can only be made in Chromium (its debugging protocol), so they are tried on the Pixel.

import { expect, test, type CDPSession, type Page } from "@playwright/test";
import { fitsAcross, makeMedia, openEditor, signInHome, sourceTime, uploadToResult, hearsACut } from "./shared";

let video = false;

test.beforeAll(({ browserName }) => {
  video = makeMedia(browserName);
});

const tab = (page: Page, name: string) => page.getByRole("tab", { name });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const saved = (page: Page) => expect(page.getByRole("status").filter({ hasText: /^Saved$/ })).toBeVisible();
const clockText = (page: Page) => page.getByText(/^\d+:\d\d\.\d of \d+:\d\d\.\d$/);
const order = (page: Page) => page.getByRole("button", { name: /^Part \d/ }).evaluateAll((all) => all.map((one) => one.getAttribute("aria-label")));

/** What can be touched in the editor now and is too small for a finger. */
const small = (page: Page) =>
  page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>('.editor-phone button, .editor-phone a.btn, .editor-phone select, .editor-phone textarea, .editor-phone input[type="range"], .editor-phone input[type="file"], .strength-one, .timeline-handle')]
      .filter((one) => one.checkVisibility() && !one.classList.contains("sheet-handle") && !one.classList.contains("timeline-label"))
      .map((one) => ({ what: one.getAttribute("aria-label") ?? one.textContent, ...one.getBoundingClientRect().toJSON() }))
      // The handles are narrow and tall: a finger finds them by their height.
      .filter((box) => box.height < 39.5 || box.width < 23.5)
      .map((box) => `${box.what} ${Math.round(box.width)}x${Math.round(box.height)}`),
  );

/** Buttons of the editor squeezed narrower than their own words, which are then written over each other. */
const squeezed = (page: Page) =>
  page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>(".editor-phone button.btn")]
      .filter((one) => one.checkVisibility() && one.scrollWidth > one.clientWidth + 1)
      .map((one) => one.textContent),
  );

/** The screen is all there: nothing sticks out, the picture is in sight, the tabs are at the bottom. */
async function wellLaidOut(page: Page): Promise<void> {
  expect(await fitsAcross(page)).toBe(true);
  const { width, height } = page.viewportSize()!;
  const stage = (await page.locator(".studio-stage").boundingBox())!;
  expect(stage.height).toBeGreaterThan(120);
  expect(stage.x).toBeGreaterThanOrEqual(0);
  expect(stage.x + stage.width).toBeLessThanOrEqual(width);
  const tabs = (await page.getByRole("tablist").boundingBox())!;
  expect(Math.round(tabs.y + tabs.height)).toBeLessThanOrEqual(height);
  for (const name of ["Undo", "Redo", "Export video"]) {
    const box = (await button(page, name).boundingBox())!;
    expect(box.x + box.width, name).toBeLessThanOrEqual(width);
  }
  expect(await small(page)).toEqual([]);
  expect(await squeezed(page)).toEqual([]);
}

test("from Home: a video is uploaded, edited and ready, by touch", async ({ page }, info) => {
  const errors = await signInHome(page);
  await uploadToResult(page, (name) => page.screenshot({ path: `test-results/editor-media/phone-${info.project.name.replaceAll(" ", "-")}-${name}.png`, fullPage: true }));
  // What was taken out is said above the video; the way to check it opens the editor at the cuts.
  await expect(page.getByText(/^Removed .* Saved \d+:\d\d\.$/)).toBeVisible();
  await page.screenshot({ path: `test-results/editor-media/phone-${info.project.name.replaceAll(" ", "-")}-result-cuts.png` });
  await page.getByRole("link", { name: "Check the cuts" }).tap();
  await expect(page.getByRole("heading", { name: "Edit clip 1" })).toBeVisible({ timeout: 60_000 });
  await expect(page.getByRole("tab", { name: "Cuts" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("button", { name: /^Hear it/ }).first()).toBeInViewport();
  await page.screenshot({ path: `test-results/editor-media/phone-${info.project.name.replaceAll(" ", "-")}-checking.png` });
  expect(await fitsAcross(page)).toBe(true);
  expect(errors).toEqual([]);
});

test("every tool, by touch", async ({ page, browserName }, info) => {
  const shot = (name: string) => page.screenshot({ path: `test-results/editor-media/phone-${info.project.name.replaceAll(" ", "-")}-${name}.png` });
  const errors = await openEditor(page, browserName, video);
  await expect(page.getByRole("tab")).toHaveText(["Trim", "Words", "Motion", "Cuts", "Style", "B-roll", "Hooks", "Ask AI"]);
  await wellLaidOut(page);
  await shot("trim");
  // Every button of the first tool is there without scrolling the panel.
  for (const name of ["Cut in two here", "Start part here", "End part here", "Move earlier", "Move later", "Delete part"]) await expect(button(page, name)).toBeInViewport({ ratio: 1 });

  // Trim: a tap on the bar goes there; the part the player is in is cut in two and moved, and the video plays in that order.
  await expect(clockText(page)).toHaveText("0:00.0 of 0:19.0");
  const bar = page.locator(".timeline");
  let box = (await bar.boundingBox())!;
  await page.touchscreen.tap(box.x + box.width * 0.25, box.y + box.height / 2);
  await expect(clockText(page)).toHaveText(/^0:0[45]\./);
  await button(page, "Move later").tap();
  await expect.poll(() => order(page)).toEqual(["Part 1, 9.6 seconds", "Part 2, 9.4 seconds"]);
  await saved(page);
  await expect(clockText(page)).toHaveText(/^0:09\.6 /);
  if (video) await expect.poll(async () => Math.abs((await sourceTime(page)) - 10)).toBeLessThan(0.15);
  await button(page, "Move earlier").tap();
  await expect.poll(() => order(page)).toEqual(["Part 1, 9.4 seconds", "Part 2, 9.6 seconds"]);
  await button(page, "Play").tap();
  await expect(clockText(page)).not.toHaveText(/^0:00\.0 /);
  await button(page, "Pause").tap();
  await bar.scrollIntoViewIfNeeded();
  box = (await bar.boundingBox())!;
  await page.touchscreen.tap(box.x + box.width * 0.25, box.y + box.height / 2);
  await expect(clockText(page)).toHaveText(/^0:0[45]\./);
  await button(page, "Cut in two here").tap();
  await expect.poll(async () => (await order(page)).length).toBe(3);
  await button(page, "Delete part").tap();
  await expect.poll(async () => (await order(page)).length).toBe(2);
  await button(page, "Undo").tap();
  await expect.poll(async () => (await order(page)).length).toBe(3);
  await button(page, "Undo").tap();
  await expect.poll(async () => (await order(page)).length).toBe(2);

  // Zoomed with the buttons, the bar is longer than the screen and scrolls; the page does not.
  const wide = (await bar.boundingBox())!.width;
  await button(page, "Zoom in").tap();
  await button(page, "Zoom in").tap();
  expect((await bar.boundingBox())!.width).toBeGreaterThan(wide * 2);
  expect(await fitsAcross(page)).toBe(true);
  await button(page, "Zoom out").tap();
  await button(page, "Zoom out").tap();

  // Words: one is chosen with a tap, cut, and brought back from the list of what was cut; another is spelled anew.
  await tab(page, "Words").tap();
  await wellLaidOut(page);
  await button(page, "Most").tap();
  await shot("words");
  await wellLaidOut(page);
  await button(page, "Cut from video").tap();
  await expect(button(page, "Most")).toHaveCount(0);
  await tab(page, "Cuts").tap();
  await wellLaidOut(page);
  await shot("cuts");
  const mine = page.getByRole("group", { name: "Cuts" }).getByRole("listitem").filter({ hasText: "Cut by you" });
  await mine.getByRole("button", { name: "Bring back" }).tap();
  await expect(mine.getByRole("button", { name: "Cut again" })).toBeVisible();
  await page.getByRole("radio", { name: "Cut more" }).tap();
  await expect(page.getByRole("radio", { name: "Cut more" })).toBeChecked();
  await saved(page);
  await wellLaidOut(page);
  expect(await small(page)).toEqual([]);
  if (video) await hearsACut(page);
  await shot("cuts-more");
  await tab(page, "Words").tap();
  await button(page, "Most").tap();
  await button(page, "Fix word").tap();
  await page.getByLabel('Caption for "Most"').fill("Many");
  await button(page, "Save").tap();
  await expect(button(page, "Many")).toBeVisible();

  // Motion graphics: added over a chosen word, changed, moved, marked on the bar, tapped there, and all taken off.
  await button(page, "Many").tap();
  await button(page, "Add motion").tap();
  await expect(tab(page, "Motion")).toHaveAttribute("aria-selected", "true");
  const kind = page.getByRole("combobox", { name: "Show as" });
  await expect(kind).toBeInViewport();
  await saved(page);
  await wellLaidOut(page);
  await shot("motion");
  const ends = page.getByText(/^Ends \d/);
  const was = await ends.textContent();
  await button(page, "End later").tap();
  await expect(ends).not.toHaveText(was!);
  await kind.selectOption("quote");
  await expect(page.getByRole("textbox", { name: "Quote" })).toBeVisible();
  await saved(page);
  await tab(page, "Trim").tap();
  const mark = page.getByRole("button", { name: /^Motion graphic at/ });
  await expect(mark).toHaveCount(1);
  await wellLaidOut(page);
  await shot("marks");
  // The bar's marks take no button of the first tool out of sight.
  for (const name of ["Cut in two here", "Start part here", "End part here", "Move earlier", "Move later", "Delete part"]) await expect(button(page, name)).toBeInViewport({ ratio: 1 });
  await mark.tap();
  await expect(tab(page, "Motion")).toHaveAttribute("aria-selected", "true");
  await expect(kind).toBeInViewport();
  await wellLaidOut(page);
  await button(page, "Remove all motion").tap();
  await expect(mark).toHaveCount(0);
  await saved(page);

  // The panel is pulled taller, and back.
  await button(page, "Make the panel bigger").tap();
  await expect(button(page, "Make the panel smaller")).toBeVisible();
  await button(page, "Make the panel smaller").tap();

  // Style: captions, their look, and the title.
  await tab(page, "Style").tap();
  await wellLaidOut(page);
  await shot("style");
  const look = page.getByRole("combobox", { name: "Caption style" });
  const other = (await look.locator("option").nth(1).getAttribute("value"))!;
  await look.selectOption(other);
  await saved(page);
  await page.getByRole("textbox", { name: "Title" }).fill("Made on a phone");
  await page.getByRole("heading", { name: "Captions and title" }).tap();
  await page.getByRole("textbox", { name: "Title" }).blur();
  await saved(page);
  await expect(button(page, "Start over")).toBeVisible();

  // The colour look: each tile is the clip's own picture; one is tapped, made softer, and put on a part only.
  const tiles = page.getByRole("group", { name: "Colour looks" });
  await tiles.scrollIntoViewIfNeeded();
  await expect(tiles.getByRole("button")).toHaveCount(8);
  await expect(tiles.locator("canvas.skeleton")).toHaveCount(0);
  await tiles.getByRole("button", { name: "Black and white" }).tap();
  await expect(tiles.getByRole("button", { name: "Black and white" })).toHaveAttribute("aria-pressed", "true");
  await saved(page);
  const picture = page.locator("canvas.studio-picture");
  await expect.poll(() => picture.evaluate((one: HTMLElement) => one.style.filter)).toContain("studio-look-mono");
  await wellLaidOut(page);
  await shot("colour");
  await page.getByRole("slider", { name: "Strength of the colour look" }).press("ArrowLeft");
  await saved(page);
  await expect.poll(() => picture.evaluate((one: HTMLElement) => one.style.filter)).toContain("studio-look-mono-95");
  await button(page, "Part of the video").tap();
  await tiles.getByRole("button", { name: "Vintage" }).tap();
  await expect(page.getByRole("list", { name: "Looks on parts of the video" })).toContainText("Vintage");
  await saved(page);
  expect(await fitsAcross(page)).toBe(true);

  // The logo: there is none yet, so it is added first, then put on the video and taken off.
  await page.getByRole("link", { name: "Add your logo" }).tap();
  // (Not until the page is there: the editor has a file field of its own, for b-roll.)
  await expect(page.getByRole("heading", { name: "Brand kit" })).toBeVisible();
  await page.getByLabel(/^Picture/).setInputFiles({ name: "logo.png", mimeType: "image/png", buffer: Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==", "base64") });
  await page.getByRole("button", { name: "Upload logo" }).tap();
  await expect(page.getByRole("button", { name: "Remove logo" })).toBeVisible();
  await page.goBack();
  await tab(page, "Style").tap();
  await button(page, "Put logo on video").tap();
  await expect(page.locator("img.studio-insert")).toBeVisible();
  await wellLaidOut(page);
  await shot("logo");
  await page.getByRole("combobox", { name: "Where the logo goes" }).selectOption("bottom_left");
  await saved(page);
  await button(page, "Take logo off").tap();
  await expect(page.locator("img.studio-insert")).toHaveCount(0);

  // B-roll: searched for, added where the player is, and taken off.
  await tab(page, "B-roll").tap();
  await wellLaidOut(page);
  await page.getByRole("searchbox", { name: "Search footage" }).fill("city at night");
  await button(page, "Search").tap();
  const results = page.getByRole("group", { name: "Search results" });
  await results.getByRole("button", { name: "Add to video" }).first().tap();
  const inserts = page.getByRole("list", { name: "B-roll in this clip" });
  await expect(inserts.getByRole("listitem")).toHaveCount(1);
  await saved(page);
  await wellLaidOut(page);
  await shot("broll");
  await inserts.getByRole("button", { name: "Remove" }).tap();
  await expect(inserts).toHaveCount(0);
  await saved(page);

  // Hooks and the thumbnail: asked for, and laid out for a finger.
  await tab(page, "Hooks").tap();
  await wellLaidOut(page);
  await button(page, "Suggest hooks and titles").tap();
  await expect(page.getByRole("list", { name: "Opening lines" })).toBeVisible();
  await button(page, "Make a thumbnail").tap();
  await wellLaidOut(page);
  await shot("hooks");

  // The AI: asked, looked at, applied.
  await tab(page, "Ask AI").tap();
  await wellLaidOut(page);
  await page.getByRole("textbox", { name: "What should the AI change?" }).fill("captions off");
  await button(page, "Ask").tap();
  await expect(button(page, "Apply")).toBeVisible();
  await shot("ai");
  await button(page, "Apply").tap();
  await expect(page.getByText(/^Applied:/)).toBeVisible();

  // Export.
  await button(page, "Export video").tap();
  await expect(page.getByRole("dialog")).toBeVisible();
  await shot("export");
  await page.getByRole("dialog").getByRole("button", { name: "Export" }).tap();
  await expect(page).toHaveURL(/\/jobs\//);
  expect(errors).toEqual([]);
});

/** Fingers on the screen, as the browser itself feels them (Chromium). */
const fingers = (session: CDPSession) => (type: "touchStart" | "touchMove" | "touchEnd", ...points: [number, number][]) =>
  session.send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });

test("a held finger moves a part, a finger trims, and two fingers zoom", async ({ page, browserName }, info) => {
  test.skip(browserName !== "chromium", "only Chromium can be given raw touches");
  const errors = await openEditor(page, browserName, video);
  const touch = fingers(await page.context().newCDPSession(page));
  const bar = page.locator(".timeline");
  let box = (await bar.boundingBox())!;
  const y = box.y + box.height / 2;

  // Held on the second part, then taken to the front.
  await touch("touchStart", [box.x + box.width * 0.75, y]);
  await expect(page.getByText("Let go where the part should play.")).toBeVisible();
  for (const share of [0.6, 0.4, 0.2, 0.1]) await touch("touchMove", [box.x + box.width * share, y]);
  await expect(page.locator(".timeline-drop")).toBeVisible();
  await page.screenshot({ path: `test-results/editor-media/phone-${info.project.name.replaceAll(" ", "-")}-moving.png` });
  await touch("touchEnd");
  await expect.poll(() => order(page)).toEqual(["Part 1, 9.6 seconds", "Part 2, 9.4 seconds"]);
  await saved(page);

  // A finger drawn along the bar, without waiting, moves the player and no part.
  await touch("touchStart", [box.x + box.width * 0.2, y]);
  for (const share of [0.3, 0.5, 0.75]) await touch("touchMove", [box.x + box.width * share, y]);
  await touch("touchEnd");
  await expect(clockText(page)).toHaveText(/^0:1[34]\./);
  expect(await order(page)).toEqual(["Part 1, 9.6 seconds", "Part 2, 9.4 seconds"]);

  // The end of the part the player is in, dragged shorter.
  const handle = (await page.getByRole("slider", { name: "End of part 2" }).boundingBox())!;
  const [x, middle] = [handle.x + handle.width / 2, handle.y + handle.height / 2];
  await touch("touchStart", [x, middle]);
  for (const by of [20, 40, 60]) await touch("touchMove", [x - by, middle]);
  await touch("touchEnd");
  await expect.poll(async () => (await order(page))[1]).toMatch(/^Part 2, [5-8]\./);

  // Two fingers apart: the bar is longer. Together: it fits again. One of them is on an end of a part, which stays where it is.
  box = (await bar.boundingBox())!;
  const centre = box.x + box.width / 2;
  const lengths = await order(page);
  await touch("touchStart", [centre - 30, y], [centre + 30, y]);
  for (const apart of [60, 90, 120]) await touch("touchMove", [centre - apart, y], [centre + apart, y]);
  await touch("touchEnd");
  await expect.poll(async () => (await bar.boundingBox())!.width).toBeGreaterThan(box.width * 2.5);
  expect(await fitsAcross(page)).toBe(true);
  expect(await order(page)).toEqual(lengths);
  // Zoomed, a finger drawn along scrolls the bar.
  const scrolled = () => page.locator(".timeline-view").evaluate((view) => view.scrollLeft);
  const before = await scrolled();
  await touch("touchStart", [centre + 80, y]);
  for (const by of [40, 80, 120, 160]) await touch("touchMove", [centre + 80 - by, y]);
  await touch("touchEnd");
  await expect.poll(scrolled).toBeGreaterThan(before + 50);
  box = (await page.locator(".timeline-view").boundingBox())!;
  const across = box.x + box.width / 2;
  await touch("touchStart", [across - 130, y], [across + 130, y]);
  for (const apart of [90, 50, 15]) await touch("touchMove", [across - apart, y], [across + apart, y]);
  await touch("touchEnd");
  await expect(button(page, "Zoom out")).toBeDisabled();
  expect(errors).toEqual([]);
});

test("on its side, the picture is beside the tools", async ({ page, browserName }, info) => {
  const { width, height } = page.viewportSize()!;
  await page.setViewportSize({ width: Math.max(width, height), height: Math.min(width, height) });
  const errors = await openEditor(page, browserName, video);
  await expect(page.getByRole("tab")).toHaveCount(8);
  expect(await fitsAcross(page)).toBe(true);
  const stage = (await page.locator(".studio-stage").boundingBox())!;
  const sheet = (await page.locator(".phone-sheet").boundingBox())!;
  expect(stage.x + stage.width).toBeLessThanOrEqual(sheet.x);
  expect(stage.height).toBeGreaterThan(150);
  await page.screenshot({ path: `test-results/editor-media/phone-${info.project.name.replaceAll(" ", "-")}-side.png` });
  expect(errors).toEqual([]);
});
