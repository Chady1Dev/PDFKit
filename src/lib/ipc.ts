/**
 * Binary transport over the Tauri IPC. Counterpart of `src-tauri/src/ipc.rs`;
 * the frame layout is documented there and must stay the same on both sides:
 *
 *   [u32 LE json length][UTF-8 json] ( [u32 LE blob length][blob bytes] )*
 *
 * Never pass a large `Uint8Array` inside a normal argument object: Tauri turns
 * it into a JSON array of numbers.
 *
 * vite.config.ts runs this file under Node, so it must not import the i18n
 * module. Its error texts are translated by `backend.ts` when they are shown.
 */
import { invoke } from "@tauri-apps/api/core";

export type Bytes = Uint8Array | number[];

/** What a raw response looks like; an array if Tauri fell back to postMessage. */
type RawBody = ArrayBuffer | Uint8Array | number[];

export interface Frame<M> {
  meta: M;
  /** Views into the received buffer, not copies. */
  blobs: Uint8Array[];
}

const LEN_SIZE = 4;

export function toBytes(body: RawBody): Uint8Array {
  if (body instanceof Uint8Array) return body;
  if (body instanceof ArrayBuffer || Array.isArray(body)) return new Uint8Array(body);
  throw new Error("Geçersiz ikili veri paketi: ikili gövde bekleniyordu"); // i18n-ignore
}

export function packFrame(meta: unknown, blobs: Bytes[] = []): Uint8Array {
  const json = new TextEncoder().encode(JSON.stringify(meta));
  const sections: Bytes[] = [json, ...blobs];
  const out = new Uint8Array(sections.reduce((sum, s) => sum + LEN_SIZE + s.length, 0));
  const view = new DataView(out.buffer);
  let pos = 0;
  for (const section of sections) {
    view.setUint32(pos, section.length, true);
    out.set(section, pos + LEN_SIZE);
    pos += LEN_SIZE + section.length;
  }
  return out;
}

export function unpackFrame<M>(body: RawBody): Frame<M> {
  const bytes = toBytes(body);
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const sections: Uint8Array[] = [];
  let pos = 0;
  while (pos < bytes.length || sections.length === 0) {
    const start = pos + LEN_SIZE;
    const end = start <= bytes.length ? start + view.getUint32(pos, true) : Infinity;
    if (end > bytes.length) {
      throw new Error("Geçersiz ikili veri paketi: bölüm uzunluğu veriyi aşıyor"); // i18n-ignore
    }
    sections.push(bytes.subarray(start, end));
    pos = end;
  }
  const [json, ...blobs] = sections;
  return { meta: JSON.parse(new TextDecoder().decode(json)) as M, blobs };
}

/**
 * Sends `meta` and `blobs` to a command that takes `tauri::ipc::Request`, and
 * resolves to whatever it returns. For a framed response use `unpackFrame`.
 */
export function invokeFrame<T>(cmd: string, meta: unknown, blobs: Bytes[] = []): Promise<T> {
  return invoke<T>(cmd, packFrame(meta, blobs));
}

/** Calls a command that returns raw bytes (`tauri::ipc::Response`). */
export async function invokeBytes(cmd: string, args?: Record<string, unknown>): Promise<Uint8Array> {
  return toBytes(await invoke<RawBody>(cmd, args));
}
