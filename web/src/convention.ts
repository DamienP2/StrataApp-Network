// La convention d'adressage tenue par Network (Réglages › Network › Convention multicast) : les
// mêmes contrôles que le serveur et le Core, les 2e octets permis, l'adresse d'une essence.
// Sans dépendance (testé par `npm test`).
import type { Convention } from './types';

/** Les normes ST 2110 réglées, dans l'ordre. */
export const PARTS = [20, 22, 30, 31, 40, 41, 43] as const;

import { portOf } from './plan.ts';
export { portOf };

const int = (x: number) => Number.isInteger(x);

/** Ce qui ne va pas (vide : rien). */
export function issues(c: Convention): string[] {
  const out: string[] = [];
  if (!(int(c.prefix) && c.prefix >= 224 && c.prefix <= 239)) out.push('The prefix goes from 224 to 239');
  const es = [c.e.video, c.e.audio, c.e.data];
  if (es.some((x) => !(int(x) && x >= 1 && x <= 9))) out.push('E goes from 1 to 9');
  else if (new Set(es).size < 3) out.push('Two essences have the same E');
  const rs = [c.r.a, c.r.b];
  if (rs.some((x) => !(int(x) && x >= 0 && x <= 9))) out.push('R goes from 0 to 9');
  else if (c.r.a === c.r.b) out.push('A and B have the same R');
  if (es.some((e) => rs.some((r) => e * 10 + r > 255))) out.push('The second byte goes past 255');
  const ports = PARTS.map((p) => portOf(c, p));
  if (ports.some((p) => !(int(p) && p >= 1024 && p <= 65535))) out.push('A port goes from 1024 to 65535');
  else if (ports.some((p) => p % 2 === 1)) out.push('A port is odd');
  else if (new Set(ports).size < ports.length) out.push('Two standards have the same port');
  if (!(c.ids.every(int) && c.ids[0] >= 1 && c.ids[0] <= c.ids[1] && c.ids[1] <= 254)) out.push('The device IDs go from 1 to 254');
  else if (!(int(c.core) && c.core >= c.ids[0] && c.core <= c.ids[1])) out.push('The Core ID is out of the device IDs');
  return out;
}

/** Les champs en faute (« prefix », « e.video », « r.a », « ports.20 », « ids.0 », « core »). */
export function badFields(c: Convention): Set<string> {
  const out = new Set<string>();
  if (!(int(c.prefix) && c.prefix >= 224 && c.prefix <= 239)) out.add('prefix');
  const es = [c.e.video, c.e.audio, c.e.data];
  (['video', 'audio', 'data'] as const).forEach((k) => {
    const v = c.e[k];
    if (!(int(v) && v >= 1 && v <= 9) || es.filter((x) => x === v).length > 1 || [c.r.a, c.r.b].some((r) => v * 10 + r > 255)) out.add(`e.${k}`);
  });
  (['a', 'b'] as const).forEach((k) => {
    const v = c.r[k];
    if (!(int(v) && v >= 0 && v <= 9) || c.r.a === c.r.b) out.add(`r.${k}`);
  });
  const ports = PARTS.map((p) => portOf(c, p));
  PARTS.forEach((p, i) => {
    const v = ports[i];
    if (!(int(v) && v >= 1024 && v <= 65535) || v % 2 === 1 || ports.filter((x) => x === v).length > 1) out.add(`ports.${p}`);
  });
  const [lo, hi] = c.ids;
  if (!(int(lo) && lo >= 1 && lo <= 254) || lo > hi) out.add('ids.0');
  if (!(int(hi) && hi >= 1 && hi <= 254) || lo > hi) out.add('ids.1');
  if (!(int(c.core) && c.core >= lo && c.core <= hi)) out.add('core');
  return out;
}

/** Les 2e octets permis (21, 22, 31, 32, 41, 42 par défaut). */
export const secondBytes = (c: Convention) => [c.e.video, c.e.audio, c.e.data].flatMap((e) => [e * 10 + c.r.a, e * 10 + c.r.b]);

/** L'adresse (sans port) de l'essence `part`, n° F `f`, de l'équipement `id` sur un réseau ;
 *  null : hors de la convention (au-delà de l'ID 254). */
export function address(c: Convention, part: number, net: 'a' | 'b', id: number, f: number): string | null {
  const e = part < 30 ? c.e.video : part < 40 ? c.e.audio : c.e.data;
  const eff = id + Math.floor((f - 1) / 254);
  if (f < 1 || id < 1 || eff > 254) return null;
  return `${c.prefix}.${e * 10 + c.r[net]}.${eff}.${((f - 1) % 254) + 1}`;
}

export const sameConvention = (a: Convention, b: Convention) => JSON.stringify(a) === JSON.stringify(b);
