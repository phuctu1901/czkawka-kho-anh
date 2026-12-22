export interface ToastAction {
  label: string;
  run: () => void | Promise<unknown>;
}

export interface Toast {
  id: number;
  message: string;
  kind: 'info' | 'error';
  action?: ToastAction;
}

/** Errors stay until closed; keep the pile from covering the page. */
const MAX_VISIBLE = 4;

class Toasts {
  items = $state<Toast[]>([]);
  private next = 1;
  private timers = new Map<number, ReturnType<typeof setTimeout>>();

  /** `ms = 0` keeps the toast until the user closes it. */
  show(message: string, kind: Toast['kind'] = 'info', ms = 3500, action?: ToastAction) {
    const id = this.next++;
    this.items.push({ id, message, kind, action });
    while (this.items.length > MAX_VISIBLE) this.dismiss(this.items[0].id);
    if (ms > 0) this.timers.set(id, setTimeout(() => this.dismiss(id), ms));
    return id;
  }

  /** A message with a way back (e.g. "Hoàn tác"); stays long enough to be read and reached. */
  withAction(message: string, action: ToastAction) {
    return this.show(message, 'info', 9000, action);
  }

  /** Problems are not timed out: the user may be looking elsewhere when they happen. */
  error(message: string) {
    return this.show(message, 'error', 0);
  }

  /** Stops the countdown while the pointer or keyboard focus is on the toast. */
  hold(id: number) {
    clearTimeout(this.timers.get(id));
    this.timers.delete(id);
  }

  release(id: number, ms = 4000) {
    const toast = this.items.find((t) => t.id === id);
    if (!toast || toast.kind === 'error' || this.timers.has(id)) return;
    this.timers.set(id, setTimeout(() => this.dismiss(id), ms));
  }

  dismiss(id: number) {
    clearTimeout(this.timers.get(id));
    this.timers.delete(id);
    this.items = this.items.filter((t) => t.id !== id);
  }
}

export const toasts = new Toasts();
