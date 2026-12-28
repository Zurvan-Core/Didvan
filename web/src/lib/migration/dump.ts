export type Row = Record<string, unknown>;
export type Tables = Partial<Record<string, Row[]>>;
export const catalog = [
  "users",
  "nodes",
  "admins",
  "groups",
  "hosts",
  "inbounds",
  "core_configs",
  "user_hwids",
  "next_plans",
  "user_usage_logs",
  "users_groups_association",
  "inbounds_groups_association",
  "alembic_version",
];
export const maxRows = 25000;

function unsupported(): never {
  throw new Error("unsupported");
}

function identifier(token: string) {
  const name = token.replace(/^(?:"(\w+)"|`(\w+)`)$/, "$1$2");
  return /^\w+$/.test(name) ? name.toLowerCase() : unsupported();
}

function literal(token: string) {
  if (/^null$/i.test(token)) return null;
  if (/^-?\d+(?:\.\d+)?$/.test(token)) return Number(token);
  if (/^(?:true|false)$/i.test(token)) return token.toLowerCase() === "true";
  if (token.startsWith("'")) return token.slice(1, -1).replaceAll("''", "'");
  return unsupported();
}

export function readDump(input: string) {
  const text = input.replaceAll("\r\n", "\n");
  const engine = /^-- MariaDB/im.test(text)
    ? "MariaDB"
    : /^-- MySQL/im.test(text)
      ? "MySQL"
      : /^-- PostgreSQL/im.test(text)
        ? "PostgreSQL"
        : /^-- SQLite|^PRAGMA foreign_keys/im.test(text)
          ? "SQLite"
          : "unknown";
  const tables: Tables = Object.create(null);
  const fields = new Map<string, string[]>();
  let rowCount = 0;
  let transaction = false;
  const token = /\s+|--[^\n]*|\/\*[\s\S]*?\*\/|'(?:''|[^'])*'|"[^"]*"|`[^`]*`|-?\d+\.\d+|[-\w]+|[(),.;=]/y;
  let pos = 0;
  function next(): string {
    while (pos < text.length) {
      token.lastIndex = pos;
      const word = token.exec(text)?.[0] ?? unsupported();
      pos = token.lastIndex;
      if (!/^(?:\s|--|\/\*)/.test(word)) return word;
    }
    return "";
  }
  function expect(word: string) {
    if (next().toUpperCase() !== word) unsupported();
  }
  function skipStatement() {
    for (let word = next(); word !== ";"; word = next()) if (!word) unsupported();
  }
  function list() {
    const names: string[] = [];
    let sep = ",";
    while (sep === ",") {
      names.push(identifier(next()));
      if (names.length > 512) unsupported();
      sep = next();
    }
    if (sep !== ")" || new Set(names).size !== names.length) unsupported();
    return names;
  }
  for (let word = next(); word; word = next()) {
    const op = word.toUpperCase();
    if (op === "BEGIN" || op === "COMMIT" || op === "END") {
      if (transaction === (op === "BEGIN")) unsupported();
      transaction = op === "BEGIN";
      const part = next().toUpperCase();
      if (part === "TRANSACTION") expect(";");
      else if (part !== ";") unsupported();
      continue;
    }
    if (["PRAGMA", "SET", "LOCK", "UNLOCK"].includes(op)) {
      skipStatement();
      continue;
    }
    if (op === "CREATE") {
      const kind = next().toUpperCase();
      if (kind === "INDEX" || kind === "UNIQUE") {
        skipStatement();
        continue;
      }
      if (kind !== "TABLE") unsupported();
    } else if (op === "INSERT") expect("INTO");
    else if (op !== "COPY") unsupported();
    let name = identifier(next());
    if (op === "CREATE" && name === "if") {
      expect("NOT");
      expect("EXISTS");
      name = identifier(next());
    }
    if (name === "public") {
      expect(".");
      name = identifier(next());
    }
    const tracked = catalog.includes(name);
    if (tracked) tables[name] ??= [];
    let part = next();
    if (op === "CREATE") {
      if (part !== "(" || fields.has(name)) unsupported();
      const names: string[] = [];
      let depth = 1;
      let first = true;
      while (depth) {
        part = next();
        if (!part || depth > 64 || names.length > 512) unsupported();
        if (first && !/^(?:primary|unique|constraint|key|foreign|check|index)$/i.test(part))
          names.push(identifier(part));
        if (part === "(") depth++;
        if (part === ")") depth--;
        first = depth === 1 && part === ",";
      }
      if (new Set(names).size !== names.length) unsupported();
      fields.set(name, names);
      skipStatement();
      continue;
    }
    const cols = part === "(" ? list() : (fields.get(name) ?? unsupported());
    if (part === "(") part = next();
    const add = (values: unknown[]) => {
      if (values.length !== cols.length) unsupported();
      if (++rowCount > maxRows) throw new Error("limit");
      if (!tracked) (tables.unrecognized ??= []).push({});
      else tables[name]?.push(Object.fromEntries(cols.map((c, i) => [c, values[i]])));
    };
    if (op === "COPY") {
      if (part.toUpperCase() !== "FROM") unsupported();
      expect("STDIN");
      expect(";");
      if (text[pos++] !== "\n") unsupported();
      for (;;) {
        const end = text.indexOf("\n", pos);
        const line = text.slice(pos, end < 0 ? text.length : end);
        pos = end < 0 ? text.length : end + 1;
        if (line === "\\.") break;
        if (end < 0) unsupported();
        add(line.split("\t").map((v) => (v === "\\N" ? null : v)));
      }
      continue;
    }
    if (part.toUpperCase() !== "VALUES") unsupported();
    do {
      expect("(");
      const values: unknown[] = [];
      do {
        if (values.length >= cols.length) unsupported();
        values.push(literal(next()));
        part = next();
      } while (part === ",");
      if (part !== ")") unsupported();
      add(values);
      part = next();
    } while (part === ",");
    if (part !== ";") unsupported();
  }
  if (transaction) unsupported();
  return { tables, engine, userColumns: fields.get("users") ?? [] };
}
