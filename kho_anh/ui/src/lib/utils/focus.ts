// Keyboard focus helpers shared by dialogs and full-screen overlays.

const FOCUSABLE =
  'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), ' +
  'video[controls], [tabindex]:not([tabindex="-1"])';

function focusable(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
    (el) => el.offsetParent !== null || el === document.activeElement,
  );
}

/**
 * Svelte action for a modal surface: moves focus inside when it opens, keeps Tab cycling within it,
 * and gives focus back to whatever had it once the surface is gone.
 *
 * `initial` picks the element to focus first (a CSS selector inside the node); without a match the
 * node itself takes focus, so it needs `tabindex="-1"`.
 */
export function trapFocus(node: HTMLElement, initial?: string) {
  const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  // Wait for children rendered in the same tick (dialog bodies, snippets).
  queueMicrotask(() => {
    if (node.contains(document.activeElement)) return;
    const target = (initial && node.querySelector<HTMLElement>(initial)) || node;
    target.focus({ preventScroll: true });
    // A disabled or hidden target refuses focus; the surface itself must still own it.
    if (!node.contains(document.activeElement)) node.focus({ preventScroll: true });
  });

  function onKeydown(e: KeyboardEvent) {
    if (e.key !== 'Tab') return;
    // Only the topmost trap reacts; an inner dialog handles its own Tab first.
    const traps = document.querySelectorAll('[data-focus-trap]');
    if (traps[traps.length - 1] !== node) return;
    const items = focusable(node);
    if (items.length === 0) {
      e.preventDefault();
      node.focus();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    if (!node.contains(active)) {
      e.preventDefault();
      first.focus();
    } else if (e.shiftKey && (active === first || active === node)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && active === last) {
      e.preventDefault();
      first.focus();
    }
  }

  node.setAttribute('data-focus-trap', '');
  document.addEventListener('keydown', onKeydown, true);
  return {
    destroy() {
      document.removeEventListener('keydown', onKeydown, true);
      if (previous && previous.isConnected) previous.focus({ preventScroll: true });
    },
  };
}

/** True while the user is typing somewhere; global shortcuts must stay out of the way. */
export function isTyping(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || !el.tagName) return false;
  return el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT' || el.isContentEditable;
}

/**
 * Id of the nearest photo tile (`[data-asset-id]`) in the row above or below `el`, by horizontal
 * position. Reads layout once per key press; `null` when no such row is rendered.
 */
export function tileInAdjacentRow(container: HTMLElement, el: HTMLElement, dir: 1 | -1): number | null {
  const cur = el.getBoundingClientRect();
  const cx = cur.left + cur.width / 2;
  let rowTop: number | null = null;
  let best: { id: number; dx: number } | null = null;
  for (const tile of container.querySelectorAll<HTMLElement>('[data-asset-id]')) {
    const r = tile.getBoundingClientRect();
    const beyond = dir === 1 ? r.top >= cur.bottom - 1 : r.bottom <= cur.top + 1;
    if (!beyond) continue;
    const closerRow = rowTop === null || (dir === 1 ? r.top < rowTop - 1 : r.top > rowTop + 1);
    const sameRow = rowTop !== null && Math.abs(r.top - rowTop) <= 1;
    if (!closerRow && !sameRow) continue;
    const dx = cx < r.left ? r.left - cx : cx > r.right ? cx - r.right : 0;
    if (closerRow || !best || dx < best.dx) {
      rowTop = r.top;
      best = { id: Number(tile.dataset.assetId), dx };
    }
  }
  return best?.id ?? null;
}
