// Les IP libres d'une plage, en intervalles calculés par le serveur (`[première, dernière]`) :
// leur écriture courte et la première libre à proposer. Sans dépendance (testé par `npm test`).
import { ipNum } from './sort.ts';

export type Gap = [string, string];

/** `167772172` → `10.0.0.12`. */
export function ipStr(n: number): string {
  return [n >>> 24, (n >>> 16) & 255, (n >>> 8) & 255, n & 255].join('.');
}

/** La fin d'un intervalle telle qu'écrite : son dernier octet seul s'il partage les trois premiers. */
export function gapEnd([from, to]: Gap): string {
  const a = from.split('.');
  const b = to.split('.');
  return a.length === 4 && b.length === 4 && a.slice(0, 3).join('.') === b.slice(0, 3).join('.') ? b[3] : to;
}

/** `10.0.0.12–29`, `10.0.0.31` (une IP seule), `10.0.0.200–10.0.1.4`. */
export function gapText(g: Gap): string {
  return g[0] === g[1] ? g[0] : `${g[0]}–${gapEnd(g)}`;
}

/** Ce qui se copie : `10.0.0.12-10.0.0.29`, ou l'IP seule. */
export function gapCopy(g: Gap): string {
  return g[0] === g[1] ? g[0] : `${g[0]}-${g[1]}`;
}

/** Les `n` premières IP libres, sans celles de `skip` (déjà proposées ailleurs). */
export function firstFree(gaps: readonly Gap[], skip: Iterable<string> = [], n = 1): string[] {
  const no = new Set<number>();
  for (const s of skip) {
    const k = ipNum(s);
    if (k !== null) no.add(k);
  }
  const out: string[] = [];
  for (const [a, b] of gaps) {
    const lo = ipNum(a);
    const hi = ipNum(b);
    if (lo === null || hi === null) continue;
    for (let k = lo; k <= hi && out.length < n; k++) if (!no.has(k)) out.push(ipStr(k));
    if (out.length >= n) break;
  }
  return out;
}

/** Une IP est-elle dans les intervalles libres ? */
export function isFree(gaps: readonly Gap[], ip: string): boolean {
  const k = ipNum(ip);
  if (k === null) return false;
  return gaps.some(([a, b]) => (ipNum(a) ?? Infinity) <= k && k <= (ipNum(b) ?? -1));
}
