import type { Problem } from './api';

/** Plain words for the spec's reason codes (Appendix B). The code itself is shown too, so it can be looked up. */
export function reasonWords(reason: string): string {
  const [code, arg] = splitReason(reason);
  switch (code) {
    case 'expect-mismatch': return 'the code there changed';
    case 'build-unknown': return 'no place for this version';
    case 'pattern-not-found': return 'the pattern is not in this version';
    case 'pattern-ambiguous': return 'the pattern matches more than one place';
    case 'outside': return 'the place lies outside its module';
    case 'module-unknown': return 'the game has no module of that name';
    case 'region-unknown': return 'the platform has no region of that name';
    case 'value-out-of-range': return 'a value does not fit where it is written';
    case 'path-broken': return 'a pointer path does not resolve';
    case 'requires': return `it needs ${arg}, which stays off`;
    case 'excludes': return `it can never be on with ${arg}`;
    case 'invalid': return arg ? `${arg} breaks a rule of the format` : 'the cheat does nothing yet: add a patch, write or read in Source';
    case 'unknown-key': return `the format has no key ${arg}`;
    case 'capability-missing': return `a runtime needs ${arg} for it`;
    case 'extension-missing': return `a runtime needs the ${arg} extension for it`;
    case 'game-mismatch': return 'the file is for another game';
    default: return '';
  }
}

function splitReason(reason: string): [string, string] {
  const at = reason.indexOf(':');
  return at < 0 ? [reason, ''] : [reason.slice(0, at), reason.slice(at + 1)];
}

/** One line for a problem: "expect-mismatch in 1.1.0: the code there changed." */
export function problemLine(p: Problem, allBuilds: number): string {
  if (p.text && !p.reason) return p.text;
  if (p.cheat === null) return `${p.reason}: ${p.text ?? ''}`;
  const words = reasonWords(p.reason);
  if (p.reason === 'build-unknown' && p.fits.length && p.builds.length + p.fits.length === allBuilds) {
    return `Offsets for ${p.fits.join(', ')} only: build-unknown on every other version.`;
  }
  const where = p.builds.length ? ` in ${p.builds.join(', ')}` : '';
  return `${p.reason}${where}${words ? `: ${words}` : ''}.`;
}
