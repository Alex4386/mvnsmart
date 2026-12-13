// Prints UTF-16 / ASCII strings and dwords at VAs of a PE laid out by RVA.
// usage: node wince/tools/peview.mjs <pe> <va> [len=256]
import fs from 'fs';
const [pePath, vaStr, lenStr = '256'] = process.argv.slice(2);
const buf = fs.readFileSync(pePath);
const pe = buf.readUInt32LE(0x3c), nsec = buf.readUInt16LE(pe + 6), optSize = buf.readUInt16LE(pe + 20), opt = pe + 24;
const base = buf.readUInt32LE(opt + 28), size = buf.readUInt32LE(opt + 56);
const img = Buffer.alloc(size);
for (let i = 0; i < nsec; i++) {
  const s = opt + optSize + i * 40, vs = buf.readUInt32LE(s + 8), rva = buf.readUInt32LE(s + 12);
  const rs = buf.readUInt32LE(s + 16), rp = buf.readUInt32LE(s + 20);
  const n = Math.min(rs, vs || rs, size - rva);
  if (n > 0 && rp) buf.copy(img, rva, rp, rp + n);
}
const va = Number(vaStr), len = Number(lenStr), off = va - base;
for (let p = off; p < off + len; p += 16) {
  const b = img.subarray(p, p + 16);
  const hex = [...b].map((x) => x.toString(16).padStart(2, '0')).join(' ');
  const asc = [...b].map((x) => (x >= 32 && x < 127 ? String.fromCharCode(x) : '.')).join('');
  console.log((base + p).toString(16).padStart(8, '0') + '  ' + hex.padEnd(48) + ' ' + asc);
}
