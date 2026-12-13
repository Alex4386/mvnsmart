/** Main-thread side of the worker protocol (shared/protocol.ts). */
import type { DirEntry, EmulatorConfig, FromWorker, GpsFix, InputEvent, MountSpec, ToWorker } from '../shared/protocol';
import type { WorkerFactory } from './worker-factory';

export type ClientListener = (msg: FromWorker) => void;

export class EmulatorClient {
  private readonly worker: Worker;
  private ready = false;
  /** Messages sent before 'ready' (except init), delivered in order once the worker is ready. */
  private queue: Array<{ msg: ToWorker; transfer: Transferable[] }> = [];
  private nextReqId = 1;
  private pending = new Map<number, { resolve: (e: DirEntry[]) => void; reject: (err: Error) => void }>();
  private terminated = false;
  private wasmUrl = '';

  constructor(factory: WorkerFactory, private readonly listener: ClientListener) {
    this.worker = factory();
    this.worker.onmessage = (ev: MessageEvent<FromWorker>) => this.onMessage(ev.data);
    this.worker.onerror = (ev: ErrorEvent) => {
      ev.preventDefault();
      this.listener({ type: 'log', level: 'error', source: 'worker', text: `Worker error: ${ev.message || 'unknown'}` });
    };
    this.worker.onmessageerror = () =>
      this.listener({ type: 'log', level: 'error', source: 'worker', text: 'Could not deserialize a worker message' });
  }

  get isReady(): boolean {
    return this.ready;
  }

  /**
   * Starts the worker. If the canvas supports transferControlToOffscreen it is handed over (and can never be drawn
   * from the main thread again); otherwise the worker posts 'frame' messages.
   * Returns true if the canvas was transferred.
   */
  init(config: EmulatorConfig, canvas: HTMLCanvasElement | null, wasmUrl: string, cancel?: SharedArrayBuffer): boolean {
    this.wasmUrl = wasmUrl;
    let offscreen: OffscreenCanvas | undefined;
    if (canvas && typeof canvas.transferControlToOffscreen === 'function') {
      canvas.width = config.screenWidth;
      canvas.height = config.screenHeight;
      offscreen = canvas.transferControlToOffscreen();
    }
    const msg: ToWorker = { type: 'init', config, canvas: offscreen, wasmUrl, cancel };
    this.worker.postMessage(msg, offscreen ? [offscreen] : []);
    return !!offscreen;
  }

  private post(msg: ToWorker, transfer: Transferable[] = []): void {
    if (this.terminated) return;
    if (this.ready) this.worker.postMessage(msg, transfer);
    else this.queue.push({ msg, transfer });
  }

  mount(spec: MountSpec): void {
    this.post({ type: 'mount', spec });
  }

  unmount(cePath: string): void {
    this.post({ type: 'unmount', cePath });
  }

  run(exePath: string, cmdLine: string): void {
    this.post({ type: 'run', exePath, cmdLine });
  }

  stop(): void {
    this.post({ type: 'stop' });
  }

  input(event: InputEvent): void {
    // Input before the worker is ready is meaningless; drop it rather than replaying stale events.
    if (this.ready) this.worker.postMessage({ type: 'input', event } satisfies ToWorker);
  }

  gpsFix(fix: GpsFix | null, time: number): void {
    if (this.ready) this.worker.postMessage({ type: 'gpsFix', fix, time } satisfies ToWorker);
  }

  setConfig(config: Partial<EmulatorConfig>): void {
    this.post({ type: 'setConfig', config });
  }

  /** Lists a CE directory. Rejects with the worker's error text. */
  list(cePath: string): Promise<DirEntry[]> {
    const reqId = this.nextReqId++;
    return new Promise((resolve, reject) => {
      this.pending.set(reqId, { resolve, reject });
      this.post({ type: 'list', reqId, cePath });
    });
  }

  terminate(): void {
    this.terminated = true;
    this.worker.terminate();
    for (const p of this.pending.values()) p.reject(new Error('emulator restarted'));
    this.pending.clear();
    this.queue = [];
  }

  private onMessage(msg: FromWorker): void {
    if (this.terminated) return;
    if (msg.type === 'ready' && !this.ready) {
      this.ready = true;
      const q = this.queue;
      this.queue = [];
      for (const { msg: m, transfer } of q) this.worker.postMessage(m, transfer);
    } else if (msg.type === 'listResult') {
      const p = this.pending.get(msg.reqId);
      if (p) {
        this.pending.delete(msg.reqId);
        if (msg.entries) p.resolve(msg.entries);
        else p.reject(new Error(msg.error ?? 'cannot list directory'));
      }
      return;
    }
    this.listener(msg);
  }
}
