import { describe, expect, it } from 'vitest';
import { commands } from './commands.svelte';

const ctrlO = { key: 'o', ctrlKey: true, metaKey: false, shiftKey: false, altKey: false, preventDefault() {} } as KeyboardEvent;

describe('commands', () => {
  it('runs the command bound to the place before a global one on the same keys', () => {
    const ran: string[] = [];
    let here = true;
    const drop = commands.add(
      { id: 'test.global', label: 'Open', keys: 'Ctrl O', run: () => ran.push('global') },
      { id: 'test.here', label: 'Add', keys: 'Ctrl O', when: () => here, run: () => ran.push('here') },
    );
    expect(commands.handle(ctrlO)).toBe(true);
    here = false;
    expect(commands.handle(ctrlO)).toBe(true);
    drop();
    expect(ran).toEqual(['here', 'global']);
    expect(commands.handle(ctrlO)).toBe(false);
  });
});
