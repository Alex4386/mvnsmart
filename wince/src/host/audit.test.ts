/** Adversarial tests: failure paths of the run loop and the host, the read cache, and overlay corner cases. */
import { describe, expect, it } from 'vitest';
import type { FromWorker } from '../shared/protocol';
import { BaseLayer } from './base-layer';
import { OPEN_CREATE, OPEN_WRITE, OVERLAY_MIN_EXTENT, STEP_BUSY, STEP_EXITED, STEP_IDLE } from './constants';
import { EmulatorHost } from './emulator-host';
import { MountFs } from './overlay-fs';
import { MemSyncHandle, OverlayStore } from './overlay-store';
import { BlockCache } from './read-cache';
import { RunLoop, type LoopScheduler } from './run-loop';
import { callNeeded } from './structs';
import { WasmApi, type WinceExports } from './wasm';

const enc = new TextEncoder();
const dec = new TextDecoder();

function manualScheduler() {
  const yields: Array<() => void> = [];
  const sched: LoopScheduler = { yieldNow: (fn) => yields.push(fn), after: () => () => undefined, now: () => 0 };
  return { sched, pending: () => yields.length, run: () => yields.splice(0).forEach((f) => f()) };
}

describe('run loop failure paths', () => {
  it('stops instead of spinning when step returns an unknown code (-1 = invalid handle)', () => {
    const s = manualScheduler();
    const failures: Array<[string, boolean]> = [];
    let steps = 0;
    const loop = new RunLoop(
      { step: () => (steps++, -1), nextWake: () => Infinity, exited: () => undefined, failed: (e, t) => failures.push([e.message, t]) },
      s.sched,
    );
    loop.start();
    s.run();
    expect(steps).toBe(1);
    expect(s.pending()).toBe(0); // nothing queued: the loop is not spinning
    expect(loop.running).toBe(false);
    expect(failures).toEqual([['wce_emu_step returned -1', false]]);
  });

  it('reports a trap thrown by step and stops', () => {
    const s = manualScheduler();
    const failures: boolean[] = [];
    const loop = new RunLoop(
      {
        step: () => {
          throw new WebAssembly.RuntimeError('unreachable');
        },
        nextWake: () => Infinity,
        exited: () => undefined,
        failed: (_e, threw) => failures.push(threw),
      },
      s.sched,
    );
    loop.start();
    s.run();
    expect(failures).toEqual([true]);
    expect(loop.running).toBe(false);
    loop.kick();
    expect(s.pending()).toBe(0);
  });
});

/** A fake wince.wasm: a bump allocator over real memory, with scripted step/run behaviour. */
function fakeExports(script: { run?: () => number; step?: () => number }) {
  const memory = new WebAssembly.Memory({ initial: 2 });
  let top = 1024;
  let frees = 0;
  const x = {
    memory,
    wce_alloc: (n: number) => {
      const p = top;
      top += (n + 7) & ~7;
      return p;
    },
    wce_free: () => void frees++,
    wce_emu_new: () => 1,
    wce_emu_mount: () => 1,
    wce_emu_unmount: () => 1,
    wce_emu_run: () => (script.run ? script.run() : 1),
    wce_emu_step: () => (script.step ? script.step() : STEP_IDLE),
    wce_emu_next_wake: () => Infinity,
    wce_emu_pointer: () => undefined,
    wce_emu_key: () => undefined,
    wce_emu_push_gps: () => undefined,
    wce_emu_set_gps_fix: () => undefined,
    wce_emu_list: () => -1,
    wce_emu_stop: () => undefined,
    wce_emu_free: () => undefined,
    wce_guest_read: () => 0,
    wce_guest_write: () => 0,
  } satisfies WinceExports;
  return { x, frees: () => frees };
}

function hostWith(x: WinceExports) {
  const posted: FromWorker[] = [];
  const host = new EmulatorHost((m) => posted.push(m));
  const h = host as unknown as Record<string, unknown>;
  h.api = new WasmApi(x);
  h.emu = 1;
  h.config = { screenWidth: 480, screenHeight: 272, registrySeed: [], gpsOutputs: [], gpsApi: false, traceApi: false };
  return { host, posted, h };
}

const tick = () => new Promise((r) => setTimeout(r, 30));

describe('emulator host and wasm traps', () => {
  it('a trap while starting a program reports a crash and abandons the instance', () => {
    const { x } = fakeExports({
      run: () => {
        throw new WebAssembly.RuntimeError('unreachable executed');
      },
    });
    const { host, posted, h } = hostWith(x);
    host.run('\\Storage Card\\a.exe', '');
    const types = posted.map((m) => (m.type === 'state' ? `state:${m.state}` : m.type));
    expect(types).toContain('crash');
    expect(types).toContain('state:crashed');
    expect(types).not.toContain('state:running');
    expect(types.filter((t) => t.startsWith('state:'))).toHaveLength(1); // no extra "exited"
    expect(h.api).toBeNull();
    expect(h.trapped).toBe(true);
    // The dead instance is never called again.
    host.input({ kind: 'key', action: 'down', vk: 0x41 });
    host.list(1, '\\');
    expect(posted.at(-1)).toMatchObject({ type: 'listResult', entries: null });
  });

  it('a trap inside step while running reports the crash once and stops the loop', async () => {
    let steps = 0;
    const { x } = fakeExports({
      step: () => {
        steps++;
        if (steps === 2) throw new WebAssembly.RuntimeError('memory access out of bounds');
        return STEP_BUSY;
      },
    });
    const { host, posted } = hostWith(x);
    host.run('\\a.exe', '');
    await tick();
    await tick();
    const states = posted.filter((m) => m.type === 'state').map((m) => (m as { state: string }).state);
    expect(states).toEqual(['running', 'crashed']);
    expect(posted.filter((m) => m.type === 'crash')).toHaveLength(1);
    const crash = posted.find((m) => m.type === 'crash') as Extract<FromWorker, { type: 'crash' }>;
    expect(crash.reason).toContain('memory access out of bounds');
    expect(steps).toBe(2);
  });

  it('a bad step code ends the program as exited instead of spinning', async () => {
    let steps = 0;
    const { x } = fakeExports({ step: () => (steps++, -1) });
    const { host, posted } = hostWith(x);
    host.run('\\a.exe', '');
    await tick();
    const states = posted.filter((m) => m.type === 'state').map((m) => (m as { state: string }).state);
    expect(states).toEqual(['running', 'exited']);
    expect(steps).toBe(1);
  });

  it('a normal exit after a run lets the next run recreate the emulator', async () => {
    let created = 0;
    const { x } = fakeExports({ step: () => STEP_EXITED });
    x.wce_emu_new = () => (++created, 1);
    const { host, posted } = hostWith(x);
    host.run('\\a.exe', '');
    await tick();
    host.run('\\a.exe', '');
    await tick();
    expect(created).toBe(1); // only the second run recreated the process
    expect(posted.filter((m) => m.type === 'state').map((m) => (m as { state: string }).state)).toEqual(['running', 'exited', 'running', 'exited']);
  });

  it('wce_alloc returning 0 is an error, not a write to address 0', () => {
    const { x } = fakeExports({});
    x.wce_alloc = () => 0;
    const api = new WasmApi(x);
    expect(() => api.run(1, 'a', 'b')).toThrow(/wce_alloc/);
  });
});

describe('needed-length helper', () => {
  it('gives up when the answer keeps growing', () => {
    let need = 10;
    expect(() =>
      callNeeded(
        () => 8,
        () => undefined,
        () => (need *= 2),
        () => new Uint8Array(0),
        4,
      ),
    ).toThrow(/did not settle/);
  });
});

describe('base read cache', () => {
  function blob(n: number) {
    const data = new Uint8Array(n).map((_, i) => (i * 7 + 3) & 0xff);
    const b = new Blob([data]);
    let calls = 0;
    const reader = (_b: Blob, pos: number, len: number) => (calls++, data.slice(pos, pos + len));
    return { data, b, reader, calls: () => calls };
  }

  it('returns exactly the requested bytes for reads across and at the ends of blocks', () => {
    const f = blob(10_000);
    const cache = new BlockCache(f.reader, 1024, 4096, 4);
    for (const [pos, len] of [
      [0, 1],
      [1023, 2],
      [1000, 3000],
      [9_999, 1],
      [8_000, 2_000],
      [5, 1024],
      [0, 10_000], // spans 10 blocks: bypasses the cache
    ]) {
      expect([...cache.read(f.b, 10_000, pos, len)]).toEqual([...f.data.subarray(pos, pos + len)]);
    }
    expect(cache.cachedBytes).toBeLessThanOrEqual(4096);
  });

  it('serves repeated small reads from one host read and evicts least recently used blocks', () => {
    const f = blob(8192);
    const cache = new BlockCache(f.reader, 1024, 2048, 4);
    for (let p = 0; p < 1024; p += 64) cache.read(f.b, 8192, p, 64);
    expect(f.calls()).toBe(1);
    cache.read(f.b, 8192, 1024, 10); // block 1
    cache.read(f.b, 8192, 0, 10); // block 0 again: most recent now
    cache.read(f.b, 8192, 2048, 10); // block 2 evicts block 1
    expect(f.calls()).toBe(3);
    cache.read(f.b, 8192, 0, 10);
    expect(f.calls()).toBe(3);
    cache.read(f.b, 8192, 1024, 10);
    expect(f.calls()).toBe(4);
  });

  it('distinguishes blobs with equal contents', () => {
    const a = new Blob([Uint8Array.of(1, 2, 3)]);
    const b = new Blob([Uint8Array.of(1, 2, 3)]);
    const src = new Map([
      [a, Uint8Array.of(1, 2, 3)],
      [b, Uint8Array.of(9, 9, 9)],
    ]);
    const cache = new BlockCache((bl, p, l) => src.get(bl)!.slice(p, p + l), 1024, 1 << 20, 4);
    expect([...cache.read(a, 3, 0, 3)]).toEqual([1, 2, 3]);
    expect([...cache.read(b, 3, 0, 3)]).toEqual([9, 9, 9]);
  });
});

function setupFs(files: Record<string, string>, dirs: string[] = [], handles = { meta: new MemSyncHandle(), data: new MemSyncHandle() }) {
  const bytes = new Map<Blob, Uint8Array>();
  const list = Object.entries(files).map(([path, s]) => {
    const file = new File([s], path.split('/').pop()!, { lastModified: 1 });
    bytes.set(file, enc.encode(s));
    return { path, file };
  });
  const base = new BaseLayer({ files: list, dirs }, (b, p, l) => bytes.get(b)!.slice(p, p + l), 1);
  let t = 100;
  return { fs: new MountFs(base, new OverlayStore(handles.meta, handles.data), () => t++), handles };
}

const ls = (fs: MountFs, d: string) => fs.list(d)?.map((e) => e.name + (e.isDir ? '/' : ''));
const cat = (fs: MountFs, k: string) => dec.decode(fs.read(k.toLowerCase(), 0, 1 << 16));

describe('overlay corner cases', () => {
  it('a reused extent never leaks the bytes of a deleted file', () => {
    const { fs } = setupFs({}, ['d']);
    const a = fs.open('d/a', OPEN_WRITE | OPEN_CREATE)!;
    const b = fs.open('d/b', OPEN_WRITE | OPEN_CREATE)!;
    fs.write(a, 0, new Uint8Array(OVERLAY_MIN_EXTENT).fill(0x41));
    fs.write(b, 0, enc.encode('b'));
    expect(fs.remove('d/a')).toBe(true); // frees extent 0 (not the tail)
    const c = fs.open('d/c', OPEN_WRITE | OPEN_CREATE)!;
    fs.write(c, 100, enc.encode('Z')); // reuses extent 0; the gap must read as zeros
    expect(fs.store.get('d/c')!.off).toBe(0);
    const got = fs.read(c, 0, 200);
    expect(got.length).toBe(101);
    expect(got.subarray(0, 100).every((x) => x === 0)).toBe(true);
    // Shrink then grow past the old end: the cut-off bytes must not come back.
    fs.truncate(c, 50);
    expect(fs.truncate(c, 101)).toBe(true);
    expect(fs.read(c, 100, 1)[0]).toBe(0);
  });

  it('rename of a partly deleted base directory, then reopen from the persisted handles', () => {
    const files = { 'd/a.txt': 'A', 'd/b.txt': 'B', 'd/s/c.txt': 'C' };
    const s1 = setupFs(files);
    s1.fs.remove('d/a.txt');
    const k = s1.fs.open('d/s/new.txt', OPEN_WRITE | OPEN_CREATE)!;
    s1.fs.write(k, 0, enc.encode('N'));
    expect(s1.fs.rename('d', 'e')).toBe(true);
    s1.fs.close();
    const s2 = setupFs(files, [], s1.handles);
    expect(ls(s2.fs, '')).toEqual(['e/']);
    expect(ls(s2.fs, 'e')).toEqual(['b.txt', 's/']);
    expect(ls(s2.fs, 'e/s')).toEqual(['c.txt', 'new.txt']);
    expect(cat(s2.fs, 'e/b.txt')).toBe('B');
    expect(cat(s2.fs, 'e/s/c.txt')).toBe('C');
    expect(cat(s2.fs, 'e/s/new.txt')).toBe('N');
    expect(s2.fs.stat('d')).toBeNull();
    expect(s2.fs.stat('d/b.txt')).toBeNull();
    // Re-creating the old name gives an empty directory.
    expect(s2.fs.mkdir('d')).toBe(true);
    expect(ls(s2.fs, 'd')).toEqual([]);
  });

  it('rename a file away and back restores it without copying data', () => {
    const { fs, handles } = setupFs({ 'x.txt': 'base' }, ['sub']);
    expect(fs.rename('x.txt', 'sub/y.txt')).toBe(true);
    expect(fs.rename('sub/y.txt', 'X.txt')).toBe(true);
    expect(ls(fs, '')).toEqual(['sub/', 'X.txt']);
    expect(ls(fs, 'sub')).toEqual([]);
    expect(cat(fs, 'x.txt')).toBe('base');
    expect(handles.data.getSize()).toBe(0);
  });

  it('a file created over a deleted base directory hides its children, and removing it brings nothing back', () => {
    const { fs } = setupFs({ 'd/a.txt': 'A' });
    fs.remove('d/a.txt');
    expect(fs.rmdir('d')).toBe(true);
    const k = fs.open('d', OPEN_WRITE | OPEN_CREATE)!;
    fs.write(k, 0, enc.encode('file'));
    expect(fs.stat('d')).toMatchObject({ isDir: false, size: 4 });
    expect(fs.stat('d/a.txt')).toBeNull();
    expect(fs.list('d')).toBeNull();
    expect(fs.remove('d')).toBe(true);
    expect(fs.stat('d')).toBeNull();
    expect(fs.stat('d/a.txt')).toBeNull();
    expect(ls(fs, '')).toEqual([]);
  });

  it('extents allocated after a reload never overlap live files', () => {
    const handles = { meta: new MemSyncHandle(), data: new MemSyncHandle() };
    const s1 = setupFs({}, ['d'], handles);
    for (const n of ['a', 'b', 'c']) s1.fs.write(s1.fs.open(`d/${n}`, OPEN_WRITE | OPEN_CREATE)!, 0, enc.encode(n.repeat(10)));
    s1.fs.remove('d/b');
    s1.fs.close();
    const s2 = setupFs({}, ['d'], handles);
    const k = s2.fs.open('d/n', OPEN_WRITE | OPEN_CREATE)!;
    s2.fs.write(k, 0, new Uint8Array(OVERLAY_MIN_EXTENT * 2).fill(0x4e)); // too big for b's hole
    expect(s2.fs.open('d/m', OPEN_WRITE)).toBeNull(); // no such file and no OPEN_CREATE
    expect(cat(s2.fs, 'd/a')).toBe('aaaaaaaaaa');
    expect(cat(s2.fs, 'd/c')).toBe('cccccccccc');
    const m = s2.fs.open('d/m', OPEN_WRITE | OPEN_CREATE)!;
    s2.fs.write(m, 0, enc.encode('m')); // fits b's old hole
    expect(s2.fs.store.get('d/m')!.off).toBe(OVERLAY_MIN_EXTENT);
    expect(cat(s2.fs, 'd/a')).toBe('aaaaaaaaaa');
    expect(cat(s2.fs, 'd/c')).toBe('cccccccccc');
    expect(s2.fs.read(k, 0, OVERLAY_MIN_EXTENT * 2).every((x) => x === 0x4e)).toBe(true);
  });
});
