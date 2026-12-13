/**
 * The shell's state outside of components: the emulator client, mounts, run state, stats, logs, audio, GPS and
 * settings. Components subscribe and re-render on change.
 */
import type { DirEntry, FromWorker, InputEvent, MountSpec } from '../shared/protocol';
import { GpsController } from '../gps/controller';
import { AudioPlayer } from './audio';
import { EmulatorClient } from './client';
import { LOG_SOURCE_SHELL } from './constants';
import { LogStore } from './log-store';
import type { CollectedFolder } from './mount';
import { nextMountPath } from './mount-paths';
import { loadSettings, resolveResolution, saveSettings, toEmulatorConfig, type ShellSettings } from './settings';
import { createEmulatorWorker, wasmUrl } from './worker-factory';

export type Phase = 'starting' | 'ready' | 'error' | 'running';

export interface MountInfo {
  cePath: string;
  name: string;
  files: number;
  status: 'mounting' | 'mounted' | 'failed';
  persistent: boolean;
  note?: string;
}

export interface ExitReport {
  state: 'exited' | 'crashed';
  detail: string;
  crash: Extract<FromWorker, { type: 'crash' }> | null;
  exe: string;
}

export interface Stats {
  mips: number;
  fps: number;
  apiCalls: number;
  startedAt: number | null;
}

export interface ShellState {
  phase: Phase;
  initError: string | null;
  mounts: MountInfo[];
  running: string | null;
  lastExit: ExitReport | null;
  stats: Stats;
  settings: ShellSettings;
  /** Screen size in use: the running program's, else the settings'. */
  screen: { width: number; height: number };
  /** Set when the canvas could not be transferred and frames arrive as messages. */
  frameFallback: boolean;
  /** Bumped whenever the guest file system may have changed (explorer windows refresh). */
  fsVersion: number;
}

export class ShellController {
  readonly logs = new LogStore();
  readonly audio = new AudioPlayer((t) => this.log('warn', 'audio', t));
  readonly gps: GpsController;
  private client: EmulatorClient | null = null;
  private listeners = new Set<() => void>();
  private frameSink: ((msg: Extract<FromWorker, { type: 'frame' }>) => void) | null = null;
  private pendingCrash: ExitReport['crash'] = null;
  state: ShellState;

  constructor() {
    const settings = loadSettings();
    this.state = {
      phase: 'starting',
      initError: null,
      mounts: [],
      running: null,
      lastExit: null,
      stats: { mips: 0, fps: 0, apiCalls: 0, startedAt: null },
      settings,
      screen: resolveResolution(settings),
      frameFallback: false,
      fsVersion: 0,
    };
    this.gps = new GpsController((nmea) => this.client?.nmea(nmea));
    this.applyGpsSettings(settings);
  }

  subscribe(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private set(patch: Partial<ShellState>): void {
    this.state = { ...this.state, ...patch };
    for (const fn of this.listeners) fn();
  }

  log(level: 'debug' | 'info' | 'warn' | 'error', source: string, text: string): void {
    this.logs.add(level, source, text);
  }

  /** Starts the worker with the canvas (transferred to it if possible). Call once. */
  start(canvas: HTMLCanvasElement | null): void {
    if (this.client) return;
    this.client = new EmulatorClient(createEmulatorWorker, (m) => this.onMessage(m));
    const transferred = this.client.init(toEmulatorConfig(this.state.settings), canvas, wasmUrl());
    this.set({ frameFallback: !transferred });
  }

  onFrame(fn: ((msg: Extract<FromWorker, { type: 'frame' }>) => void) | null): void {
    this.frameSink = fn;
  }

  private onMessage(m: FromWorker): void {
    switch (m.type) {
      case 'ready':
        this.set({ phase: this.state.running ? 'running' : 'ready', initError: null });
        break;
      case 'initError':
        this.set({ phase: 'error', initError: m.message });
        break;
      case 'log':
        this.logs.add(m.level, m.source, m.text);
        break;
      case 'logs':
        for (const l of m.lines) this.logs.add(l.level, l.source, l.text, l.time);
        break;
      case 'mounted':
        this.set({
          mounts: this.state.mounts.map((x) =>
            x.cePath === m.cePath ? { ...x, status: m.ok ? 'mounted' : 'failed', persistent: m.persistent, note: m.error } : x,
          ),
          fsVersion: this.state.fsVersion + 1,
        });
        break;
      case 'state':
        this.onState(m);
        break;
      case 'crash':
        this.pendingCrash = m;
        this.log('error', 'emulator', `Crash: ${m.reason} at pc=0x${(m.pc >>> 0).toString(16).padStart(8, '0')}`);
        break;
      case 'frame':
        this.frameSink?.(m);
        break;
      case 'audio':
        this.audio.handle(m);
        break;
      case 'stats':
        this.set({ stats: { ...this.state.stats, mips: m.mips, fps: m.frames, apiCalls: m.apiCalls } });
        break;
      case 'listResult':
        break; // resolved inside the client
    }
  }

  private onState(m: Extract<FromWorker, { type: 'state' }>): void {
    if (m.state === 'running') {
      this.set({ phase: 'running', stats: { mips: 0, fps: 0, apiCalls: 0, startedAt: Date.now() } });
      return;
    }
    if (m.state === 'exited' || m.state === 'crashed') {
      const exe = this.state.running ?? '';
      const crashed = m.state === 'crashed' || this.pendingCrash !== null;
      this.set({
        phase: 'ready',
        running: null,
        lastExit: { state: crashed ? 'crashed' : 'exited', detail: m.detail ?? '', crash: this.pendingCrash, exe },
        screen: resolveResolution(this.state.settings),
        stats: { ...this.state.stats, startedAt: null },
        fsVersion: this.state.fsVersion + 1,
      });
      this.pendingCrash = null;
      this.audio.stop(null);
      this.log(crashed ? 'error' : 'info', LOG_SOURCE_SHELL, `${exe || 'Program'} ${crashed ? 'crashed' : 'exited'}${m.detail ? `: ${m.detail}` : ''}`);
    }
  }

  // ── Actions ──

  run(exePath: string, args: string): void {
    if (!this.client || this.state.phase !== 'ready') return;
    this.audio.unlock();
    this.pendingCrash = null;
    this.set({ running: exePath, lastExit: null, screen: resolveResolution(this.state.settings) });
    this.log('info', LOG_SOURCE_SHELL, `Run ${exePath}${args ? ` ${args}` : ''}`);
    this.client.run(exePath, args);
  }

  stop(): void {
    this.client?.stop();
  }

  input(ev: InputEvent): void {
    if (this.state.phase === 'running') this.client?.input(ev);
  }

  list(cePath: string): Promise<DirEntry[]> {
    if (!this.client) return Promise.reject(new Error('The emulator is not started'));
    return this.client.list(cePath);
  }

  dismissExit(): void {
    this.set({ lastExit: null });
  }

  /** Mounts a collected folder at the next free storage-card path. */
  mountFolder(folder: CollectedFolder): string {
    const cePath = nextMountPath(this.state.mounts.map((m) => m.cePath));
    const spec: MountSpec = { cePath, files: folder.files, dirs: folder.dirs, overlayKey: folder.name };
    this.client?.mount(spec);
    this.set({ mounts: [...this.state.mounts, { cePath, name: folder.name, files: folder.files.length, status: 'mounting', persistent: false }] });
    this.log('info', LOG_SOURCE_SHELL, `Mounting "${folder.name}" (${folder.files.length} files) at ${cePath}`);
    return cePath;
  }

  unmount(cePath: string): void {
    if (this.state.running) return;
    this.client?.unmount(cePath);
    this.set({ mounts: this.state.mounts.filter((m) => m.cePath !== cePath), fsVersion: this.state.fsVersion + 1 });
  }

  updateSettings(patch: Partial<ShellSettings>): void {
    const prev = this.state.settings;
    const settings = { ...prev, ...patch };
    saveSettings(settings);
    const before = JSON.stringify(toEmulatorConfig(prev));
    const cfg = toEmulatorConfig(settings);
    // The worker applies it at once when idle, otherwise at the next run.
    if (JSON.stringify(cfg) !== before) this.client?.setConfig(cfg);
    this.set({ settings, screen: this.state.running ? this.state.screen : resolveResolution(settings) });
    this.applyGpsSettings(settings, prev);
  }

  private applyGpsSettings(s: ShellSettings, prev?: ShellSettings): void {
    if (!prev || prev.simLat !== s.simLat || prev.simLon !== s.simLon) {
      if (this.gps.sim.snapshot().mode === 'static') this.gps.sim.setPosition({ lat: s.simLat, lon: s.simLon });
    }
    if (!prev || prev.gpsMode !== s.gpsMode) this.gps.setMode(s.gpsMode);
    else this.gps.simChanged();
  }

  dispose(): void {
    this.gps.dispose();
    this.audio.dispose();
    this.client?.terminate();
    this.client = null;
  }
}
