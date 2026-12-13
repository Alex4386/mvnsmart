/**
 * Host DLLs in settings and profiles (EmulatorConfig.hostDlls): validation of the JSON the user edits, and turning a
 * picked file into an entry (a .dll becomes an image, a .wasm a WebAssembly plugin).
 */
import type { HostDllSpec } from '../shared/protocol';

export type HostDllValidation = { ok: true; dlls: HostDllSpec[] } | { ok: false, errors: string[] };

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const BASE64_RE = /^[A-Za-z0-9+/]*={0,2}$/;
/** Base64 of "MZ" starts with "TV". */
const MZ_BASE64_PREFIX = 'TV';
/** Base64 of "\0asm" starts with "AGFzbQ". */
const WASM_BASE64_PREFIX = 'AGFzbQ';

/** Lower-case file name with ".dll" added when there is no extension; null if it is a path or empty. */
export function hostDllName(name: string): string | null {
  const n = name.trim().toLowerCase();
  if (!n || /[\\/:]/.test(n)) return null;
  return n.includes('.') ? n : `${n}.dll`;
}

/** Kind of an entry, for lists. */
export function hostDllKind(d: HostDllSpec): 'image' | 'js' | 'wasm' {
  return 'image' in d ? 'image' : 'wasm' in d ? 'wasm' : 'js';
}

/** Entries whose code runs in the browser (JS or wasm plugins). */
export function pluginCount(dlls: readonly HostDllSpec[] | undefined): number {
  return (dlls ?? []).filter((d) => hostDllKind(d) !== 'image').length;
}

/** Validates a parsed hostDlls value. `exports` may also be a list of names (declared, not implemented). */
export function validateHostDllList(raw: unknown): HostDllValidation {
  if (!Array.isArray(raw)) return { ok: false, errors: ['Expected a JSON array of host DLLs'] };
  const errors: string[] = [];
  const dlls: HostDllSpec[] = [];
  const seen = new Set<string>();
  raw.forEach((item: unknown, i) => {
    const at = `DLL ${i + 1}`;
    if (!isObj(item)) return void errors.push(`${at}: expected an object`);
    const name = typeof item.name === 'string' ? hostDllName(item.name) : null;
    if (!name) return void errors.push(`${at}: "name" must be a DLL file name like "oem.dll"`);
    if (seen.has(name)) return void errors.push(`${at}: ${name} is listed twice`);
    seen.add(name);
    const forms = (['image', 'exports', 'wasm'] as const).filter((k) => item[k] !== undefined);
    // A file the native runner reads (relative to the profile): nothing to load in the browser.
    if (forms.length === 0 && typeof item.path === 'string') return;
    if (forms.length !== 1) return void errors.push(`${at} (${name}): needs exactly one of "image", "exports" or "wasm"`);
    const b64 = (v: unknown) => typeof v === 'string' && BASE64_RE.test(v.replace(/\s+/g, ''));
    switch (forms[0]) {
      case 'image':
        if (!b64(item.image) || !(item.image as string).startsWith(MZ_BASE64_PREFIX))
          return void errors.push(`${at} (${name}): "image" must be the DLL file in base64`);
        dlls.push({ name, image: (item.image as string).replace(/\s+/g, '') });
        return;
      case 'wasm':
        if (!b64(item.wasm) || !(item.wasm as string).startsWith(WASM_BASE64_PREFIX))
          return void errors.push(`${at} (${name}): "wasm" must be a WebAssembly module in base64`);
        dlls.push({ name, wasm: (item.wasm as string).replace(/\s+/g, ''), ...(item.data !== undefined ? { data: item.data } : {}) });
        return;
      case 'exports': {
        const ex = item.exports;
        let exports: Record<string, string>;
        if (Array.isArray(ex) && ex.every((n) => typeof n === 'string' && n)) exports = Object.fromEntries(ex.map((n) => [n, '']));
        else if (isObj(ex) && Object.values(ex).every((v) => typeof v === 'string')) exports = ex as Record<string, string>;
        else return void errors.push(`${at} (${name}): "exports" maps export names to JavaScript function source`);
        dlls.push({ name, exports, ...(item.data !== undefined ? { data: item.data } : {}) });
      }
    }
  });
  return errors.length ? { ok: false, errors } : { ok: true, dlls };
}

/** Validates the editor text (a JSON array). */
export function validateHostDlls(text: string): HostDllValidation {
  try {
    return validateHostDllList(JSON.parse(text.trim() === '' ? '[]' : text));
  } catch (e) {
    return { ok: false, errors: [`Invalid JSON: ${(e as Error).message}`] };
  }
}

export function hostDllsToText(dlls: readonly HostDllSpec[]): string {
  return dlls.length ? JSON.stringify(dlls, null, 2) : '[]';
}

function toBase64(bytes: Uint8Array): string {
  let s = '';
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) s += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  return btoa(s);
}

/** A picked file as an entry: a WebAssembly module becomes a wasm plugin, anything else (MZ) a DLL image. */
export function hostDllFromFile(fileName: string, bytes: Uint8Array): HostDllSpec | string {
  const base = fileName.replace(/^.*[\\/]/, '');
  const isWasm = bytes[0] === 0 && bytes[1] === 0x61 && bytes[2] === 0x73 && bytes[3] === 0x6d;
  if (isWasm) {
    const name = hostDllName(base.replace(/\.wasm$/i, ''));
    return name ? { name, wasm: toBase64(bytes) } : `${base}: not a usable DLL name`;
  }
  if (bytes[0] !== 0x4d || bytes[1] !== 0x5a) return `${base} is neither a DLL (MZ) nor a WebAssembly module`;
  const name = hostDllName(base);
  return name ? { name, image: toBase64(bytes) } : `${base}: not a usable DLL name`;
}
