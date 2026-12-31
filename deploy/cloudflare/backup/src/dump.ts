// The database as SQL that rebuilds it: tables, rows, then indexes and triggers (so that the ledger's triggers do not
// judge rows that are only being put back). Rows are read a page at a time, up to where each table ended when the dump
// began, which is taken for all tables in one transaction: the append-only ledger, events and audit are then exact.

/** Signs-in and one-time links are not worth keeping: they are secrets, and useless after a restore. Their tables are kept. */
const NO_ROWS = new Set(["sessions", "email_tokens", "rate_events", "test_outbox"]);
const PAGE = 500;

const name = (text: string) => `"${text.replaceAll('"', '""')}"`;

export function literal(value: unknown): string {
  if (value === null || value === undefined) return "NULL";
  if (typeof value === "number") {
    if (!Number.isFinite(value)) throw new Error("a number that SQL cannot write");
    return String(value);
  }
  if (typeof value === "string") {
    // A NUL would end the statement early: such text is written as its bytes.
    if (value.includes("\0")) return `CAST(X'${hex(new TextEncoder().encode(value))}' AS TEXT)`;
    return `'${value.replaceAll("'", "''")}'`;
  }
  if (value instanceof ArrayBuffer) return `X'${hex(new Uint8Array(value))}'`;
  if (Array.isArray(value)) return `X'${hex(Uint8Array.from(value as number[]))}'`;
  throw new Error(`a value of an unknown kind: ${typeof value}`);
}

const hex = (bytes: Uint8Array) => Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

interface Table {
  name: string;
  sql: string;
}

/** Tables with those they refer to first, so that rows go back in an order the foreign keys accept. */
async function ordered(db: D1Database, tables: Table[]): Promise<Table[]> {
  const needs = new Map<string, string[]>();
  for (const table of tables) {
    const { results } = await db.prepare(`PRAGMA foreign_key_list(${name(table.name)})`).all<{ table: string }>();
    needs.set(table.name, results.map((row) => row.table).filter((other) => other !== table.name));
  }
  const done = new Set<string>();
  const order: Table[] = [];
  const add = (table: Table) => {
    if (done.has(table.name)) return;
    done.add(table.name);
    for (const other of needs.get(table.name) ?? []) {
      const found = tables.find((one) => one.name === other);
      if (found) add(found);
    }
    order.push(table);
  };
  tables.forEach(add);
  return order;
}

export async function* dump(db: D1Database, counts: Record<string, number> = {}): AsyncGenerator<string> {
  const { results: objects } = await db
    .prepare(
      `SELECT type, name, sql FROM sqlite_master
       WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' AND name NOT LIKE '\\_cf\\_%' ESCAPE '\\' ORDER BY rowid`,
    )
    .all<{ type: string; name: string; sql: string }>();
  const found = objects.filter((object) => object.type === "table");
  for (const table of found) {
    // Neither has a rowid to page by. There are none today; a silent gap in a backup would be worse than a failed one.
    if (/^CREATE\s+VIRTUAL|WITHOUT\s+ROWID/i.test(table.sql)) throw new Error(`the backup cannot copy the table ${table.name}`);
  }
  const tables = await ordered(db, found);
  const ends = await db.batch<{ top: number | null }>(tables.map((table) => db.prepare(`SELECT MAX(rowid) AS top FROM ${name(table.name)}`)));

  yield "PRAGMA defer_foreign_keys = TRUE;\n";
  for (const table of tables) yield `${table.sql};\n`;
  for (const [at, table] of tables.entries()) {
    counts[table.name] = 0;
    const top = ends[at]!.results[0]!.top;
    if (top === null || NO_ROWS.has(table.name)) continue;
    let after = Number.MIN_SAFE_INTEGER;
    for (;;) {
      const { results } = await db
        .prepare(`SELECT rowid AS __rowid, * FROM ${name(table.name)} WHERE rowid > ?1 AND rowid <= ?2 ORDER BY rowid LIMIT ${PAGE}`)
        .bind(after, top)
        .all<Record<string, unknown>>();
      for (const { __rowid, ...row } of results) {
        after = __rowid as number;
        counts[table.name]! += 1;
        yield `INSERT INTO ${name(table.name)} (${Object.keys(row).map(name).join(",")}) VALUES (${Object.values(row).map(literal).join(",")});\n`;
      }
      if (results.length < PAGE) break;
    }
  }
  for (const object of objects) if (object.type !== "table") yield `${object.sql};\n`;
}
