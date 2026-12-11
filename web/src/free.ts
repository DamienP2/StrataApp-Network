// Les IP libres d'une plage, en intervalles calculés par le serveur (`[première, dernière]`) :
// leur écriture courte et la première libre à proposer. Sans dépendance (testé par `npm test`).
import { compare, ipNum, type SortKey } from './sort.ts';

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

/** Plus de `FOLD` IP libres à la suite : une seule ligne d'intervalle, qu'un clic déplie. */
export const FOLD = 4;
/** Un intervalle déplié montre au plus `STEP` IP, puis la suite en intervalle (une /16 reste fluide). */
export const STEP = 256;

/** Une ligne LIBRE : une IP (`from === to`) ou un intervalle replié, dans sa plage. */
export interface FreeRow {
  range: string;
  from: number;
  to: number;
  /** Sur la première IP d'un intervalle déplié : sa clé (pour le replier) et la fin de l'intervalle. */
  fold?: { key: string; end: number };
}

/** La clé d'un intervalle déplié : sa plage et sa première IP. */
export const foldKey = (range: string, from: number) => `${range}|${from}`;

/** Les lignes LIBRE d'une plage ; `open` : les intervalles dépliés (`foldKey`). */
export function freeRows(range: string, gaps: readonly Gap[], open: ReadonlySet<string>): FreeRow[] {
  const out: FreeRow[] = [];
  for (const g of gaps) {
    const lo = ipNum(g[0]);
    const hi = ipNum(g[1]);
    if (lo === null || hi === null || hi < lo) continue;
    let a = lo;
    while (a <= hi) {
      if (hi - a + 1 <= FOLD) {
        for (let k = a; k <= hi; k++) out.push({ range, from: k, to: k });
        break;
      }
      const key = foldKey(range, a);
      if (!open.has(key)) {
        out.push({ range, from: a, to: hi });
        break;
      }
      const end = Math.min(hi, a + STEP - 1);
      for (let k = a; k <= end; k++) out.push(k === a ? { range, from: k, to: k, fold: { key, end: hi } } : { range, from: k, to: k });
      a = end + 1;
    }
  }
  return out;
}

/** Les intervalles dépliés d'une plage entre deux IP (pour replier tout un intervalle). */
export function unfold(open: ReadonlySet<string>, range: string, from: number, end: number): Set<string> {
  const next = new Set<string>();
  for (const k of open) {
    const i = k.lastIndexOf('|');
    const n = Number(k.slice(i + 1));
    if (!(k.slice(0, i) === range && n >= from && n <= end)) next.add(k);
  }
  return next;
}

/** Une ligne du tableau : un équipement ou une IP LIBRE. */
export type Line<D> = { dev: D; free?: undefined } | { free: FreeRow; dev?: undefined };

export interface Merge<D> {
  /** Les plages, dans l'ordre des sous-colonnes. */
  ranges: readonly string[];
  /** La première IP de l'équipement dans une plage (null : aucune). */
  ipIn: (d: D, range: string) => number | null;
  /** Sa valeur dans une colonne autre que les IP. */
  key: (d: D, col: string) => SortKey;
  /** Le tri choisi (`ip:<plage>` ou une colonne) ; null : par IP, plage après plage. */
  sort: { col: string; dir: 1 | -1 } | null;
}

/**
 * Les équipements et les lignes LIBRE ensemble. Sans tri : par plage (dans l'ordre des
 * sous-colonnes) puis par IP, chaque équipement à sa première plage. Tri par une plage : sa
 * colonne, les lignes LIBRE des autres plages à la fin. Tri par une autre colonne : les
 * équipements, puis les lignes LIBRE.
 */
export function mergeLines<D>(devs: readonly D[], free: readonly FreeRow[], m: Merge<D>): Line<D>[] {
  const rank = new Map(m.ranges.map((r, i) => [r, i]));
  const natural = (l: Line<D>): [number, number] => {
    if (l.free) return [rank.get(l.free.range) ?? m.ranges.length, l.free.from];
    for (let i = 0; i < m.ranges.length; i++) {
      const v = m.ipIn(l.dev, m.ranges[i]);
      if (v !== null) return [i, v];
    }
    return [m.ranges.length + 1, 0];
  };
  const col = m.sort?.col ?? null;
  const dir = m.sort?.dir ?? 1;
  const ipCol = col?.startsWith('ip:') ? col.slice(3) : null;
  const primary = (l: Line<D>): SortKey => {
    if (col === null) return null;
    if (ipCol !== null) return l.free ? (l.free.range === ipCol ? l.free.from : null) : m.ipIn(l.dev, ipCol);
    return l.free ? null : m.key(l.dev, col);
  };
  const all: Line<D>[] = [...devs.map((d) => ({ dev: d })), ...free.map((f) => ({ free: f }))];
  return all
    .map((l, i) => ({ l, i, k: primary(l), n: natural(l) }))
    .sort((x, y) => {
      // Tri par une autre colonne : les lignes LIBRE toujours après les équipements.
      if (col !== null && ipCol === null && !x.l.free !== !y.l.free) return x.l.free ? 1 : -1;
      return compare(x.k, y.k, dir) || x.n[0] - y.n[0] || x.n[1] - y.n[1] || x.i - y.i;
    })
    .map((x) => x.l);
}
