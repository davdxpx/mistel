/**
 * Fuzzy match for the command palette: every letter of the query appears in order in the text.
 * The score favours letters at word starts and runs of letters next to each other, so "ip" finds
 * "Import and convert" before "Test on a device ... ip".
 */
export interface Match {
  score: number;
  /** Indexes of the matched characters in the text, to highlight them. */
  hits: number[];
}

export function fuzzy(query: string, text: string): Match | null {
  const q = query.trim().toLowerCase();
  if (!q) return { score: 0, hits: [] };
  const t = text.toLowerCase();
  const hits: number[] = [];
  let score = 0;
  let from = 0;
  for (const ch of q) {
    if (ch === ' ') continue;
    // Prefer the next word start that carries this letter, else the next occurrence.
    let at = -1;
    for (let i = from; i < t.length; i++) {
      if (t[i] === ch && (i === 0 || /[\s\-_./,]/.test(t[i - 1]))) { at = i; break; }
    }
    const next = t.indexOf(ch, from);
    if (next < 0) return null;
    if (at < 0 || (hits.length && next === hits[hits.length - 1] + 1)) at = next;
    const prev = hits[hits.length - 1];
    score += 1;
    if (at === 0 || /[\s\-_./,]/.test(t[at - 1])) score += 3;
    if (prev !== undefined && at === prev + 1) score += 2;
    hits.push(at);
    from = at + 1;
  }
  // Shorter texts win ties: "Port" before "Port run on 1.1.0".
  return { score: score - t.length * 0.01, hits };
}

/** Matches and sorts items by their label; items that do not match are left out. */
export function rank<T>(query: string, items: T[], label: (item: T) => string): { item: T; match: Match }[] {
  const out: { item: T; match: Match }[] = [];
  for (const item of items) {
    const match = fuzzy(query, label(item));
    if (match) out.push({ item, match });
  }
  if (query.trim()) out.sort((a, b) => b.match.score - a.match.score);
  return out;
}
