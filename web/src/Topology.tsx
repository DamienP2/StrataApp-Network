// La page Topologie : le schéma déduit des switchs (LLDP entre eux, tables MAC pour les équipements).
// Une vue par plage (les liens où passent ses adresses) ; « Tout » : les réseaux multicast A et B
// (A à gauche, B à droite). Équipements au centre ; épaisseur = charge, pointillés = hors ligne.
import { useMemo, useState } from 'react';
import { Network as NetIcon } from 'lucide-react';
import { Empty, t, tc } from '@strata/ui';
import type { Goto } from './App';
import { usePoll } from './poll';
import { ipNum } from './sort';
import type { TLink, TNode } from './types';
import { BottomTabs, Dot, KindIcon, kindName } from './ui';

/** `all`, ou une plage (CIDR). */
type View = string;

const W = 150;
const H = 44;
const LEFT = 60;
const MID = 465;
const RIGHT = 870;

interface Pos {
  x: number;
  y: number;
}

function layout(nodes: TNode[], links: TLink[], view: View) {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  // « Tout » : les switchs des réseaux multicast A et B et ce qui y est branché (sans eux : tout).
  const fabric = nodes.some((n) => n.kind === 'sw' && (n.side === 'a' || n.side === 'b'));
  const other = (id: string) => byId.get(id)?.kind === 'sw' && byId.get(id)?.side === 'g';
  const inView = (l: TLink) => (view === 'all' ? !fabric || (!other(l.from) && !other(l.to)) : l.ranges.includes(view));
  const ls = links.filter(inView);
  const used = new Set(ls.flatMap((l) => [l.from, l.to]));
  // Un switch joint seulement par son port de gestion est un équipement de cette vue : au centre.
  const reached = (n: TNode) => {
    const mine = ls.filter((l) => l.from === n.id || l.to === n.id);
    return mine.length > 0 && mine.every((l) => l.mgmt === n.id);
  };
  const left = (n: TNode) => n.kind === 'sw' && !reached(n);
  const sws = nodes.filter((n) => left(n) && used.has(n.id));
  const devs = nodes.filter((n) => !left(n) && used.has(n.id)).sort((a, b) => Number(b.kind === 'sw') - Number(a.kind === 'sw'));
  const top = devs.filter((n) => n.kind === 'clk');
  const center = devs.filter((n) => n.kind !== 'clk');
  const pos: Record<string, Pos> = {};
  top.forEach((n, i) => (pos[n.id] = { x: MID + (i - (top.length - 1) / 2) * (W + 20), y: 40 }));
  center.forEach((n, i) => (pos[n.id] = { x: MID, y: 130 + i * 52 }));
  const bottom = Math.max(130 + center.length * 52, 420);
  // Les switchs du réseau B à droite, les autres à gauche.
  const side = (n: TNode): 'l' | 'r' => (n.side === 'b' ? 'r' : 'l');
  for (const s of ['l', 'r'] as const) {
    const col = sws.filter((n) => side(n) === s);
    const spines = col.filter((n) => n.role === 'spine');
    const rest = col.filter((n) => n.role !== 'spine');
    const x = s === 'l' ? LEFT : RIGHT;
    spines.forEach((n, i) => (pos[n.id] = { x, y: 40 + i * 70 }));
    const from = 40 + spines.length * 70 + 120;
    const span = Math.max(0, bottom - from - H);
    rest.forEach((n, i) => (pos[n.id] = { x, y: rest.length === 1 ? Math.max(from, from + span / 2 - H) : from + (i * span) / Math.max(1, rest.length - 1) }));
  }
  const height = Math.max(bottom, ...Object.values(pos).map((p) => p.y + H)) + 40;
  return { pos, links: ls.filter((l) => pos[l.from] && pos[l.to]), shown: nodes.filter((n) => pos[n.id]), height };
}

export function Topology({ onGo }: { onGo: (g: Goto) => void }) {
  const [data] = usePoll<{ nodes: TNode[]; links: TLink[] }>('/api/topology', 10_000);
  const [view, setView] = useState<View>('all');
  const [sel, setSel] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const nodes = data?.nodes ?? [];
  // Les plages des liens, dans l'ordre des adresses.
  const views = useMemo(() => {
    const set = new Set((data?.links ?? []).flatMap((l) => l.ranges));
    return [...set].sort((a, b) => (ipNum(a.split('/')[0]) ?? 0) - (ipNum(b.split('/')[0]) ?? 0));
  }, [data]);
  const current0 = view === 'all' || views.includes(view) ? view : 'all';
  const { pos, links, shown, height } = layout(nodes, data?.links ?? [], current0);
  const current = nodes.find((n) => n.id === sel) ?? shown.find((n) => n.role === 'leaf') ?? shown.find((n) => n.kind === 'sw') ?? null;
  const byId = (id: string) => nodes.find((n) => n.id === id);
  const ipOf = (n: TNode) => (n.kind === 'sw' || current0 === 'all' ? n.ip : (n.ips.find((x) => x.range === current0)?.ip ?? n.ip));
  return (
    <section className="nw-page two">
      <div className="nw-topo">
        <div className="nw-canvas">
          {data && !shown.length ? (
            <Empty icon={NetIcon} text={t('Nothing to show')} />
          ) : (
            <svg width={1090 * zoom} height={height * zoom} viewBox={`0 0 1090 ${height}`}>
              {links.map((l, k) => {
                const a = pos[l.from];
                const b = pos[l.to];
                const na = byId(l.from)!;
                const nb = byId(l.to)!;
                let d: string;
                let lx = 0;
                let ly = 0;
                if (a.x !== b.x) {
                  // D'une colonne à l'autre : de côté.
                  const [pl, pr] = a.x < b.x ? [a, b] : [b, a];
                  const x1 = pl.x + W;
                  const y1 = pl.y + H / 2;
                  const x2 = pr.x;
                  const y2 = pr.y + H / 2;
                  const mx = (x1 + x2) / 2;
                  d = `M${x1} ${y1} C${mx} ${y1} ${mx} ${y2} ${x2} ${y2}`;
                  lx = mx + 6;
                  ly = (y1 + y2) / 2 - 6;
                } else {
                  const [up, down] = a.y <= b.y ? [a, b] : [b, a];
                  const x1 = up.x + W / 2;
                  const y1 = up.y + H;
                  const x2 = down.x + W / 2;
                  const y2 = down.y;
                  d = `M${x1} ${y1} L${x2} ${y2}`;
                  lx = (x1 + x2) / 2 + 10;
                  ly = (y1 + y2) / 2;
                }
                return (
                  <g key={k}>
                    <path className="nw-lk" d={d} strokeOpacity={l.offline ? 0.25 : 0.7} strokeWidth={1.5 + Math.min(100, l.load) / 18} strokeDasharray={l.offline || l.conflict ? '5 5' : undefined} />
                    {na.kind === 'sw' && nb.kind === 'sw' && a.x === b.x && (
                      <text className="nw-lbl" x={lx} y={ly}>
                        {`${l.count > 1 ? `${l.count}×` : ''}${l.speed ? `${Math.round(l.speed / 1e9)}G` : ''} · ${Math.round(l.load)} %`}
                      </text>
                    )}
                  </g>
                );
              })}
              {shown.map((n) => {
                const p = pos[n.id];
                const tone = n.offline ? 'var(--text-3)' : n.conflict || n.tone === 'bad' ? 'var(--live)' : n.tone === 'warn' ? 'var(--warn)' : 'var(--pvw)';
                return (
                  <g key={n.id} className={`nw-node ${current?.id === n.id ? 'on' : ''}`} transform={`translate(${p.x},${p.y})`} opacity={n.offline ? 0.45 : 1} onClick={() => setSel(n.id)}>
                    <rect width={W} height={H} rx={10} />
                    <g transform="translate(12,13)" className="nw-node-ic">
                      <KindIcon kind={n.kind} size={17} />
                    </g>
                    <circle cx={W - 12} cy={14} r={3.5} fill={tone} />
                    <text x={36} y={22}>
                      {n.name.length > 17 ? `${n.name.slice(0, 16)}…` : n.name}
                    </text>
                    <text className="s" x={36} y={38}>
                      {ipOf(n)}
                    </text>
                  </g>
                );
              })}
            </svg>
          )}
          <div className="nw-zoom">
            <button type="button" className="st-btn small" onClick={() => setZoom((z) => Math.min(2, z + 0.15))}>
              +
            </button>
            <button type="button" className="st-btn small" onClick={() => setZoom((z) => Math.max(0.5, z - 0.15))}>
              −
            </button>
          </div>
        </div>
        <aside className="nw-side">{current && <Side n={current} links={(data?.links ?? []).filter((l) => l.from === current.id || l.to === current.id)} byId={byId} onGo={onGo} />}</aside>
      </div>
      <BottomTabs<View>
        value={current0}
        onChange={setView}
        tabs={[{ value: 'all', label: tc('view', 'All') }, ...views.map((r) => ({ value: r, label: <span className="nw-mono">{r}</span> }))]}
      />
    </section>
  );
}

function Side({ n, links, byId, onGo }: { n: TNode; links: TLink[]; byId: (id: string) => TNode | undefined; onGo: (g: Goto) => void }) {
  const state = n.offline ? t('Offline') : n.conflict ? t('IP conflict') : n.tone === 'bad' ? t('Unreachable') : t('Online');
  const tone = n.offline ? undefined : n.conflict || n.tone === 'bad' ? 'bad' : n.tone === 'warn' ? 'warn' : 'ok';
  return (
    <>
      <div className="nw-ty nw-sideh">
        <KindIcon kind={n.kind} size={20} />
        <div>
          <h3>{n.name}</h3>
          <span className="nw-muted">{n.kind === 'sw' ? (n.role === 'spine' ? 'Spine' : n.role === 'leaf' ? 'Leaf' : t('Access')) : kindName(n.kind)}</span>
        </div>
      </div>
      <dl className="nw-kv">
        <dt>{t('State')}</dt>
        <dd>
          <span className="nw-st">
            <Dot tone={tone} />
            {state}
          </span>
        </dd>
        {n.kind === 'sw' ? (
          <>
            <dt>{t('Address')}</dt>
            <dd className="nw-mono">{n.ip || '—'}</dd>
          </>
        ) : (
          n.ips.map((x, k) => <Pair key={k} label={x.range || t('Others')} value={x.ip} />)
        )}
        <dt>{t('Links')}</dt>
        <dd>
          {links.map((l, k) => {
            const o = byId(l.from === n.id ? l.to : l.from);
            return (
              <div key={k} className="nw-st nw-linkrow" title={[...l.ports, ...l.ranges].join(' · ')}>
                {o?.name ?? '?'} <span className="nw-mono nw-muted">{Math.round(l.load)} %</span>
              </div>
            );
          })}
        </dd>
      </dl>
      <div className="nw-sidebtns">
        {n.device && (
          <button type="button" className="st-btn small" onClick={() => onGo({ page: 'eq', device: n.device! })}>
            {t('Device')}
          </button>
        )}
        {n.switch && (
          <button type="button" className="st-btn small" onClick={() => onGo({ page: 'sw', switch: n.switch! })}>
            {t('Ports')}
          </button>
        )}
      </div>
    </>
  );
}

function Pair({ label, value }: { label: string; value: string }) {
  return (
    <>
      <dt className="nw-mono nw-dtl">{label}</dt>
      <dd className="nw-mono">{value}</dd>
    </>
  );
}
