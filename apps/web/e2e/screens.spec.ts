import { api, expect, openResults, test } from "./fixtures";

test("Style Studio opens on a clip and its tiles and preview are drawn from the clip's picture", async ({ signedIn: page }) => {
  await openResults(page);
  await page.getByRole("button", { name: /^Change the style of Test clip/ }).click();
  await expect(page.getByRole("heading", { name: "Style Studio" })).toBeVisible();

  // The clip's own picture is on screen in the preview: a canvas that is not empty and not one flat colour.
  const preview = page.getByRole("img", { name: "The clip with the style you chose" });
  await expect(preview).toBeVisible();
  const flat = (canvas: Element) => {
    const element = canvas as HTMLCanvasElement;
    const pixels = element.getContext("2d")!.getImageData(0, 0, element.width, element.height).data;
    const first = [pixels[0], pixels[1], pixels[2]];
    for (let at = 0; at < pixels.length; at += 4 * 97) if (Math.abs(pixels[at] - first[0]) + Math.abs(pixels[at + 1] - first[1]) + Math.abs(pixels[at + 2] - first[2]) > 30) return false;
    return true;
  };
  await expect.poll(() => preview.evaluate((canvas) => (canvas as HTMLCanvasElement).width > 0), { timeout: 30_000 }).toBe(true);
  await expect.poll(() => preview.evaluate(flat), { timeout: 30_000 }).toBe(false);

  // The tiles: every one that is asked for (those near the window) gets its picture, and none stays blank or comes back failed.
  const tiles = page.locator(".studio-still:not([data-state='none'])");
  await expect.poll(() => page.locator(".studio-still[data-state='ready']").count(), { timeout: 60_000 }).toBeGreaterThan(3);
  await page.waitForTimeout(3000);
  expect(await page.locator(".studio-still[data-state='none']").count(), "tiles with nothing drawn (failed)").toBeLessThanOrEqual(await page.locator(".studio-tile:disabled .studio-still").count());
  const verdicts = await tiles.evaluateAll((boxes) =>
    boxes
      .filter((box) => box.getAttribute("data-state") === "ready")
      .map((box) => {
        const canvas = box.querySelector("canvas") as HTMLCanvasElement | null;
        if (!canvas || canvas.width === 0) return "no canvas";
        const pixels = canvas.getContext("2d")!.getImageData(0, 0, canvas.width, canvas.height).data;
        let bright = 0;
        for (let at = 0; at < pixels.length; at += 4 * 53) if (pixels[at] + pixels[at + 1] + pixels[at + 2] > 60) bright++;
        return bright > 5 ? "drawn" : "black";
      }),
  );
  expect(verdicts.length).toBeGreaterThan(3);
  expect(verdicts.filter((verdict) => verdict !== "drawn"), "blank or black tiles").toEqual([]);
  await page.getByRole("button", { name: "← Back to clips" }).click();
});

test("Settings loads, and the buttons that need a desktop are absent", async ({ signedIn: page }) => {
  await page.getByRole("link", { name: "Settings" }).click();
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  await expect(page.getByText("Export folder")).toBeVisible();
  await expect(page.getByText("Where things are kept")).toBeVisible();
  // There is no app to update and no Mac folder to open: the server is updated and files are downloaded.
  for (const name of [/Show in Finder/i, /Check for updates/i, /Open logs folder/i, /Install update/i, /Show the licence texts/i]) {
    await expect(page.getByRole("button", { name })).toHaveCount(0);
    await expect(page.getByRole("link", { name })).toHaveCount(0);
  }
  await expect(page.getByText("Update the server to update Clipkit.")).toBeVisible();
  // A folder is typed (it is on the server), in a dialog that says so.
  await page.getByRole("button", { name: "Choose…" }).first().click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText("Folder on the server")).toBeVisible();
  await expect(dialog.getByLabel("Folder path")).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
});

test("Posted with no Instagram account shows its empty state", async ({ signedIn: page }) => {
  await page.getByRole("link", { name: "Posted" }).click();
  await expect(page.getByRole("heading", { name: "Posted" })).toBeVisible();
  await expect(page.getByText("Nothing has been posted yet.")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  expect(await api<unknown[]>("instagram_posts", { videoKey: null })).toEqual([]);
});
