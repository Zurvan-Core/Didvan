import { Uint8ArrayReader, ZipReader } from "@zip.js/zip.js/index-native.js";

export const maxFile = 16 * 1024 * 1024;
const expanded = maxFile * 2;
const maxEntries = 128;

function candidate(path: string) {
  if (
    /^[/\\]|^[a-z]:|\\|(?:^|\/)\.\.(?:\/|$)|-(?:wal|shm|journal)$|\.(?:zip|gz|tar|7z|xz|rar)$/i.test(path)
  ) {
    throw new Error("archive");
  }
  return /\.(?:db|sqlite3?|json|sql)$/i.test(path);
}

async function unzip(bytes: Uint8Array) {
  const zip = new ZipReader(new Uint8ArrayReader(bytes), { useWebWorkers: false, checkSignature: true });
  let count = 0;
  let total = 0;
  let data: Uint8Array | undefined;
  try {
    for await (const entry of zip.getEntriesGenerator()) {
      total += entry.uncompressedSize;
      if (++count > maxEntries || total > expanded || entry.symlink || entry.encrypted)
        throw new Error("archive");
      if (!candidate(entry.filename) || entry.directory) continue;
      if (data) throw new Error("archive");
      const out = new Uint8Array(entry.uncompressedSize);
      let offset = 0;
      await entry.getData(
        new WritableStream<Uint8Array>({
          write(chunk) {
            if (offset + chunk.length > out.length) throw new Error("archive");
            out.set(chunk, offset);
            offset += chunk.length;
          },
        }),
      );
      if (offset !== out.length) throw new Error("archive");
      data = out;
    }
  } finally {
    await zip.close();
  }
  if (!data) throw new Error("archive");
  return data;
}

async function untar(bytes: Uint8Array<ArrayBuffer>) {
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"));
  const parts: Uint8Array[] = [];
  let length = 0;
  await stream.pipeTo(
    new WritableStream<Uint8Array>({
      write(part) {
        length += part.length;
        if (length > expanded) throw new Error("archive");
        parts.push(part);
      },
    }),
  );
  const tar = new Uint8Array(length);
  let offset = 0;
  for (const part of parts) {
    tar.set(part, offset);
    offset += part.length;
  }
  let data: Uint8Array | undefined;
  let count = 0;
  for (let pos = 0; pos + 1024 <= length; ) {
    const header = tar.subarray(pos, pos + 512);
    if (!header.some(Boolean)) {
      if (!data || length % 512 || tar.subarray(pos).some(Boolean)) throw new Error("archive");
      return data;
    }
    const field = (start: number, size: number) =>
      new TextDecoder("utf-8", { fatal: true }).decode(header.subarray(start, start + size)).split("\0")[0];
    const octal = (start: number, size: number) => {
      const value = field(start, size).trim();
      if (!/^[0-7]+$/.test(value)) throw new Error("archive");
      return parseInt(value, 8);
    };
    const sum = header.reduce((n, b, i) => n + (i >= 148 && i < 156 ? 32 : b), 0);
    if (++count > maxEntries || sum !== octal(148, 8) || ![0, 48, 53].includes(header[156]))
      throw new Error("archive");
    const size = octal(124, 12);
    const name = [field(345, 155), field(0, 100)].filter(Boolean).join("/");
    pos += 512;
    if (pos + size > length) throw new Error("archive");
    if (candidate(name) && header[156] !== 53) {
      if (data) throw new Error("archive");
      data = tar.subarray(pos, pos + size);
    }
    pos += 512 * Math.ceil(size / 512);
  }
  throw new Error("archive");
}

export async function unpack(bytes: Uint8Array<ArrayBuffer>) {
  try {
    if (bytes[0] === 80 && bytes[1] === 75) return { format: "zip", data: await unzip(bytes) };
    if (bytes[0] === 31 && bytes[1] === 139) return { format: "tar.gz", data: await untar(bytes) };
    return { format: null, data: bytes };
  } catch {
    throw new Error("archive");
  }
}
