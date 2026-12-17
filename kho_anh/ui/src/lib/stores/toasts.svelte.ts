export interface Toast {
  id: number;
  message: string;
  kind: 'info' | 'error';
}

class Toasts {
  items = $state<Toast[]>([]);
  private next = 1;

  show(message: string, kind: Toast['kind'] = 'info', ms = 3500) {
    const id = this.next++;
    this.items.push({ id, message, kind });
    setTimeout(() => this.dismiss(id), ms);
  }

  error(message: string) {
    this.show(message, 'error', 6000);
  }

  dismiss(id: number) {
    this.items = this.items.filter((t) => t.id !== id);
  }
}

export const toasts = new Toasts();
