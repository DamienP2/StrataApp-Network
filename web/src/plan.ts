// Le plan d'un émetteur par flux, comme dans le Core : chaque flux a une vidéo, Audio 1, Audio 2
// et l'ANC (activable). Sans dépendance (testé par `npm test`).
import type { Convention } from './types';

/** Les normes de chaque essence. */
export const NORMS: Record<number, number[]> = { 2: [20, 22], 3: [30, 31], 4: [40, 41, 43] };

/** Le nom du `k`-ième flux ajouté (à partir de 0) sur `count` : « Nom », ou « Nom 1 »… */
export function lineName(base: string, count: number, k: number): string {
  const b = base.trim();
  if (!b) return '';
  return count > 1 ? `${b} ${k + 1}` : b;
}

/** Les essences d'un flux, dans l'ordre des colonnes. */
export type EssKey = 'video' | 'audio1' | 'audio2' | 'anc';
export const ESS_KEYS: readonly EssKey[] = ['video', 'audio1', 'audio2', 'anc'];
export const ESS_LABEL: Record<EssKey, string> = { video: 'Video', audio1: 'Audio 1', audio2: 'Audio 2', anc: 'ANC' };

/** L'essence `k` d'un flux (null : absente). */
export function essOf<T>(f: { video: T | null; audio: [T | null, T | null]; anc: T | null }, k: EssKey): T | null {
  return k === 'video' ? f.video : k === 'audio1' ? f.audio[0] : k === 'audio2' ? f.audio[1] : f.anc;
}

/** Le port d'une norme selon la convention (par défaut : la partie × 1000). */
export const portOf = (c: Pick<Convention, 'ports'>, part: number) => c.ports[part] ?? part * 1000;

/** Le motif lisible de la convention : « 239.{E}{R}.{ID}.{F} ». */
export const pattern = (c: Pick<Convention, 'prefix'>) => `${c.prefix}.{E}{R}.{ID}.{F}`;

/** Ce qui peut être saisi à la main dans une essence : l'adresse A, B, le port. */
export type HandField = 'a' | 'b' | 'port';

/** Ce qui est saisi à la main (une adresse du Core saisie à la main : A et B). */
export const handOf = (r: { hand?: HandField[]; manual?: boolean }): HandField[] => r.hand ?? (r.manual ? ['a', 'b'] : []);

/** Une adresse de groupe multicast (224.0.0.0/4, hors du bloc local 224.0.0.0/24). */
export function mcastOk(v: string): boolean {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(v.trim());
  if (!m) return false;
  const o = m.slice(1).map(Number);
  if (o.some((x) => x > 255)) return false;
  return o[0] >= 224 && o[0] <= 239 && !(o[0] === 224 && o[1] === 0 && o[2] === 0);
}

/** Un port UDP saisi (vide : celui de la convention, 0). null : invalide. */
export function portIn(v: string): number | null {
  const s = v.trim();
  if (!s) return 0;
  if (!/^\d+$/.test(s)) return null;
  const n = Number(s);
  return n >= 1 && n <= 65535 ? n : null;
}

/** L'émetteur montré : celui choisi, sinon le premier modifiable (celui du Core, réglé dans le Core,
 * est en lecture seule : le montrer d'office laissait croire que la saisie en place ne marchait
 * pas). */
export function shownEmitter<T extends { device: string; core: boolean }>(list: T[], sel: string | null): T | null {
  return list.find((x) => x.device === sel) ?? list.find((x) => !x.core) ?? list[0] ?? null;
}

/** Ses noms, adresses et ports se saisissent en place : avec le droit, sauf l'émetteur du Core. */
export const editable = (e: { core: boolean }, manage: boolean) => manage && !e.core;
