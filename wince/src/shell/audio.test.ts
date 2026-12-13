import { afterEach, describe, expect, it, vi } from 'vitest';
import { AudioPlayer, volumeToGain } from './audio';

/** A fake AudioContext whose decodes finish when the test says so. */
function installFakeAudio() {
  const decodes: Array<() => void> = [];
  const started: Array<{ loop: boolean; stopped: boolean }> = [];
  class FakeCtx {
    state = 'running';
    currentTime = 0;
    destination = {};
    createGain() {
      return { gain: { value: 1, setValueAtTime() {} }, connect() {} };
    }
    decodeAudioData() {
      return new Promise((resolve) => decodes.push(() => resolve({})));
    }
    createBufferSource() {
      const rec = { loop: false, stopped: false };
      return {
        buffer: null,
        set loop(v: boolean) {
          rec.loop = v;
        },
        connect() {},
        disconnect() {},
        start: () => started.push(rec),
        stop: () => {
          rec.stopped = true;
        },
        onended: null,
      };
    }
    resume() {
      return Promise.resolve();
    }
    close() {
      return Promise.resolve();
    }
  }
  vi.stubGlobal('AudioContext', FakeCtx);
  return { decodes, started, playing: () => started.filter((s) => !s.stopped).length };
}

const flush = () => new Promise((r) => setTimeout(r, 0));
const wav = () => new ArrayBuffer(8);

afterEach(() => vi.unstubAllGlobals());

describe('audio player', () => {
  it('maps 0xLLLLRRRR volume to the louder channel', () => {
    expect(volumeToGain(0xffffffff)).toBe(1);
    expect(volumeToGain(0x0000ffff)).toBe(1);
    expect(volumeToGain(0xffff0000)).toBe(1);
    expect(volumeToGain(0x80000000)).toBeCloseTo(0x8000 / 0xffff);
    expect(volumeToGain(0)).toBe(0);
  });

  it('a second play of the same id while the first still decodes yields one sound, not two', async () => {
    const a = installFakeAudio();
    const p = new AudioPlayer(() => undefined);
    p.handle({ type: 'audio', op: 'play', id: 1, wav: wav(), loop: false });
    p.handle({ type: 'audio', op: 'play', id: 1, wav: wav(), loop: true });
    a.decodes[0]();
    a.decodes[1]();
    await flush();
    expect(a.started).toHaveLength(1);
    expect(a.started[0].loop).toBe(true);
  });

  it('a stop that arrives during decoding cancels the sound; stop-all cancels every pending one', async () => {
    const a = installFakeAudio();
    const p = new AudioPlayer(() => undefined);
    p.handle({ type: 'audio', op: 'play', id: 1, wav: wav(), loop: false });
    p.handle({ type: 'audio', op: 'stop', id: 1 });
    p.handle({ type: 'audio', op: 'play', id: 2, wav: wav(), loop: false });
    p.handle({ type: 'audio', op: 'play', id: 3, wav: wav(), loop: false });
    p.handle({ type: 'audio', op: 'stop', id: null });
    a.decodes.forEach((d) => d());
    await flush();
    expect(a.started).toHaveLength(0);
    // A later play of a cancelled id works normally.
    p.handle({ type: 'audio', op: 'play', id: 1, wav: wav(), loop: false });
    a.decodes.at(-1)!();
    await flush();
    expect(a.playing()).toBe(1);
    p.stop(null);
    expect(a.playing()).toBe(0);
  });

  it('reports sound muted by the browser until a gesture brings the output back', async () => {
    let ctx: { state: string; onstatechange: (() => void) | null } | null = null;
    class MutedCtx {
      state = 'suspended';
      onstatechange: (() => void) | null = null;
      sampleRate = 44100;
      destination = {};
      constructor() {
        ctx = this;
      }
      createGain() {
        return { gain: { value: 1 }, connect() {} };
      }
      createBuffer() {
        return {};
      }
      createBufferSource() {
        return { connect() {}, disconnect() {}, start() {}, onended: null };
      }
      resume() {
        this.state = 'running';
        this.onstatechange?.();
        return Promise.resolve();
      }
      close() {
        return Promise.resolve();
      }
    }
    vi.stubGlobal('AudioContext', MutedCtx);
    const seen: boolean[] = [];
    const p = new AudioPlayer(() => undefined, (b) => seen.push(b));
    p.handleWave({ type: 'wave', op: 'open', id: 1, channels: 1, rate: 8000 });
    // Data while suspended: its resume (no gesture) is refused here by keeping the state.
    const resume = MutedCtx.prototype.resume;
    MutedCtx.prototype.resume = () => Promise.resolve();
    p.handleWave({ type: 'wave', op: 'data', id: 1, pcm: new ArrayBuffer(4) });
    expect(p.isBlocked).toBe(true);
    MutedCtx.prototype.resume = resume;
    p.unlock(); // the tap
    await flush();
    expect(p.isBlocked).toBe(false);
    // Hidden page: Safari interrupts the context again.
    ctx!.state = 'interrupted';
    ctx!.onstatechange?.();
    expect(p.isBlocked).toBe(true);
    p.stop(null); // the program ended: nothing to hear
    expect(p.isBlocked).toBe(false);
    expect(seen).toEqual([true, false, true, false]);
  });

  it('resumes a suspended context on a gesture and replaces one that stays interrupted', async () => {
    const made: Array<{ state: string; resumes: number; closed: boolean; recover: boolean }> = [];
    class StuckCtx {
      rec = { state: 'suspended', resumes: 0, closed: false, recover: made.length > 0 };
      sampleRate = 44100;
      destination = {};
      constructor() {
        made.push(this.rec);
      }
      get state() {
        return this.rec.state;
      }
      createGain() {
        return { gain: { value: 1 }, connect() {} };
      }
      createBuffer() {
        return {};
      }
      createBufferSource() {
        return { connect() {}, disconnect() {}, start() {}, onended: null };
      }
      resume() {
        this.rec.resumes++;
        if (this.rec.recover) this.rec.state = 'running';
        return Promise.resolve();
      }
      close() {
        this.rec.closed = true;
        this.rec.state = 'closed';
        return Promise.resolve();
      }
    }
    vi.stubGlobal('AudioContext', StuckCtx);
    const p = new AudioPlayer(() => undefined);
    p.unlock(); // the first context never leaves 'suspended' (like iOS after an interruption)
    await flush();
    expect(made).toHaveLength(1);
    expect(made[0].resumes).toBe(1);
    p.unlock(); // next gesture: a fresh context, resumed inside the gesture
    await flush();
    expect(made).toHaveLength(2);
    expect(made[0].closed).toBe(true);
    expect(made[1].state).toBe('running');
    p.unlock(); // running: nothing more to do
    expect(made).toHaveLength(2);
    expect(made[1].resumes).toBe(1);
  });

  it('after the lock screen interrupts a context, the next tap replaces it even if it claims to run again', async () => {
    const made: Array<{ state: string; onstatechange: (() => void) | null; closed: boolean }> = [];
    class LockCtx {
      state = 'running';
      onstatechange: (() => void) | null = null;
      closed = false;
      sampleRate = 44100;
      destination = {};
      currentTime = 0;
      constructor() {
        made.push(this);
      }
      createGain() {
        return { gain: { value: 1 }, connect() {} };
      }
      createBuffer() {
        return { duration: 0.01, copyToChannel() {} };
      }
      createBufferSource() {
        return { connect() {}, disconnect() {}, start() {}, onended: null };
      }
      resume() {
        return new Promise(() => undefined); // never settles, like iOS after the lock screen
      }
      close() {
        this.closed = true;
        return Promise.resolve();
      }
    }
    vi.stubGlobal('AudioContext', LockCtx);
    const p = new AudioPlayer(() => undefined);
    p.handleWave({ type: 'wave', op: 'open', id: 1, channels: 1, rate: 8000 });
    p.handleWave({ type: 'wave', op: 'data', id: 1, pcm: new ArrayBuffer(4) });
    expect(p.isBlocked).toBe(false);
    made[0].state = 'interrupted'; // locked
    made[0].onstatechange?.();
    made[0].state = 'running'; // unlocked: WebKit says running, but it stays silent
    made[0].onstatechange?.();
    p.wake();
    expect(p.isBlocked).toBe(true); // the "tap for sound" button shows
    p.unlock(); // the tap
    expect(made).toHaveLength(2);
    expect(made[0].closed).toBe(true);
    expect(p.isBlocked).toBe(false);
  });

  it('a gesture whose resume never settles makes the next gesture replace the context', async () => {
    vi.useFakeTimers();
    try {
      const made: Array<{ closed: boolean }> = [];
      class HangCtx {
        state = 'suspended';
        onstatechange: (() => void) | null = null;
        closed = false;
        sampleRate = 44100;
        destination = {};
        constructor() {
          made.push(this);
        }
        createGain() {
          return { gain: { value: 1 }, connect() {} };
        }
        createBuffer() {
          return {};
        }
        createBufferSource() {
          return { connect() {}, disconnect() {}, start() {}, onended: null };
        }
        resume() {
          return new Promise(() => undefined);
        }
        close() {
          this.closed = true;
          return Promise.resolve();
        }
      }
      vi.stubGlobal('AudioContext', HangCtx);
      const p = new AudioPlayer(() => undefined);
      p.unlock();
      vi.advanceTimersByTime(5000);
      p.unlock();
      expect(made).toHaveLength(2);
      expect(made[0].closed).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});
