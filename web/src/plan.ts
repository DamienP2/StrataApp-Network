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
