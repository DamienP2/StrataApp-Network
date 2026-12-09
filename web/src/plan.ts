// Le plan d'un émetteur en lignes : une par n° de flux F, ses flux vidéo, audio et données
// côte à côte (une essence peut sauter des numéros). Sans dépendance (testé par `npm test`).

/** Les essences (E) dans l'ordre, et leur norme par défaut. */
export const ESSENCES: readonly [number, string][] = [
  [2, 'Video'],
  [3, 'Audio'],
  [4, 'Data'],
];
export const DEFAULT_PART: Record<number, number> = { 2: 20, 3: 30, 4: 40 };
/** Les normes de chaque essence. */
export const NORMS: Record<number, number[]> = { 2: [20, 22], 3: [30, 31], 4: [40, 41, 43] };

/** L'essence d'une partie ST 2110 : 20, 22 → 2 ; 30, 31 → 3 ; 40, 41, 43 → 4. */
export const essence = (part: number) => Math.floor(part / 10);

export interface Line<T> {
  n: number;
  /** Le flux de chaque essence à ce numéro. */
  cells: Record<number, T>;
}

/** Les lignes qui ont un flux dans ces essences, dans l'ordre des numéros. */
export function byFlow<T extends { part: number; n: number }>(rows: readonly T[], fams: readonly number[]): Line<T>[] {
  const m = new Map<number, Line<T>>();
  for (const r of rows) {
    const f = essence(r.part);
    if (!fams.includes(f)) continue;
    let l = m.get(r.n);
    if (!l) m.set(r.n, (l = { n: r.n, cells: {} }));
    l.cells[f] = r;
  }
  return [...m.values()].sort((a, b) => a.n - b.n);
}

/** Le nombre de flux de chaque essence. */
export function perEssence(rows: readonly { part: number }[]): Record<number, number> {
  const c: Record<number, number> = {};
  for (const r of rows) c[essence(r.part)] = (c[essence(r.part)] ?? 0) + 1;
  return c;
}

/** Le nom de la `k`-ième ligne ajoutée (à partir de 0) sur `count` : « Nom », ou « Nom 1 »… */
export function lineName(base: string, count: number, k: number): string {
  const b = base.trim();
  if (!b) return '';
  return count > 1 ? `${b} ${k + 1}` : b;
}
