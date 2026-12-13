/** The worker-side emulator: owns the wasm instance, the emulator handle, mounts and the run loop. */
import { CancelFlag } from '../shared/cancel';
import type { EmulatorConfig, FromWorker, GpsFix, InputEvent, LogRecord, MountSpec } from '../shared/protocol';
import { BaseLayer, fileReaderSyncReader } from './base-layer';
import {
  LOG_BATCH_MAX,
  LOG_FLUSH_MS,
  LOG_LEVEL_NAMES,
  POINTER_DOWN,
  POINTER_MOVE,
  POINTER_UP,
  STATS_INTERVAL_MS,
  STEP_BUDGET_MS,
  STEP_EXITED,
} from './constants';
import { Display } from './display';
import { parseEmit, parseList, type StatsEvent } from './events';
import { FontRasterizer } from './fonts';
import { HostDllSet } from './host-dlls';
import { buildImports } from './imports';
import { MountRegistry } from './mounts';
import { KeyValueStorage, openOverlayHandles, opfsRoot } from './opfs';
import { MountFs } from './overlay-fs';
import { MemSyncHandle, OverlayStore, type SyncHandle } from './overlay-store';
import { RunLoop, browserScheduler } from './run-loop';
import { sevenZipReaderFor } from './sevenzip-mount';
import { utf8 } from './structs';
import type { BusyProgress } from '../shared/busy';
import { WasmApi, fetchWasm } from './wasm';

export type Post = (msg: FromWorker, transfer?: Transferable[]) => void;

const SOURCE = 'host';

export class EmulatorHost {
  private api: WasmApi | null = null;
  private module: WebAssembly.Module | null = null;
  /** The instance trapped and must not be called again; recover() replaces it. */
  private trapped = false;
  /** Inside run(), before the program is reported as running. */
  private starting = false;
  private emu = 0;
  private config: EmulatorConfig | null = null;
  /** Set when the config changed after the emulator was created; the next run recreates it. */
  private configDirty = false;
  private ranBefore = false;
  private running = false;
  /** A terminal state (exited/crashed) was emitted by the emulator for the current run. */
  private terminalStateSent = false;
  private readonly registry = new MountRegistry();
  private storage: KeyValueStorage | null = null;
  private readonly display: Display;
  private fonts: FontRasterizer | null = null;
  private readonly loop: RunLoop;
  private logBatch: LogRecord[] = [];
  private logDropped = 0;
  private logTimer: ReturnType<typeof setTimeout> | null = null;
  private statsTimer: ReturnType<typeof setInterval> | null = null;
  private lastStats: StatsEvent = { mips: 0, frames: 0, apiCalls: 0 };
  private hostDlls: HostDllSet | null = null;
  /** Set by the shell on stop: long decompressions poll it (shared/cancel.ts). */
  private cancel: CancelFlag | null = null;
  private readonly cancelled = (): boolean => this.cancel?.isSet ?? false;

  constructor(private readonly post: Post) {
    this.display = new Display(null, post);
    // step/nextWake are called raw: the loop catches a trap and reports it through failed().
    this.loop = new RunLoop(
      {
        step: () => (this.emu && this.api ? this.api.x.wce_emu_step(this.emu, STEP_BUDGET_MS) : STEP_EXITED),
        nextWake: () => (this.emu && this.api ? this.api.x.wce_emu_next_wake(this.emu) : Infinity),
        exited: () => this.onExited(),
        failed: (e, threw) => this.onStepFailed(e, threw),
      },
      browserScheduler(),
    );
  }

  // ── Logging ──

  log(level: number, source: string, text: string): void {
    const lvl = LOG_LEVEL_NAMES[Math.max(0, Math.min(LOG_LEVEL_NAMES.length - 1, level | 0))];
    if (this.logBatch.length >= LOG_BATCH_MAX) {
      this.logBatch.shift();
      this.logDropped++;
    }
    this.logBatch.push({ level: lvl, source, text, time: Date.now() });
    if (this.logTimer === null) this.logTimer = setTimeout(() => this.flushLogs(), LOG_FLUSH_MS);
  }

  private flushLogs(): void {
    if (this.logTimer !== null) clearTimeout(this.logTimer);
    this.logTimer = null;
    if (this.logDropped > 0) {
      this.logBatch.unshift({ level: 'warn', source: SOURCE, text: `${this.logDropped} log lines dropped (too many)`, time: Date.now() });
      this.logDropped = 0;
    }
    if (this.logBatch.length === 0) return;
    const lines = this.logBatch;
    this.logBatch = [];
    this.post({ type: 'logs', lines });
  }

  // ── Messages ──

  async init(config: EmulatorConfig, canvas: OffscreenCanvas | undefined, wasmUrl: string, cancel?: SharedArrayBuffer): Promise<void> {
    if (cancel) this.cancel = new CancelFlag(cancel);
    this.config = { ...this.config, ...config };
    this.display.setCanvas(canvas ?? null);
    try {
      if (!this.api) await this.instantiate(wasmUrl);
      await this.prepareHostDlls();
      this.createEmu();
      this.post({ type: 'ready' });
    } catch (e) {
      const message = (e as Error).message ?? String(e);
      this.log(3, SOURCE, message);
      this.flushLogs();
      this.post({ type: 'initError', message });
    }
  }

  private async instantiate(wasmUrl: string): Promise<void> {
    const root = await opfsRoot();
    this.storage ??= await KeyValueStorage.open(root, (m) => this.log(2, SOURCE, m));
    if (!this.fonts) {
      this.fonts = new FontRasterizer();
      if (!this.fonts.available) this.log(2, SOURCE, 'OffscreenCanvas is unavailable: text will not render');
    }
    this.module ??= await fetchWasm(wasmUrl);
    const module = this.module;
    let api: WasmApi | null = null;
    const imports = buildImports(
      {
        registry: this.registry,
        storage: this.storage,
        display: this.display,
        fonts: this.fonts,
        log: (l, s, t) => this.log(l, s, t),
        emit: (json) => this.onEmit(json),
        audioPlay: (id, wav, loop) => this.post({ type: 'audio', op: 'play', id, wav: wav.buffer as ArrayBuffer, loop }, [wav.buffer as ArrayBuffer]),
        audioStop: (id) => this.post({ type: 'audio', op: 'stop', id }),
        audioVolume: (value) => this.post({ type: 'audio', op: 'volume', value }),
        waveOpen: (id, channels, rate) => this.post({ type: 'wave', op: 'open', id, channels, rate }),
        waveWrite: (id, pcm) => this.post({ type: 'wave', op: 'data', id, pcm: pcm.buffer as ArrayBuffer }, [pcm.buffer as ArrayBuffer]),
        waveReset: (id) => this.post({ type: 'wave', op: 'reset', id }),
        waveClose: (id) => this.post({ type: 'wave', op: 'close', id }),
        hostCall: (dll, name, args) => {
          const a = api!;
          return this.hostDlls?.call(dll, name, args, { read: (p, n) => a.guestRead(p, n), write: (p, d) => a.guestWrite(p, d) }) ?? null;
        },
        unknownImport: (m, n) => this.log(3, SOURCE, `wince.wasm called unknown import ${m}.${n} (ABI mismatch?)`),
      },
      () => api!.mem,
      module,
    );
    const instance = await WebAssembly.instantiate(module, imports);
    api = new WasmApi(WasmApi.check(instance));
    this.api = api;
    this.trapped = false;
  }

  // ── Wasm traps ──

  /**
   * Calls into the wasm. A trap (a Rust panic aborts; also unreachable or out-of-bounds) leaves the instance in an
   * unknown state (the emulator slot stays busy, the allocator may be mid-update), so the instance is abandoned: the
   * running program is reported as crashed and the next message re-instantiates the module (mounts are re-attached).
   */
  private call<T>(what: string, fallback: T, fn: (api: WasmApi, emu: number) => T): T {
    if (!this.api || this.trapped) return fallback;
    try {
      return fn(this.api, this.emu);
    } catch (e) {
      this.onTrap(what, e);
      return fallback;
    }
  }

  private onTrap(what: string, e: unknown): void {
    const err = e instanceof Error ? e : new Error(String(e));
    const wasRunning = this.running;
    this.stopLoop();
    this.trapped = true;
    this.api = null;
    this.emu = 0;
    this.registry.closeAllFds();
    const reason = `wince.wasm trapped in ${what}: ${err.message}`;
    this.log(3, SOURCE, reason);
    this.flushLogs();
    // Only a program that runs (or is starting) can crash; a trap in list/mount while idle is just logged.
    if (!wasRunning && !this.starting) return;
    const backtrace = (err.stack ?? '').split('\n').map((l) => l.trim()).filter((l) => l !== '' && !l.endsWith(err.message));
    this.post({ type: 'crash', reason, pc: 0, regs: [], backtrace });
    this.post({ type: 'state', state: 'crashed', detail: reason });
    this.terminalStateSent = true;
  }

  /** Re-instantiates the module after a trap. Called before every message except init. */
  async recover(): Promise<void> {
    if (!this.trapped || !this.module || !this.config) return;
    try {
      await this.instantiate('');
      await this.prepareHostDlls();
      this.createEmu();
      this.log(1, SOURCE, 'Emulator restarted after the trap');
    } catch (e) {
      this.log(3, SOURCE, `Cannot restart the emulator: ${(e as Error).message ?? e}`);
    }
    this.flushLogs();
  }

  /** Compiles the config's host DLLs (and imports the profile script) for the next createEmu. */
  private async prepareHostDlls(): Promise<void> {
    const cfg = this.config!;
    this.hostDlls = await HostDllSet.create(cfg, (l, t) => this.log(l, 'hostdll', t));
  }

  /** (Re)creates the emulator with the current config and re-attaches every mount. Call prepareHostDlls first. */
  private createEmu(): void {
    const api = this.api!;
    this.stopLoop();
    if (this.emu) api.x.wce_emu_free(this.emu);
    this.emu = 0;
    this.registry.closeAllFds();
    const cfg = this.config!;
    this.display.resize(cfg.screenWidth, cfg.screenHeight);
    this.hostDlls ??= new HostDllSet(cfg.hostDlls ?? [], (l, t) => this.log(l, 'hostdll', t));
    const { profileScript: _script, ...plain } = cfg;
    const emu = api.newEmu(JSON.stringify({ ...plain, hostDlls: this.hostDlls.config }));
    if (!emu) throw new Error('wce_emu_new failed (invalid configuration?)');
    this.emu = emu;
    this.configDirty = false;
    this.ranBefore = false;
    for (const m of this.registry.all()) {
      if (!api.mount(emu, m.cePath, m.id)) this.log(3, SOURCE, `Cannot mount ${m.cePath}`);
    }
  }

  async mount(spec: MountSpec): Promise<void> {
    const old = this.registry.byPath(spec.cePath);
    if (old) this.unmount(spec.cePath);
    let handles: { meta: SyncHandle; data: SyncHandle } | null = null;
    let warning: string | undefined;
    const root = await opfsRoot();
    if (root) {
      try {
        handles = await openOverlayHandles(root, spec.overlayKey);
      } catch (e) {
        warning = `OPFS overlay for "${spec.overlayKey}" unavailable (${(e as Error).message ?? e}); writes are kept in memory`;
      }
    } else {
      warning = 'OPFS is unavailable; writes are kept in memory for this session';
    }
    let store: OverlayStore;
    try {
      store = handles ? new OverlayStore(handles.meta, handles.data) : new OverlayStore(new MemSyncHandle(), new MemSyncHandle());
    } catch (e) {
      handles?.meta.close();
      handles?.data.close();
      handles = null;
      warning = `Overlay "${spec.overlayKey}" is unreadable (${(e as Error).message}); writes are kept in memory`;
      store = new OverlayStore(new MemSyncHandle(), new MemSyncHandle());
    }
    if (warning) this.log(2, SOURCE, warning);
    let sevenZip = null;
    try {
      sevenZip = await sevenZipReaderFor(spec, (progress) => this.post({ type: 'busy', progress }), this.cancelled);
    } catch (e) {
      this.log(3, SOURCE, `Cannot load 7-Zip for ${spec.cePath}: ${(e as Error).message ?? e}`);
    }
    const busy = (progress: BusyProgress | null) => this.post({ type: 'busy', progress });
    const fs = new MountFs(new BaseLayer(spec, fileReaderSyncReader(), Date.now(), undefined, sevenZip, busy, this.cancelled), store);
    const rec = this.registry.add(spec.cePath, fs, handles !== null);
    let ok = true;
    if (this.api && this.emu) ok = this.call('wce_emu_mount', 0, (a, emu) => a.mount(emu, spec.cePath, rec.id)) !== 0;
    if (!ok) this.log(3, SOURCE, `Cannot mount ${spec.cePath}`);
    else this.log(1, SOURCE, `Mounted ${spec.files.length} files at ${spec.cePath}${handles ? '' : ' (writes in memory)'}`);
    this.post({ type: 'mounted', cePath: spec.cePath, ok, persistent: handles !== null, error: ok ? warning : `Cannot mount ${spec.cePath}` });
  }

  unmount(cePath: string): void {
    const rec = this.registry.byPath(cePath);
    if (!rec) return;
    if (this.api && this.emu) this.call('wce_emu_unmount', 0, (a, emu) => a.unmount(emu, rec.cePath));
    this.registry.unmount(rec.id);
  }

  list(reqId: number, cePath: string): void {
    if (!this.api || !this.emu) {
      this.post({ type: 'listResult', reqId, entries: null, error: 'The emulator is not ready' });
      return;
    }
    const json = this.call<string | null | undefined>('wce_emu_list', undefined, (a, emu) => a.listJson(emu, cePath));
    if (json === undefined) {
      this.post({ type: 'listResult', reqId, entries: null, error: 'The emulator failed (see the log)' });
      return;
    }
    if (json === null) {
      this.post({ type: 'listResult', reqId, entries: null, error: `${cePath} does not exist` });
      return;
    }
    try {
      this.post({ type: 'listResult', reqId, entries: parseList(JSON.parse(json)) });
    } catch (e) {
      this.post({ type: 'listResult', reqId, entries: null, error: `Bad listing from the emulator: ${(e as Error).message ?? e}` });
    }
  }

  /** createEmu, reporting failures. A trap abandons the instance (see call). */
  private tryCreateEmu(): boolean {
    try {
      this.createEmu();
      return true;
    } catch (e) {
      if (e instanceof WebAssembly.RuntimeError) this.onTrap('wce_emu_new', e);
      else this.log(3, SOURCE, (e as Error).message ?? String(e));
      return false;
    }
  }

  async run(exePath: string, cmdLine: string): Promise<void> {
    if (!this.api) {
      this.post({ type: 'state', state: 'exited', detail: 'The emulator is not ready' });
      return;
    }
    if (this.running) {
      this.log(2, SOURCE, 'A program is already running');
      return;
    }
    this.cancel?.clear();
    this.starting = true;
    this.terminalStateSent = false;
    try {
      // Each run gets a fresh process; a changed config (resolution, registry seed...) applies here.
      // (No emulator at all: an earlier wce_emu_new failed; try again.)
      // Plugin state starts fresh with each process too.
      const fresh = this.ranBefore || this.configDirty || !this.emu;
      if (fresh) await this.prepareHostDlls();
      if (fresh && !this.tryCreateEmu()) {
        this.flushLogs();
        if (!this.terminalStateSent) this.post({ type: 'state', state: 'exited', detail: 'Cannot create the emulator (see the log)' });
        return;
      }
      this.ranBefore = true;
      const started = this.call('wce_emu_run', 0, (a, emu) => a.run(emu, exePath, cmdLine));
      if (started !== 1) {
        this.flushLogs();
        if (!this.terminalStateSent) this.post({ type: 'state', state: 'exited', detail: `Could not start ${exePath} (see the log)` });
        return;
      }
    } finally {
      this.starting = false;
    }
    this.running = true;
    this.post({ type: 'state', state: 'running', detail: exePath });
    this.lastStats = { mips: 0, frames: 0, apiCalls: 0 };
    this.display.takeFrameCount();
    this.statsTimer = setInterval(() => this.postStats(), STATS_INTERVAL_MS);
    this.loop.start();
  }

  stop(): void {
    // The stop the flag was set for has arrived: later reads work again.
    this.cancel?.clear();
    if (!this.api || !this.emu || !this.running) return;
    this.call('wce_emu_stop', undefined, (a, emu) => a.x.wce_emu_stop(emu));
    this.loop.kick();
  }

  input(ev: InputEvent): void {
    if (!this.api || !this.emu || !this.running) return;
    if (ev.kind === 'pointer') {
      const action = ev.action === 'down' ? POINTER_DOWN : ev.action === 'move' ? POINTER_MOVE : POINTER_UP;
      this.call('wce_emu_pointer', undefined, (a, emu) => a.x.wce_emu_pointer(emu, action, Math.round(ev.x), Math.round(ev.y)));
    } else {
      const ch = ev.char ? (ev.char.codePointAt(0) ?? 0) : 0;
      this.call('wce_emu_key', undefined, (a, emu) => a.x.wce_emu_key(emu, ev.action === 'down' ? 1 : 0, ev.vk >>> 0, ch));
    }
    this.loop.kick();
  }

  gpsFix(fix: GpsFix | null, time: number): void {
    if (!this.api || !this.emu) return;
    this.call('wce_emu_set_gps_fix', undefined, (a, emu) => a.setGpsFix(emu, fix, time));
    this.loop.kick();
  }

  async setConfig(partial: Partial<EmulatorConfig>): Promise<void> {
    if (!this.config) return;
    this.config = { ...this.config, ...partial };
    this.configDirty = true;
    // Nothing runs and nothing ran: apply now, so listings and the next run see it.
    if (this.api && !this.running && (!this.ranBefore || !this.emu)) {
      const hadEmu = this.emu !== 0;
      await this.prepareHostDlls();
      // A config that failed init (phase 'error' in the shell) was fixed: the emulator is usable now.
      if (this.tryCreateEmu() && !hadEmu) this.post({ type: 'ready' });
    }
  }

  // ── Emulator events ──

  private onEmit(json: string): void {
    const ev = parseEmit(json);
    switch (ev.kind) {
      case 'state':
        if (ev.msg.state === 'exited' || ev.msg.state === 'crashed') this.terminalStateSent = true;
        this.flushLogs();
        this.post(ev.msg);
        break;
      case 'crash':
        this.flushLogs();
        this.post(ev.msg);
        break;
      case 'stats':
        this.lastStats = ev.stats;
        break;
      default:
        this.log(0, SOURCE, `emit: ${ev.text}`);
    }
  }

  private postStats(): void {
    this.post({ type: 'stats', mips: this.lastStats.mips, apiCalls: this.lastStats.apiCalls, frames: this.display.takeFrameCount() });
    this.registry.syncAll();
  }

  private stopLoop(): void {
    this.loop.stop();
    if (this.statsTimer !== null) clearInterval(this.statsTimer);
    this.statsTimer = null;
    this.running = false;
  }

  /** The loop stopped on a thrown error (a trap) or an unexpected step code. */
  private onStepFailed(e: Error, threw: boolean): void {
    if (threw) {
      this.onTrap('wce_emu_step', e);
      return;
    }
    // A bad step code (e.g. an invalid handle): the program is gone.
    this.log(3, SOURCE, e.message);
    this.onExited();
  }

  private onExited(): void {
    this.stopLoop();
    this.registry.syncAll();
    this.flushLogs();
    if (!this.terminalStateSent) this.post({ type: 'state', state: 'exited', detail: 'The program exited' });
    this.terminalStateSent = true;
  }
}
