/** Dialogs: command line / arguments prompt, archive URL prompt, program exit or crash report. */
import { Check, Copy, OctagonX, Info } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import type { ExitReport } from '../controller';
import { formatRegisters } from '../screen';

interface PromptProps {
  open: boolean;
  title: string;
  description: ReactNode;
  label: string;
  initial: string;
  placeholder?: string;
  okLabel?: string;
  /** Returns an error to show instead of closing, or null. */
  validate?: (text: string) => string | null;
  onOk: (text: string) => void;
  onOpenChange: (open: boolean) => void;
}

/** A one-line text prompt (Run, arguments, URL). */
export function PromptDialog(p: PromptProps) {
  const [text, setText] = useState(p.initial);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (p.open) {
      setText(p.initial);
      setError(null);
    }
  }, [p.open, p.initial]);
  return (
    <Dialog open={p.open} onOpenChange={p.onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <form
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            const err = p.validate?.(text) ?? null;
            setError(err);
            if (err) return;
            p.onOk(text);
            p.onOpenChange(false);
          }}
        >
          <DialogHeader>
            <DialogTitle>{p.title}</DialogTitle>
            <DialogDescription>{p.description}</DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-2">
            <Label htmlFor="prompt-input">{p.label}</Label>
            <Input
              id="prompt-input"
              autoFocus
              value={text}
              placeholder={p.placeholder}
              aria-invalid={error !== null}
              aria-describedby={error ? 'prompt-error' : undefined}
              onChange={(e) => setText(e.target.value)}
              className="font-mono"
            />
            {error && (
              <p id="prompt-error" className="text-xs text-destructive">
                {error}
              </p>
            )}
          </div>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => p.onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit">{p.okLabel ?? 'OK'}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

const hex = (n: number) => `0x${(n >>> 0).toString(16).padStart(8, '0')}`;

/** Why the program ended; with registers and backtrace for a crash. */
export function ExitDialog({ report, onClose }: { report: ExitReport | null; onClose: () => void }) {
  const [copied, setCopied] = useState(false);
  if (!report) return null;
  const crashed = report.state === 'crashed';
  const c = report.crash;
  const regs = c ? formatRegisters(c.regs) : [];
  const details = c ? `PC ${hex(c.pc)}\n\n${regs.join('\n')}${c.backtrace.length ? `\n\nBacktrace:\n${c.backtrace.join('\n')}` : ''}` : '';
  const summary = `${report.exe || 'The program'} ${crashed ? 'crashed' : 'exited'}.${report.detail ? ` ${report.detail}` : ''}${c ? ` ${c.reason}` : ''}`;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(`${summary}\n\n${details}`);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  };
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className={crashed ? 'sm:max-w-2xl' : 'sm:max-w-md'}>
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            {crashed ? <OctagonX className="size-5 text-destructive" /> : <Info className="size-5 text-info" />}
            {crashed ? 'Application error' : 'Program exited'}
          </DialogTitle>
          <DialogDescription className="break-words">{summary}</DialogDescription>
        </DialogHeader>
        {/* Long lines wrap: one vertical scroll only, no sideways scrolling on a phone. */}
        {c && (
          <div className="max-h-[50dvh] min-w-0 overflow-x-hidden overflow-y-auto overscroll-contain rounded-md border bg-muted/40">
            <pre aria-label="Crash details" className="p-3 font-mono text-xs leading-snug break-all whitespace-pre-wrap select-text">
              {details}
            </pre>
          </div>
        )}
        <DialogFooter>
          {c && (
            <Button variant="outline" onClick={() => void copy()}>
              {copied ? <Check /> : <Copy />}
              {copied ? 'Copied' : 'Copy'}
            </Button>
          )}
          <Button autoFocus onClick={onClose}>
            OK
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
