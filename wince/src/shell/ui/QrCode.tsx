/** A QR code as an SVG (dark modules on white, with the standard 4-module quiet zone). */
import { useMemo } from 'react';
import { encodeQr } from '../../lib/qr';

const QUIET_ZONE = 4;

export function QrCode({ text, size = 240, label }: { text: string; size?: number; label: string }) {
  const qr = useMemo(() => {
    try {
      return encodeQr(text);
    } catch {
      return null;
    }
  }, [text]);
  if (!qr) return null;
  const dim = qr.size + QUIET_ZONE * 2;
  let d = '';
  qr.modules.forEach((row, y) =>
    row.forEach((dark, x) => {
      if (dark) d += `M${x + QUIET_ZONE} ${y + QUIET_ZONE}h1v1h-1z`;
    }),
  );
  return (
    <svg role="img" aria-label={label} width={size} height={size} viewBox={`0 0 ${dim} ${dim}`} shapeRendering="crispEdges" className="rounded bg-white">
      <rect width={dim} height={dim} fill="#fff" />
      <path d={d} fill="#000" />
    </svg>
  );
}
