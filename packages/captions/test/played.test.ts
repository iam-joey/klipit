import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { createScene, leadOf, played, type ClipFile } from '../src/index.ts';
import { LEAD_NUMBERS } from '../src/played.ts';
import { captionWords } from '../src/timeline.ts';
import { changed, fixture, root, styles } from './helpers.ts';

interface Case {
  name: string;
  clip: { kept: [number, number][]; recipe: { name: string; best_first?: boolean } | null; best_moment: { start: number; end: number; by: string } | null };
  lead: [number, number] | null;
  why?: string;
}
const shared: { numbers: Record<string, number>; cases: Case[] } = JSON.parse(readFileSync(join(root, 'test/fixtures/lead.json'), 'utf8'));

/** A clip file with the shared case's kept parts, style and moment (the rest of a clip does not enter the rule). */
const of = (one: Case): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    copy.kept = one.clip.kept.map(([start, end]) => ({ start, end }));
    if (one.clip.recipe) copy.recipe = one.clip.recipe;
    else delete copy.recipe;
    if (one.clip.best_moment) copy.best_moment = one.clip.best_moment as ClipFile['best_moment'] & object;
    else delete copy.best_moment;
  });

test('the rule gives what every shared case says, the same as the engine does', () => {
  for (const one of shared.cases) {
    const found = leadOf(of(one));
    if (one.lead === null) assert.equal(found, null, one.name);
    else assert.ok(found && Math.abs(found.start - one.lead[0]) < 1e-9 && Math.abs(found.end - one.lead[1]) < 1e-9, `${one.name}: ${JSON.stringify(found)}`);
  }
  // Every reason for no lead is among the cases, and so is a lead.
  for (const why of ['off', 'no_moment', 'short_clip', 'cut', 'no_room', 'length', 'at_start', 'too_long']) assert.ok(shared.cases.some((one) => one.why === why), why);
  assert.ok(shared.cases.some((one) => one.lead !== null));
});

test('the numbers of the rule are the ones the shared cases (and so the engine) have', () => {
  assert.deepEqual(shared.numbers, { shortest_clip: LEAD_NUMBERS.shortest_clip, plays_from: LEAD_NUMBERS.plays_from, plays_to: LEAD_NUMBERS.plays_to, edge: LEAD_NUMBERS.edge, longest_total: LEAD_NUMBERS.longest_total });
});

/** The podcast clip (121.13 to 175.78) opened with a best moment of 5 seconds at 151.2 (a lead of 6 would take the clip past a minute with it): from where "for" begins, past where "myself" ends. */
const LEAD = { start: 151.2, end: 156.2 };
const opened = (edit: (copy: ClipFile) => void = () => {}): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    copy.recipe = { name: 'studio', best_first: true };
    copy.best_moment = { ...LEAD, by: 'rules' };
    edit(copy);
  });

test('a clip with no lead is played as the very same clip', () => {
  const clip = fixture('podcast');
  assert.equal(played(clip), clip);
  for (const one of [opened((copy) => { copy.recipe!.best_first = false; }), opened((copy) => { delete copy.best_moment; }), opened((copy) => { copy.best_moment = { start: 122, end: 124.4 }; })]) {
    assert.equal(leadOf(one), null);
    assert.equal(played(one), one);
  }
});

test('a clip with no lead has the same scene as before, whatever the new fields say', () => {
  const clip = fixture('podcast');
  const before = createScene(clip, styles);
  for (const same of [opened((copy) => { copy.recipe!.best_first = false; }), changed(clip, (copy) => { copy.best_moment = { ...LEAD }; })]) {
    const scene = createScene(same, styles);
    assert.deepEqual(scene.changes(), before.changes());
    assert.deepEqual(scene.shown, before.shown);
    assert.equal(scene.duration, before.duration);
  }
});

test('a clip with a lead is as much longer as the lead, and what it shows first is the best moment', () => {
  const clip = fixture('podcast');
  const plain = createScene(clip, styles);
  const scene = createScene(opened(), styles);
  const lead = LEAD.end - LEAD.start;
  assert.ok(Math.abs(scene.duration - (plain.duration + lead)) < 1e-9);
  // The first caption is the best moment's first word, where it is in the moment.
  const said = clip.words.filter((word) => word.start >= LEAD.start - 0.02 && word.start < LEAD.end);
  const captions = scene.shown.filter((item) => item.kind === 'caption');
  assert.ok(said.length > 3);
  assert.ok(Math.abs(captions[0]!.start - (said[0]!.start - LEAD.start)) < 0.1 && captions[0]!.words[0] === said[0]!.text, JSON.stringify(captions[0]));
  // Its words are not on after the lead except as the clip says them: the clip's own captions begin at the lead's length.
  assert.ok(captions.some((item) => item.start >= lead - 1e-9 && item.words[0] === clip.words[0]!.text));
  // The clip's words come again at the lead plus their time in the clip.
  const all = captionWords(played(opened()));
  const again = all.filter((word) => word.span === 1);
  const own = captionWords(clip);
  assert.equal(again.length, own.length);
  assert.ok(again.every((word, index) => Math.abs(word.start - (own[index]!.start + lead)) < 1e-9 && word.text === own[index]!.text));
  const first = all.filter((word) => word.span === 0);
  assert.equal(first.length, said.length);
  assert.ok(Math.abs(first[0]!.start - (said[0]!.start - LEAD.start)) < 1e-9 || first[0]!.start === 0);
});

test('the title is on from the first frame and stays as long as it would have, after the lead', () => {
  const lead = LEAD.end - LEAD.start;
  const [one] = createScene(fixture('podcast'), styles).shown.filter((item) => item.kind === 'title');
  const titles = createScene(opened(), styles).shown.filter((item) => item.kind === 'title');
  assert.ok(one);
  // On from the first frame the style puts it there (the same time as on the clip alone), in the lead and then on through the join.
  assert.ok(titles[0]!.start === one.start && titles[0]!.part === 0 && titles[0]!.start < 0.2, 'on at the first frame');
  assert.ok(titles.length === 2 && titles[1]!.start === titles[0]!.end && Math.abs(titles[0]!.end - lead) < 1e-9, 'on through the join');
  assert.ok(Math.abs(Math.max(...titles.map((item) => item.end)) - (one.end + lead)) < 1e-9);
  // A bar stays up for the whole video.
  const bar = createScene(opened((copy) => { copy.recipe!.title = { mode: 'bar' }; }), styles);
  assert.ok(Math.abs(bar.shown.filter((item) => item.kind === 'title').at(-1)!.end - bar.duration) < 1e-9);
});

test('a light leak is not drawn at the join of the lead and the clip', () => {
  const lead = LEAD.end - LEAD.start;
  const leaks = (clip: ClipFile) => createScene(clip, styles).shown.filter((item) => item.kind === 'leak').map((item) => item.start);
  const joined = leaks(opened((copy) => { copy.recipe!.cuts = 'leak'; }));
  assert.ok(joined.length > 0);
  assert.ok(joined.every((at) => Math.abs(at - lead) > 0.3), JSON.stringify(joined));
  // A cut inside the clip still flares, that much later.
  const cut = changed(fixture('podcast'), (copy) => { copy.recipe = { name: 'studio', cuts: 'leak' }; copy.kept = [{ start: 121.13, end: 140 }, { start: 145, end: 175.78 }]; });
  const before = leaks(cut);
  const after = leaks(changed(cut, (copy) => { copy.recipe!.best_first = true; copy.best_moment = { ...LEAD, by: 'rules' }; }));
  assert.ok(before.some((at) => Math.abs(at - (18.87 - 0.07)) < 0.2));
  assert.ok(after.some((at) => Math.abs(at - (18.87 - 0.07 + lead)) < 0.2), JSON.stringify(after));
});

test('a word that a swear was starred in is starred in the lead and in the clip', () => {
  const clip = opened((copy) => {
    const word = copy.words.find((one) => one.start >= LEAD.start + 0.3 && one.start < LEAD.end - 0.3)!;
    word.fix = { change: 'text', text: 'f***' };
  });
  const starred = captionWords(played(clip)).filter((word) => word.text === 'f***');
  assert.deepEqual(starred.map((word) => word.span), [0, 1]);
});

test('the parts, the zooms, the emphasis and the matte follow the lead', () => {
  const lead = LEAD.end - LEAD.start;
  const clip = opened((copy) => {
    copy.zooms = [{ at: 150, zoom: 1.2 }, { at: 160, zoom: 1.4 }];
    copy.effects = [
      { kind: 'emphasis', start: 152, end: 154 },
      { kind: 'emphasis', start: 121.13, end: 123 },
      { kind: 'look', start: 121.13, end: 175.78, params: { name: 'warm' } },
      { kind: 'sticker', start: 130, end: 132, params: { emoji: 'skull' } },
    ];
    copy.matte = { poor: [[1, 2], [40, 43]] };
  });
  const out = played(clip);
  assert.equal(out.lead, lead);
  assert.deepEqual(out.kept[1], clip.kept[0]);
  assert.ok(Math.abs(out.kept[0]!.start - (clip.kept[0]!.start - 10 - lead)) < 1e-9);
  // The part in force at the moment (the one from 141.13) comes first, the clip's parts after, the first of them at the clip's first moment.
  assert.equal(out.parts.length, clip.parts.length + 1);
  assert.equal(out.parts[0]!.start, out.kept[0]!.start);
  assert.equal(out.parts[1]!.start, clip.parts[0]!.start);
  // The close-up at the start of the moment, then the one the clip starts with (none: 1).
  assert.deepEqual(out.zooms!.slice(0, 2).map((entry) => entry.zoom), [1.2, 1]);
  // An effect that starts with the clip starts with the lead; the emphasis over the moment is copied onto it.
  assert.equal(out.effects!.find((effect) => effect.kind === 'look')!.start, out.kept[0]!.start);
  // (A pop of words at the clip's start is not a whole-video effect: it stays where it is.)
  assert.deepEqual(out.effects!.find((effect) => effect.kind === 'emphasis' && effect.end === 123), clip.effects![1]);
  assert.equal(out.effects!.filter((effect) => effect.kind === 'emphasis').length, 3);
  assert.deepEqual(out.effects!.at(-1), clip.effects![3]);
  // The matte: the clip's poor stretches are later by the lead (and a poor stretch is not copied onto the lead unless the moment is in it).
  assert.deepEqual(out.matte!.poor, [[1 + lead, 2 + lead], [40 + lead, 43 + lead]]);
  const inside = played(changed(clip, (copy) => { copy.matte = { poor: [[29, 31]] }; }));
  const at = LEAD.start - clip.kept[0]!.start;
  assert.ok(at > 29 && at < 31, 'the moment is at 30.07 of the clip');
  assert.deepEqual(inside.matte!.poor[0], [0, 31 - at]);
});

test('a clip that is played is not played again', () => {
  const once = played(opened());
  assert.equal(played(once), once);
  assert.ok(Math.abs(createScene(once, styles).duration - createScene(opened(), styles).duration) < 1e-9);
});
