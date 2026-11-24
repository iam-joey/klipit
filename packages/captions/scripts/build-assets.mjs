// After tsc: puts the fonts and one styles.json (all styles/*.json) next to the browser module in dist/.
import { cpSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const root = join(import.meta.dirname, '..');
mkdirSync(join(root, 'dist'), { recursive: true });
cpSync(join(root, 'fonts'), join(root, 'dist/fonts'), { recursive: true, filter: (from) => !from.includes('licences') });
cpSync(join(root, 'stickers'), join(root, 'dist/stickers'), { recursive: true });
const styles = readdirSync(join(root, 'styles'))
  .filter((file) => file.endsWith('.json'))
  .sort()
  .map((file) => JSON.parse(readFileSync(join(root, 'styles', file), 'utf8')));
writeFileSync(join(root, 'dist/styles.json'), JSON.stringify(styles));
console.log(`dist: ${styles.length} styles, fonts`);
