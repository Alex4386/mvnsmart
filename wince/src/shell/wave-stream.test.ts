import { describe, expect, it } from 'vitest';
import { WAVE_START_LEAD_S } from './constants';
import { toPlanar, WaveStreams, type AudioOut } from './wave-stream';

function fakeOut(state = 'running') {
  const starts: Array<{ at: number; frames: number; rate: number; stopped: boolean }> = [];
  const ctx = {
    state,
    currentTime: 1,
    resume: () => Promise.resolve(),
    createBuffer: (channels: number, frames: number, rate: number) => ({
      numberOfChannels: channels,
      length: frames,
      sampleRate: rate,
      duration: frames / rate,
      copyToChannel() {},
    }),
    createBufferSource() {
      const rec = { at: -1, frames: 0, rate: 0, stopped: false };
      const src = {
        buffer: null as null | { length: number; sampleRate: number },
        onended: null,
        connect() {},
        disconnect() {},
        start(at: number) {
          rec.at = at;
          rec.frames = src.buffer!.length;
          rec.rate = src.buffer!.sampleRate;
          starts.push(rec);
        },
        stop() {
          rec.stopped = true;
        },
      };
      return src;
    },
  };
  return { out: { ctx, dest: {} } as unknown as AudioOut, ctx, starts };
}

const pcm = (frames: number, channels = 1) => new Int16Array(frames * channels).buffer;

describe('waveOut streams', () => {
  it('converts interleaved s16 to planes and lifts very low rates', () => {
    const { planes, rate } = toPlanar(new Int16Array([16384, -32768, 0, 32767]).buffer, 2, 8000);
    expect(rate).toBe(8000);
    expect(Array.from(planes[0])).toEqual([0.5, 0]);
    expect(Array.from(planes[1])).toEqual([-1, 32767 / 32768]);
    const low = toPlanar(new Int16Array([1000, 2000]).buffer, 1, 1000);
    expect(low.rate).toBe(3000);
    expect(low.planes[0].length).toBe(6);
  });

  it('schedules buffers back to back and restarts after a reset', () => {
    const f = fakeOut();
    const w = new WaveStreams(() => f.out);
    w.handle({ type: 'wave', op: 'open', id: 1, channels: 1, rate: 8000 });
    w.handle({ type: 'wave', op: 'data', id: 1, pcm: pcm(800) });
    w.handle({ type: 'wave', op: 'data', id: 1, pcm: pcm(400) });
    expect(f.starts.map((s) => s.at)).toEqual([1 + WAVE_START_LEAD_S, 1 + WAVE_START_LEAD_S + 0.1]);
    w.handle({ type: 'wave', op: 'reset', id: 1 });
    expect(f.starts.every((s) => s.stopped)).toBe(true);
    f.ctx.currentTime = 5;
    w.handle({ type: 'wave', op: 'data', id: 1, pcm: pcm(80) });
    expect(f.starts.at(-1)!.at).toBe(5 + WAVE_START_LEAD_S);
    w.handle({ type: 'wave', op: 'close', id: 1 });
    w.handle({ type: 'wave', op: 'data', id: 1, pcm: pcm(80) });
    expect(f.starts).toHaveLength(3);
  });

  it('drops data while audio is still locked', () => {
    const f = fakeOut('suspended');
    const w = new WaveStreams(() => f.out);
    w.handle({ type: 'wave', op: 'open', id: 2, channels: 2, rate: 22050 });
    w.handle({ type: 'wave', op: 'data', id: 2, pcm: pcm(100, 2) });
    expect(f.starts).toHaveLength(0);
  });
});
