/**
 * The worker's progress over the screen: one line (file name, percent, bytes) with a bar, the full details in a
 * tooltip on hover, or expanded in place by a tap (touch screens have no hover).
 */
import { ChevronDown, ChevronUp } from 'lucide-react';
import { useState } from 'react';
import { Spinner } from '@/components/ui/spinner';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { cn } from '@/lib/utils';
import { baseName, type BusyProgress, busyPercent, formatBytes } from '../../shared/busy';

function Details({ p }: { p: BusyProgress }) {
  return (
    <dl className="grid grid-cols-[auto_1fr] gap-x-2 gap-y-0.5 text-left">
      <dt className="opacity-70">File</dt>
      <dd className="break-all font-mono">{p.file}</dd>
      {p.archive && (
        <>
          <dt className="opacity-70">Archive</dt>
          <dd className="break-all font-mono">{p.archive}</dd>
        </>
      )}
      <dt className="opacity-70">Done</dt>
      <dd className="tabular-nums">
        {busyPercent(p)}% · {formatBytes(p.done)} of {formatBytes(p.total)}
      </dd>
    </dl>
  );
}

export function BusyOverlay({ p, onStop }: { p: BusyProgress; onStop: (() => void) | null }) {
  const [open, setOpen] = useState(false);
  const pct = busyPercent(p);
  return (
    // Pointer events stay out of the screen: it captures the pointer, which would swallow the buttons' clicks.
    <div
      role="status"
      aria-label={`${p.action} ${p.file}: ${pct}%`}
      onPointerDown={(e) => e.stopPropagation()}
      className="absolute inset-x-2 bottom-2 flex flex-col gap-1 rounded-md bg-black/75 px-2 py-1.5 text-xs text-white"
    >
      <div className="flex min-w-0 items-center gap-2">
        <Spinner className="size-3.5 shrink-0" />
        <Tooltip>
          <TooltipTrigger asChild>
            <button type="button" className="flex min-w-0 flex-1 items-center gap-1 text-left" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
              <span className="min-w-0 truncate">
                {p.action} {baseName(p.file)}
              </span>
              {open ? <ChevronUp className="size-3 shrink-0" /> : <ChevronDown className="size-3 shrink-0" />}
            </button>
          </TooltipTrigger>
          {!open && (
            <TooltipContent side="top" className="max-w-[min(32rem,90vw)]">
              <Details p={p} />
            </TooltipContent>
          )}
        </Tooltip>
        <span className="shrink-0 tabular-nums">
          {pct}%<span className="hidden opacity-70 min-[420px]:inline"> · {formatBytes(p.done)}/{formatBytes(p.total)}</span>
        </span>
        {onStop && (
          <button type="button" className="shrink-0 rounded border border-white/40 px-1.5 py-0.5 hover:bg-white/15" onClick={onStop}>
            Stop
          </button>
        )}
      </div>
      <div className="h-0.5 overflow-hidden rounded bg-white/20" aria-hidden>
        <div className={cn('h-full bg-white transition-[width]')} style={{ width: `${pct}%` }} />
      </div>
      {open && (
        <div className="pt-0.5">
          <Details p={p} />
        </div>
      )}
    </div>
  );
}
