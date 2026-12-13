/**
 * Binary patches in settings and profiles (EmulatorConfig.patches, hle/src/patch.rs): bytes written into a module's
 * image as it loads, like thpatch's binhacks. Validation of the JSON the user edits; entries are normalized to hex
 * strings, so a profile script may give bytes as arrays or Uint8Arrays.
 */
import type { BinaryPatch } from '../shared/protocol';

export type PatchValidation = { ok: true; patches: BinaryPatch[] } | { ok: false; errors: string[] };

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const HEX_SEPARATORS = /[\s,:-]/g;
const MAX_U32 = 0xffffffff;

/** Hex string (separators allowed) or byte array → lower-case hex without separators; null when invalid or empty. */
export function normalizeHex(v: unknown): string | null {
  if (typeof v === 'string') {
    const h = v.replace(HEX_SEPARATORS, '').toLowerCase();
    return h.length > 0 && h.length % 2 === 0 && /^[0-9a-f]+$/.test(h) ? h : null;
  }
  const arr = ArrayBuffer.isView(v) ? Array.from(v as Uint8Array) : v;
  if (Array.isArray(arr) && arr.length > 0 && arr.every((b) => Number.isInteger(b) && b >= 0 && b <= 0xff)) {
    return (arr as number[]).map((b) => b.toString(16).padStart(2, '0')).join('');
  }
  return null;
}

/** A 32-bit number from a number or a "0x..."/decimal string; null otherwise. */
function u32(v: unknown): number | null {
  let n = NaN;
  if (typeof v === 'number') n = v;
  else if (typeof v === 'string') {
    const t = v.trim();
    n = /^0x[0-9a-f]+$/i.test(t) ? parseInt(t.slice(2), 16) : /^\d+$/.test(t) ? Number(t) : NaN;
  }
  return Number.isInteger(n) && n >= 0 && n <= MAX_U32 ? n : null;
}

/** Validates a parsed patches value. */
export function validatePatchList(raw: unknown): PatchValidation {
  if (!Array.isArray(raw)) return { ok: false, errors: ['Expected a JSON array of patches'] };
  const errors: string[] = [];
  const patches: BinaryPatch[] = [];
  raw.forEach((item: unknown, i) => {
    const at = `Patch ${i + 1}`;
    if (!isObj(item)) return errors.push(`${at}: expected an object`);
    const module = typeof item.module === 'string' ? item.module.trim().split(/[\\/]/).pop() ?? '' : '';
    if (!module) return errors.push(`${at}: needs a "module" file name like "app.exe"`);
    const label = typeof item.name === 'string' && item.name.trim() ? `${at} (${item.name.trim()})` : at;
    const hasRva = item.rva != null;
    const hasAddr = item.addr != null;
    if (hasRva === hasAddr) return errors.push(`${label}: give one of "rva" or "addr"`);
    const where = u32(hasRva ? item.rva : item.addr);
    if (where === null) return errors.push(`${label}: "${hasRva ? 'rva' : 'addr'}" must be a 32-bit number or "0x..."`);
    const bytes = normalizeHex(item.bytes);
    if (!bytes) return errors.push(`${label}: "bytes" must be hex (e.g. "00 00 a0 e3") or an array of bytes`);
    const p: BinaryPatch = { module, ...(hasRva ? { rva: where } : { addr: where }), bytes };
    if (item.expect != null) {
      const expect = normalizeHex(item.expect);
      if (!expect) return errors.push(`${label}: "expect" must be hex or an array of bytes`);
      if (expect.length !== bytes.length) return errors.push(`${label}: "expect" and "bytes" differ in length`);
      p.expect = expect;
    }
    if (typeof item.name === 'string' && item.name.trim()) p.name = item.name.trim();
    patches.push(p);
  });
  return errors.length ? { ok: false, errors } : { ok: true, patches };
}

/** Validates the patches JSON text kept in settings. */
export function validatePatches(text: string): PatchValidation {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch (e) {
    return { ok: false, errors: [`Invalid JSON: ${(e as Error).message}`] };
  }
  return validatePatchList(raw);
}

export function patchesToText(patches: readonly BinaryPatch[]): string {
  return JSON.stringify(patches, null, 2);
}

/** "app.dll+0x1A2B0" / "app.exe @0x1001A2B0" for lists. */
export function patchPlace(p: BinaryPatch): string {
  const hex = (n: number) => `0x${n.toString(16).toUpperCase()}`;
  return p.rva !== undefined ? `${p.module}+${hex(p.rva)}` : `${p.module} @${hex(p.addr ?? 0)}`;
}
