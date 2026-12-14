/**
 * The page a phone opens from a remote GPS link (`#gps-send=<code>`): answers the emulator page's offer and streams
 * the device's position over WebRTC. With a pairing code the offer and the answer go through the relay (pairing.ts);
 * with an offer code the user carries the answer code back by hand. It loads no emulator.
 */
import { Copy, MapPin, Share2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Button } from '@/components/ui/button';
import type { GpsFix } from '../shared/protocol';
import { MS_TO_KMH, PAIR_HELLO_MS, REMOTE_RESEND_MS } from './constants';
import { GeolocationSource, type GeoPermission } from './geolocation';
import { PairChannel, parsePairingCode } from './pairing';
import { RemoteGpsSender, type RemoteState } from './remote';

const STATE_TEXT: Record<RemoteState, string> = {
  idle: 'Contacting the emulator…',
  preparing: 'Preparing the answer code…',
  waiting: 'Send the answer code to the emulator and paste it there',
  connecting: 'Connecting…',
  connected: 'Linked: sending the position',
  closed: 'Link closed',
  failed: 'Link failed',
};

/** While paired through the relay, the answer has already gone out: the code by hand is only a fallback. */
const PAIRED_WAITING = 'Answer sent, waiting for the emulator…';

export function SenderPage({ code }: { code: string }) {
  const paired = parsePairingCode(code) !== null;
  const [answer, setAnswer] = useState<string | null>(null);
  const [state, setState] = useState<RemoteState>('idle');
  const [detail, setDetail] = useState<string | null>(null);
  const [fix, setFix] = useState<GpsFix | null>(null);
  const [permission, setPermission] = useState<GeoPermission>('unknown');
  const [geoError, setGeoError] = useState<string | null>(null);
  const [sent, setSent] = useState(0);
  const [copied, setCopied] = useState(false);
  const geo = useRef<GeolocationSource | null>(null);
  const wakeLock = useRef<WakeLockSentinel | null>(null);

  useEffect(() => {
    // StrictMode runs this twice: callbacks of the first (closed) link must not touch the page.
    let alive = true;
    let last: GpsFix | null = null;
    let lastError = 'Waiting for a position';
    let ch: PairChannel | null = null;
    let hello: ReturnType<typeof setInterval> | null = null;
    const stopPairing = () => {
      if (hello !== null) clearInterval(hello);
      hello = null;
      ch?.close();
      ch = null;
    };
    const sender = new RemoteGpsSender({
      onState: (s, d) => {
        if (!alive) return;
        setState(s);
        setDetail(d ?? null);
        if (s === 'connected' || s === 'closed' || s === 'failed') stopPairing();
      },
    });
    const fail = (m: string) => {
      if (!alive) return;
      setState('failed');
      setDetail(m);
    };
    const answerOffer = (offerCode: string) =>
      sender.answer(offerCode).then((a) => {
        if (!alive) return;
        setAnswer(a);
        void ch?.send({ t: 'answer', code: a });
      }, (e: Error) => fail(e.message));
    const push = () => {
      const ok = last ? sender.send({ t: 'fix', fix: { ...last, time: Date.now() } }) : sender.send({ t: 'nofix', reason: lastError });
      if (ok && last) setSent((n) => n + 1);
    };
    const g = new GeolocationSource({
      onFix: (f) => {
        last = f;
        setFix(f);
        setGeoError(null);
        push();
      },
      onError: (m) => {
        lastError = m;
        setGeoError(m);
      },
      onPermission: setPermission,
    });
    geo.current = g;
    g.start();
    const timer = setInterval(push, REMOTE_RESEND_MS);
    const pairing = parsePairingCode(code);
    if (pairing) {
      let gotOffer = false;
      PairChannel.join(
        pairing,
        'phone',
        (m) => {
          if (!alive || m.t !== 'offer' || gotOffer) return;
          gotOffer = true;
          if (hello !== null) clearInterval(hello);
          hello = null;
          void answerOffer(m.code);
        },
        (reason) => {
          if (alive && !gotOffer) fail(reason);
        },
      ).then(
        (c) => {
          if (!alive) {
            c.close();
            return;
          }
          ch = c;
          const say = () => void c.send({ t: 'hello' });
          say();
          hello = setInterval(say, PAIR_HELLO_MS);
        },
        (e: Error) => fail(`${e.message}. Ask for a link without automatic pairing`),
      );
    } else {
      void answerOffer(code);
    }
    return () => {
      alive = false;
      stopPairing();
      clearInterval(timer);
      g.stop();
      sender.close();
    };
  }, [code]);

  const keepAwake = async () => {
    try {
      wakeLock.current ??= (await navigator.wakeLock?.request('screen')) ?? null;
    } catch {
      // Not allowed (battery saver, or no support): the user keeps the screen on.
    }
  };
  const allow = () => {
    geo.current?.request();
    void keepAwake();
  };
  const copy = async () => {
    if (!answer) return;
    void keepAwake();
    try {
      await navigator.clipboard.writeText(answer);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  const share = async () => {
    if (!answer) return;
    void keepAwake();
    try {
      await navigator.share({ text: answer });
    } catch {
      // Cancelled.
    }
  };

  return (
    <main className="mx-auto flex min-h-dvh max-w-lg flex-col gap-4 p-4 text-sm">
      <h1 className="text-lg font-semibold">Send GPS to the emulator</h1>
      <p aria-live="polite" className={state === 'failed' ? 'text-destructive' : state === 'connected' ? 'text-success' : ''}>
        {paired && state === 'waiting' ? PAIRED_WAITING : STATE_TEXT[state]}
        {detail ? `: ${detail}` : ''}
      </p>

      {answer && state !== 'connected' && paired && (
        <details className="text-xs text-muted-foreground">
          <summary>Not connecting? Send the answer code by hand</summary>
          <AnswerCode answer={answer} copied={copied} onCopy={() => void copy()} onShare={() => void share()} />
        </details>
      )}
      {answer && state !== 'connected' && !paired && (
        <AnswerCode answer={answer} copied={copied} onCopy={() => void copy()} onShare={() => void share()} />
      )}

      <section aria-label="Position" className="rounded-lg border p-3 font-mono text-xs">
        <p className="text-muted-foreground">Location permission: {permission}</p>
        {permission !== 'granted' && permission !== 'insecure' && permission !== 'unsupported' && (
          <Button className="mt-2" variant="outline" size="sm" onClick={allow}>
            <MapPin /> Allow location access
          </Button>
        )}
        {geoError && <p className="text-destructive">{geoError}</p>}
        {fix && (
          <dl className="mt-2 grid grid-cols-[auto_1fr] gap-x-4 gap-y-0.5">
            <dt className="text-muted-foreground">Position</dt>
            <dd>
              {fix.lat.toFixed(6)}, {fix.lon.toFixed(6)}
            </dd>
            <dt className="text-muted-foreground">Speed</dt>
            <dd>{fix.speed === null ? '-' : `${(fix.speed * MS_TO_KMH).toFixed(1)} km/h`}</dd>
            <dt className="text-muted-foreground">Accuracy</dt>
            <dd>{fix.accuracy === null ? '-' : `${fix.accuracy.toFixed(0)} m`}</dd>
            <dt className="text-muted-foreground">Sent</dt>
            <dd>{sent}</dd>
          </dl>
        )}
      </section>
      <p className="text-xs text-muted-foreground">Keep this page open with the screen on while driving.</p>
    </main>
  );
}

interface AnswerCodeProps {
  answer: string;
  copied: boolean;
  onCopy(): void;
  onShare(): void;
}

function AnswerCode({ answer, copied, onCopy, onShare }: AnswerCodeProps) {
  return (
    <section aria-label="Answer code" className="mt-2 flex flex-col gap-2">
      <textarea
        readOnly
        aria-label="Answer code"
        className="h-28 w-full rounded-lg border bg-transparent p-2 font-mono text-xs break-all text-foreground"
        value={answer}
        onFocus={(e) => e.currentTarget.select()}
      />
      <div className="flex gap-2">
        <Button onClick={onCopy}>
          <Copy /> {copied ? 'Copied' : 'Copy code'}
        </Button>
        {'share' in navigator && (
          <Button variant="outline" onClick={onShare}>
            <Share2 /> Share code
          </Button>
        )}
      </div>
    </section>
  );
}
