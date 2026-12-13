/**
 * waveOut streams with WebAudio: each 'data' message (interleaved s16le PCM) becomes an AudioBuffer scheduled right
 * after the stream's previous one, so consecutive buffers play without gaps. The emulator keeps its own clock, so
 * nothing is reported back; data arriving while audio is locked (no user gesture yet) is dropped rather than
 * piled up to play late.
 */
import type { FromWorker } from '../shared/protocol';
import { WAVE_MIN_RATE, WAVE_START_LEAD_S } from './constants';

type WaveMsg = Extract<FromWorker, { type: 'wave' }>;

export interface AudioOut {
  ctx: AudioContext;
  dest: AudioNode;
}

interface Stream {
  channels: number;
  rate: number;
  /** AudioContext time the next buffer starts at. */
  next: number;
  sources: Set<AudioBufferSourceNode>;
}

/** s16le interleaved → planar float in [-1, 1). Rates below what WebAudio accepts are repeated up to it. */
export function toPlanar(pcm: ArrayBuffer, channels: number, rate: number): { planes: Float32Array<ArrayBuffer>[]; rate: number } {
  const s = new Int16Array(pcm, 0, Math.floor(pcm.byteLength / 2));
  const frames = Math.floor(s.length / channels);
  const factor = rate >= WAVE_MIN_RATE ? 1 : Math.ceil(WAVE_MIN_RATE / rate);
  const planes = Array.from({ length: channels }, () => new Float32Array(frames * factor));
  for (let i = 0; i < frames; i++) {
    for (let c = 0; c < channels; c++) {
      const v = s[i * channels + c] / 32768;
      for (let k = 0; k < factor; k++) planes[c][i * factor + k] = v;
    }
  }
  return { planes, rate: rate * factor };
}

export class WaveStreams {
  private streams = new Map<number, Stream>();

  constructor(private readonly out: () => AudioOut | null) {}

  handle(msg: WaveMsg): void {
    switch (msg.op) {
      case 'open':
        this.close(msg.id);
        this.streams.set(msg.id, { channels: Math.max(1, msg.channels), rate: msg.rate, next: 0, sources: new Set() });
        break;
      case 'data':
        this.write(msg.id, msg.pcm);
        break;
      case 'reset':
        this.reset(msg.id);
        break;
      case 'close':
        this.close(msg.id);
        break;
    }
  }

  private write(id: number, pcm: ArrayBuffer): void {
    const s = this.streams.get(id);
    const o = this.out();
    if (!s || !o || pcm.byteLength < 2 * s.channels) return;
    if (o.ctx.state !== 'running') {
      void o.ctx.resume().catch(() => undefined);
      return;
    }
    const { planes, rate } = toPlanar(pcm, s.channels, s.rate);
    const buf = o.ctx.createBuffer(s.channels, planes[0].length, rate);
    planes.forEach((p, c) => buf.copyToChannel(p, c));
    const src = o.ctx.createBufferSource();
    src.buffer = buf;
    src.connect(o.dest);
    // After an underrun (or at the start) begin a little ahead, so the next buffers can follow seamlessly.
    const now = o.ctx.currentTime;
    if (s.next < now) s.next = now + WAVE_START_LEAD_S;
    src.start(s.next);
    s.next += buf.duration;
    s.sources.add(src);
    src.onended = () => {
      s.sources.delete(src);
      src.disconnect();
    };
  }

  private reset(id: number): void {
    const s = this.streams.get(id);
    if (!s) return;
    for (const src of s.sources) {
      try {
        src.stop();
      } catch {
        // not started or already stopped
      }
      src.disconnect();
    }
    s.sources.clear();
    s.next = 0;
  }

  private close(id: number): void {
    this.reset(id);
    this.streams.delete(id);
  }

  /** Keeps the streams open but forgets their schedule (the audio context was replaced; its clock starts over). */
  restartTiming(): void {
    for (const id of this.streams.keys()) this.reset(id);
  }

  /** Stops and forgets every stream (the program ended). */
  closeAll(): void {
    for (const id of [...this.streams.keys()]) this.close(id);
  }
}
