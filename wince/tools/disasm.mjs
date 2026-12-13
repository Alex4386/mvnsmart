// Disassembles part of a WinCE ARM PE (machine 0x1C2) with llvm-objdump.
// llvm cannot read 0x1C2 COFF, so the image is laid out by RVA, wrapped into an ELF with llvm-objcopy and
// disassembled from there. Needs `rustup component add llvm-tools`.
//
// usage: node wince/tools/disasm.mjs <pe> <rva|va> [count=32] [arm|thumb] [--base 0xADDR]
//   Addresses >= the image base are treated as VAs. --base overrides the base used for display (e.g. the address
//   the loader relocated a DLL to); otherwise the preferred ImageBase is used.

import fs from 'fs';
import os from 'os';
import path from 'path';
import { execFileSync } from 'child_process';

const args = process.argv.slice(2);
let base = null;
const bi = args.indexOf('--base');
if (bi >= 0) {
  base = Number(args[bi + 1]);
  args.splice(bi, 2);
}
const [pePath, addrStr, countStr = '32', mode = 'arm'] = args;
if (!pePath || !addrStr) {
  console.error('usage: node disasm.mjs <pe> <rva|va> [count] [arm|thumb] [--base 0xADDR]');
  process.exit(1);
}

const buf = fs.readFileSync(pePath);
const pe = buf.readUInt32LE(0x3c);
const nsec = buf.readUInt16LE(pe + 6);
const optSize = buf.readUInt16LE(pe + 20);
const opt = pe + 24;
const imageBase = buf.readUInt32LE(opt + 28);
const imageSize = buf.readUInt32LE(opt + 56);
const headersSize = buf.readUInt32LE(opt + 60);
if (base === null) base = imageBase;

const img = Buffer.alloc(imageSize);
buf.copy(img, 0, 0, Math.min(headersSize, buf.length));
const sec = opt + optSize;
for (let i = 0; i < nsec; i++) {
  const s = sec + i * 40;
  const vsize = buf.readUInt32LE(s + 8);
  const rva = buf.readUInt32LE(s + 12);
  const rawSize = buf.readUInt32LE(s + 16);
  const rawPtr = buf.readUInt32LE(s + 20);
  const n = Math.min(rawSize, vsize || rawSize, imageSize - rva);
  if (n > 0 && rawPtr) buf.copy(img, rva, rawPtr, rawPtr + n);
}

let addr = Number(addrStr);
const rva = addr >= base ? addr - base : addr;
const count = Number(countStr);
const step = mode === 'thumb' ? 2 : 4;

const tools = path.join(os.homedir(), '.rustup', 'toolchains');
const tc = fs.readdirSync(tools).find((d) => d.startsWith('stable')) ?? fs.readdirSync(tools)[0];
const binDir = fs
  .readdirSync(path.join(tools, tc, 'lib', 'rustlib'))
  .map((d) => path.join(tools, tc, 'lib', 'rustlib', d, 'bin'))
  .find((d) => fs.existsSync(path.join(d, 'llvm-objdump.exe')) || fs.existsSync(path.join(d, 'llvm-objdump')));
const exe = (n) => path.join(binDir, process.platform === 'win32' ? `${n}.exe` : n);

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'wce-disasm-'));
const raw = path.join(tmp, 'img.bin');
const elf = path.join(tmp, 'img.elf');
fs.writeFileSync(raw, img);
execFileSync(exe('llvm-objcopy'), [
  '-I', 'binary', '-O', 'elf32-littlearm',
  '--rename-section', '.data=.text,alloc,load,readonly,code,contents',
  '--change-section-address', `*=${base}`,
  raw, elf,
]);
const out = execFileSync(exe('llvm-objdump'), [
  '-D', `--triple=${mode === 'thumb' ? 'thumbv4t' : 'armv4t'}-none-eabi`,
  `--start-address=${base + rva}`, `--stop-address=${base + rva + count * step}`,
  elf,
]).toString();
console.log(out.replace(/_binary_\w+?_start\+?/g, 'img+').split('\n').filter((l) => /^\s*[0-9a-f]+:|<|\.\.\./.test(l)).join('\n') || out);
fs.rmSync(tmp, { recursive: true, force: true });
