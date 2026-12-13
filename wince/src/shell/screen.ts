/** Pure screen geometry: zoom factors and pointer mapping from CSS pixels to guest screen pixels. */
import type { ZoomOption } from './constants';

/**
 * The scale for a zoom option. 'fit' picks the largest integer scale that fits the available area (crisp pixels),
 * or a fractional one below 1x when even 1x does not fit. 'fill' is fractional: as large as fits.
 */
export function zoomScale(zoom: ZoomOption, width: number, height: number, availW: number, availH: number): number {
  if (zoom === 'fill') return fillScale(width, height, availW, availH);
  if (zoom !== 'fit') return Number(zoom);
  if (width <= 0 || height <= 0 || availW <= 0 || availH <= 0) return 1;
  const s = Math.min(availW / width, availH / height);
  return s >= 1 ? Math.floor(s) : s;
}

/** The scale that fills the available area (full screen): fractional, keeps the aspect ratio. */
export function fillScale(width: number, height: number, availW: number, availH: number): number {
  if (width <= 0 || height <= 0 || availW <= 0 || availH <= 0) return 1;
  return Math.min(availW / width, availH / height);
}

/** Maps a client position over an element showing the screen to a guest pixel, clamped to the screen. */
export function mapPointer(
  clientX: number,
  clientY: number,
  rect: { left: number; top: number; width: number; height: number },
  width: number,
  height: number,
): { x: number; y: number } {
  const fx = rect.width > 0 ? (clientX - rect.left) / rect.width : 0;
  const fy = rect.height > 0 ? (clientY - rect.top) / rect.height : 0;
  return {
    x: Math.max(0, Math.min(width - 1, Math.floor(fx * width))),
    y: Math.max(0, Math.min(height - 1, Math.floor(fy * height))),
  };
}

/** HH:MM for the taskbar clock. */
export function clockText(d: Date): string {
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

/** r0..r15 then cpsr, as "r0  = 0x00000000" lines for the crash report. */
export function formatRegisters(regs: readonly number[]): string[] {
  return regs.map((v, i) => {
    const name = i < 16 ? (i === 13 ? 'sp' : i === 14 ? 'lr' : i === 15 ? 'pc' : `r${i}`) : 'cpsr';
    return `${name.padEnd(4)} = 0x${(v >>> 0).toString(16).padStart(8, '0')}`;
  });
}
