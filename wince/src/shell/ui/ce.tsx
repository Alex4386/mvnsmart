/** Windows CE look-alike primitives: windows, buttons and icons. */
import type { ComponentChildren, JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { ShellController, ShellState } from '../controller';

/** Re-renders on every controller change and returns the current state. */
export function useShell(ctrl: ShellController): ShellState {
  const [, setTick] = useState(0);
  useEffect(() => ctrl.subscribe(() => setTick((t) => t + 1)), [ctrl]);
  return ctrl.state;
}

export function CeButton(props: JSX.ButtonHTMLAttributes<HTMLButtonElement>) {
  const { class: cls, className, type, ...rest } = props;
  return <button type={type ?? 'button'} class={`ce-btn ${cls ?? className ?? ''}`} {...rest} />;
}

interface CeWindowProps {
  title: string;
  onClose?: () => void;
  children: ComponentChildren;
  class?: string;
  style?: JSX.CSSProperties;
  /** Labelled dialog semantics. */
  role?: 'dialog' | 'alertdialog' | 'region';
  toolbar?: ComponentChildren;
}

let nextTitleId = 1;

export function CeWindow({ title, onClose, children, class: cls, style, role = 'dialog', toolbar }: CeWindowProps) {
  const id = useRef(`ce-win-${nextTitleId++}`).current;
  return (
    <section role={role} aria-labelledby={id} class={`ce ce-raised absolute flex flex-col p-[3px] ${cls ?? ''}`} style={style}>
      <header class="ce-title flex h-[18px] items-center gap-1 pl-1 pr-[2px]">
        <span id={id} class="flex-1 truncate">
          {title}
        </span>
        {onClose && (
          <button
            type="button"
            aria-label={`Close ${title}`}
            class="ce-btn flex h-[14px] w-[16px] min-h-0 items-center justify-center p-0 text-[10px] font-bold leading-none"
            onClick={onClose}
          >
            ✕
          </button>
        )}
      </header>
      {toolbar && <div class="flex items-center gap-1 py-[2px]">{toolbar}</div>}
      <div class="flex min-h-0 flex-1 flex-col">{children}</div>
    </section>
  );
}

export type IconKind = 'device' | 'storage' | 'folder' | 'exe' | 'file' | 'up' | 'gps' | 'start';

/** Small pixel-style icons drawn with SVG (no external assets). */
export function Icon({ kind, size = 32 }: { kind: IconKind; size?: number }) {
  const common = { width: size, height: size, viewBox: '0 0 32 32', 'aria-hidden': true as const, class: 'pixelated shrink-0' };
  switch (kind) {
    case 'device':
      return (
        <svg {...common}>
          <rect x="7" y="2" width="18" height="28" rx="2" fill="#404040" stroke="#000" />
          <rect x="9" y="5" width="14" height="17" fill="#3a6ea5" stroke="#000" />
          <circle cx="16" cy="26" r="2" fill="#c0c0c0" />
        </svg>
      );
    case 'storage':
      return (
        <svg {...common}>
          <path d="M6 4h16l4 4v20H6z" fill="#2b5797" stroke="#000" />
          <rect x="9" y="4" width="2" height="6" fill="#ffd700" />
          <rect x="13" y="4" width="2" height="6" fill="#ffd700" />
          <rect x="17" y="4" width="2" height="6" fill="#ffd700" />
          <rect x="9" y="15" width="14" height="9" fill="#fff" stroke="#000" />
        </svg>
      );
    case 'folder':
      return (
        <svg {...common}>
          <path d="M2 8h10l2 3h16v17H2z" fill="#f4d264" stroke="#806000" />
          <path d="M2 13h28v15H2z" fill="#ffe680" stroke="#806000" />
        </svg>
      );
    case 'exe':
      return (
        <svg {...common}>
          <rect x="3" y="5" width="26" height="22" fill="#fff" stroke="#000" />
          <rect x="3" y="5" width="26" height="5" fill="#000080" />
          <rect x="7" y="14" width="8" height="8" fill="#c0c0c0" stroke="#000" />
        </svg>
      );
    case 'file':
      return (
        <svg {...common}>
          <path d="M7 3h13l6 6v20H7z" fill="#fff" stroke="#000" />
          <path d="M20 3v6h6" fill="#c0c0c0" stroke="#000" />
          <path d="M10 14h12M10 18h12M10 22h9" stroke="#808080" />
        </svg>
      );
    case 'up':
      return (
        <svg {...common}>
          <path d="M2 8h10l2 3h16v17H2z" fill="#f4d264" stroke="#806000" />
          <path d="M16 13l-6 7h4v6h4v-6h4z" fill="#008000" stroke="#003000" />
        </svg>
      );
    case 'gps':
      return (
        <svg {...common}>
          <circle cx="16" cy="16" r="6" fill="currentColor" stroke="#000" />
          <path d="M16 2v6M16 24v6M2 16h6M24 16h6" stroke="#000" stroke-width="2" />
        </svg>
      );
    case 'start':
      return (
        <svg {...common}>
          <rect x="3" y="3" width="12" height="12" fill="#f25022" />
          <rect x="17" y="3" width="12" height="12" fill="#7fba00" />
          <rect x="3" y="17" width="12" height="12" fill="#00a4ef" />
          <rect x="17" y="17" width="12" height="12" fill="#ffb900" />
        </svg>
      );
  }
}
