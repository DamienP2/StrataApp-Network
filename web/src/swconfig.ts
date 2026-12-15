// Les VLAN et la configuration d'un switch, mis en forme pour l'interface. Sans dépendance
// (testé par `npm test`).

/** Des ports en plages : `Eth1/1-4, Eth1/6, Po10` (les suites sur le dernier numéro). */
export function portRanges(names: string[]): string {
  const out: string[] = [];
  let k = 0;
  const split = (n: string) => {
    const m = /^(.*?)(\d+)$/.exec(n);
    return m ? { head: m[1], no: Number(m[2]) } : null;
  };
  while (k < names.length) {
    const a = split(names[k]);
    let j = k;
    while (a && j + 1 < names.length) {
      const b = split(names[j + 1]);
      if (!b || b.head !== a.head || b.no !== a.no + (j + 1 - k)) break;
      j++;
    }
    out.push(j > k && a ? `${names[k]}-${a.no + (j - k)}` : names[k]);
    k = j + 1;
  }
  return out.join(', ');
}

/** Les sections d'une configuration NX-OS, dans l'ordre montré. */
export const SECTIONS = ['General', 'Features', 'Access', 'PTP', 'VLAN', 'Routing', 'Interfaces'] as const;
export type SectionKey = (typeof SECTIONS)[number];

/** Un bloc : une commande de premier niveau et ses lignes en retrait. */
export interface Block {
  lines: string[];
}

/** La section d'une commande de premier niveau. */
function sectionOf(line: string): SectionKey {
  const w = line.trim().split(/\s+/);
  const a = w[0] ?? '';
  if (a === 'feature') return 'Features';
  if (a === 'interface') return 'Interfaces';
  if (a === 'ptp' || (a === 'clock' && w[1] === 'protocol')) return 'PTP';
  if (a === 'vlan' || a === 'spanning-tree' || (a === 'system' && w[1] === 'vlan')) return 'VLAN';
  if (['username', 'role', 'aaa', 'radius-server', 'tacacs-server', 'ssh', 'snmp-server', 'line', 'banner', 'ntp', 'logging'].includes(a)) return 'Access';
  if (['ip', 'ipv6', 'vrf', 'router', 'route-map', 'hardware'].includes(a)) return 'Routing';
  return 'General';
}

/** La configuration en blocs, rangés par section (les lignes `!` et vides en moins). */
export function configSections(text: string): Record<SectionKey, Block[]> {
  const out = Object.fromEntries(SECTIONS.map((s) => [s, [] as Block[]])) as Record<SectionKey, Block[]>;
  let cur: Block | null = null;
  for (const raw of text.split('\n')) {
    const line = raw.replace(/\s+$/, '');
    if (!line.trim() || line.trimStart().startsWith('!')) continue;
    if (/^\s/.test(line) && cur) {
      cur.lines.push(line);
      continue;
    }
    cur = { lines: [line] };
    out[sectionOf(line)].push(cur);
  }
  return out;
}

/** Les blocs qui contiennent `q` (sans casse ; vide : tous). */
export function filterBlocks(blocks: Block[], q: string): Block[] {
  const s = q.trim().toLowerCase();
  if (!s) return blocks;
  return blocks.filter((b) => b.lines.some((l) => l.toLowerCase().includes(s)));
}
