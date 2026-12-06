import { comboOf } from './keys';

/** Something the app can do from the command palette and, with keys, from the keyboard. */
export interface Command {
  id: string;
  label: string;
  /** Shortcut in display words, as on the buttons: "Ctrl Shift T". */
  keys?: string;
  /** Whether it can run now; commands that cannot are left out of the palette and their keys do nothing. */
  when?: () => boolean;
  run: () => void;
}

class Commands {
  list = $state<Command[]>([]);

  /** Adds commands; returns a function that takes them away again (for views that come and go). */
  add(...cmds: Command[]): () => void {
    for (const c of cmds) {
      if (this.list.some((x) => x.id === c.id)) throw new Error(`command ${c.id} is registered twice`);
    }
    this.list.push(...cmds);
    const ids = new Set(cmds.map((c) => c.id));
    return () => {
      this.list = this.list.filter((c) => !ids.has(c.id));
    };
  }

  available(): Command[] {
    return this.list.filter((c) => !c.when || c.when());
  }

  /** Runs the command bound to this key press. Returns whether one ran. */
  handle(e: KeyboardEvent): boolean {
    const combo = comboOf(e);
    const ready = this.list.filter((c) => c.keys === combo && (!c.when || c.when()));
    // Two commands on the same keys: the one bound to where the player is (it has a `when`) goes before a global one.
    const cmd = ready.find((c) => c.when) ?? ready[0];
    if (!cmd) return false;
    e.preventDefault();
    cmd.run();
    return true;
  }
}

export const commands = new Commands();

/** The Ctrl K command palette: open or not. */
export const palette = $state({ open: false });
