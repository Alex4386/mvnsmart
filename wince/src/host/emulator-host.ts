/** The worker-side emulator: owns the wasm instance, the emulator handle, mounts and the run loop. */
import type { EmulatorConfig, FromWorker, InputEvent, LogRecord, MountSpec } from '../shared/protocol';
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
import { buildImports } from './imports';
import { MountRegistry } from './mounts';
import { KeyValueStorage, openOverlayHandles, opfsRoot } from './opfs';
import { MountFs } from './overlay-fs';
import { MemSyncHandle, OverlayStore, type SyncHandle } from './overlay-store';
import { RunLoop, browserScheduler } from './run-loop';
import { utf8 } from './structs';
import { WasmApi, fetchWasm } from './wasm';

export type Post = (msg: FromWorker, transfer?: Transferable[]) => void;

const SOURCE = 'host';

export class EmulatorHost {
  private api: WasmApi | null = null;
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

  constructor(private readonly post: Post) {
    this.display = new Display(null, post);
    this.loop = new RunLoop(
      {
        step: () => (this.emu ? this.api!.x.wce_emu_step(this.emu, STEP_BUDGET_MS) : STEP_EXITED),
        nextWake: () => (this.emu ? this.api!.x.wce_emu_next_wake(this.emu) : Infinity),
        exited: () => this.onExited(),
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

  async init(config: EmulatorConfig, canvas: OffscreenCanvas | undefined, wasmUrl: string): Promise<void> {
    this.config = { ...this.config, ...config };
    this.display.setCanvas(canvas ?? null);
    try {
      if (!this.api) await this.instantiate(wasmUrl);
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
    this.fonts ??= new FontRasterizer();
    if (!this.fonts.available) this.log(2, SOURCE, 'OffscreenCanvas is unavailable: text will not render');
    const module = await fetchWasm(wasmUrl);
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
        unknownImport: (m, n) => this.log(3, SOURCE, `wince.wasm called unknown import ${m}.${n} (ABI mismatch?)`),
      },
      () => api!.mem,
      module,
    );
    const instance = await WebAssembly.instantiate(module, imports);
    api = new WasmApi(WasmApi.check(instance));
    this.api = api;
  }

  /** (Re)creates the emulator with the current config and re-attaches every mount. */
  private createEmu(): void {
    const api = this.api!;
    this.stopLoop();
    if (this.emu) api.x.wce_emu_free(this.emu);
    this.emu = 0;
    this.registry.closeAllFds();
    const cfg = this.config!;
    this.display.resize(cfg.screenWidth, cfg.screenHeight);
    const emu = api.newEmu(JSON.stringify(cfg));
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
    const fs = new MountFs(new BaseLayer(spec, fileReaderSyncReader()), store);
    const rec = this.registry.add(spec.cePath, fs, handles !== null);
    let ok = true;
    if (this.api && this.emu) ok = this.api.mount(this.emu, spec.cePath, rec.id) !== 0;
    if (!ok) this.log(3, SOURCE, `Cannot mount ${spec.cePath}`);
    else this.log(1, SOURCE, `Mounted ${spec.files.length} files at ${spec.cePath}${handles ? '' : ' (writes in memory)'}`);
    this.post({ type: 'mounted', cePath: spec.cePath, ok, persistent: handles !== null, error: ok ? warning : `Cannot mount ${spec.cePath}` });
  }

  unmount(cePath: string): void {
    const rec = this.registry.byPath(cePath);
    if (!rec) return;
    if (this.api && this.emu) this.api.unmount(this.emu, rec.cePath);
    this.registry.unmount(rec.id);
  }

  list(reqId: number, cePath: string): void {
    if (!this.api || !this.emu) {
      this.post({ type: 'listResult', reqId, entries: null, error: 'The emulator is not ready' });
      return;
    }
    try {
      const raw = this.api.list(this.emu, cePath);
      if (raw === null) this.post({ type: 'listResult', reqId, entries: null, error: `${cePath} does not exist` });
      else this.post({ type: 'listResult', reqId, entries: parseList(raw) });
    } catch (e) {
      this.post({ type: 'listResult', reqId, entries: null, error: (e as Error).message ?? String(e) });
    }
  }

  run(exePath: string, cmdLine: string): void {
    if (!this.api || !this.emu) {
      this.post({ type: 'state', state: 'exited', detail: 'The emulator is not ready' });
      return;
    }
    if (this.running) {
      this.log(2, SOURCE, 'A program is already running');
      return;
    }
    try {
      // Each run gets a fresh process; a changed config (resolution, registry seed...) applies here.
      if (this.ranBefore || this.configDirty) this.createEmu();
      this.ranBefore = true;
      this.terminalStateSent = false;
      if (this.api.run(this.emu, exePath, cmdLine) !== 1) {
        this.flushLogs();
        if (!this.terminalStateSent) this.post({ type: 'state', state: 'exited', detail: `Could not start ${exePath} (see the log)` });
        return;
      }
    } catch (e) {
      this.flushLogs();
      this.post({ type: 'state', state: 'crashed', detail: `Emulator error: ${(e as Error).message ?? e}` });
      return;
    }
    this.running = true;
    this.post({ type: 'state', state: 'running', detail: exePath });
    this.lastStats = { mips: 0, frames: 0, apiCalls: 0 };
    this.display.takeFrameCount();
    this.statsTimer = setInterval(() => this.postStats(), STATS_INTERVAL_MS);
    this.loop.start();
  }

  stop(): void {
    if (!this.api || !this.emu || !this.running) return;
    this.api.x.wce_emu_stop(this.emu);
    this.loop.kick();
  }

  input(ev: InputEvent): void {
    if (!this.api || !this.emu || !this.running) return;
    if (ev.kind === 'pointer') {
      const action = ev.action === 'down' ? POINTER_DOWN : ev.action === 'move' ? POINTER_MOVE : POINTER_UP;
      this.api.x.wce_emu_pointer(this.emu, action, Math.round(ev.x), Math.round(ev.y));
    } else {
      const ch = ev.char ? (ev.char.codePointAt(0) ?? 0) : 0;
      this.api.x.wce_emu_key(this.emu, ev.action === 'down' ? 1 : 0, ev.vk >>> 0, ch);
    }
    this.loop.kick();
  }

  nmea(data: string): void {
    if (!this.api || !this.emu) return;
    this.api.pushGps(this.emu, utf8(data));
    this.loop.kick();
  }

  setConfig(partial: Partial<EmulatorConfig>): void {
    if (!this.config) return;
    this.config = { ...this.config, ...partial };
    this.configDirty = true;
    // Nothing runs and nothing ran: apply now, so listings and the next run see it.
    if (this.api && !this.running && !this.ranBefore) {
      try {
        this.createEmu();
      } catch (e) {
        this.log(3, SOURCE, (e as Error).message ?? String(e));
      }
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

  private onExited(): void {
    this.stopLoop();
    this.registry.syncAll();
    this.flushLogs();
    if (!this.terminalStateSent) this.post({ type: 'state', state: 'exited', detail: 'The program exited' });
    this.terminalStateSent = true;
  }
}
