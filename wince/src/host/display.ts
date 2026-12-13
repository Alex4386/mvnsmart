/** The present import: copies frames out of wasm memory into the OffscreenCanvas, or posts them as 'frame'. */
import type { FromWorker } from '../shared/protocol';

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Clamps a (left, top, right-exclusive, bottom-exclusive) rect to the frame. Null if empty. */
export function clampDirty(width: number, height: number, left: number, top: number, right: number, bottom: number): Rect | null {
  const x0 = Math.max(0, Math.min(width, left));
  const y0 = Math.max(0, Math.min(height, top));
  const x1 = Math.max(0, Math.min(width, right));
  const y1 = Math.max(0, Math.min(height, bottom));
  return x1 > x0 && y1 > y0 ? { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } : null;
}

/** Copies the rows of `rect` from a top-down RGBA frame at src[srcOff..] into dst (same frame width). */
export function copyRect(src: Uint8Array, srcOff: number, frameWidth: number, dst: Uint8ClampedArray | Uint8Array, rect: Rect): void {
  const stride = frameWidth * 4;
  const rowBytes = rect.w * 4;
  for (let y = rect.y; y < rect.y + rect.h; y++) {
    const o = y * stride + rect.x * 4;
    dst.set(src.subarray(srcOff + o, srcOff + o + rowBytes), o);
  }
}

type Post = (msg: FromWorker, transfer?: Transferable[]) => void;

export class Display {
  private ctx: OffscreenCanvasRenderingContext2D | null = null;
  private image: ImageData | null = null;
  /** Frames presented since the counter was last read. */
  private frames = 0;

  constructor(
    private canvas: OffscreenCanvas | null,
    private readonly post: Post,
  ) {
    this.attach();
  }

  setCanvas(canvas: OffscreenCanvas | null): void {
    if (canvas) {
      this.canvas = canvas;
      this.attach();
    }
  }

  private attach(): void {
    this.ctx = this.canvas ? (this.canvas.getContext('2d', { alpha: false }) as OffscreenCanvasRenderingContext2D | null) : null;
    this.image = null;
  }

  /** Sets the screen size (the canvas buffer follows; CSS scaling is the shell's business). */
  resize(width: number, height: number): void {
    if (this.canvas && (this.canvas.width !== width || this.canvas.height !== height)) {
      this.canvas.width = width;
      this.canvas.height = height;
      this.attach();
    }
  }

  takeFrameCount(): number {
    const n = this.frames;
    this.frames = 0;
    return n;
  }

  /** `mem` must be a fresh view of wasm memory (views die when memory grows). */
  present(mem: Uint8Array, width: number, height: number, ptr: number, len: number, l: number, t: number, r: number, b: number): void {
    if (width <= 0 || height <= 0 || len < width * height * 4 || ptr + width * height * 4 > mem.length) return;
    this.frames++;
    if (!this.ctx || !this.canvas) {
      const rgba = mem.slice(ptr, ptr + width * height * 4).buffer;
      this.post({ type: 'frame', width, height, rgba }, [rgba]);
      return;
    }
    if (this.canvas.width !== width || this.canvas.height !== height) this.resize(width, height);
    let rect = clampDirty(width, height, l, t, r, b);
    if (!this.image || this.image.width !== width || this.image.height !== height) {
      this.image = new ImageData(width, height);
      rect = { x: 0, y: 0, w: width, h: height }; // a new buffer has no earlier content
    }
    if (!rect) return;
    copyRect(mem, ptr, width, this.image.data, rect);
    this.ctx.putImageData(this.image, 0, 0, rect.x, rect.y, rect.w, rect.h);
  }
}
