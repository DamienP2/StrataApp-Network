// Le tri des tableaux : les IP comme des nombres (10.0.0.9 avant 10.0.0.10), les textes avec
// leurs chiffres (CAM 2 avant CAM 10), les vides toujours à la fin. Sans dépendance (testé par
// `npm test`).

/** Une valeur triable : un nombre, un texte, ou rien (à la fin). */
export type SortKey = number | string | null;

/** `10.0.0.9` → 167772169 ; autre chose → null. */
export function ipNum(ip: string | null | undefined): number | null {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec((ip ?? '').trim());
  if (!m) return null;
  const o = m.slice(1).map(Number);
  if (o.some((x) => x > 255)) return null;
  return ((o[0] * 256 + o[1]) * 256 + o[2]) * 256 + o[3];
}

const coll = new Intl.Collator('fr', { numeric: true, sensitivity: 'base' });

/** Compare deux valeurs dans un sens (1 croissant, -1 décroissant) ; les vides à la fin. */
export function compare(a: SortKey, b: SortKey, dir: 1 | -1): number {
  const ea = a === null || a === '';
  const eb = b === null || b === '';
  if (ea || eb) return ea === eb ? 0 : ea ? 1 : -1;
  if (typeof a === 'number' && typeof b === 'number') return (a - b) * dir;
  return coll.compare(String(a), String(b)) * dir;
}

/** Trie des lignes par une clé (tri stable : à égalité, l'ordre d'avant). */
export function sortBy<T>(rows: T[], key: (r: T) => SortKey, dir: 1 | -1): T[] {
  return rows
    .map((r, i) => ({ r, i, k: key(r) }))
    .sort((x, y) => compare(x.k, y.k, dir) || x.i - y.i)
    .map((x) => x.r);
}

/** L'ordre des colonnes gardé, remis d'aplomb : les inconnues retirées, les manquantes ajoutées. */
export function fixOrder<C extends string>(saved: unknown, all: readonly C[]): C[] {
  const list = Array.isArray(saved) ? saved.filter((c): c is C => all.includes(c as C)) : [];
  const uniq = [...new Set(list)];
  return [...uniq, ...all.filter((c) => !uniq.includes(c))];
}

/** Déplace la colonne `from` avant (ou après) `to`. */
export function move<C>(order: C[], from: C, to: C, after: boolean): C[] {
  if (from === to) return order;
  const rest = order.filter((c) => c !== from);
  const i = rest.indexOf(to);
  if (i < 0) return order;
  rest.splice(after ? i + 1 : i, 0, from);
  return rest;
}

/**
 * L'ordre des colonnes gardé, remis d'aplomb, avec le groupe des adresses (`ip`) : les colonnes
 * Gestion / Média A / Média B de 0.2.0 (`g`, `a`, `b`) deviennent ce groupe, à la place de la
 * première d'entre elles.
 */
export function colOrder<C extends string>(saved: unknown, all: readonly C[]): C[] {
  if (!Array.isArray(saved)) return fixOrder(saved, all);
  const old = ['g', 'a', 'b'];
  const at = saved.findIndex((c) => old.includes(c as string));
  const list = saved.filter((c) => !old.includes(c as string));
  if (at >= 0 && !list.includes('ip')) list.splice(Math.min(at, list.length), 0, 'ip');
  return fixOrder(list, all);
}

/**
 * L'ordre des sous-colonnes des plages (par CIDR ; "" : « Autres ») : l'ordre gardé, les plages
 * disparues oubliées, les nouvelles à la fin.
 */
export function rangeOrder(saved: unknown, all: readonly string[]): string[] {
  return fixOrder<string>(saved, all);
}

/** Ce qu'il faut garder d'un ordre des plages : rien (null) s'il est celui par défaut. */
export function keptOrder(order: readonly string[], all: readonly string[]): string[] | null {
  return order.length === all.length && order.every((c, i) => c === all[i]) ? null : [...order];
}
