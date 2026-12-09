// La recherche d'un équipement : un champ, plusieurs mots (tous doivent se trouver), chacun
// cherché dans le nom, la MAC (avec ou sans séparateurs), les IP, le constructeur, le type et
// l'ID 2110, sans tenir compte des majuscules ni des accents. Les résultats sont classés : un
// mot qui commence le champ, puis le début d'un mot, puis ailleurs ; le nom avant le reste.
// Sans dépendance (testé par `npm test`).

/** Ce qu'on cherche dans un équipement. */
export interface Findable {
  name: string;
  mac: string;
  ips: string[];
  vendor: string;
  /** Le type, en clair (Caméra…). */
  kind: string;
  id2110: number;
}

/** Les champs cherchés : nom, mac, ip0, ip1…, vendor, kind, id. */
export type Hits = Record<string, [number, number][]>;

export interface Found<T> {
  item: T;
  score: number;
  /** Les parties trouvées, par champ. */
  hits: Hits;
}

/** En minuscules, sans accents (même longueur que le texte d'origine). */
export function fold(s: string): string {
  return [...s].map((c) => c.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase().slice(0, 1) || c).join('');
}

const bare = (s: string) => s.replace(/[:.\-\s]/g, '');

/** Le poids d'un champ (le nom passe avant). */
const WEIGHT: Record<string, number> = { name: 6, id: 5, ip: 4, mac: 3, vendor: 2, kind: 1 };

function fields(x: Findable): [string, string][] {
  return [
    ['name', x.name],
    ['mac', x.mac],
    ...x.ips.map((ip, k): [string, string] => [`ip${k}`, ip]),
    ['vendor', x.vendor],
    ['kind', x.kind],
    ['id', x.id2110 ? String(x.id2110) : ''],
  ];
}

const isWordStart = (s: string, i: number) => i === 0 || !/[\p{L}\p{N}]/u.test(s[i - 1]);

/** Où est `term` dans `text` (déjà pliés) : (rang, début, fin), le meilleur ; ou null. */
function place(text: string, term: string): [number, number, number] | null {
  let best: [number, number, number] | null = null;
  let i = text.indexOf(term);
  while (i >= 0) {
    const rank = i === 0 ? 3 : isWordStart(text, i) ? 2 : 1;
    if (!best || rank > best[0]) best = [rank, i, i + term.length];
    if (rank === 3) break;
    i = text.indexOf(term, i + 1);
  }
  return best;
}

/** Une MAC cherchée sans séparateurs (4 caractères au moins) : la partie trouvée, remise sur la
 * MAC écrite. */
function placeMac(mac: string, term: string): [number, number, number] | null {
  const t = bare(term);
  if (t.length < 4) return null;
  const idx: number[] = [];
  let flat = '';
  [...mac].forEach((c, k) => {
    if (!/[:.\-]/.test(c)) {
      flat += c;
      idx.push(k);
    }
  });
  const i = flat.indexOf(t);
  if (i < 0) return null;
  return [i === 0 ? 3 : 1, idx[i], idx[i + t.length - 1] + 1];
}

/** Cherche ; une requête vide rend tout, dans l'ordre. */
export function search<T extends Findable>(items: T[], query: string): Found<T>[] {
  const terms = fold(query).split(/\s+/).filter(Boolean);
  if (!terms.length) return items.map((item) => ({ item, score: 0, hits: {} }));
  const out: Found<T>[] = [];
  items.forEach((item, order) => {
    const fs = fields(item).map(([k, v]) => [k, v, fold(v)] as const);
    const hits: Hits = {};
    let score = 0;
    for (const term of terms) {
      let best: { k: string; at: [number, number]; s: number } | null = null;
      for (const [k, v, f] of fs) {
        if (!f) continue;
        const p = place(f, term) ?? (k === 'mac' ? placeMac(v.toLowerCase(), term) : null);
        if (!p) continue;
        const s = p[0] * 10 + (WEIGHT[k.replace(/\d+$/, '')] ?? 0);
        if (!best || s > best.s) best = { k, at: [p[1], p[2]], s };
      }
      if (!best) return;
      score += best.s;
      (hits[best.k] ??= []).push(best.at);
    }
    out.push({ item, score: score * 10000 - order, hits });
  });
  return out.sort((a, b) => b.score - a.score);
}

/** Un texte découpé en parties trouvées ou non (pour les surligner). */
export function pieces(text: string, at: [number, number][] | undefined): { t: string; on: boolean }[] {
  if (!at?.length) return [{ t: text, on: false }];
  const marks = [...at].sort((a, b) => a[0] - b[0]);
  const out: { t: string; on: boolean }[] = [];
  let i = 0;
  for (const [a, b] of marks) {
    if (b <= i) continue;
    const from = Math.max(a, i);
    if (from > i) out.push({ t: text.slice(i, from), on: false });
    out.push({ t: text.slice(from, b), on: true });
    i = b;
  }
  if (i < text.length) out.push({ t: text.slice(i), on: false });
  return out;
}
