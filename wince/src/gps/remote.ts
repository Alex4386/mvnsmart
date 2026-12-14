/**
 * Remote GPS over WebRTC: another device (a phone) sends its position to this page over a data channel.
 * The receiver (the emulator page) makes the offer and the data channel; the sender page answers. Signalling is by
 * hand (remote-code.ts), so each side waits for ICE gathering to finish and puts every candidate into its code.
 */
import type { GpsFix } from '../shared/protocol';
import { ICE_GATHER_TIMEOUT_MS, REMOTE_GPS_CHANNEL, RTC_ICE_SERVERS } from './constants';
import { decodeSdp, encodeSdp, parseRemoteMessage, type RemoteMessage } from './remote-code';

/**
 * idle: nothing yet. preparing: gathering candidates for the code. waiting: the code is out, waiting for the other
 * side. connecting: both descriptions set, ICE checking. connected: the channel is open. closed / failed: over.
 */
export type RemoteState = 'idle' | 'preparing' | 'waiting' | 'connecting' | 'connected' | 'closed' | 'failed';

export function rtcSupported(): boolean {
  return typeof RTCPeerConnection !== 'undefined';
}

/** Resolves when ICE gathering completes, or after ICE_GATHER_TIMEOUT_MS with what was gathered. */
function gathered(pc: RTCPeerConnection): Promise<void> {
  if (pc.iceGatheringState === 'complete') return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      pc.removeEventListener('icegatheringstatechange', check);
      resolve();
    };
    const check = () => {
      if (pc.iceGatheringState === 'complete') done();
    };
    const timer = setTimeout(done, ICE_GATHER_TIMEOUT_MS);
    pc.addEventListener('icegatheringstatechange', check);
  });
}

interface PeerCallbacks {
  onState(state: RemoteState, detail?: string): void;
}

abstract class Peer {
  protected pc: RTCPeerConnection | null = null;
  protected channel: RTCDataChannel | null = null;
  state: RemoteState = 'idle';

  constructor(protected readonly cb: PeerCallbacks) {}

  close(): void {
    this.channel?.close();
    this.pc?.close();
    this.channel = null;
    this.pc = null;
    this.set('closed');
  }

  protected set(state: RemoteState, detail?: string): void {
    this.state = state;
    this.cb.onState(state, detail);
  }

  protected newConnection(): RTCPeerConnection {
    this.pc?.close();
    const pc = new RTCPeerConnection({ iceServers: RTC_ICE_SERVERS });
    pc.addEventListener('connectionstatechange', () => {
      if (pc !== this.pc) return;
      if (pc.connectionState === 'failed') this.set('failed', 'The devices could not reach each other (both behind strict NAT?)');
      else if (pc.connectionState === 'disconnected' && this.state === 'connected') this.set('connecting', 'Connection lost, retrying…');
      else if (pc.connectionState === 'closed' && this.state !== 'closed') this.set('closed');
    });
    this.pc = pc;
    return pc;
  }

  protected attach(ch: RTCDataChannel, onMessage: (m: RemoteMessage) => void): void {
    this.channel = ch;
    ch.addEventListener('open', () => this.set('connected'));
    ch.addEventListener('close', () => {
      if (ch === this.channel && this.state !== 'failed') this.set('closed', 'The other device closed the link');
    });
    ch.addEventListener('message', (e) => {
      if (typeof e.data !== 'string') return;
      const m = parseRemoteMessage(e.data);
      if (m) onMessage(m);
    });
  }
}

/** The emulator side: makes the offer code, takes the answer code, and reports the fixes it receives. */
export class RemoteGpsReceiver extends Peer {
  constructor(private readonly rcb: PeerCallbacks & { onFix(fix: GpsFix): void; onNoFix(reason: string): void }) {
    super(rcb);
  }

  /** A new connection's offer code (any earlier connection is dropped). */
  async createOffer(): Promise<string> {
    this.set('preparing');
    const pc = this.newConnection();
    this.attach(pc.createDataChannel(REMOTE_GPS_CHANNEL), (m) => (m.t === 'fix' ? this.rcb.onFix(m.fix) : this.rcb.onNoFix(m.reason)));
    await pc.setLocalDescription(await pc.createOffer());
    await gathered(pc);
    if (pc !== this.pc) throw new Error('Cancelled');
    this.set('waiting');
    return encodeSdp('offer', pc.localDescription!.sdp);
  }

  /** Completes the connection with the sender's answer code. Throws a readable error for a bad code. */
  async acceptAnswer(code: string): Promise<void> {
    const pc = this.pc;
    if (!pc || pc.signalingState !== 'have-local-offer') throw new Error('Create a connection link first');
    const sdp = decodeSdp('answer', code);
    await pc.setRemoteDescription({ type: 'answer', sdp });
    if (this.state !== 'connected') this.set('connecting');
  }
}

/** The sender side (the phone): answers an offer code and sends positions. */
export class RemoteGpsSender extends Peer {
  /** The answer code for an offer code. Throws a readable error for a bad code. */
  async answer(offerCode: string): Promise<string> {
    const sdp = decodeSdp('offer', offerCode);
    this.set('preparing');
    const pc = this.newConnection();
    pc.addEventListener('datachannel', (e) => this.attach(e.channel, () => {}));
    await pc.setRemoteDescription({ type: 'offer', sdp });
    await pc.setLocalDescription(await pc.createAnswer());
    await gathered(pc);
    this.set('waiting');
    return encodeSdp('answer', pc.localDescription!.sdp);
  }

  /** Sends a message when the channel is open; returns whether it went out. */
  send(m: RemoteMessage): boolean {
    if (this.channel?.readyState !== 'open') return false;
    this.channel.send(JSON.stringify(m));
    return true;
  }
}
