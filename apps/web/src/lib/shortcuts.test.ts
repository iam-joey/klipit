import { renderHook } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { RESERVED, SHORTCUTS, keyName, matchShortcut, shortcutsFor, useShortcuts, type Key, type Screen } from "./shortcuts";
import catalog from "../../../../crates/engine/src/studio/catalog.json";
import { neighbour } from "./results";
import { cardOf } from "../screens/results/playback";

const press = (key: string, extra: Partial<Parameters<typeof matchShortcut>[0]> = {}, screen: Screen = "clips", target: EventTarget | null = document.body) =>
  matchShortcut({ key, shiftKey: false, metaKey: false, ctrlKey: false, altKey: false, repeat: false, target, ...extra }, screen, true)?.id ?? null;
const element = (tag: string, attributes: Record<string, string> = {}) => {
  const made = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) made.setAttribute(name, value);
  return made;
};
const sameKey = (a: Key, b: Key) => a.key === b.key && !!a.mod === !!b.mod && !!a.shift === !!b.shift;

describe("the table of shortcuts", () => {
  it("has each shortcut once, and no key does two things on one screen", () => {
    expect(new Set(SHORTCUTS.map((s) => s.id)).size).toBe(SHORTCUTS.length);
    for (const screen of ["clips", "studio", "editor"] as const) {
      const keys = shortcutsFor(screen).flatMap((s) => s.keys);
      for (const [i, key] of keys.entries()) expect(keys.findIndex((other) => sameKey(other, key)), keyName(key)).toBe(i);
    }
  });

  it("takes no key the app menu or the Mac uses with Cmd, and uses Cmd only for the two that act on the style", () => {
    // (The web editor's Undo and Redo are the system's own keys doing the system's own job.)
    const withMod = SHORTCUTS.filter((s) => s.id !== "undo" && s.id !== "redo").flatMap((s) => s.keys.filter((key) => key.mod).map((key) => ({ id: s.id, key })));
    expect(withMod.map((one) => one.id).sort()).toEqual(["applyToClip", "saveAsMine"]);
    for (const { key } of withMod) expect(RESERVED.some((reserved) => sameKey(reserved, key)), keyName(key)).toBe(false);
  });

  it("lists the shortcuts of a screen: the studio's only in the studio", () => {
    expect(shortcutsFor("clips").map((s) => s.id)).toEqual(["play", "back", "forward", "backMore", "forwardMore", "previousClip", "nextClip", "sound", "help"]);
    expect(shortcutsFor("studio").map((s) => s.id)).toContain("section6");
    expect(shortcutsFor("studio").map((s) => s.id)).toContain("close");
  });

  it("names the six steps as the studio's catalog does, in the same order", () => {
    // The steps are the sections the list offers; the cards and the moves are not steps.
    const sections = (catalog as { sections: { number: string; title: string; offered?: boolean }[] }).sections.filter((section) => section.offered !== false);
    expect(sections).toHaveLength(6);
    const listed = SHORTCUTS.filter((s) => s.id.startsWith("section"));
    expect(listed.map((s) => s.label)).toEqual(sections.map((section) => `Go to ${Number(section.number)}. ${section.title}`));
    expect(listed.map((s) => s.keys[0]!.key)).toEqual(sections.map((section) => String(Number(section.number))));
  });

  it("writes keys as the keycaps are", () => {
    expect(SHORTCUTS.find((s) => s.id === "play")!.keys.map(keyName)).toEqual(["Space"]);
    expect(SHORTCUTS.find((s) => s.id === "backMore")!.keys.map(keyName)).toEqual(["Shift ←"]);
    expect(SHORTCUTS.find((s) => s.id === "saveAsMine")!.keys.map(keyName)).toEqual(["⌘ S"]);
    expect(SHORTCUTS.find((s) => s.id === "nextClip")!.keys.map(keyName)).toEqual(["↓", "J"]);
    expect(SHORTCUTS.find((s) => s.id === "previousClip")!.keys.map(keyName)).toEqual(["↑", "K"]);
  });
});

describe("reading a key press", () => {
  it("finds each shortcut by its key", () => {
    expect(press(" ")).toBe("play");
    expect(press("ArrowLeft")).toBe("back");
    expect(press("ArrowRight", { shiftKey: true })).toBe("forwardMore");
    expect(press("ArrowUp")).toBe("previousClip");
    expect(press("k")).toBe("previousClip");
    expect(press("J")).toBe("nextClip");
    expect(press("m")).toBe("sound");
    expect(press("?", { shiftKey: true })).toBe("help");
    expect(press("?")).toBe("help");
  });

  it("knows the studio's keys only in the studio", () => {
    expect(press("3")).toBeNull();
    expect(press("3", {}, "studio")).toBe("section3");
    expect(press("Enter", { metaKey: true }, "studio")).toBe("applyToClip");
    expect(press("s", { metaKey: true }, "studio")).toBe("saveAsMine");
    expect(press("Escape", {}, "studio")).toBe("close");
    expect(press("Escape")).toBeNull();
    expect(press("7", {}, "studio")).toBeNull();
  });

  it("never reads what is typed in a field", () => {
    for (const target of [element("input", { type: "text" }), element("input"), element("textarea"), element("select"), element("div", { contenteditable: "true" })]) {
      const typing = target.tagName === "DIV" ? Object.defineProperty(target, "isContentEditable", { value: true }) : target;
      for (const key of [" ", "j", "m", "?", "ArrowLeft", "3"]) expect(press(key, {}, "studio", typing), `${target.tagName} ${key}`).toBeNull();
      expect(press("s", { metaKey: true }, "studio", typing)).toBeNull();
      expect(press("Escape", {}, "studio", typing)).toBeNull();
    }
  });

  it("leaves a key to the control that has the focus when the control uses it", () => {
    expect(press(" ", {}, "clips", element("button"))).toBeNull();
    expect(press(" ", {}, "clips", element("input", { type: "checkbox" }))).toBeNull();
    expect(press(" ", {}, "clips", element("video"))).toBeNull();
    expect(press("ArrowLeft", {}, "clips", element("input", { type: "range" }))).toBeNull();
    expect(press("ArrowRight", {}, "clips", element("button", { role: "tab" }))).toBeNull();
    expect(press("ArrowDown", {}, "clips", element("video"))).toBeNull();
    // A letter is not used by those: it still works, and so do the arrows on a button.
    expect(press("m", {}, "clips", element("button"))).toBe("sound");
    expect(press("k", {}, "clips", element("video"))).toBe("previousClip");
    expect(press("ArrowDown", {}, "clips", element("button"))).toBe("nextClip");
  });

  it("does not take a key pressed with the Mac's own modifiers, or a held key that is not a repeat", () => {
    expect(press(" ", { metaKey: true })).toBeNull();
    expect(press("m", { metaKey: true })).toBeNull();
    expect(press("1", { metaKey: true }, "studio")).toBeNull();
    expect(press(",", { metaKey: true }, "studio")).toBeNull();
    expect(press("m", { altKey: true })).toBeNull();
    expect(press("m", { ctrlKey: true })).toBeNull();
    expect(press("s", { ctrlKey: true }, "studio")).toBeNull();
    expect(press("k", { shiftKey: true })).toBeNull();
    expect(press("m", { repeat: true })).toBeNull();
    expect(press(" ", { repeat: true })).toBeNull();
    expect(press("ArrowRight", { repeat: true })).toBe("forward");
    expect(press("j", { repeat: true })).toBe("nextClip");
  });
});

describe("moving between clips", () => {
  const ids = ["a", "b", "c"];
  it("goes on and back, stops at the ends, and starts from the first or last when none is current", () => {
    expect(neighbour(ids, "a", 1)).toBe("b");
    expect(neighbour(ids, "c", 1)).toBe("c");
    expect(neighbour(ids, "a", -1)).toBe("a");
    expect(neighbour(ids, "b", -1)).toBe("a");
    expect(neighbour(ids, null, 1)).toBe("a");
    expect(neighbour(ids, "gone", -1)).toBe("c");
    expect(neighbour([], "a", 1)).toBeNull();
  });
});

describe("the clip card on the screen", () => {
  it("is found by its id, whatever characters the id has", () => {
    const card = document.createElement("article");
    card.dataset.clipId = 'a"b\\c-1';
    document.body.append(card);
    expect(cardOf('a"b\\c-1')).toBe(card);
    expect(cardOf("other")).toBeNull();
    card.remove();
  });
});

describe("useShortcuts", () => {
  it("gives the one step handler the seconds of the key: 2 for an arrow, 10 with Shift, back as a negative number", async () => {
    const user = userEvent.setup();
    const step = vi.fn();
    const { unmount } = renderHook(() => useShortcuts("clips", { step }));
    await user.keyboard("{ArrowRight}{ArrowLeft}{Shift>}{ArrowRight}{ArrowLeft}{/Shift}");
    expect(step.mock.calls).toEqual([[2], [-2], [10], [-10]]);
    unmount();
  });

  it("runs the handler of the key, keeps the page from doing its own, and lets a button pressed with the mouse go so that Space still plays", async () => {
    const user = userEvent.setup();
    const play = vi.fn();
    const { unmount } = renderHook(() => useShortcuts("clips", { play }));
    const button = document.createElement("button");
    document.body.append(button);
    await user.click(button);
    expect(document.activeElement).toBe(document.body);
    await user.keyboard(" ");
    expect(play).toHaveBeenCalledTimes(1);
    // A key with no handler is left alone, and a box open over the screen takes every key.
    const event = new KeyboardEvent("keydown", { key: "m", cancelable: true });
    window.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    const box = document.createElement("div");
    box.setAttribute("role", "dialog");
    document.body.append(box);
    await user.keyboard(" ");
    expect(play).toHaveBeenCalledTimes(1);
    box.remove();
    unmount();
    await user.keyboard(" ");
    expect(play).toHaveBeenCalledTimes(1);
    button.remove();
  });
});
