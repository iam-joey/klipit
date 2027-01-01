import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { Problem, parseStyle } from '../src/index.ts';
import { loadStyles, STYLES_DIR } from '../src/node.ts';
import { root, styles } from './helpers.ts';

test('the styles ship, and the old prototype names are aliases', () => {
  assert.deepEqual(styles.names().sort(), ['big_word', 'bold', 'box', 'clean', 'clean_plain', 'cream_side', 'floating', 'gaming', 'gaming_box', 'gaming_plain', 'giant_caps', 'glow', 'glow_caps', 'glow_phrase', 'glow_slant', 'glow_word', 'minimal', 'neon_phrase', 'neon_word', 'one_word', 'plain', 'red_wall', 'scatter', 'script_accent', 'serif', 'serif_glow', 'small_caps', 'soft', 'soft_yellow', 'speaker_colour', 'stack_glow', 'story', 'thin_beside', 'thin_word', 'tiny_word']);
  assert.equal(styles.get('band_plain').name, 'plain');
  assert.equal(styles.get('bold_keyword').name, 'bold');
  assert.equal(styles.get('gaming_bold').name, 'bold');
});

test('the glow word look is capitals with one glowing word, and an outline so that it reads on a pale shirt', () => {
  const { caption } = styles.get('neon_word');
  assert.equal(caption.case, 'upper');
  assert.deepEqual(caption.glow?.words, 'keyword');
  assert.ok(caption.outline !== null && caption.keyword !== null);
});

test('an unknown style is a plain problem that names the ones there are', () => {
  assert.throws(() => styles.get('house'), (error: unknown) => {
    assert.ok(error instanceof Problem);
    assert.equal(error.code, 'bad_input');
    assert.match(error.fix ?? '', /speaker_colour/);
    return true;
  });
});

test('every font a style uses is bundled with its licence', () => {
  const fonts = JSON.parse(readFileSync(join(root, 'fonts/fonts.json'), 'utf8'));
  for (const name of styles.names()) {
    const style = styles.get(name);
    const used = [style.caption.font, style.title.font, style.caption.keyword?.font, style.caption.tail?.font].filter(Boolean) as string[];
    for (const font of used) assert.ok(font in fonts, `${name} uses ${font}`);
  }
  const licences = readFileSync(join(root, 'fonts/README.md'), 'utf8');
  for (const family of ['Inter', 'Nunito Sans', 'League Gothic', 'Gelasio', 'Great Vibes', 'Barlow Condensed', 'Quicksand', 'Noto Serif']) assert.match(licences, new RegExp(family));
});

test('a style file with a mistake says where, and a new file is a new style', () => {
  const dir = mkdtempSync(join(tmpdir(), 'captions-styles-'));
  const style = JSON.parse(readFileSync(join(STYLES_DIR, 'minimal.json'), 'utf8'));
  writeFileSync(join(dir, 'quiet.json'), JSON.stringify({ ...style, name: 'quiet' }));
  const set = loadStyles(STYLES_DIR, dir, join(dir, 'there-is-no-such-folder'));
  assert.equal(set.get('quiet').caption.font, 'Inter Medium');
  assert.equal(set.names().length, 36);

  writeFileSync(join(dir, 'minimal.json'), JSON.stringify({ ...style, caption: { ...style.caption, size: 30 } }));
  assert.equal(loadStyles(STYLES_DIR, dir).get('minimal').caption.size, 30, 'a file of the same name replaces the built-in one');

  const broken = structuredClone(style);
  broken.caption.words = 'three';
  assert.throws(() => parseStyle(broken, 'broken.json'), (error: unknown) => error instanceof Problem && error.code === 'bad_input' && /broken\.json/.test(error.message) && /caption\.words/.test(error.message));
  const typo = structuredClone(style);
  typo.caption.outlines = null;
  assert.throws(() => parseStyle(typo, 'typo.json'), /caption\.outlines/);
});
