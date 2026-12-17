// Justified-row layout (Google Photos / Immich style): each row is scaled to fill the width exactly,
// except the last row which keeps the target height.

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface JustifiedLayout {
  boxes: Box[];
  height: number;
}

export function aspectOf(width: number, height: number): number {
  if (!width || !height) return 1;
  // Clamp extreme panoramas/slivers so one asset can't take a whole row or collapse.
  return Math.min(Math.max(width / height, 0.4), 4);
}

export function justify(
  aspects: number[],
  containerWidth: number,
  targetRowHeight: number,
  gap: number,
): JustifiedLayout {
  const boxes: Box[] = new Array(aspects.length);
  if (containerWidth <= 0 || aspects.length === 0) return { boxes: [], height: 0 };
  let top = 0;
  let rowStart = 0;
  let rowAspect = 0;

  const flush = (end: number, rowHeight: number) => {
    let left = 0;
    for (let i = rowStart; i < end; i++) {
      const w = aspects[i] * rowHeight;
      boxes[i] = { left, top, width: w, height: rowHeight };
      left += w + gap;
    }
    top += rowHeight + gap;
    rowStart = end;
    rowAspect = 0;
  };

  for (let i = 0; i < aspects.length; i++) {
    rowAspect += aspects[i];
    const count = i - rowStart + 1;
    const naturalWidth = rowAspect * targetRowHeight + (count - 1) * gap;
    if (naturalWidth >= containerWidth) {
      const rowHeight = (containerWidth - (count - 1) * gap) / rowAspect;
      flush(i + 1, rowHeight);
    }
  }
  if (rowStart < aspects.length) flush(aspects.length, targetRowHeight);
  return { boxes, height: Math.max(0, top - gap) };
}

/** Rough height estimate for `count` assets before they are loaded (avg aspect ≈ 1.3). */
export function estimateHeight(
  count: number,
  containerWidth: number,
  targetRowHeight: number,
  gap: number,
): number {
  if (count === 0 || containerWidth <= 0) return 0;
  const perRow = Math.max(1, (containerWidth + gap) / (1.3 * targetRowHeight + gap));
  const rows = Math.ceil(count / perRow);
  return rows * (targetRowHeight + gap) - gap;
}
