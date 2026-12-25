// Pan and zoom for the canvas plates: screen = world * k + (x, y).

export interface Bounds {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

export class PanZoom {
  k = 1;
  x = 0;
  y = 0;
  minK = 0.05;
  maxK = 400;
  private anim = 0;
  private drag: { px: number; py: number; x: number; y: number; moved: boolean } | null = null;
  /** True right after a drag, so the click that ends it is not treated as a selection. */
  dragged = false;

  constructor(
    private el: HTMLElement,
    private onChange: () => void,
  ) {
    el.addEventListener("wheel", this.onWheel, { passive: false });
    el.addEventListener("pointerdown", this.onDown);
    window.addEventListener("pointermove", this.onMove);
    window.addEventListener("pointerup", this.onUp);
  }

  dispose(): void {
    cancelAnimationFrame(this.anim);
    this.el.removeEventListener("wheel", this.onWheel);
    this.el.removeEventListener("pointerdown", this.onDown);
    window.removeEventListener("pointermove", this.onMove);
    window.removeEventListener("pointerup", this.onUp);
  }

  toWorld(sx: number, sy: number): [number, number] {
    return [(sx - this.x) / this.k, (sy - this.y) / this.k];
  }

  toScreen(wx: number, wy: number): [number, number] {
    return [wx * this.k + this.x, wy * this.k + this.y];
  }

  /** The transform that shows `b` inside a w x h viewport with `pad` pixels around it. */
  frame(b: Bounds, w: number, h: number, pad = 24): { k: number; x: number; y: number } {
    const bw = Math.max(b.x1 - b.x0, 1e-6);
    const bh = Math.max(b.y1 - b.y0, 1e-6);
    const k = Math.min((w - pad * 2) / bw, (h - pad * 2) / bh);
    return { k, x: w / 2 - ((b.x0 + b.x1) / 2) * k, y: h / 2 - ((b.y0 + b.y1) / 2) * k };
  }

  set(t: { k: number; x: number; y: number }): void {
    cancelAnimationFrame(this.anim);
    this.k = t.k;
    this.x = t.x;
    this.y = t.y;
    this.onChange();
  }

  animateTo(t: { k: number; x: number; y: number }, ms = 420): void {
    cancelAnimationFrame(this.anim);
    if (reducedMotion()) return this.set(t);
    const from = { k: this.k, x: this.x, y: this.y };
    const start = performance.now();
    const tick = (now: number) => {
      const p = Math.min(1, (now - start) / ms);
      const e = p < 0.5 ? 2 * p * p : 1 - Math.pow(-2 * p + 2, 2) / 2;
      // Interpolate the scale geometrically so zooming feels even.
      const k = from.k * Math.pow(t.k / from.k, e);
      // Keep the world point under the viewport centre moving linearly.
      const w = this.el.clientWidth / 2;
      const hh = this.el.clientHeight / 2;
      const cx0 = (w - from.x) / from.k;
      const cy0 = (hh - from.y) / from.k;
      const cx1 = (w - t.x) / t.k;
      const cy1 = (hh - t.y) / t.k;
      const cx = cx0 + (cx1 - cx0) * e;
      const cy = cy0 + (cy1 - cy0) * e;
      this.k = k;
      this.x = w - cx * k;
      this.y = hh - cy * k;
      this.onChange();
      if (p < 1) this.anim = requestAnimationFrame(tick);
    };
    this.anim = requestAnimationFrame(tick);
  }

  zoomAt(sx: number, sy: number, factor: number): void {
    const k = Math.min(this.maxK, Math.max(this.minK, this.k * factor));
    const f = k / this.k;
    this.x = sx - (sx - this.x) * f;
    this.y = sy - (sy - this.y) * f;
    this.k = k;
    this.onChange();
  }

  pan(dx: number, dy: number): void {
    this.x += dx;
    this.y += dy;
    this.onChange();
  }

  private onWheel = (e: WheelEvent) => {
    e.preventDefault();
    cancelAnimationFrame(this.anim);
    const r = this.el.getBoundingClientRect();
    const delta = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    this.zoomAt(e.clientX - r.left, e.clientY - r.top, Math.exp(-delta * 0.0016));
  };

  private onDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    cancelAnimationFrame(this.anim);
    this.drag = { px: e.clientX, py: e.clientY, x: this.x, y: this.y, moved: false };
    this.dragged = false;
  };

  private onMove = (e: PointerEvent) => {
    if (!this.drag) return;
    const dx = e.clientX - this.drag.px;
    const dy = e.clientY - this.drag.py;
    if (!this.drag.moved && Math.hypot(dx, dy) < 4) return;
    this.drag.moved = true;
    this.el.style.cursor = "grabbing";
    this.x = this.drag.x + dx;
    this.y = this.drag.y + dy;
    this.onChange();
  };

  private onUp = () => {
    if (!this.drag) return;
    this.dragged = this.drag.moved;
    this.drag = null;
    this.el.style.cursor = "";
  };
}

/** A canvas sized to its parent at the device pixel ratio. Returns a function that resizes it. */
export function fitCanvas(canvas: HTMLCanvasElement): () => { w: number; h: number; ctx: CanvasRenderingContext2D } {
  const ctx = canvas.getContext("2d")!;
  return () => {
    const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    return { w, h, ctx };
  };
}
