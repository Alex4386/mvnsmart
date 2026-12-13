/**
 * Cancelling long synchronous work in the emulator worker (decompressing an archive entry): the worker thread is
 * blocked, so a 'stop' message would wait for it. The shell sets a flag in shared memory instead, which the work polls.
 * Needs SharedArrayBuffer (cross-origin isolation); without it, stop waits for the work to end.
 */

/** Thrown by work that noticed the flag. */
export class CancelledError extends Error {
  constructor(what = 'Cancelled') {
    super(what);
    this.name = 'CancelledError';
  }
}

export class CancelFlag {
  private readonly cell: Int32Array;

  constructor(readonly buffer: SharedArrayBuffer) {
    this.cell = new Int32Array(buffer, 0, 1);
  }

  /** A new flag, or null when shared memory is unavailable. */
  static create(): CancelFlag | null {
    if (typeof SharedArrayBuffer === 'undefined' || !(globalThis as { crossOriginIsolated?: boolean }).crossOriginIsolated) return null;
    return new CancelFlag(new SharedArrayBuffer(Int32Array.BYTES_PER_ELEMENT));
  }

  set(): void {
    Atomics.store(this.cell, 0, 1);
  }

  clear(): void {
    Atomics.store(this.cell, 0, 0);
  }

  get isSet(): boolean {
    return Atomics.load(this.cell, 0) !== 0;
  }
}
