// Les plages (un réseau `10.0.0.0/24` ou `10.0.0.100-10.0.0.199`) et les filtres des colonnes du
// tableau des équipements : un texte cherché, ou des valeurs cochées.
import { ipNum } from './sort.ts';

/** La première et la dernière adresse d'une plage (null : illisible). */
export function rangeSpan(key: string): [number, number] | null {
  if (key.includes('-')) {
    const [a, b] = key.split('-').map((x) => ipNum(x.trim()));
    return a !== null && b !== null && b >= a ? [a, b] : null;
  }
  const [base, len] = key.split('/');
  const b = ipNum(base);
  const p = Number(len);
  if (b === null || !(p >= 0 && p <= 32) || len === undefined) return null;
  const size = 2 ** (32 - p);
  const lo = Math.floor(b / size) * size;
  return [lo, lo + size - 1];
}

/** La plage (la plus petite) qui contient une IP, ou "". */
export function rangeOf(ip: string, ranges: { cidr: string }[]): string {
  const n = ipNum(ip);
  if (n === null) return '';
  let best = '';
  let bestSize = Infinity;
  for (const r of ranges) {
    const s = rangeSpan(r.cidr);
    if (!s || n < s[0] || n > s[1]) continue;
    const size = s[1] - s[0] + 1;
    if (size < bestSize) {
      best = r.cidr;
      bestSize = size;
    }
  }
  return best;
}

/** Le filtre d'une colonne : un texte, ou des valeurs (au moins une). */
export type ColFilter = string | string[];
export type Filters = Record<string, ColFilter>;

/** Un filtre posé (un texte non vide, au moins une valeur). */
export const isSet = (f: ColFilter | undefined): f is ColFilter => (Array.isArray(f) ? f.length > 0 : !!f?.trim());

/** Un texte qui contient la recherche (sans casse ni accents). */
export function textHit(text: string, q: string): boolean {
  const n = (s: string) => s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();
  return n(text).includes(n(q.trim()));
}

/** Ce qu'il faut savoir d'une ligne pour la filtrer : ses textes et ses valeurs, par colonne. */
export interface Facts {
  text: Record<string, string[]>;
  values: Record<string, string[]>;
}

/** Une ligne garde sa place si chaque filtre posé la trouve : un texte dans un des siens, une
 * valeur parmi les siennes. */
export function keeps(f: Facts, filters: Filters): boolean {
  return Object.entries(filters).every(([col, x]) => {
    if (!isSet(x)) return true;
    if (Array.isArray(x)) return (f.values[col] ?? []).some((v) => x.includes(v));
    return (f.text[col] ?? []).some((v) => textHit(v, x));
  });
}
