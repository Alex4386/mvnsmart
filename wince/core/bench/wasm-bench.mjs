// Interpreter speed in wasm, driven through the wce_core_* exports.
//   cargo build --release --target wasm32-unknown-unknown -p wince-core     (in wince/)
//   node wince/core/bench/wasm-bench.mjs [path/to/wince_core.wasm] [iterations]
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const here = fileURLToPath(new URL('.', import.meta.url));
const wasmPath = process.argv[2] ?? `${here}../../target/wasm32-unknown-unknown/release/wince_core.wasm`;
const iters = Number(process.argv[3] ?? 50_000_000);

const PTE_PRESENT = 1, PTE_WRITE = 2, PTE_EXEC = 4;
const EXIT_BUDGET = 0, EXIT_SWI = 4;
const CPSR_T = 1 << 5, CPSR_MODE_USER = 0x10;
const CODE = 0x10000, DATA = 0x20000;

// loop: ADD r1,r1,r0; LDR r3,[r2]; ADD r3,r3,#1; STR r3,[r2]; SUBS r0,r0,#1; BNE loop; SWI 0
const ARM = [0xe0811000, 0xe5923000, 0xe2833001, 0xe5823000, 0xe2500001, 0x1afffff9, 0xef000000];
// Same loop in Thumb.
const THUMB = [0x1809, 0x6813, 0x3301, 0x6013, 0x3801, 0xd1f9, 0xdf00];

const { instance } = await WebAssembly.instantiate(readFileSync(wasmPath), {});
const x = instance.exports;
if (x.wce_core_abi_version() !== 1) throw new Error('unexpected ABI version');

function measure(thumb) {
  const c = x.wce_core_new();
  const code = x.wce_core_alloc_frame(c);
  const data = x.wce_core_alloc_frame(c);
  x.wce_core_set_pte(c, CODE, code | PTE_PRESENT | PTE_EXEC);
  x.wce_core_set_pte(c, DATA, data | PTE_PRESENT | PTE_WRITE);
  const p = x.wce_core_host_ptr(c, code);
  const view = new DataView(x.memory.buffer);
  if (thumb) THUMB.forEach((h, i) => view.setUint16(p + 2 * i, h, true));
  else ARM.forEach((w, i) => view.setUint32(p + 4 * i, w, true));
  x.wce_core_set_reg(c, 0, iters);
  x.wce_core_set_reg(c, 2, DATA);
  x.wce_core_set_reg(c, 15, CODE);
  x.wce_core_set_cpsr(c, CPSR_MODE_USER | (thumb ? CPSR_T : 0));
  const t0 = performance.now();
  let exit = EXIT_BUDGET;
  while (exit === EXIT_BUDGET) exit = x.wce_core_run(c, 10_000_000);
  const secs = (performance.now() - t0) / 1000;
  const n = Number(x.wce_core_insn_count(c));
  if (exit !== EXIT_SWI || n !== iters * 6) throw new Error(`bad run: exit ${exit}, ${n} insns`);
  const d = x.wce_core_host_ptr(c, data);
  if (new DataView(x.memory.buffer).getUint32(d, true) !== iters) throw new Error('bad result');
  x.wce_core_free(c);
  return n / secs / 1e6;
}

for (let round = 0; round < 2; round++) {
  console.log(`ARM loop ${measure(false).toFixed(0)} MIPS, Thumb loop ${measure(true).toFixed(0)} MIPS`);
}
