/**
 * The shell's state outside of components: the emulator client, mounts, run state, stats, logs, audio, GPS and
 * settings. Components subscribe and re-render on change.
 */
import { CancelFlag } from '../shared/cancel';
import type { DirEntry, FromWorker, InputEvent, MountSpec } from '../shared/protocol';
import { GpsController } from '../gps/controller';
import { AudioPlayer } from './audio';
import { EmulatorClient } from './client';
import { LOG_SOURCE_SHELL } from './constants';
import { LogStore } from './log-store';
import type { CollectedFolder } from './mount';
import { nextMountPath } from './mount-paths';
import {
  loadProfiles,
  profileFromSettings,
  settingsFromProfile,
  storeProfiles,
  upsertProfile,
  type Autorun,
  type DeviceProfile,
  type ProfileMount,
  type SavedProfile,
} from './profiles';
import { loadSettings, resolveResolution, saveSettings, toEmulatorConfig, type ShellSettings } from './settings';
import type { BusyProgress } from '../shared/busy';
import { createEmulatorWorker, wasmUrl } from './worker-factory';

export type Phase = 'starting' | 'ready' | 'error' | 'running';

export interface MountInfo {
  cePath: string;
  name: string;
  files: number;
  status: 'mounting' | 'mounted' | 'failed';
  persistent: boolean;
  note?: string;
  /** Archive URL it was read from (kept when the setup is saved as a profile). */
  url?: string;
}

/** The profile applied last: its mounts and autorun drive what happens next. */
export interface ActiveProfile {
  /** Saved profile id, or null for an imported or found one that was not saved. */
  id: string | null;
  name: string;
  mounts: ProfileMount[];
  autorun: Autorun | null;
  /**
   * Profile mount paths still waiting for a folder or archive the user picks (the next mounts go there, in order).
   * Mounts with an archive URL are not listed: the caller mounts them.
   */
  pending: string[];
  /** Run the autorun program once every profile mount is ready. */
  autorunArmed: boolean;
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
  profile: ActiveProfile | null;
  /** Saved profiles (localStorage). */
  profiles: SavedProfile[];
  /** What the worker is blocked on (extracting or decompressing archive data) and how far it got, or null. */
  busy: BusyProgress | null;
  /** The program plays sound the browser keeps muted until a tap or key press (Safari after the page was hidden). */
  audioBlocked: boolean;
}

export class ShellController {
  /** Shared with the worker: set on stop (see shared/cancel.ts). */
  private readonly cancel = CancelFlag.create();
  readonly logs = new LogStore();
  readonly audio = new AudioPlayer(
    (t) => this.log('warn', 'audio', t),
    (blocked) => this.set({ audioBlocked: blocked }),
  );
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
      busy: null,
      audioBlocked: false,
      stats: { mips: 0, fps: 0, apiCalls: 0, startedAt: null },
      settings,
      screen: resolveResolution(settings),
      frameFallback: false,
      fsVersion: 0,
      profile: null,
      profiles: loadProfiles(),
    };
    this.gps = new GpsController((fix, time) => this.client?.gpsFix(fix, time));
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
    const transferred = this.client.init(toEmulatorConfig(this.state.settings), canvas, wasmUrl(), this.cancel?.buffer);
    this.set({ frameFallback: !transferred });
  }

  onFrame(fn: ((msg: Extract<FromWorker, { type: 'frame' }>) => void) | null): void {
    this.frameSink = fn;
  }

  private onMessage(m: FromWorker): void {
    switch (m.type) {
      case 'ready':
        this.set({ phase: this.state.running ? 'running' : 'ready', initError: null });
        this.maybeAutorun();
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
      case 'mounted': {
        const p = this.state.profile;
        // A failed profile mount goes back to waiting for a folder.
        const back = !m.ok && p?.mounts.some((x) => x.cePath === m.cePath) && !p.pending.includes(m.cePath);
        this.set({
          profile: back && p ? { ...p, pending: [m.cePath, ...p.pending] } : p,
          mounts: this.state.mounts.map((x) =>
            x.cePath === m.cePath ? { ...x, status: m.ok ? 'mounted' : 'failed', persistent: m.persistent, note: m.error } : x,
          ),
          fsVersion: this.state.fsVersion + 1,
        });
        this.maybeAutorun();
        break;
      }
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
      case 'wave':
        this.audio.handleWave(m);
        break;
      case 'busy':
        this.set({ busy: m.progress });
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
    // `running` is set before the worker confirms (it may be busy extracting the exe): no second start meanwhile.
    if (!this.client || this.state.phase !== 'ready' || this.state.running) return;
    this.audio.unlock();
    this.pendingCrash = null;
    this.set({ running: exePath, lastExit: null, screen: resolveResolution(this.state.settings) });
    this.log('info', LOG_SOURCE_SHELL, `Run ${exePath}${args ? ` ${args}` : ''}`);
    this.client.run(exePath, args);
  }

  stop(): void {
    // Interrupts a decompression the worker is blocked in; the worker clears it when it handles the stop.
    this.cancel?.set();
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

  /**
   * Mounts a collected folder at `at`, else at the first profile mount still waiting, else at the next free
   * storage-card path. `url` records the archive URL it came from.
   */
  mountFolder(folder: CollectedFolder, opts: { at?: string; url?: string } = {}): string {
    const p = this.state.profile;
    const cePath = opts.at ?? p?.pending[0] ?? nextMountPath(this.state.mounts.map((m) => m.cePath));
    const spec: MountSpec = { cePath, files: folder.files, dirs: folder.dirs, overlayKey: folder.name };
    this.client?.mount(spec);
    const lower = cePath.toLowerCase();
    this.set({
      mounts: [
        ...this.state.mounts.filter((m) => m.cePath.toLowerCase() !== lower),
        { cePath, name: folder.name, files: folder.files.length, status: 'mounting', persistent: false, url: opts.url },
      ],
      profile: p ? { ...p, pending: p.pending.filter((x) => x.toLowerCase() !== lower) } : p,
    });
    this.log('info', LOG_SOURCE_SHELL, `Mounting "${folder.name}" (${folder.files.length} files) at ${cePath}`);
    return cePath;
  }

  unmount(cePath: string): void {
    if (this.state.running) return;
    this.client?.unmount(cePath);
    const p = this.state.profile;
    // Unmounting a profile mount makes it wait for a folder again.
    const back = p?.mounts.some((x) => x.cePath === cePath) && !p.pending.includes(cePath);
    this.set({
      mounts: this.state.mounts.filter((m) => m.cePath !== cePath),
      fsVersion: this.state.fsVersion + 1,
      profile: back && p ? { ...p, pending: [...p.pending, cePath] } : p,
    });
  }

  // ── Profiles ──

  /**
   * Applies a profile: its device settings now (the worker takes them when idle, else at the next run), its mounts
   * as paths waiting for folders, and its autorun once they are ready. Returns the mounts with an archive URL, which
   * the caller mounts (they need the archive reader and its progress UI).
   */
  applyProfile(profile: DeviceProfile, meta: { id?: string | null; name?: string } = {}): ProfileMount[] {
    this.updateSettings(settingsFromProfile(profile));
    const mounted = new Set(this.state.mounts.filter((m) => m.status !== 'failed').map((m) => m.cePath.toLowerCase()));
    const mounts = profile.mounts ?? [];
    const name = meta.name ?? profile.name ?? 'Profile';
    this.set({
      profile: {
        id: meta.id ?? null,
        name,
        mounts,
        autorun: profile.autorun ?? null,
        pending: mounts.filter((m) => !m.url && !mounted.has(m.cePath.toLowerCase())).map((m) => m.cePath),
        autorunArmed: !!profile.autorun,
      },
    });
    this.log('info', LOG_SOURCE_SHELL, `Applied profile "${name}"`);
    this.maybeAutorun();
    return mounts.filter((m) => m.url && !mounted.has(m.cePath.toLowerCase()));
  }

  /** Forgets the active profile (its settings stay). */
  clearProfile(): void {
    this.set({ profile: null });
  }

  /** The current setup as a profile: settings, the mounts (archive URLs kept) and the autorun. */
  currentProfile(name?: string, autorun?: Autorun | null): DeviceProfile {
    const p = this.state.profile;
    const mounts: ProfileMount[] = this.state.mounts
      .filter((m) => m.status !== 'failed')
      .map((m) => {
        const prev = p?.mounts.find((x) => x.cePath.toLowerCase() === m.cePath.toLowerCase());
        const out: ProfileMount = { cePath: m.cePath };
        if (prev?.hostDir) out.hostDir = prev.hostDir;
        if (m.url ?? prev?.url) out.url = m.url ?? prev?.url;
        return out;
      });
    for (const m of p?.mounts ?? []) {
      if (!mounts.some((x) => x.cePath.toLowerCase() === m.cePath.toLowerCase())) mounts.push(m);
    }
    return profileFromSettings(this.state.settings, { name: name ?? p?.name, mounts, autorun: autorun === undefined ? p?.autorun : autorun });
  }

  /** Saves a profile under `name` (replacing one with the same name) and makes it the active one when `activate`. */
  saveProfile(name: string, profile: DeviceProfile, activate = false): SavedProfile {
    const { list, saved } = upsertProfile(this.state.profiles, name, profile, Date.now());
    storeProfiles(list);
    const p = this.state.profile;
    this.set({ profiles: list, profile: activate && p ? { ...p, id: saved.id, name: saved.name, autorun: saved.profile.autorun ?? null } : p });
    return saved;
  }

  renameProfile(id: string, name: string): void {
    const trimmed = name.trim();
    if (!trimmed) return;
    const list = this.state.profiles.map((x) => (x.id === id ? { ...x, name: trimmed, profile: { ...x.profile, name: trimmed } } : x));
    storeProfiles(list);
    const p = this.state.profile;
    this.set({ profiles: list, profile: p?.id === id ? { ...p, name: trimmed } : p });
  }

  /** Replaces a saved profile's mounts (e.g. to drop an archive URL so the mount is asked for instead). */
  setProfileMounts(id: string, mounts: ProfileMount[]): void {
    const list = this.state.profiles.map((x) => {
      if (x.id !== id) return x;
      const profile = { ...x.profile };
      if (mounts.length) profile.mounts = mounts;
      else delete profile.mounts;
      return { ...x, profile };
    });
    storeProfiles(list);
    const p = this.state.profile;
    this.set({ profiles: list, profile: p?.id === id ? { ...p, mounts } : p });
  }

  deleteProfile(id: string): void {
    const list = this.state.profiles.filter((x) => x.id !== id);
    storeProfiles(list);
    const p = this.state.profile;
    this.set({ profiles: list, profile: p?.id === id ? { ...p, id: null } : p });
  }

  /** Runs the active profile's autorun program. */
  runAutorun(): void {
    const a = this.state.profile?.autorun;
    if (a) this.run(a.exe, a.args);
  }

  /** Starts the armed autorun once the emulator is idle and every profile mount (archive URLs too) is mounted. */
  private maybeAutorun(): void {
    const p = this.state.profile;
    if (!p?.autorunArmed || !p.autorun || this.state.phase !== 'ready' || p.pending.length) return;
    const ready = (path: string) => this.state.mounts.some((m) => m.status === 'mounted' && m.cePath.toLowerCase() === path.toLowerCase());
    if (!p.mounts.every((m) => ready(m.cePath))) return;
    this.set({ profile: { ...p, autorunArmed: false } });
    this.run(p.autorun.exe, p.autorun.args);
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
