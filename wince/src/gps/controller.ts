/**
 * Chooses the GPS source (browser, another device over WebRTC, simulator or off) and hands this second's fix to a sink once per second (the shell
 * sends it to the worker as { type: 'gpsFix' }; the HLE encodes it as NMEA, SiRF or UBX per output). Main thread only.
 */
import type { GpsFix } from '../shared/protocol';
import { GPS_INTERVAL_MS } from './constants';
import { GeolocationSource, type GeoPermission } from './geolocation';
import { newPairing, PairChannel, pairingCode, type Pairing } from './pairing';
import { RemoteGpsReceiver, type RemoteState } from './remote';
import { GpsSimulator, type SimulatorSnapshot } from './simulator';

export type GpsMode = 'off' | 'browser' | 'remote' | 'sim';

export interface RemoteStatus {
  state: RemoteState;
  /** The offer code while waiting for the other device (the sender link carries it). */
  offerCode: string | null;
  /** Why the link failed or closed, or the sender's reason for having no fix. */
  detail: string | null;
  /** The pairing code while the automatic pairing room is open (the QR link carries it). */
  pairCode: string | null;
  /** Why automatic pairing is not available (then the codes go by hand). */
  pairError: string | null;
}

const REMOTE_IDLE: RemoteStatus = { state: 'idle', offerCode: null, detail: null, pairCode: null, pairError: null };

/** A browser fix older than this is no longer reported as valid. */
export const BROWSER_FIX_STALE_MS = 30_000;

export interface GpsStatus {
  mode: GpsMode;
  /** The fix last reported (null = no fix). */
  fix: GpsFix | null;
  permission: GeoPermission;
  error: string | null;
  sentCount: number;
  sim: SimulatorSnapshot;
  remote: RemoteStatus;
}

export class GpsController {
  readonly sim = new GpsSimulator();
  private mode: GpsMode = 'off';
  private geo: GeolocationSource | null = null;
  /** Last fix from the browser or the remote device, and when it came. */
  private browserFix: GpsFix | null = null;
  private browserFixAt = 0;
  private receiver: RemoteGpsReceiver | null = null;
  private pair: PairChannel | null = null;
  private remote: RemoteStatus = REMOTE_IDLE;
  private permission: GeoPermission = 'unknown';
  private error: string | null = null;
  private lastFix: GpsFix | null = null;
  private sentCount = 0;
  /** The browser source was asked again from a user gesture since it started. */
  private askedInGesture = false;
  private gotBrowserFix = false;
  private timer: ReturnType<typeof setInterval> | null = null;
  private listeners = new Set<(s: GpsStatus) => void>();

  constructor(private readonly sink: (fix: GpsFix | null, time: number) => void) {}

  getMode(): GpsMode {
    return this.mode;
  }

  setMode(mode: GpsMode): void {
    if (mode === this.mode) return;
    this.mode = mode;
    this.error = null;
    this.askedInGesture = false;
    if (mode === 'browser') {
      this.geo = new GeolocationSource({
        onFix: (f) => {
          this.gotBrowserFix = true;
          this.browserFix = f;
          this.browserFixAt = Date.now();
          this.error = null;
          this.emit();
        },
        onError: (m) => {
          this.error = m;
          this.emit();
        },
        onPermission: (p) => {
          this.permission = p;
          this.emit();
        },
      });
      this.geo.start();
    } else {
      this.geo?.stop();
      this.geo = null;
    }
    if (mode !== 'remote') this.remoteStop();
    this.browserFix = null;
    if (mode === 'off') {
      this.stopTimer();
      this.lastFix = null;
    } else {
      this.startTimer();
      this.tick();
    }
    this.emit();
  }

  /** Remote mode: starts a new link and resolves to its offer code (for the sender link). Also opens a pairing room. */
  async remoteOffer(): Promise<string> {
    if (this.mode !== 'remote') throw new Error('Choose the Remote GPS source first');
    this.receiver?.close();
    this.closePair();
    const r = new RemoteGpsReceiver({
      onState: (state, detail) => {
        if (r !== this.receiver) return;
        this.remote = { ...this.remote, state, detail: detail ?? null, offerCode: state === 'connected' ? null : this.remote.offerCode };
        if (state === 'connected' || state === 'closed' || state === 'failed') this.closePair();
        this.emit();
      },
      onFix: (f) => {
        if (r !== this.receiver) return;
        this.browserFix = f;
        this.browserFixAt = Date.now();
        if (this.remote.detail) this.remote = { ...this.remote, detail: null };
        this.emit();
      },
      onNoFix: (reason) => {
        if (r !== this.receiver) return;
        this.remote = { ...this.remote, detail: reason || 'The other device has no position yet' };
        this.emit();
      },
    });
    this.receiver = r;
    this.browserFix = null;
    this.remote = { ...REMOTE_IDLE, state: 'preparing' };
    this.emit();
    const offer = r.createOffer();
    void this.openPair(r, newPairing(), offer);
    const code = await offer;
    if (r === this.receiver) {
      this.remote = { ...this.remote, offerCode: code };
      this.emit();
    }
    return code;
  }

  /** Remote mode: completes the link with the sender's answer code (throws a readable error). */
  async remoteAnswer(code: string): Promise<void> {
    if (!this.receiver) throw new Error('Create a connection link first');
    await this.receiver.acceptAnswer(code);
  }

  /** Drops the remote link. */
  remoteStop(): void {
    const r = this.receiver;
    this.receiver = null;
    r?.close();
    this.closePair();
    this.remote = REMOTE_IDLE;
  }

  /**
   * Joins the pairing room of a new link: answers the phone's hello with the offer code and completes the link with
   * its answer code. When the relay is out of reach the link still works with codes by hand.
   */
  private async openPair(r: RemoteGpsReceiver, p: Pairing, offer: Promise<string>): Promise<void> {
    let ch: PairChannel | null = null;
    try {
      ch = await PairChannel.join(
        p,
        'emu',
        (m) => {
          if (r !== this.receiver || ch !== this.pair) return;
          if (m.t === 'hello') {
            offer.then((code) => ch?.send({ t: 'offer', code })).catch(() => {});
          } else if (m.t === 'answer' && r.state === 'waiting') {
            r.acceptAnswer(m.code).catch((e: Error) => {
              if (r !== this.receiver) return;
              this.remote = { ...this.remote, detail: e.message };
              this.emit();
            });
          }
        },
        (reason) => {
          if (ch !== this.pair) return;
          this.pair = null;
          this.remote = { ...this.remote, pairCode: null, pairError: reason };
          this.emit();
        },
      );
    } catch (e) {
      if (r !== this.receiver) return;
      this.remote = { ...this.remote, pairError: (e as Error).message };
      this.emit();
      return;
    }
    if (r !== this.receiver || r.state === 'connected' || r.state === 'closed' || r.state === 'failed') {
      ch.close();
      return;
    }
    this.pair = ch;
    this.remote = { ...this.remote, pairCode: pairingCode(p), pairError: null };
    this.emit();
  }

  private closePair(): void {
    const ch = this.pair;
    this.pair = null;
    ch?.close();
    if (this.remote.pairCode) this.remote = { ...this.remote, pairCode: null };
  }

  /** Asks for location access again (call from a click or tap: Safari prompts only then). */
  requestPermission(): void {
    if (this.mode !== 'browser' || !this.geo || this.permission === 'insecure' || this.permission === 'unsupported') return;
    this.askedInGesture = true;
    this.error = null;
    this.geo.request();
    this.emit();
  }

  /**
   * Call from every user gesture: the first one after the browser source started without access asks again, so a
   * mode restored at page load still gets its permission prompt.
   */
  userGesture(): void {
    if (this.mode !== 'browser' || this.askedInGesture || this.gotBrowserFix || this.permission === 'granted') return;
    this.requestPermission();
  }

  /** Call after changing the simulator so the panel and the stream update immediately. */
  simChanged(): void {
    if (this.mode === 'sim') this.tick();
    else this.emit();
  }

  subscribe(fn: (s: GpsStatus) => void): () => void {
    this.listeners.add(fn);
    fn(this.status());
    return () => this.listeners.delete(fn);
  }

  status(): GpsStatus {
    return {
      mode: this.mode,
      fix: this.lastFix,
      permission: this.permission,
      error: this.error,
      sentCount: this.sentCount,
      sim: this.sim.snapshot(),
      remote: this.remote,
    };
  }

  dispose(): void {
    this.stopTimer();
    this.geo?.stop();
    this.geo = null;
    this.remoteStop();
    this.listeners.clear();
  }

  private startTimer(): void {
    if (this.timer === null) this.timer = setInterval(() => this.tick(), GPS_INTERVAL_MS);
  }

  private stopTimer(): void {
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
  }

  private tick(): void {
    const now = Date.now();
    let fix: GpsFix | null = null;
    if (this.mode === 'sim') {
      fix = this.sim.fix(now);
    } else if (this.mode === 'browser' || this.mode === 'remote') {
      // A receiver keeps reporting its last solution with the current time; drop it once it is stale.
      if (this.browserFix && now - this.browserFixAt < BROWSER_FIX_STALE_MS) fix = { ...this.browserFix, time: now };
    } else {
      return;
    }
    this.lastFix = fix;
    this.sentCount++;
    this.sink(fix, now);
    this.emit();
  }

  private emit(): void {
    const s = this.status();
    for (const fn of this.listeners) fn(s);
  }
}
