// MAQUETTE : copie de web/src/Faceplate.tsx ; avec `ptp`, les cages prennent la couleur de leur état
// PTP (Master, Slave, Passive…) et la légende les compte (l'onglet PTP proposé).
// La façade d'un switch : ses cages comme sur l'appareil, remplies de la couleur de leur VLAN
// (rayures pour un trunk), vides si le lien est coupé ; la légende des VLAN met leurs ports en
// avant. Un clic sur une cage ouvre la fiche du port. Ce n'est qu'une représentation : elle prend
// toute la largeur (les cages s'élargissent, chaque bloc selon son nombre de colonnes), avec une
// taille minimale, puis un défilement sur un écran étroit.
import { useState } from 'react';
import { t } from '@strata/ui';
import { groups, place, portFill, portVlans, vlanColor, type PortVlans } from '../../src/face';
import type { FaceBlock, Faceplate as Face, Port, Vlan } from '../../src/types';

const MODE: Record<string, string> = { access: 'Access', trunk: 'Trunk', routed: 'Routed' };

function tip(p: Port | undefined, name: string, v: PortVlans, vlans: Vlan[], media?: string): string {
  const vname = (id: number) => {
    const x = vlans.find((y) => y.id === id);
    return x?.name ? `${id} ${x.name}` : String(id);
  };
  const state = !p ? '' : !p.adminUp ? 'Admin down' : p.up ? t('Link up') : t('Link down');
  return [
    [name, state].filter(Boolean).join(' · '),
    [t(MODE[v.mode]), v.vlans.map(vname).join(', ')].filter(Boolean).join(' · '),
    v.native !== null ? `${t('Native VLAN')} ${vname(v.native)}` : '',
    p?.device ?? '',
    // Un switch média : PTP, groupes, charge, MTU, erreurs, réseau.
    media && p?.up
      ? [p.ptp ? `PTP ${p.ptp}` : '', p.groups ? `${p.groups} ${t('groups')}` : '', `${t('Load')} ${Math.round(p.load)} %`, p.mtu ? `MTU ${p.mtu}` : '', p.recent ? `${t('Errors')} ${p.recent}` : '', media !== 'g' ? `${t('Network')} ${media.toUpperCase()}` : '']
          .filter(Boolean)
          .join(' · ')
      : '',
  ]
    .filter(Boolean)
    .join('\n');
}

/** La couleur de chaque état PTP sur la façade. */
export const PTP_FILL: Record<string, string> = { Slave: 'var(--pvw)', Master: 'var(--accent)', Passive: 'var(--nw-grey)', Listening: 'var(--warn)', Uncalibrated: 'var(--warn)', 'Pre-master': 'var(--warn)', Faulty: 'var(--live)' };
const PTP_ORDER = ['Slave', 'Master', 'Passive', 'Listening', 'Uncalibrated', 'Pre-master', 'Faulty', 'Disabled'];

export function Faceplate({ face, ports, vlans, sel, onPort, media, ptp }: { face: Face; ports: Port[]; vlans: Vlan[]; sel: string | null; onPort: (name: string) => void; media?: string; ptp?: boolean }) {
  const [hs, setHs] = useState<string | null>(null);
  const [hi, setHi] = useState<number | null>(null);
  const byName = new Map(ports.map((p) => [p.name, p]));
  const info = (name: string) => portVlans(name, byName.get(name)?.vlan ?? '', vlans);
  const count = (id: number) => ports.filter((p) => info(p.name).vlans.includes(id)).length;
  const cage = (name: string | null, label: string, mini = false) => {
    if (!name)
      return (
        <div className={`nw-fp-cage none ${mini ? 'mini' : ''}`} key={label}>
          {!mini && label}
        </div>
      );
    const p = byName.get(name);
    const v = info(name);
    const off = !p || !p.up;
    const dim = ptp ? hs !== null && (p?.ptp || '') !== hs : hi !== null && !v.vlans.includes(hi);
    const fill = ptp ? PTP_FILL[p?.ptp ?? ''] : portFill(v.vlans) || undefined;
    const cls = ['nw-fp-cage', off || (ptp && !fill) ? 'off' : '', v.mode === 'trunk' && !off && !ptp ? 't' : '', dim ? 'dim' : '', sel === name ? 'sel' : '', mini ? 'mini' : '', p && (p.state === 'err' || p.state === 'warn') ? p.state : '']
      .filter(Boolean)
      .join(' ');
    return (
      <div key={name} className={cls} style={off ? undefined : { background: fill }} title={ptp ? [name, p?.device, p?.ptp ? `PTP ${p.ptp}` : 'Sans PTP'].filter(Boolean).join('\n') : tip(p, name, v, vlans, media)} onClick={() => onPort(name)}>
        {!mini && label}
      </div>
    );
  };
  const colsOf = (g: unknown[], b: FaceBlock) => Math.max(...g.map((_, i) => place(i, g.length, Math.max(1, b.rows), b.order).col)) + 1;
  const width = (b: FaceBlock) => groups(b.slots, b.group).reduce((n, g) => n + colsOf(g, b) * (b.uplink ? 1.3 : 1), 0);
  const block = (b: FaceBlock, k: number) => (
    <div key={k} className={`nw-fp-blk ${b.uplink ? 'up' : ''}`} style={{ flexGrow: width(b) }}>
      {groups(b.slots, b.group).map((g, gi) => {
        const rows = Math.max(1, b.rows);
        const cols = colsOf(g, b);
        return (
          <div key={gi} className="nw-fp-grp" style={{ flexGrow: cols, gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`, gridTemplateRows: `auto repeat(${rows}, auto) auto` }}>
            {g.map((s, i) => {
              const at = place(i, g.length, rows, b.order);
              const top = at.row === 0;
              const bottom = rows > 1 && at.row === rows - 1;
              const pos = { gridColumn: at.col + 1 };
              return [
                top && (
                  <span key={`t${s.label}`} className="nw-fp-n" style={{ ...pos, gridRow: 1 }}>
                    {s.label}
                  </span>
                ),
                <div key={`c${s.label}`} style={{ ...pos, gridRow: at.row + 2 }} className="nw-fp-slot">
                  {s.subs.length && !s.port ? <div className="nw-fp-break">{s.subs.map((x) => cage(x, x, true))}</div> : cage(s.port, rows > 2 && !top && !bottom ? s.label : '')}
                </div>,
                bottom && (
                  <span key={`b${s.label}`} className="nw-fp-n" style={{ ...pos, gridRow: rows + 2 }}>
                    {s.label}
                  </span>
                ),
              ];
            })}
          </div>
        );
      })}
    </div>
  );
  const shown = vlans.filter((v) => count(v.id) > 0);
  return (
    <div className="nw-fp">
      <div className="nw-fp-faces">
        {face.units.map((u, i) => (
          <div key={`${u.name}-${i}`} className="nw-fp-face">
            {(face.units.length > 1 || u.name) && <span className="nw-fp-unit nw-mono">{u.name}</span>}
            {u.blocks.map(block)}
          </div>
        ))}
      </div>
      <div className="nw-fp-foot">
        <div className="nw-fp-legend">
          {ptp &&
            PTP_ORDER.filter((st) => ports.some((p) => p.up && p.ptp === st)).map((st) => (
              <button key={st} type="button" className={`nw-fp-v ${hs === st ? 'on' : ''}`} onClick={() => setHs(hs === st ? null : st)}>
                <i style={{ background: PTP_FILL[st] ?? 'transparent', boxShadow: PTP_FILL[st] ? undefined : 'inset 0 0 0 1px var(--line-2)' }} />
                <span>{st}</span>
                <small className="nw-mono">{ports.filter((p) => p.up && p.ptp === st).length}</small>
              </button>
            ))}
          {!ptp && shown.map((v) => (
            <button key={v.id} type="button" className={`nw-fp-v ${hi === v.id ? 'on' : ''}`} onClick={() => setHi(hi === v.id ? null : v.id)}>
              <i style={{ background: vlanColor(v.id) }} />
              <span className="nw-mono">{v.id}</span>
              {v.name && <span>{v.name}</span>}
              <small className="nw-mono">{count(v.id)}</small>
            </button>
          ))}
        </div>
        <span className="nw-sp" />
        {face.model && (
          <a className="nw-fp-model nw-muted" href={face.source} target="_blank" rel="noopener noreferrer" title={face.verified?.layout ? undefined : t('Faceplate not checked')}>
            {`${face.vendor} ${face.model}`}
            {!face.verified?.layout && ' ≈'} ↗
          </a>
        )}
      </div>
    </div>
  );
}
