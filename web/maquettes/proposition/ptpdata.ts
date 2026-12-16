// Maquette seulement : les réponses de l'API PTP proposée (`GET /api/switches/{id}/ptp`), faites
// des états PTP relevés par la démo (ports, horloge) et d'un historique simulé (écart et délai
// toutes les 10 s ; un écart passager sur Leaf B1 il y a 8 min, pour montrer seuils et événements).
import type { SwitchFull, SwitchSum } from '../../src/types';
import type { PtpDetail } from './Ptp';

const STEP = 10_000;
const loaded = Date.now();
const EXC = loaded - 8 * 60_000;
const GM = 'ec:46:70:ff:fe:00:1a:2b';

const rnd = (i: number, s: number) => {
  const x = Math.sin(i * 12.9898 + s * 78.233) * 43758.5453;
  return x - Math.floor(x);
};
const seed = (id: string) => [...id].reduce((a, c) => a + c.charCodeAt(0), 0) % 97;

/** L'écart au maître, le délai, l'écart min et max entre deux relèves, à l'instant `t`. */
function sample(id: string, t: number, spine: boolean): [number, number, number, number, number] {
  const s = seed(id);
  const i = Math.floor(t / STEP);
  let o = (spine ? 6 : 14) * Math.sin(i / 9 + s) + 7 * Math.sin(i * 1.7 + s * 3) + (rnd(i, s) - 0.5) * 16 - 4;
  if (id === 'leaf-b1') {
    const k = (t - EXC) / STEP;
    if (k >= 0 && k < 9) o += [180, 520, 1420, 1260, 880, 540, 260, 120, 40][Math.floor(k)];
  }
  const d = (spine ? 236 : 412) + 6 * Math.sin(i / 40 + s) + (rnd(i, s + 1) - 0.5) * 4;
  const j = 6 + rnd(i, s + 2) * 14;
  return [i * STEP, o, d, o - j, o + j];
}

export function ptpDetail(id: string, sw: SwitchFull, all: SwitchSum[], full: (id: string) => SwitchFull | undefined): PtpDetail {
  const now = Date.now();
  const spine = sw.role === 'spine';
  const media = all.filter((x) => x.net === 'a' || x.net === 'b');
  const hist = Array.from({ length: 360 }, (_, k) => sample(id, now - (359 - k) * STEP, spine));
  const last = hist[hist.length - 1];
  const slave = sw.ports.find((p) => p.ptp === 'Slave');
  const ports = sw.ports
    .filter((p) => p.up && p.ptp)
    .map((p, k) => ({ name: p.name, device: p.device, state: p.ptp, since: id === 'leaf-b1' && p.name === 'Eth1/7' ? EXC + 120_000 : loaded - (41 * 24 + 3) * 3600_000 + k * 1000 }));
  const peers = media.map((x) => {
    const f = full(x.id);
    const sp = f?.role === 'spine';
    return { id: x.id, name: x.name, side: x.net as 'a' | 'b', gm: GM, cls: '6', steps: sp ? 1 : 2, offset: Math.round(sample(x.id, now, sp)[1]), state: 'Locked' };
  });
  const lvl = (o: number) => (Math.abs(o) > 1000 ? 'bad' : Math.abs(o) > 500 ? 'warn' : 'ok') as 'ok' | 'warn' | 'bad';
  const worst = Math.max(...hist.map((x) => Math.abs(x[1])));
  const events: PtpDetail['events'] =
    id === 'leaf-b1'
      ? [
          { at: EXC + 120_000, port: 'Eth1/7', kind: 'state', value: 'Disabled' },
          { at: EXC + 60_000, port: '', kind: 'offset', value: '-38 ns · retour sous 500 ns' },
          { at: EXC + 20_000, port: '', kind: 'offset', value: '1 420 ns · au-delà de 1 µs' },
          { at: EXC + 10_000, port: '', kind: 'offset', value: '520 ns · au-delà de 500 ns' },
          { at: loaded - 6 * 3600_000, port: 'Eth1/49', kind: 'state', value: 'Slave' },
        ]
      : [{ at: loaded - 6 * 3600_000, port: slave?.name ?? '', kind: 'state', value: 'Slave' }];
  return {
    status: sw.st2110 ? 'on' : 'off',
    side: sw.net,
    clock: { kind: 'Boundary', state: 'Locked', domain: '127', id: `00:3a:9c:ff:fe:21:${String(seed(id)).padStart(2, '0')}:01`, priority1: spine ? '100' : '128', priority2: '128', steps: spine ? 1 : 2 },
    parent: spine ? { id: GM, port: slave?.name ?? '', device: slave?.device ?? 'Grandmaster PTP' } : { id: '00:3a:9c:ff:fe:21:00:01', port: slave?.name ?? 'Eth1/49', device: slave?.device ?? '' },
    gm: { id: GM, name: 'Grandmaster PTP', cls: '6', accuracy: '33 (< 100 ns)', priority1: '128', priority2: '128', source: 'GPS (0x20) · traçable', traceable: true },
    offset: Math.round(last[1]),
    delay: Math.round(last[2]),
    hist,
    ports,
    events,
    peers,
    checks: [
      { id: 'ptp-offset', level: lvl(worst), args: [`max ${Math.round(worst)} ns · 1 h`], cmd: 'show ptp corrections' },
      { id: 'ptp-gm', level: 'ok', args: ['6'], cmd: 'show ptp parent' },
      { id: 'ptp-source', level: 'ok', args: ['GPS'], cmd: 'show ptp time-property' },
      { id: 'ptp-ab', level: 'ok', args: [], cmd: 'show ptp parent' },
      { id: 'ptp-ports', level: id === 'leaf-b1' ? 'warn' : 'ok', args: id === 'leaf-b1' ? ['Eth1/7 Disabled'] : [], cmd: 'show ptp brief' },
      { id: 'ptp-domain', level: 'ok', args: [], cmd: 'show ptp clock' },
    ],
  };
}
