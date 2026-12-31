// The backup key and an opened backup must not land where `git add` could take them.
import { existsSync, realpathSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';

/** `path`, unless its folder is in a git checkout (a home folder that is itself one is left alone). */
export function outsideGit(path) {
  const home = realpathSync(homedir());
  for (let folder = realpathSync(dirname(resolve(path))); folder !== home && folder !== dirname(folder); folder = dirname(folder)) {
    if (existsSync(join(folder, '.git'))) {
      console.error(`${path} is inside a git checkout (${folder}): write it somewhere else, such as your home folder.`);
      process.exit(1);
    }
  }
  return path;
}
