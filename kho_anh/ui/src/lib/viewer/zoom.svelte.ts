// Zoom/pan state for the asset viewer: wheel, trackpad pinch (ctrl+wheel and WebKit gesture events),
// two-finger touch pinch, double-click toggle and drag-to-pan. Coordinates are relative to the stage
// centre; transform is `translate(tx, ty) scale(scale)` with origin at the centre.

export const MAX_SCALE = 8;

export class ZoomState {
  scale = $state(1);
  tx = $state(0);
  ty = $state(0);
  /** Interacting: disable the CSS transition so gestures follow the pointer exactly. */
  live = $state(false);

  /** Size of the fitted (scale 1) content and of the stage, for pan clamping. */
  contentW = 0;
  contentH = 0;
  stageW = 0;
  stageH = 0;

  get zoomed() {
    return this.scale > 1.01;
  }

  reset() {
    this.scale = 1;
    this.tx = 0;
    this.ty = 0;
  }

  /** Zoom to `next` keeping the stage point (px, py) — relative to centre — fixed. */
  zoomAt(next: number, px: number, py: number) {
    const s = Math.min(MAX_SCALE, Math.max(1, next));
    const k = s / this.scale;
    this.tx = px - (px - this.tx) * k;
    this.ty = py - (py - this.ty) * k;
    this.scale = s;
    this.clamp();
  }

  panBy(dx: number, dy: number) {
    this.tx += dx;
    this.ty += dy;
    this.clamp();
  }

  clamp() {
    if (this.scale <= 1) {
      this.tx = 0;
      this.ty = 0;
      return;
    }
    const maxX = Math.max(0, (this.contentW * this.scale - this.stageW) / 2);
    const maxY = Math.max(0, (this.contentH * this.scale - this.stageH) / 2);
    this.tx = Math.min(maxX, Math.max(-maxX, this.tx));
    this.ty = Math.min(maxY, Math.max(-maxY, this.ty));
  }

  get transform() {
    return `translate(${this.tx}px, ${this.ty}px) scale(${this.scale})`;
  }
}
