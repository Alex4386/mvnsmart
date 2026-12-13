import { describe, expect, it } from 'vitest';
import { BaseLayer } from './base-layer';
import { HOST_MODULE, OPEN_CREATE, OPEN_WRITE, RESULT_MISSING, STEP_BUSY, STEP_EXITED, STEP_IDLE } from './constants';
import { clampDirty, copyRect } from './display';
import { parseEmit, parseList } from './events';
import { extractGlyph, faceToCss, fontCss, splitCell } from './fonts';
import { buildImports, type HostServices } from './imports';
import { MountRegistry } from './mounts';
import { MountFs } from './overlay-fs';
import { MemSyncHandle, OverlayStore } from './overlay-store';
import { RunLoop, type LoopScheduler } from './run-loop';
import { unpackGlyph, unpackStat } from './structs';
import { WasmMem, isWasm } from './wasm';

describe('emit parsing', () => {
  it('maps state, crash and stats events', () => {
    expect(parseEmit('{"type":"state","state":"running","detail":"x"}')).toEqual({
      kind: 'state',
      msg: { type: 'state', state: 'running', detail: 'x' },
    });
    const c = parseEmit(`{"type":"crash","reason":"data abort","pc":${0xf0000010},"regs":[1,2,-1],"backtrace":["a"]}`);
    expect(c).toEqual({ kind: 'crash', msg: { type: 'crash', reason: 'data abort', pc: 0xf0000010, regs: [1, 2, 0xffffffff], backtrace: ['a'] } });
    expect(parseEmit('{"type":"stats","mips":12.5,"frames":3,"apiCalls":99}')).toEqual({ kind: 'stats', stats: { mips: 12.5, frames: 3, apiCalls: 99 } });
    expect(parseEmit('{"type":"state","state":"bogus"}').kind).toBe('unknown');
    expect(parseEmit('not json').kind).toBe('unknown');
  });

  it('parses listings in either field style', () => {
    expect(parseList([{ name: 'a', isDir: true, size: 0, mtime: 5 }, { name: 'b', is_dir: false, size: 3, mtime_ms: 7 }, { bad: 1 }])).toEqual([
      { name: 'a', isDir: true, size: 0, mtime: 5 },
      { name: 'b', isDir: false, size: 3, mtime: 7 },
    ]);
    expect(() => parseList({})).toThrow();
  });
});

function fakeScheduler() {
  let t = 0;
  const yields: Array<() => void> = [];
  const timers: Array<{ at: number; fn: () => void; cancelled: boolean }> = [];
  const sched: LoopScheduler = {
    yieldNow: (fn) => yields.push(fn),
    after: (ms, fn) => {
      const tm = { at: t + ms, fn, cancelled: false };
      timers.push(tm);
      return () => (tm.cancelled = true);
    },
    now: () => t,
  };
  return {
    sched,
    advance: (ms: number) => (t += ms),
    /** Runs the turns queued so far (one round; turns they queue wait for the next call). */
    runYields: () => {
      for (const fn of yields.splice(0)) fn();
    },
    fireTimers: () => {
      for (const tm of timers.splice(0)) if (!tm.cancelled && tm.at <= t) tm.fn();
    },
    pendingTimers: () => timers.filter((x) => !x.cancelled).length,
  };
}

describe('run loop', () => {
  it('steps while busy, sleeps until next wake when idle, and stops on exit', () => {
    const f = fakeScheduler();
    const results = [STEP_BUSY, STEP_BUSY, STEP_IDLE, STEP_BUSY, STEP_EXITED];
    let steps = 0;
    let exited = 0;
    const loop = new RunLoop(
      {
        step: () => {
          f.advance(1);
          return results[steps++];
        },
        nextWake: () => 100,
        exited: () => exited++,
        failed: (e) => {
          throw e;
        },
      },
      f.sched,
    );
    loop.start();
    expect(steps).toBe(0); // the first slice runs on the next turn
    f.runYields();
    expect(steps).toBe(3); // busy, busy, idle
    expect(f.pendingTimers()).toBe(1);
    f.advance(200);
    f.fireTimers();
    f.runYields();
    expect(steps).toBe(5);
    expect(exited).toBe(1);
    expect(loop.running).toBe(false);
  });

  it('yields between slices and wakes on kick when idle forever', () => {
    const f = fakeScheduler();
    let steps = 0;
    let mode = STEP_BUSY;
    const loop = new RunLoop({ step: () => (f.advance(5), steps++, mode), nextWake: () => Infinity, exited: () => undefined, failed: (e) => {
      throw e;
    } }, f.sched);
    loop.start();
    mode = STEP_BUSY;
    // One turn runs until the slice budget (16 ms) is used, then queues another turn.
    const turn = () => {
      const y = f.runYields;
      y();
    };
    const before = steps;
    turn();
    expect(steps - before).toBeGreaterThan(1);
    mode = STEP_IDLE;
    turn();
    const idleSteps = steps;
    turn();
    expect(steps).toBe(idleSteps); // asleep: no timer for Infinity
    expect(f.pendingTimers()).toBe(0);
    loop.kick();
    turn();
    expect(steps).toBe(idleSteps + 1);
    loop.stop();
    loop.kick();
    turn();
    expect(steps).toBe(idleSteps + 1);
  });
});

describe('display helpers', () => {
  it('clamps dirty rects (right/bottom exclusive)', () => {
    expect(clampDirty(480, 272, 0, 0, 480, 272)).toEqual({ x: 0, y: 0, w: 480, h: 272 });
    expect(clampDirty(480, 272, -10, 5, 10, 600)).toEqual({ x: 0, y: 5, w: 10, h: 267 });
    expect(clampDirty(480, 272, 5, 5, 5, 10)).toBeNull();
  });

  it('copies only the dirty rows', () => {
    const w = 4;
    const src = new Uint8Array(8 + w * 3 * 4).map((_, i) => i & 0xff);
    const dst = new Uint8Array(w * 3 * 4);
    copyRect(src, 8, w, dst, { x: 1, y: 1, w: 2, h: 1 });
    const row1 = w * 4;
    expect([...dst.subarray(row1 + 4, row1 + 12)]).toEqual([...src.subarray(8 + row1 + 4, 8 + row1 + 12)]);
    expect(dst.subarray(0, row1).every((b) => b === 0)).toBe(true);
    expect(dst[row1]).toBe(0);
    expect(dst[row1 + 12]).toBe(0);
  });
});

describe('fonts', () => {
  it('maps CE faces to CSS stacks with Korean fallbacks', () => {
    const tahoma = faceToCss('Tahoma');
    expect(tahoma.startsWith('"Tahoma"')).toBe(true);
    expect(tahoma).toContain('"Malgun Gothic"');
    expect(tahoma).toContain('"Noto Sans KR"');
    expect(tahoma.endsWith('sans-serif')).toBe(true);
    expect(faceToCss('Courier New').endsWith('monospace')).toBe(true);
    expect(faceToCss('Times New Roman').endsWith('serif')).toBe(true);
    expect(faceToCss('굴림')).toMatch(/^"굴림"/);
    expect(faceToCss('System').startsWith('Tahoma')).toBe(true);
    expect(fontCss({ face: 'Tahoma', height: 16, weight: 700, italic: true }, 13)).toMatch(/^italic 700 13px "Tahoma"/);
    expect(fontCss({ face: '', height: 16, weight: 0, italic: false }, 13)).toMatch(/^400 13px /);
  });

  it('splits a cell height into ascent, descent and internal leading', () => {
    const c = splitCell(16, 0.9, 0.25);
    expect(c.ascent + c.descent).toBe(16);
    expect(c.ascent).toBe(13);
    expect(c.px).toBeCloseTo(16 / 1.15);
    expect(c.internalLeading).toBe(2);
    expect(splitCell(-12, 0, 0).ascent + splitCell(-12, 0, 0).descent).toBe(12);
  });

  it('crops glyph alpha to its ink box relative to the cell origin', () => {
    const w = 6;
    const h = 5;
    const rgba = new Uint8Array(w * h * 4);
    rgba[(1 * w + 2) * 4 + 3] = 255;
    rgba[(3 * w + 4) * 4 + 3] = 128;
    const g = unpackGlyph(extractGlyph(rgba, w, h, 1, 1, 7));
    expect(g).toMatchObject({ width: 3, height: 3, left: 1, top: 0, advance: 7 });
    expect([...g.alpha]).toEqual([255, 0, 0, 0, 0, 0, 0, 0, 128]);
    expect(unpackGlyph(extractGlyph(new Uint8Array(16), 2, 2, 0, 0, 4))).toMatchObject({ width: 0, height: 0, advance: 4 });
  });
});

describe('wce_host imports over wasm memory', () => {
  const enc = new TextEncoder();

  function env() {
    const memory = new WebAssembly.Memory({ initial: 1 });
    const mem = new WasmMem(memory);
    const reg = new MountRegistry();
    const data = new Map<Blob, Uint8Array>();
    const file = new File(['hello'], 'a.txt', { lastModified: 1234 });
    data.set(file, enc.encode('hello'));
    const base = new BaseLayer({ files: [{ path: 'dir/a.txt', file }], dirs: [] }, (b, p, l) => data.get(b)!.slice(p, p + l), 1);
    const m = reg.add('\\Storage Card', new MountFs(base, new OverlayStore(new MemSyncHandle(), new MemSyncHandle())), false);
    const logs: string[] = [];
    const stored = new Map<string, Uint8Array>();
    const services = {
      registry: reg,
      storage: { get: (k: string) => stored.get(k) ?? null, set: (k: string, v: Uint8Array) => stored.set(k, v.slice()) },
      display: { present: () => undefined },
      fonts: { metrics: () => new Uint8Array(20), glyph: () => null },
      log: (_l: number, s: string, t: string) => logs.push(`${s}: ${t}`),
      emit: () => undefined,
      audioPlay: () => undefined,
      audioStop: () => undefined,
      audioVolume: () => undefined,
      unknownImport: () => undefined,
    } as unknown as HostServices;
    const host = buildImports(services, () => mem)[HOST_MODULE] as Record<string, (...a: number[]) => number>;
    const put = (at: number, s: string) => {
      const b = enc.encode(s);
      mem.write(at, b);
      return [at, b.length] as const;
    };
    return { mem, host, m, logs, put, stored };
  }

  it('stats, lists, opens, reads and writes through linear memory', () => {
    const { mem, host, m, put } = env();
    const [p, l] = put(100, 'dir/a.txt');
    expect(host.fs_stat(m.id, p, l, 1024)).toBe(1);
    expect(unpackStat(mem.bytes(1024, 40))).toMatchObject({ isDir: false, size: 5, mtime: 1234 });
    expect(host.fs_stat(m.id, ...put(400, 'nope'), 1024)).toBe(0);

    const [dp, dl] = put(200, 'dir');
    const needed = host.fs_list(m.id, dp, dl, 2048, 4);
    expect(needed).toBeGreaterThan(4);
    expect(host.fs_list(m.id, dp, dl, 2048, needed)).toBe(needed);
    const listed = JSON.parse(mem.str(2048, needed));
    expect(listed).toEqual([{ name: 'a.txt', isDir: false, size: 5, attributes: 0, ctime: 1234, mtime: 1234, atime: 1234 }]);
    expect(host.fs_list(m.id, ...put(200, 'missing'), 2048, 100)).toBe(RESULT_MISSING);

    const fd = host.fs_open(m.id, p, l, OPEN_WRITE);
    expect(fd).toBeGreaterThan(0);
    expect(host.fs_read(fd, 1, 3000, 100)).toBe(4);
    expect(mem.str(3000, 4)).toBe('ello');
    put(3100, 'J');
    expect(host.fs_write(fd, 0, 3100, 1)).toBe(1);
    expect(host.fs_size(fd)).toBe(5);
    expect(host.fs_read(fd, 0, 3000, 5)).toBe(5);
    expect(mem.str(3000, 5)).toBe('Jello');
    host.fs_close(fd);
    expect(host.fs_open(m.id, ...put(100, 'dir/new.txt'), OPEN_WRITE | OPEN_CREATE)).toBeGreaterThan(0);
    expect(host.fs_open(m.id, ...put(100, 'nodir/new.txt'), OPEN_WRITE | OPEN_CREATE)).toBe(RESULT_MISSING);
  });

  it('implements storage with the needed-length convention, and timezone sign', () => {
    const { mem, host, put } = env();
    const [kp, kl] = put(10, 'registry');
    expect(host.storage_get(kp, kl, 500, 100)).toBe(RESULT_MISSING);
    put(50, 'HIVE');
    host.storage_set(kp, kl, 50, 4);
    expect(host.storage_get(kp, kl, 500, 2)).toBe(4);
    expect(host.storage_get(kp, kl, 500, 4)).toBe(4);
    expect(mem.str(500, 4)).toBe('HIVE');
    expect(host.tz_offset_min()).toBe(-new Date().getTimezoneOffset());
  });

  it('turns exceptions into failures instead of unwinding into wasm', () => {
    const { host, logs } = env();
    // Out-of-bounds pointer: the copy throws a RangeError inside the import.
    expect(host.fs_stat(1, 0x7fffffff, 10, 0)).toBe(0);
    expect(host.fs_open(1, 0x7fffffff, 10, 0)).toBe(RESULT_MISSING);
    expect(logs.some((l) => l.includes('fs_open failed'))).toBe(true);
  });

  it('recognizes wasm magic', () => {
    expect(isWasm(Uint8Array.of(0, 0x61, 0x73, 0x6d, 1))).toBe(true);
    expect(isWasm(enc.encode('<!doctype html>'))).toBe(false);
  });
});
