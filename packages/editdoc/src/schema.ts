// A small strict checker of parsed JSON, hand-written because Cloudflare Workers do not allow code to be made at run time. The input is from a browser
// or a model: nothing unknown is let through, every number, string and list has a bound, and a list over its bound is not even read.

export interface Issue {
  /** Where, such as `video.segments.s1.out`. */
  path: string;
  message: string;
}

/** Only the first faults are kept: a hostile document must not make a huge answer. */
const MOST_ISSUES = 30;

export class Issues {
  list: Issue[] = [];
  add(path: string, message: string): void {
    if (this.list.length < MOST_ISSUES) this.list.push({ path: path.slice(0, 200), message });
  }
}

export type Check = (value: unknown, path: string, issues: Issues) => void;

export const isPlainObject = (value: unknown): value is Record<string, unknown> => {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return false;
  const proto = Object.getPrototypeOf(value);
  return proto === Object.prototype || proto === null;
};

export const ID = /^[A-Za-z0-9_-]{1,64}$/;
/** Names that mean something to JavaScript itself. */
const RESERVED = new Set(['__proto__', 'constructor', 'prototype']);
export const isId = (key: string): boolean => ID.test(key) && !RESERVED.has(key);

const join = (path: string, key: string | number) => (path ? `${path}.${key}` : String(key));

export const num =
  (min: number, max: number, whole = false): Check =>
  (value, path, issues) => {
    if (typeof value !== 'number' || !Number.isFinite(value)) issues.add(path, 'must be a number');
    else if (value < min || value > max) issues.add(path, `must be from ${min} to ${max}`);
    else if (whole && !Number.isInteger(value)) issues.add(path, 'must be a whole number');
  };

export const bool: Check = (value, path, issues) => {
  if (typeof value !== 'boolean') issues.add(path, 'must be true or false');
};

/** One line of text (no control characters) of `min` to `max` characters; `blank` allows one of spaces only. */
export const str =
  (max: number, { min = 1, blank = false, pattern }: { min?: number; blank?: boolean; pattern?: RegExp } = {}): Check =>
  (value, path, issues) => {
    if (typeof value !== 'string') issues.add(path, 'must be text');
    else if (value.length > max * 2 || [...value].length > max) issues.add(path, `must be at most ${max} characters`);
    else if (value.length < min || (!blank && min > 0 && value.trim() === '')) issues.add(path, 'must not be empty');
    // (With the `u` flag a surrogate pair is one character, so the last range finds only half of one.)
    else if (/[\u0000-\u001f\u007f-\u009f\u2028\u2029\ud800-\udfff]/u.test(value)) issues.add(path, 'has a character that is not allowed');
    else if (pattern && !pattern.test(value)) issues.add(path, 'is not in the right form');
  };

export const oneOf =
  (...allowed: (string | number)[]): Check =>
  (value, path, issues) => {
    if (!allowed.includes(value as string)) issues.add(path, `must be one of ${allowed.join(', ')}`);
  };

/** An object with these fields and no others. An optional field that is `undefined` is one that is not there. */
export const obj =
  (required: Record<string, Check>, optional: Record<string, Check> = {}): Check =>
  (value, path, issues) => {
    if (!isPlainObject(value)) return issues.add(path, 'must be an object');
    for (const key of Object.keys(value)) {
      if (!Object.hasOwn(required, key) && !Object.hasOwn(optional, key)) issues.add(join(path, key.slice(0, 40)), 'is not a known field');
    }
    for (const [key, check] of Object.entries(required)) {
      if (!Object.hasOwn(value, key) || value[key] === undefined) issues.add(join(path, key), 'is missing');
      else check(value[key], join(path, key), issues);
    }
    for (const [key, check] of Object.entries(optional)) {
      if (Object.hasOwn(value, key) && value[key] !== undefined) check(value[key], join(path, key), issues);
    }
  };

/** An object of items by id. */
export const map =
  (item: Check, max: number, min = 0): Check =>
  (value, path, issues) => {
    if (!isPlainObject(value)) return issues.add(path, 'must be an object');
    const keys = Object.keys(value);
    if (keys.length > max) return issues.add(path, `must have at most ${max} entries`);
    if (keys.length < min) return issues.add(path, `must have at least ${min} entry`);
    for (const key of keys) {
      if (!isId(key)) issues.add(path, `"${key.slice(0, 40)}" is not an id`);
      else item(value[key], join(path, key), issues);
    }
  };

export const arr =
  (item: Check, max: number, min = 0): Check =>
  (value, path, issues) => {
    if (!Array.isArray(value)) return issues.add(path, 'must be a list');
    if (value.length > max) return issues.add(path, `must have at most ${max} items`);
    if (value.length < min) return issues.add(path, `must have at least ${min} item`);
    // (By number: a list with holes has items that are not there.)
    for (let index = 0; index < value.length; index++) item(value[index], join(path, index), issues);
  };
