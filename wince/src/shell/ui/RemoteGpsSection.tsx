/** GPS panel, Remote source: link another device (a phone) over WebRTC and take its position. */
import { Copy, Link2, Share2, Unlink } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import type { GpsStatus } from '../../gps/controller';
import { rtcSupported } from '../../gps/remote';
import { senderLink } from '../../gps/remote-code';
import type { ShellController } from '../controller';
import { QrCode } from './QrCode';

const STATE_TEXT: Record<GpsStatus['remote']['state'], string> = {
  idle: 'Not linked',
  preparing: 'Preparing a link…',
  waiting: 'Waiting for the other device',
  connecting: 'Connecting…',
  connected: 'Linked',
  closed: 'Link closed',
  failed: 'Link failed',
};

async function copy(text: string, what: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    toast.success(`${what} copied`);
  } catch {
    toast.error(`Could not copy the ${what.toLowerCase()}: select it and copy by hand`);
  }
}

export function RemoteGpsSection({ ctrl, st }: { ctrl: ShellController; st: GpsStatus }) {
  const [answer, setAnswer] = useState('');
  const [error, setError] = useState<string | null>(null);
  const r = st.remote;
  const link = r.offerCode ? senderLink(location.href, r.offerCode) : null;

  if (!rtcSupported()) return <p className="text-sm text-destructive">This browser has no WebRTC.</p>;

  const start = async () => {
    setError(null);
    setAnswer('');
    try {
      await ctrl.gps.remoteOffer();
    } catch (e) {
      setError((e as Error).message);
    }
  };
  const connect = async () => {
    setError(null);
    try {
      await ctrl.gps.remoteAnswer(answer);
      setAnswer('');
    } catch (e) {
      setError((e as Error).message);
    }
  };
  const share = async () => {
    if (!link) return;
    try {
      await navigator.share({ title: 'GPS link', text: 'Open on the device that sends its position', url: link });
    } catch {
      // Cancelled.
    }
  };

  return (
    <section aria-label="Remote GPS" className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-xs text-muted-foreground" aria-live="polite">
          {STATE_TEXT[r.state]}
          {r.detail ? `: ${r.detail}` : ''}
        </span>
        <span className="flex-1" />
        {r.state === 'idle' || r.state === 'closed' || r.state === 'failed' ? (
          <Button size="sm" onClick={() => void start()}>
            <Link2 /> {r.state === 'idle' ? 'Link a device' : 'Link again'}
          </Button>
        ) : (
          <Button size="sm" variant="outline" onClick={() => ctrl.updateSettings({ gpsMode: 'off' })}>
            <Unlink /> Unlink
          </Button>
        )}
      </div>

      {link && r.state === 'waiting' && (
        <ol className="flex list-decimal flex-col gap-2 pl-4 text-xs text-muted-foreground">
          <li>
            Scan this with the phone (or open the link on any device with GPS), and allow location access there:
            <div className="mt-2">
              <QrCode text={link} size={260} label="Link for the device that sends its position" />
            </div>
            <div className="mt-1 flex items-center gap-1">
              <code className="min-w-0 flex-1 truncate rounded border px-2 py-1 text-foreground">{link}</code>
              <Button size="xs" variant="outline" onClick={() => void copy(link, 'Link')}>
                <Copy /> Copy
              </Button>
              {'share' in navigator && (
                <Button size="xs" variant="outline" onClick={() => void share()}>
                  <Share2 /> Share
                </Button>
              )}
            </div>
          </li>
          <li>
            It shows an answer code: send it back here (copy, or share it to this computer) and paste it:
            <Textarea
              aria-label="Answer code"
              className="mt-1 h-16 font-mono text-xs [field-sizing:fixed]"
              spellCheck={false}
              value={answer}
              onChange={(e) => setAnswer(e.target.value)}
              placeholder="A…"
            />
            <Button className="mt-1" size="sm" disabled={!answer.trim()} onClick={() => void connect()}>
              Connect
            </Button>
          </li>
        </ol>
      )}
      {error && <p className="text-xs text-destructive">{error}</p>}
      <p className="text-xs text-muted-foreground">
        The devices talk directly (WebRTC; Google's STUN server only tells each its public address). Keep the page open on
        the other device, with its screen on.
      </p>
    </section>
  );
}
