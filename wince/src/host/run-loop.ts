/**
 * Drives wce_emu_step: back-to-back steps while busy (yielding to the event loop between slices through a
 * MessageChannel, which is not clamped like setTimeout(0)), and sleeping until next_wake or a kick() when idle.
 */
import { SLICE_MS, STEP_BUSY, STEP_EXITED, STEP_IDLE } from './constants';

export interface LoopScheduler {
  /** Runs fn on the next event-loop turn, after pending messages. */
  yieldNow(fn: () => void): void;
  /** Runs fn after ms; returns a cancel function. */
  after(ms: number, fn: () => void): () => void;
  now(): number;
}

export function browserScheduler(): LoopScheduler {
  const ch = new MessageChannel();
  const queue: Array<() => void> = [];
  ch.port1.onmessage = () => queue.shift()?.();
  return {
    yieldNow(fn) {
      queue.push(fn);
      ch.port2.postMessage(0);
    },
    after(ms, fn) {
      const id = setTimeout(fn, ms);
      return () => clearTimeout(id);
    },
    now: () => performance.now(),
  };
}

export interface LoopTarget {
  /** One wce_emu_step; returns STEP_*. */
  step(): number;
  /** wce_emu_next_wake: monotonic ms, Infinity = nothing scheduled. */
  nextWake(): number;
  /** Called once when step reports the process has exited. */
  exited(): void;
}

export class RunLoop {
  private active = false;
  /** A turn is queued with yieldNow. */
  private queued = false;
  private cancelTimer: (() => void) | null = null;

  constructor(
    private readonly target: LoopTarget,
    private readonly sched: LoopScheduler,
  ) {}

  get running(): boolean {
    return this.active;
  }

  start(): void {
    this.active = true;
    this.kick();
  }

  stop(): void {
    this.active = false;
    this.cancelTimer?.();
    this.cancelTimer = null;
  }

  /** Something happened (input, GPS data, stop request): run soon even if idle. */
  kick(): void {
    if (!this.active || this.queued) return;
    this.cancelTimer?.();
    this.cancelTimer = null;
    this.queued = true;
    this.sched.yieldNow(() => {
      this.queued = false;
      this.turn();
    });
  }

  private turn(): void {
    if (!this.active) return;
    const start = this.sched.now();
    let r: number;
    do {
      r = this.target.step();
    } while (r === STEP_BUSY && this.active && this.sched.now() - start < SLICE_MS);
    if (!this.active) return;
    if (r === STEP_EXITED) {
      this.stop();
      this.target.exited();
      return;
    }
    if (r === STEP_IDLE) {
      const wake = this.target.nextWake();
      if (Number.isFinite(wake)) {
        const delay = Math.max(0, wake - this.sched.now());
        this.cancelTimer = this.sched.after(delay, () => {
          this.cancelTimer = null;
          this.kick();
        });
      }
      return; // otherwise sleep until kick()
    }
    this.kick();
  }
}
