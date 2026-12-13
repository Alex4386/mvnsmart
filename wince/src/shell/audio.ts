/** Plays the worker's 'audio' (PlaySound) and 'wave' (waveOut stream) messages with WebAudio. Main thread only. */
import type { FromWorker } from '../shared/protocol';
import { AUDIO_RESUME_TIMEOUT_MS, WAVE_VOLUME_CHANNEL_MAX } from './constants';
import { WaveStreams } from './wave-stream';

type AudioMsg = Extract<FromWorker, { type: 'audio' }>;

/** CE volume DWORD (low word = left, high word = right) → gain 0..1. Mono output, so the louder channel wins. */
export function volumeToGain(value: number): number {
  const v = value >>> 0;
  const left = v & 0xffff;
  const right = v >>> 16;
  return Math.max(left, right) / WAVE_VOLUME_CHANNEL_MAX;
}

export class AudioPlayer {
  private ctx: AudioContext | null = null;
  private gain: GainNode | null = null;
  private volume = 1;
  private playing = new Map<number, AudioBufferSourceNode>();
  /**
   * Latest play request per id. Decoding is asynchronous, so a decode that finishes after a newer play or a stop of
   * the same id (its token is no longer current) is dropped instead of starting a second, overlapping sound.
   */
  private current = new Map<number, number>();
  private nextToken = 1;
  private readonly waves = new WaveStreams(() => {
    const ctx = this.context();
    return ctx && this.gain ? { ctx, dest: this.gain } : null;
  });

  /** The program has sent sound since it started (so a context that is not running means it goes unheard). */
  private wanted = false;
  private blocked = false;

  /** `onBlocked` hears when sound the program plays cannot be heard until a gesture (and when that ends). */
  constructor(
    private readonly onError: (text: string) => void,
    private readonly onBlocked: (blocked: boolean) => void = () => undefined,
  ) {}

  /** Sound is being played but the browser keeps the output suspended: a tap or key press is needed. */
  get isBlocked(): boolean {
    return this.blocked;
  }

  private update(): void {
    const b = this.wanted && this.ctx !== null && (this.ctx.state !== 'running' || this.stale);
    if (b === this.blocked) return;
    this.blocked = b;
    this.onBlocked(b);
  }

  private demand(): void {
    this.wanted = true;
    this.update();
  }

  /**
   * The context cannot be trusted to play again, so the next gesture replaces it: a resume did not bring it back,
   * or the system interrupted it (iOS lock screen, call, another app's audio). WebKit can leave such a context
   * 'interrupted' for good, never settle its resume(), or report 'running' while staying silent.
   */
  private stale = false;

  /** The context changed state: an interruption, or a stop while the page was hidden, makes it stale. */
  private stateChanged(ctx: AudioContext): void {
    if (this.ctx !== ctx) return;
    const state = ctx.state as string;
    const hidden = typeof document !== 'undefined' && document.visibilityState === 'hidden';
    if (state === 'interrupted' || (state !== 'running' && hidden)) this.stale = true;
    this.update();
  }

  /**
   * Browsers keep AudioContexts suspended until a user gesture, and Safari suspends or interrupts them again when
   * the page goes to the background; call this from every gesture. Synchronous on purpose: the resume (or the
   * replacement context) must start inside the gesture.
   */
  unlock(): void {
    if (this.ctx && (this.stale || this.ctx.state === 'closed')) this.replaceContext();
    const ctx = this.context();
    if (!ctx || ctx.state === 'running') {
      this.update(); // a replacement context created in the gesture can start out running
      return;
    }
    this.primeOutput(ctx);
    let settled = false;
    const fail = () => {
      settled = true;
      if (this.ctx === ctx && ctx.state !== 'running') this.stale = true;
      this.update();
    };
    ctx.resume().then(fail, fail);
    // A resume that never settles (seen on iOS after the lock screen) also means: replace it on the next tap.
    setTimeout(() => {
      if (!settled) fail();
    }, AUDIO_RESUME_TIMEOUT_MS);
  }

  /** Back from the background without a gesture: desktop browsers resume an already-allowed context here. */
  wake(): void {
    const ctx = this.ctx;
    if (ctx && !this.stale && ctx.state !== 'running' && ctx.state !== 'closed') void ctx.resume().catch(() => undefined);
    this.update(); // a context made stale while hidden shows the "tap for sound" button now
  }

  /** A silent one-sample buffer started in the gesture: older iOS unlocks output only on a source started there. */
  private primeOutput(ctx: AudioContext): void {
    try {
      const src = ctx.createBufferSource();
      src.buffer = ctx.createBuffer(1, 1, ctx.sampleRate);
      src.connect(ctx.destination);
      src.start();
      src.onended = () => src.disconnect();
    } catch {
      // nothing to prime with
    }
  }

  /** Drops a context that cannot come back; sounds on it are gone, wave streams restart their timing on the new one. */
  private replaceContext(): void {
    for (const k of [...this.playing.keys()]) this.stopOne(k);
    this.waves.restartTiming();
    if (this.ctx) this.ctx.onstatechange = null;
    void this.ctx?.close().catch(() => undefined);
    this.ctx = null;
    this.gain = null;
    this.stale = false;
  }

  private context(): AudioContext | null {
    if (this.ctx) return this.ctx;
    if (typeof AudioContext === 'undefined') return null;
    const ctx = new AudioContext();
    this.ctx = ctx;
    ctx.onstatechange = () => this.stateChanged(ctx);
    this.gain = this.ctx.createGain();
    this.gain.gain.value = this.volume;
    this.gain.connect(this.ctx.destination);
    return this.ctx;
  }

  handleWave(msg: Extract<FromWorker, { type: 'wave' }>): void {
    this.waves.handle(msg); // first: the first data creates the context the check looks at
    if (msg.op === 'data') this.demand();
  }

  handle(msg: AudioMsg): void {
    switch (msg.op) {
      case 'play':
        void this.play(msg.id, msg.wav, msg.loop);
        break;
      case 'stop':
        this.stop(msg.id);
        break;
      case 'volume':
        this.volume = volumeToGain(msg.value);
        if (this.gain && this.ctx) this.gain.gain.setValueAtTime(this.volume, this.ctx.currentTime);
        break;
    }
  }

  private async play(id: number, wav: ArrayBuffer, loop: boolean): Promise<void> {
    const ctx = this.context();
    if (!ctx || !this.gain) return;
    this.demand();
    this.stopOne(id);
    const token = this.nextToken++;
    this.current.set(id, token);
    let buf: AudioBuffer;
    try {
      // decodeAudioData detaches its argument; keep the original intact for the caller.
      buf = await ctx.decodeAudioData(wav.slice(0));
    } catch (e) {
      if (this.current.get(id) === token) this.current.delete(id);
      this.onError(`Cannot decode sound ${id}: ${(e as Error).message ?? e}`);
      return;
    }
    if (this.current.get(id) !== token || this.ctx !== ctx) return; // superseded or stopped meanwhile
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.loop = loop;
    src.connect(this.gain);
    src.onended = () => {
      if (this.playing.get(id) === src) {
        this.playing.delete(id);
        if (this.current.get(id) === token) this.current.delete(id);
      }
    };
    this.playing.set(id, src);
    if (ctx.state === 'suspended') void ctx.resume().catch(() => undefined);
    src.start();
  }

  private stopOne(id: number): void {
    const src = this.playing.get(id);
    if (src) {
      this.playing.delete(id);
      try {
        src.stop();
      } catch {
        // already stopped
      }
      src.disconnect();
    }
    this.current.delete(id); // a decode still in flight for this id will not start
  }

  stop(id: number | null): void {
    if (id === null) {
      this.waves.closeAll();
      for (const k of [...this.playing.keys()]) this.stopOne(k);
      this.current.clear();
      this.wanted = false; // the program ended
      this.update();
    } else {
      this.stopOne(id);
    }
  }

  dispose(): void {
    this.stop(null);
    void this.ctx?.close().catch(() => undefined);
    this.ctx = null;
    this.gain = null;
  }
}
