// Usage: node peinfo.mjs <dir> [--json out.json]
import fs from 'node:fs';
import path from 'node:path';

const dir = process.argv[2];
const jsonOut = process.argv.indexOf('--json') > 0 ? process.argv[process.argv.indexOf('--json') + 1] : null;
const MACH = { 0x1c0: 'ARM', 0x1c2: 'THUMB', 0x1c4: 'ARMNT', 0x14c: 'i386', 0x166: 'MIPS R4000', 0x1a2: 'SH3', 0x1a6: 'SH4', 0x169: 'MIPS WCE v2' };
const SUBSYS = { 2: 'GUI', 3: 'CUI', 9: 'WINDOWS_CE_GUI' };

function parse(buf) {
  if (buf.readUInt16LE(0) !== 0x5a4d) return null;
  const pe = buf.readUInt32LE(0x3c);
  if (buf.readUInt32LE(pe) !== 0x4550) return null;
  const fh = pe + 4;
  const machine = buf.readUInt16LE(fh);
  const nsec = buf.readUInt16LE(fh + 2);
  const optSize = buf.readUInt16LE(fh + 16);
  const chars = buf.readUInt16LE(fh + 18);
  const oh = fh + 20;
  const imageBase = buf.readUInt32LE(oh + 28);
  const entry = buf.readUInt32LE(oh + 16);
  const osMaj = buf.readUInt16LE(oh + 40), osMin = buf.readUInt16LE(oh + 42);
  const ssMaj = buf.readUInt16LE(oh + 48), ssMin = buf.readUInt16LE(oh + 50);
  const subsys = buf.readUInt16LE(oh + 68);
  const ndd = buf.readUInt32LE(oh + 92);
  const dd = (i) => i < ndd ? { rva: buf.readUInt32LE(oh + 96 + i * 8), size: buf.readUInt32LE(oh + 100 + i * 8) } : { rva: 0, size: 0 };
  const secs = [];
  for (let i = 0, s = oh + optSize; i < nsec; i++, s += 40) {
    secs.push({
      name: buf.toString('latin1', s, s + 8).replace(/\0+$/, ''),
      va: buf.readUInt32LE(s + 12), vsize: buf.readUInt32LE(s + 8),
      raw: buf.readUInt32LE(s + 20), rsize: buf.readUInt32LE(s + 16),
      chars: buf.readUInt32LE(s + 36),
    });
  }
  const off = (rva) => {
    for (const s of secs) if (rva >= s.va && rva < s.va + Math.max(s.vsize, s.rsize)) return rva - s.va + s.raw;
    return -1;
  };
  const cstr = (o) => { let e = o; while (buf[e]) e++; return buf.toString('latin1', o, e); };

  // Imports
  const imports = {};
  const idt = dd(1);
  if (idt.rva) {
    for (let d = off(idt.rva); ; d += 20) {
      const ilt = buf.readUInt32LE(d), nameRva = buf.readUInt32LE(d + 12), iat = buf.readUInt32LE(d + 16);
      if (!nameRva) break;
      const dll = cstr(off(nameRva)).toLowerCase();
      const list = (imports[dll] ||= []);
      for (let t = off(ilt || iat); ; t += 4) {
        const v = buf.readUInt32LE(t);
        if (!v) break;
        if (v & 0x80000000) list.push(v & 0xffff);
        else list.push(cstr(off(v) + 2));
      }
    }
  }
  // Delay imports
  const dimp = dd(13);
  if (dimp.rva) imports['<delay-load present>'] = [];

  // Exports
  let exportName = null, exports = [];
  const ed = dd(0);
  if (ed.rva) {
    const e = off(ed.rva);
    exportName = cstr(off(buf.readUInt32LE(e + 12)));
    const base = buf.readUInt32LE(e + 16), nfun = buf.readUInt32LE(e + 20), nnames = buf.readUInt32LE(e + 24);
    const aFun = off(buf.readUInt32LE(e + 28)), aNames = off(buf.readUInt32LE(e + 32)), aOrd = off(buf.readUInt32LE(e + 36));
    const names = new Map();
    for (let i = 0; i < nnames; i++) names.set(buf.readUInt16LE(aOrd + i * 2), cstr(off(buf.readUInt32LE(aNames + i * 4))));
    for (let i = 0; i < nfun; i++) {
      const rva = buf.readUInt32LE(aFun + i * 4);
      if (rva) exports.push({ ord: base + i, name: names.get(i) || null, rva, thumb: !!(rva & 1) });
    }
  }
  return {
    machine: MACH[machine] || '0x' + machine.toString(16), dll: !!(chars & 0x2000),
    relocsStripped: !!(chars & 0x1), hasRelocs: dd(5).size > 0, imageBase: '0x' + imageBase.toString(16),
    entry: '0x' + entry.toString(16), entryThumb: !!(entry & 1),
    os: `${osMaj}.${osMin}`, subsystem: `${SUBSYS[subsys] || subsys} ${ssMaj}.${ssMin}`,
    tls: dd(9).size > 0, exception: dd(3).size > 0, resources: dd(2).size > 0,
    sections: secs.map((s) => `${s.name}(${s.vsize.toString(16)})`).join(' '),
    imports, exportName, exportCount: exports.length, thumbExports: exports.filter((x) => x.thumb).length, exports,
  };
}

const out = {};
for (const f of fs.readdirSync(dir).sort()) {
  const p = path.join(dir, f);
  if (!fs.statSync(p).isFile()) continue;
  const buf = fs.readFileSync(p);
  let r = null;
  try { r = parse(buf); } catch (e) { r = { error: String(e) }; }
  if (!r) { console.log(`${f}: not a PE (${buf.length} bytes)`); continue; }
  out[f] = r;
  console.log(`\n== ${f}  [${r.machine}${r.dll ? ' DLL' : ' EXE'}] base=${r.imageBase} entry=${r.entry}${r.entryThumb ? '(T)' : ''} os=${r.os} sub=${r.subsystem} relocs=${r.hasRelocs} tls=${r.tls} pdata=${r.exception}`);
  console.log(`   sections: ${r.sections}`);
  if (r.exportName) console.log(`   exports: ${r.exportName} ${r.exportCount} (thumb ${r.thumbExports})`);
  for (const [dll, list] of Object.entries(r.imports || {})) {
    const ords = list.filter((x) => typeof x === 'number').length;
    console.log(`   import ${dll}: ${list.length} (${ords} by ordinal)`);
  }
}
if (jsonOut) fs.writeFileSync(jsonOut, JSON.stringify(out, null, 1));
