/** Desktop dialogs: Run, arguments prompt, program exit/crash report, emulator start error. */
import { useEffect, useRef, useState } from 'preact/hooks';
import type { ExitReport } from '../controller';
import { formatRegisters } from '../screen';
import { CeButton, CeWindow } from './ce';

function centered(w: number, h: number, sw: number, sh: number) {
  return { width: Math.min(w, sw - 8), height: Math.min(h, sh - 8), left: Math.max(4, (sw - w) / 2), top: Math.max(4, (sh - h) / 2) };
}

/** Command-line prompt: "Run" from the Start menu (whole command line) or the arguments of a known exe. */
export function RunDialog(props: {
  title: string;
  label: string;
  initial: string;
  screenW: number;
  screenH: number;
  onOk: (text: string) => void;
  onCancel: () => void;
}) {
  const [text, setText] = useState(props.initial);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);
  return (
    <CeWindow title={props.title} onClose={props.onCancel} style={{ ...centered(300, 104, props.screenW, props.screenH), zIndex: 50 }}>
      <form
        class="flex flex-1 flex-col gap-2 p-2"
        onSubmit={(e) => {
          e.preventDefault();
          props.onOk(text);
        }}
        onKeyDown={(e) => e.key === 'Escape' && props.onCancel()}
      >
        <label class="flex flex-col gap-1">
          <span>{props.label}</span>
          <input ref={input} class="ce-input" value={text} onInput={(e) => setText((e.target as HTMLInputElement).value)} />
        </label>
        <div class="flex justify-end gap-2">
          <CeButton type="submit" class="w-[70px]">
            OK
          </CeButton>
          <CeButton class="w-[70px]" onClick={props.onCancel}>
            Cancel
          </CeButton>
        </div>
      </form>
    </CeWindow>
  );
}

/** Why the program ended; with registers and backtrace for a crash. */
export function ExitDialog({ report, screenW, screenH, onClose }: { report: ExitReport; screenW: number; screenH: number; onClose: () => void }) {
  const ok = useRef<HTMLButtonElement>(null);
  useEffect(() => ok.current?.focus(), []);
  const crashed = report.state === 'crashed';
  const c = report.crash;
  const regs = c ? formatRegisters(c.regs) : [];
  const text = [
    `${report.exe || 'The program'} ${crashed ? 'crashed' : 'exited'}.`,
    report.detail,
    c ? `Reason: ${c.reason}` : '',
    c ? `PC: 0x${(c.pc >>> 0).toString(16).padStart(8, '0')}` : '',
    regs.length ? `\nRegisters:\n${regs.join('\n')}` : '',
    c?.backtrace.length ? `\nBacktrace:\n${c.backtrace.join('\n')}` : '',
  ]
    .filter(Boolean)
    .join('\n');
  return (
    <CeWindow
      title={crashed ? 'Application Error' : 'Program Exited'}
      role="alertdialog"
      onClose={onClose}
      style={{ ...centered(crashed ? 440 : 280, crashed ? 250 : 110, screenW, screenH), zIndex: 60 }}
    >
      <div class="flex min-h-0 flex-1 flex-col gap-1 p-2" onKeyDown={(e) => e.key === 'Escape' && onClose()}>
        <div class="flex items-start gap-2">
          <span aria-hidden="true" class={`flex h-8 w-8 shrink-0 items-center justify-center rounded-full font-bold text-white ${crashed ? 'bg-red-700' : 'bg-blue-800'}`}>
            {crashed ? '✕' : 'i'}
          </span>
          <p class="min-w-0 break-words">
            <strong>{report.exe || 'The program'}</strong> {crashed ? 'crashed' : 'exited'}.{report.detail ? ` ${report.detail}` : ''}
            {c ? ` ${c.reason}` : ''}
          </p>
        </div>
        {c && (
          <pre class="ce-sunken min-h-0 flex-1 overflow-auto bg-white p-1 font-mono text-[10px] leading-tight" aria-label="Crash details">
            {`PC ${'0x' + (c.pc >>> 0).toString(16).padStart(8, '0')}\n\n${regs.join('\n')}${c.backtrace.length ? `\n\nBacktrace:\n${c.backtrace.join('\n')}` : ''}`}
          </pre>
        )}
        <div class="flex justify-end gap-2">
          {c && <CeButton onClick={() => void navigator.clipboard?.writeText(text)}>Copy</CeButton>}
          <button ref={ok} type="button" class="ce-btn w-[70px]" onClick={onClose}>
            OK
          </button>
        </div>
      </div>
    </CeWindow>
  );
}

export function InitErrorDialog({ message, screenW, screenH }: { message: string; screenW: number; screenH: number }) {
  return (
    <CeWindow title="Emulator unavailable" role="alertdialog" style={{ ...centered(360, 120, screenW, screenH), zIndex: 70 }}>
      <div class="flex flex-1 items-start gap-2 p-2">
        <span aria-hidden="true" class="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-red-700 font-bold text-white">
          ✕
        </span>
        <p class="min-w-0 break-words select-text">{message}</p>
      </div>
    </CeWindow>
  );
}
