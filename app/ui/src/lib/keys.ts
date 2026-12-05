/**
 * Shortcuts are written the way the buttons show them: "Ctrl K", "Ctrl Shift T", "Ctrl Tab".
 * comboOf turns a key press into the same words, so a shortcut is matched by plain string compare.
 */
export function comboOf(e: KeyboardEvent): string {
  const parts: string[] = [];
  if (e.ctrlKey || e.metaKey) parts.push('Ctrl');
  if (e.shiftKey) parts.push('Shift');
  if (e.altKey) parts.push('Alt');
  let key = e.key;
  if (key.length === 1) key = key.toUpperCase();
  else if (key === ' ') key = 'Space';
  if (['Control', 'Shift', 'Alt', 'Meta'].includes(key)) return parts.join(' ');
  parts.push(key);
  return parts.join(' ');
}
