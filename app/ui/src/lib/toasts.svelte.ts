export type ToastKind = 'info' | 'ok' | 'warn' | 'bad';

export interface Toast {
  id: number;
  kind: ToastKind;
  text: string;
  action?: { label: string; run: () => void };
}

/** Short notes at the foot of the window. They go away on their own; ones with an action stay longer. */
class Toasts {
  list = $state<Toast[]>([]);
  #ids = 0;

  show(text: string, kind: ToastKind = 'info', action?: Toast['action']): number {
    const id = ++this.#ids;
    this.list.push({ id, kind, text, action });
    if (this.list.length > 4) this.list.shift();
    setTimeout(() => this.dismiss(id), action ? 8000 : 4000);
    return id;
  }

  dismiss(id: number): void {
    this.list = this.list.filter((t) => t.id !== id);
  }
}

export const toasts = new Toasts();
