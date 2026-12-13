/**
 * font_metrics / font_glyph: text rasterised with an OffscreenCanvas 2D context.
 * The requested height is the GDI cell height (ascent + descent, internal leading included), so the CSS size is
 * chosen to make the browser font's ascent+descent match it.
 */
import {
  FALLBACK_ASCENT_EM,
  FALLBACK_DESCENT_EM,
  FONT_MEASURE_PX,
  FW_MAX,
  FW_NORMAL,
  GLYPH_CACHE_MAX,
  GLYPH_PAD,
  KOREAN_FALLBACKS,
} from './constants';
import { packGlyph, packMetrics, type FontMetricsRecord } from './structs';

export interface FontRequest {
  face: string;
  height: number;
  weight: number;
  italic: boolean;
}

const SANS = ['Tahoma', 'Verdana', '"Segoe UI"', 'Arial'];
const SERIF = ['"Times New Roman"', 'Times', 'Batang', '"Noto Serif KR"'];
const MONO = ['"Courier New"', 'Courier', 'GulimChe', '"D2Coding"'];

/** Maps a CE face name to a CSS font-family list with Korean fallbacks. */
export function faceToCss(face: string): string {
  const f = face.trim();
  const lower = f.toLowerCase();
  let stack: string[];
  if (/courier|che$|mono|fixed|consol|terminal|lucida console/.test(lower) || lower === '굴림체' || lower === '바탕체') {
    stack = MONO;
  } else if (/times|batang|serif|georgia|myungjo|바탕|명조/.test(lower) && !/sans/.test(lower)) {
    stack = SERIF;
  } else {
    stack = SANS;
  }
  // Generic CE names that are not real CSS families.
  const ownName = f === '' || /^(system|ms shell dlg|ms sans serif)$/i.test(f) ? [] : [`"${f.replace(/["\\]/g, '')}"`];
  const generic = [stack === MONO ? 'monospace' : stack === SERIF ? 'serif' : 'sans-serif'];
  return [...ownName, ...stack.filter((s) => s.replace(/"/g, '').toLowerCase() !== lower), ...KOREAN_FALLBACKS, ...generic].join(', ');
}

export function cssWeight(weight: number): number {
  if (!Number.isFinite(weight) || weight <= 0) return FW_NORMAL;
  return Math.min(FW_MAX, Math.max(1, Math.round(weight)));
}

/** The CSS `font` shorthand for a request at a given pixel size. */
export function fontCss(req: FontRequest, px: number): string {
  return `${req.italic ? 'italic ' : ''}${cssWeight(req.weight)} ${px}px ${faceToCss(req.face)}`;
}

type Ctx2D = OffscreenCanvasRenderingContext2D;

interface Resolved {
  px: number;
  css: string;
  metrics: FontMetricsRecord;
}

/** Splits a cell height into ascent and descent from the font's em-relative ascent/descent. */
export function splitCell(height: number, ascentEm: number, descentEm: number): { px: number; ascent: number; descent: number; internalLeading: number } {
  const h = Math.max(1, Math.round(Math.abs(height)));
  const total = ascentEm + descentEm > 0 ? ascentEm + descentEm : FALLBACK_ASCENT_EM + FALLBACK_DESCENT_EM;
  const px = h / total;
  const ascent = Math.min(h, Math.round((ascentEm / total) * h));
  return { px, ascent, descent: h - ascent, internalLeading: Math.max(0, h - Math.round(px)) };
}

export class FontRasterizer {
  private readonly ctx: Ctx2D | null;
  private canvas: OffscreenCanvas | null = null;
  private readonly fonts = new Map<string, Resolved>();
  private readonly glyphs = new Map<string, Uint8Array | null>();

  constructor() {
    if (typeof OffscreenCanvas === 'undefined') {
      this.ctx = null;
      return;
    }
    this.canvas = new OffscreenCanvas(64, 64);
    this.ctx = this.canvas.getContext('2d', { willReadFrequently: true }) as Ctx2D | null;
  }

  get available(): boolean {
    return this.ctx !== null;
  }

  private resolve(req: FontRequest): Resolved {
    const key = `${req.face}|${req.height}|${req.weight}|${req.italic ? 1 : 0}`;
    const hit = this.fonts.get(key);
    if (hit) return hit;
    const ctx = this.ctx;
    let ascentEm = FALLBACK_ASCENT_EM;
    let descentEm = FALLBACK_DESCENT_EM;
    if (ctx) {
      ctx.font = fontCss(req, FONT_MEASURE_PX);
      const m = ctx.measureText('Hg가');
      if (Number.isFinite(m.fontBoundingBoxAscent) && m.fontBoundingBoxAscent + m.fontBoundingBoxDescent > 0) {
        ascentEm = m.fontBoundingBoxAscent / FONT_MEASURE_PX;
        descentEm = m.fontBoundingBoxDescent / FONT_MEASURE_PX;
      }
    }
    const cell = splitCell(req.height, ascentEm, descentEm);
    const css = fontCss(req, cell.px);
    let avg = Math.max(1, Math.round(cell.px * 0.5));
    let max = Math.max(avg, Math.round(cell.px));
    if (ctx) {
      ctx.font = css;
      // tmAveCharWidth: average width of the lowercase Latin letters (like GDI's weighted xAvgCharWidth).
      const letters = 'abcdefghijklmnopqrstuvwxyz';
      avg = Math.max(1, Math.round(ctx.measureText(letters).width / letters.length));
      max = avg;
      for (const s of ['W', 'M', '@', '가', '한', '漢']) max = Math.max(max, Math.ceil(ctx.measureText(s).width));
    }
    const r: Resolved = {
      px: cell.px,
      css,
      metrics: { ascent: cell.ascent, descent: cell.descent, internalLeading: cell.internalLeading, avgCharWidth: avg, maxCharWidth: max },
    };
    this.fonts.set(key, r);
    return r;
  }

  metrics(req: FontRequest): Uint8Array {
    return packMetrics(this.resolve(req).metrics);
  }

  /** The packed glyph record, or null if the character cannot be drawn. */
  glyph(req: FontRequest, codePoint: number): Uint8Array | null {
    const key = `${req.face}|${req.height}|${req.weight}|${req.italic ? 1 : 0}|${codePoint}`;
    if (this.glyphs.has(key)) return this.glyphs.get(key)!;
    const g = this.render(req, codePoint);
    if (this.glyphs.size >= GLYPH_CACHE_MAX) this.glyphs.clear();
    this.glyphs.set(key, g);
    return g;
  }

  private render(req: FontRequest, codePoint: number): Uint8Array | null {
    const ctx = this.ctx;
    if (!ctx || !this.canvas || codePoint > 0x10ffff || (codePoint >= 0xd800 && codePoint <= 0xdfff)) return null;
    const ch = String.fromCodePoint(codePoint);
    const f = this.resolve(req);
    ctx.font = f.css;
    const advance = Math.round(ctx.measureText(ch).width);
    const cellH = f.metrics.ascent + f.metrics.descent;
    // Room for italic overhang and glyphs that spill outside their advance.
    const w = Math.ceil(advance + cellH + 2 * GLYPH_PAD);
    const h = Math.ceil(cellH + 2 * GLYPH_PAD);
    if (this.canvas.width < w || this.canvas.height < h) {
      this.canvas.width = Math.max(this.canvas.width, w);
      this.canvas.height = Math.max(this.canvas.height, h);
    }
    ctx.clearRect(0, 0, w, h);
    ctx.font = f.css; // resizing the canvas resets the context state
    ctx.textBaseline = 'alphabetic';
    ctx.textAlign = 'left';
    ctx.fillStyle = '#000';
    ctx.fillText(ch, GLYPH_PAD, GLYPH_PAD + f.metrics.ascent);
    const rgba = ctx.getImageData(0, 0, w, h).data;
    return extractGlyph(rgba, w, h, GLYPH_PAD, GLYPH_PAD, advance);
  }
}

/**
 * Crops the alpha channel of an RGBA image to its inked bounding box and packs it. (originX, originY) is where the
 * cell's top-left was in the image; left/top in the result are relative to it.
 */
export function extractGlyph(rgba: Uint8ClampedArray | Uint8Array, w: number, h: number, originX: number, originY: number, advance: number): Uint8Array {
  let x0 = w;
  let y0 = h;
  let x1 = -1;
  let y1 = -1;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      if (rgba[(y * w + x) * 4 + 3] !== 0) {
        if (x < x0) x0 = x;
        if (x > x1) x1 = x;
        if (y < y0) y0 = y;
        if (y > y1) y1 = y;
      }
    }
  }
  if (x1 < 0) return packGlyph({ width: 0, height: 0, left: 0, top: 0, advance, alpha: new Uint8Array(0) });
  const gw = x1 - x0 + 1;
  const gh = y1 - y0 + 1;
  const alpha = new Uint8Array(gw * gh);
  for (let y = 0; y < gh; y++) {
    for (let x = 0; x < gw; x++) alpha[y * gw + x] = rgba[((y0 + y) * w + (x0 + x)) * 4 + 3];
  }
  return packGlyph({ width: gw, height: gh, left: x0 - originX, top: y0 - originY, advance, alpha });
}
