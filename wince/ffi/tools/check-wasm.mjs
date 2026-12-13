// Checks wince.wasm against the WASM ABI table of wince/ARCHITECTURE.md: lists its imports and exports, compares
// them (names and signatures) with the expected tables, and instantiates it with stub imports.
// Usage: node wince/ffi/tools/check-wasm.mjs [path/to/wince.wasm]   (default wince/public/wince.wasm)
import { readFileSync } from 'node:fs';

const path = process.argv[2] ?? 'wince/public/wince.wasm';
const bytes = readFileSync(path);
const mod = new WebAssembly.Module(bytes);

// [params, results] using wasm value types.
const I = 'i32', F = 'f64';
const IMPORTS = {
  log: [[I, I, I, I, I], []],
  now_ms: [[], [F]],
  wall_ms: [[], [F]],
  tz_offset_min: [[], [I]],
  fs_stat: [[I, I, I, I], [I]],
  fs_list: [[I, I, I, I, I], [I]],
  fs_open: [[I, I, I, I], [I]],
  fs_read: [[I, F, I, I], [I]],
  fs_write: [[I, F, I, I], [I]],
  fs_size: [[I], [F]],
  fs_truncate: [[I, F], [I]],
  fs_flush: [[I], []],
  fs_close: [[I], []],
  fs_mkdir: [[I, I, I], [I]],
  fs_remove: [[I, I, I], [I]],
  fs_rmdir: [[I, I, I], [I]],
  fs_rename: [[I, I, I, I, I], [I]],
  fs_set_times: [[I, I, I, F, F, F], [I]],
  storage_get: [[I, I, I, I], [I]],
  storage_set: [[I, I, I, I], []],
  present: [[I, I, I, I, I, I, I, I], []],
  audio_play: [[I, I, I, I], []],
  audio_stop: [[I], []],
  audio_volume: [[I], []],
  font_metrics: [[I, I, I, I, I, I], []],
  font_glyph: [[I, I, I, I, I, I, I, I], [I]],
  emit: [[I, I], []],
  wave_open: [[I, I, I], []],
  wave_write: [[I, I, I], []],
  wave_reset: [[I], []],
  wave_close: [[I], []],
  host_call: [[I, I, I, I, I, I], [I]],
};
const EXPORTS = {
  wce_alloc: [[I], [I]],
  wce_free: [[I, I], []],
  wce_emu_new: [[I, I], [I]],
  wce_emu_free: [[I], []],
  wce_emu_mount: [[I, I, I, I], [I]],
  wce_emu_unmount: [[I, I, I], [I]],
  wce_emu_run: [[I, I, I, I, I], [I]],
  wce_emu_step: [[I, F], [I]],
  wce_emu_next_wake: [[I], [F]],
  wce_emu_pointer: [[I, I, I, I], []],
  wce_emu_key: [[I, I, I, I], []],
  wce_emu_push_gps: [[I, I, I], []],
  wce_emu_set_gps_fix: [[I, I, F, F, F, F, F, F, F, I], []],
  wce_emu_list: [[I, I, I, I, I], [I]],
  wce_emu_stop: [[I], []],
  wce_guest_read: [[I, I, I], [I]],
  wce_guest_write: [[I, I, I], [I]],
};

// ── Minimal binary parser for the type, import and export sections (signatures are not in the JS API). ──
function parse(buf) {
  let p = 8;
  const u = () => {
    let r = 0, s = 0, b;
    do { b = buf[p++]; r |= (b & 0x7f) << s; s += 7; } while (b & 0x80);
    return r >>> 0;
  };
  const name = () => { const n = u(); const s = buf.subarray(p, p + n).toString('utf8'); p += n; return s; };
  const vt = (b) => ({ 0x7f: 'i32', 0x7e: 'i64', 0x7d: 'f32', 0x7c: 'f64' })[b] ?? `0x${b.toString(16)}`;
  const types = [], imports = [], exports = [];
  let nImportedFuncs = 0;
  const funcTypes = [];
  while (p < buf.length) {
    const id = buf[p++];
    const size = u();
    const end = p + size;
    if (id === 1) {
      for (let n = u(); n > 0; n--) {
        p++; // 0x60
        const params = []; for (let k = u(); k > 0; k--) params.push(vt(buf[p++]));
        const results = []; for (let k = u(); k > 0; k--) results.push(vt(buf[p++]));
        types.push([params, results]);
      }
    } else if (id === 2) {
      for (let n = u(); n > 0; n--) {
        const m = name(), f = name(), kind = buf[p++];
        if (kind === 0) { imports.push({ module: m, name: f, type: types[u()] }); nImportedFuncs++; }
        else if (kind === 1) { p++; const fl = u(); u(); if (fl & 1) u(); imports.push({ module: m, name: f, kind: 'table' }); }
        else if (kind === 2) { const fl = u(); u(); if (fl & 1) u(); imports.push({ module: m, name: f, kind: 'memory' }); }
        else { p += 2; imports.push({ module: m, name: f, kind: 'global' }); }
      }
    } else if (id === 3) {
      for (let n = u(); n > 0; n--) funcTypes.push(types[u()]);
    } else if (id === 7) {
      for (let n = u(); n > 0; n--) {
        const f = name(), kind = buf[p++], idx = u();
        exports.push({ name: f, kind, type: kind === 0 ? (idx < nImportedFuncs ? imports[idx].type : funcTypes[idx - nImportedFuncs]) : null });
      }
    }
    p = end;
  }
  return { imports, exports };
}

const sig = (t) => `(${t[0].join(', ')}) -> (${t[1].join(', ')})`;
const { imports, exports } = parse(bytes);
let bad = 0;
const fail = (msg) => { console.error(`MISMATCH ${msg}`); bad++; };

console.log(`imports (${imports.length}):`);
for (const im of imports) {
  console.log(`  ${im.module}.${im.name} ${im.type ? sig(im.type) : im.kind}`);
  if (im.module !== 'wce_host') { fail(`unexpected import module ${im.module}.${im.name}`); continue; }
  const want = IMPORTS[im.name];
  if (!want) fail(`unexpected import ${im.name}`);
  else if (sig(want) !== sig(im.type)) fail(`import ${im.name}: ${sig(im.type)} != ${sig(want)}`);
}
// Imports the module does not use are dropped by the linker; that is fine (the host must still provide them all).
console.log(`exports (${exports.length}):`);
for (const ex of exports) console.log(`  ${ex.name} ${ex.type ? sig(ex.type) : ex.kind === 2 ? 'memory' : `kind ${ex.kind}`}`);
for (const [n, want] of Object.entries(EXPORTS)) {
  const ex = exports.find((e) => e.name === n);
  if (!ex) fail(`missing export ${n}`);
  else if (sig(ex.type) !== sig(want)) fail(`export ${n}: ${sig(ex.type)} != ${sig(want)}`);
}
if (!exports.some((e) => e.name === 'memory' && e.kind === 2)) fail('missing export memory');

// Instantiate with stub imports and exercise the allocator and a config round trip.
const logs = [];
const host = {};
for (const n of Object.keys(IMPORTS)) host[n] = () => 0;
host.now_ms = () => performance.now();
host.wall_ms = () => Date.now();
host.fs_stat = () => 0;
host.fs_list = () => -1;
host.fs_open = () => -1;
host.storage_get = () => -1;
host.font_glyph = () => -1;
host.host_call = () => -1;
let x = null;
const mem = () => new Uint8Array(x.memory.buffer);
host.log = (lvl, sp, sl, mp, ml) => {
  const d = new TextDecoder();
  logs.push([lvl, d.decode(mem().subarray(sp, sp + sl)), d.decode(mem().subarray(mp, mp + ml))]);
};
x = new WebAssembly.Instance(mod, { wce_host: host }).exports;
const p = x.wce_alloc(16);
if (p === 0 || p % 8 !== 0) fail(`wce_alloc returned ${p}`);
x.wce_free(p, 16);
const cfg = new TextEncoder().encode('{bad json');
const cp = x.wce_alloc(cfg.length);
mem().set(cfg, cp);
const h = x.wce_emu_new(cp, cfg.length);
x.wce_free(cp, cfg.length);
if (h !== 0) fail(`wce_emu_new accepted a bad config (handle ${h})`);
if (!logs.some((l) => l[0] === 3 && l[2].startsWith('config:'))) fail('bad config was not logged through wce_host.log');
const good = new TextEncoder().encode('{"screenWidth":480,"screenHeight":272,"registrySeed":[],"gpsPorts":[],"traceApi":false}');
const gp = x.wce_alloc(good.length);
mem().set(good, gp);
const h2 = x.wce_emu_new(gp, good.length);
x.wce_free(gp, good.length);
if (h2 < 1) fail(`wce_emu_new rejected a valid config: ${JSON.stringify(logs)}`);
x.wce_emu_free(h2);
if (x.wce_emu_step(h2, 1) !== -1) fail('wce_emu_step on a freed handle');
if (x.wce_emu_step(12345, 1) !== -1) fail('wce_emu_step on an invalid handle');
x.wce_emu_free(12345);
console.log(`instantiated OK; bad-config log: ${JSON.stringify(logs[0])}`);
if (bad) { console.error(`${bad} mismatch(es)`); process.exit(1); }
console.log('wasm ABI OK');
