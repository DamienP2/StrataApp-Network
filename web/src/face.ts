// La façade d'un switch : la couleur de chaque VLAN, les VLAN d'un port, la place des cages.
// Sans dépendance (testé par `npm test`).

/** La couleur d'un VLAN, toujours la même pour un n° (le VLAN 1 en gris). */
export function vlanColor(id: number): string {
  if (id === 1) return '#7a8190';
  const h = Math.round((id * 137.508) % 360);
  return `hsl(${h} 62% 52%)`;
}

export interface PortVlans {
  mode: 'access' | 'trunk' | 'routed';
  /** Les VLAN du port (le natif compris), triés. */
  vlans: number[];
  native: number | null;
}

/** Les VLAN d'un port, d'après les VLAN du switch et le VLAN lu par `show interface status`. */
export function portVlans(name: string, status: string, vlans: { id: number; untagged: string[]; tagged: string[] }[]): PortVlans {
  const untagged = vlans.filter((v) => v.untagged.includes(name)).map((v) => v.id);
  const tagged = vlans.filter((v) => v.tagged.includes(name)).map((v) => v.id);
  if (status === 'routed') return { mode: 'routed', vlans: [], native: null };
  if (status === 'trunk' || tagged.length > 0) {
    return { mode: 'trunk', vlans: [...new Set([...untagged, ...tagged])].sort((a, b) => a - b), native: untagged[0] ?? null };
  }
  const v = untagged.length ? untagged : /^\d+$/.test(status) ? [Number(status)] : [];
  return { mode: 'access', vlans: v, native: null };
}

/** Le fond d'une cage : la couleur de son VLAN ; des rayures pour un trunk (gris au-delà de 4). */
export function portFill(v: number[]): string {
  if (!v.length) return '';
  if (v.length === 1) return vlanColor(v[0]);
  if (v.length > 4) return 'repeating-linear-gradient(135deg, #6b7280 0 4px, #4b5058 4px 8px)';
  const w = 5;
  const stops = v.map((id, k) => `${vlanColor(id)} ${k * w}px ${(k + 1) * w}px`).join(', ');
  return `repeating-linear-gradient(135deg, ${stops})`;
}

/** La place de la `k`-ième cage d'un groupe de `n` sur `rows` rangées (à partir de 0). */
export function place(k: number, n: number, rows: number, order: string): { row: number; col: number } {
  const r = Math.max(1, rows);
  if (order === 'row') {
    const cols = Math.ceil(n / r);
    return { row: Math.floor(k / cols), col: k % cols };
  }
  return { row: k % r, col: Math.floor(k / r) };
}

/** Les cages d'un bloc en groupes visuels de `size` (0 : un seul). */
export function groups<T>(slots: T[], size: number): T[][] {
  if (!size || size >= slots.length) return [slots];
  const out: T[][] = [];
  for (let i = 0; i < slots.length; i += size) out.push(slots.slice(i, i + size));
  return out;
}
