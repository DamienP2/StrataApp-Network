// Maquette seulement : la proposition de l'onglet PTP d'un switch (lecture seule). Lu par une API
// proposée, `GET /api/switches/{id}/ptp` (relève toutes les 10 s, historique d'une heure) :
// - le grandmaster (identité, classe, précision, priorité, source du temps), l'horloge du switch
//   (type, état, domaine, sauts), le parent (horloge, port, équipement) ;
// - l'écart au maître et le délai moyen dans le temps (courbes, min, max, moyenne), avec les seuils ;
// - l'état PTP de chaque port (aussi sur la façade), les événements (changement de grandmaster,
//   d'état de port, écarts), les réseaux A et B comparés, des contrôles avec la commande NX-OS.
// Sources des seuils : SMPTE ST 2059-2 (1 µs entre équipements), guide PTP Cisco IPFM (corrections
// sous 500 ns). Les données viennent de `show ptp clock`, `parent`, `brief`, `corrections` et
// `time-property` (NX-OS 9.3 / 10.x).
import { useState, type ReactNode } from 'react';
import { Copy } from 'lucide-react';
import { Segmented, t, toast } from '@strata/ui';
import { usePoll } from '../../src/poll';
import { Dot, NetDot, clock } from '../../src/ui';

export interface PtpDetail {
  status: 'on' | 'off' | 'unread';
  side: 'a' | 'b' | 'g';
  clock: { kind: string; state: string; domain: string; id: string; priority1: string; priority2: string; steps: number | null };
  parent: { id: string; port: string; device: string };
  gm: { id: string; name: string; cls: string; accuracy: string; priority1: string; priority2: string; source: string; traceable: boolean };
  offset: number | null;
  delay: number | null;
  /** [instant, écart, délai, écart min, écart max] toutes les 10 s, la dernière heure. */
  hist: [number, number, number, number, number][];
  ports: { name: string; device: string; state: string; since: number }[];
  events: { at: number; port: string; kind: 'gm' | 'state' | 'offset' | 'clock'; value: string }[];
  peers: { id: string; name: string; side: 'a' | 'b'; gm: string; cls: string; steps: number | null; offset: number | null; state: string }[];
  checks: { id: string; level: 'ok' | 'warn' | 'bad'; args: string[]; cmd: string }[];
}

/** Les seuils de l'écart au maître (ns). */
export const WARN = 500;
export const BAD = 1000;
const level = (o: number | null) => (o === null ? undefined : Math.abs(o) > BAD ? 'bad' : Math.abs(o) > WARN ? 'warn' : 'ok');

/** La classe d'horloge d'un grandmaster (IEEE 1588 / ST 2059-2), en clair. */
export function classText(c: string): [string, 'ok' | 'warn' | 'bad'] {
  const n = Number(c);
  if (n === 6) return ['Calé sur sa référence', 'ok'];
  if (n === 7) return ['Maintien (holdover)', 'warn'];
  if ([52, 58, 187, 193].includes(n)) return ['Dégradé', 'warn'];
  if (n === 13 || n === 14) return ['Référence applicative', 'ok'];
  if (n === 248) return ['Sans référence', 'bad'];
  if (n === 255) return ['Esclave seulement', 'bad'];
  return ['—', 'warn'];
}

/** Depuis quand : l'heure dans la journée, sinon le nombre de jours. */
const sinceText = (at: number) => (Date.now() - at > 86_400_000 ? `${Math.floor((Date.now() - at) / 86_400_000)} j` : clock(at, null, true));

const ns = (v: number | null) => (v === null ? '—' : `${Math.round(v)} ns`);

function Kv({ k, v, mono }: { k: string; v: ReactNode; mono?: boolean }) {
  return (
    <div className="mq-kv">
      <span>{k}</span>
      <b className={mono ? 'nw-mono' : undefined}>{v}</b>
    </div>
  );
}

/** Une courbe sur le temps, une seule échelle ; `bands` : les seuils (±), ombrés. */
function Chart({ pts, band, unit, bands }: { pts: [number, number][]; band?: [number, number, number][]; unit: string; bands?: [number, 'warn' | 'bad'][] }) {
  const [hover, setHover] = useState<number | null>(null);
  const W = 720;
  const H = 150;
  const L = 52;
  const R = 8;
  const T = 8;
  const B = 26;
  if (pts.length < 2) return <div className="mq-chart nw-muted">—</div>;
  const t0 = pts[0][0];
  const t1 = pts[pts.length - 1][0];
  const vals = [...pts.map((p) => p[1]), ...(band ?? []).flatMap((b) => [b[1], b[2]])];
  let lo = Math.min(...vals);
  let hi = Math.max(...vals);
  if (bands) {
    const top = Math.max(...bands.map((b) => b[0]));
    lo = Math.min(lo, -top * 1.15);
    hi = Math.max(hi, top * 1.15);
  }
  const pad = (hi - lo) * 0.08 || 10;
  lo -= pad;
  hi += pad;
  const x = (tm: number) => L + ((tm - t0) / (t1 - t0 || 1)) * (W - L - R);
  const y = (v: number) => T + (1 - (v - lo) / (hi - lo)) * (H - T - B);
  const line = pts.map((p, i) => `${i ? 'L' : 'M'}${x(p[0]).toFixed(1)} ${y(p[1]).toFixed(1)}`).join('');
  const area = band ? `${band.map((b, i) => `${i ? 'L' : 'M'}${x(b[0]).toFixed(1)} ${y(b[2]).toFixed(1)}`).join('')}${[...band].reverse().map((b) => `L${x(b[0]).toFixed(1)} ${y(b[1]).toFixed(1)}`).join('')}Z` : '';
  const ticks = bands ? [0, ...bands.flatMap((b) => [b[0], -b[0]])] : [lo + pad, (lo + hi) / 2, hi - pad].map((v) => Math.round(v));
  const h = hover !== null ? pts[hover] : null;
  return (
    <div className="mq-chart">
      <svg
        viewBox={`0 0 ${W} ${H}`}
        preserveAspectRatio="none"
        onMouseMove={(ev) => {
          const r = ev.currentTarget.getBoundingClientRect();
          const tm = t0 + (((ev.clientX - r.left) / r.width) * W - L) / (W - L - R) * (t1 - t0);
          let k = 0;
          pts.forEach((p, i) => Math.abs(p[0] - tm) < Math.abs(pts[k][0] - tm) && (k = i));
          setHover(k);
        }}
        onMouseLeave={() => setHover(null)}
      >
        {bands?.map(([v, tone]) => (
          <g key={v} className={`mq-th ${tone}`}>
            <line x1={L} x2={W - R} y1={y(v)} y2={y(v)} />
            <line x1={L} x2={W - R} y1={y(-v)} y2={y(-v)} />
          </g>
        ))}
        {ticks.map((v) => (
          <g key={v} className="mq-grid">
            {(!bands || v === 0) && <line x1={L} x2={W - R} y1={y(v)} y2={y(v)} />}
            <text x={L - 6} y={y(v) + 3}>
              {v}
            </text>
          </g>
        ))}
        {area && <path className="mq-band" d={area} />}
        <path className="mq-line" d={line} />
        {h && (
          <g className="mq-cross">
            <line x1={x(h[0])} x2={x(h[0])} y1={T} y2={H - B} />
            <circle cx={x(h[0])} cy={y(h[1])} r={4} />
          </g>
        )}
        <text className="mq-axis start" x={L} y={H - 6}>
          {clock(t0, null)}
        </text>
        <text className="mq-axis" x={W - R} y={H - 6}>
          {clock(t1, null)}
        </text>
      </svg>
      {h && (
        <div className="mq-tip" style={{ left: `${(x(h[0]) / W) * 100}%` }}>
          <span className="nw-mono">{clock(h[0], null, true)}</span>
          <b className="nw-mono">
            {Math.round(h[1])} {unit}
          </b>
        </div>
      )}
    </div>
  );
}

const stats = (v: number[]) => (v.length ? { min: Math.min(...v), max: Math.max(...v), avg: v.reduce((a, b) => a + b, 0) / v.length } : null);

const CHECK: Record<string, string> = {
  'ptp-offset': 'Écart au maître',
  'ptp-gm': 'Grandmaster calé',
  'ptp-source': 'Source du temps',
  'ptp-ab': 'Réseaux A et B',
  'ptp-ports': 'États des ports',
  'ptp-domain': 'Domaine 127',
};
const TIP: Record<string, string> = {
  'ptp-offset': 'Sous 500 ns en régime établi ; au-delà de 1 µs, les équipements ne sont plus alignés (ST 2059-2).',
  'ptp-gm': 'Classe 6 attendue. 7 : le GM a perdu sa référence ; 248 : aucune référence.',
  'ptp-source': 'Une référence GNSS (GPS) ; un oscillateur interne dérive.',
  'ptp-ab': 'Même classe de grandmaster sur A et B, par des chemins séparés (ST 2022-7).',
  'ptp-ports': 'Un port Listening ou Faulty longtemps : annonces perdues ou boucle.',
  'ptp-domain': 'Profil SMPTE ST 2059-2 : domaine 127.',
};

/** L'onglet PTP proposé. */
export function PtpMonitor({ id, devName }: { id: string; devName: (p: string) => string }) {
  const [d] = usePoll<PtpDetail>(`/api/switches/${id}/ptp`, 10000);
  const [span, setSpan] = useState<'15' | '60'>('15');
  if (!d) return null;
  if (d.status === 'off')
    return (
      <div className="nw-line">
        <Dot />
        PTP désactivé sur ce switch
      </div>
    );
  const since = Date.now() - Number(span) * 60000;
  const h = d.hist.filter((x) => x[0] >= since);
  const off = stats(h.map((x) => x[1]));
  const dl = stats(h.map((x) => x[2]));
  const [ctext, ctone] = classText(d.gm.cls);
  const order = { bad: 0, warn: 1, ok: 2 };
  const EV: Record<string, (v: string) => string> = {
    gm: (v) => `Nouveau grandmaster ${v}`,
    state: (v) => `État ${v}`,
    offset: (v) => `Écart ${v}`,
    clock: (v) => `Horloge ${v}`,
  };
  return (
    <div className="mq-ptp">
      <div className="mq-ptp-top">
        <section className="nw-card mq-box">
          <header>Grandmaster</header>
          <Kv k="Identité" v={d.gm.id} mono />
          <Kv k="Équipement" v={d.gm.name || '—'} />
          <Kv
            k="Classe"
            v={
              <span className="nw-st">
                <Dot tone={ctone} />
                {d.gm.cls} · {ctext}
              </span>
            }
          />
          <Kv k="Précision · Priorité" v={`${d.gm.accuracy} · ${d.gm.priority1}/${d.gm.priority2}`} mono />
          <Kv k="Source" v={d.gm.source} />
        </section>
        <section className="nw-card mq-box">
          <header>Horloge</header>
          <Kv
            k="État"
            v={
              <span className="nw-st">
                <Dot tone={d.clock.state === 'Locked' ? 'ok' : 'warn'} />
                {d.clock.state === 'Locked' ? 'Verrouillée' : d.clock.state}
              </span>
            }
          />
          <Kv k="Type · Domaine" v={`${d.clock.kind} · ${d.clock.domain}`} />
          <Kv k="Sauts jusqu'au GM" v={d.clock.steps ?? '—'} mono />
          <Kv k="Priorité" v={`${d.clock.priority1}/${d.clock.priority2}`} mono />
          <Kv k="Identité" v={d.clock.id} mono />
        </section>
        <section className="nw-card mq-box">
          <header>Parent</header>
          <Kv k="Horloge" v={d.parent.id} mono />
          <Kv k="Port esclave" v={d.parent.port || '—'} mono />
          <Kv k="Vers" v={d.parent.device || '—'} />
          <Kv
            k="Écart"
            v={
              <span className="nw-st">
                <Dot tone={level(d.offset)} />
                {ns(d.offset)}
              </span>
            }
          />
          <Kv k="Délai moyen" v={ns(d.delay)} mono />
        </section>
      </div>
      <section className="nw-card mq-box">
        <header>
          Écart au maître
          <span className="mq-stats nw-mono">{off && `min ${Math.round(off.min)} · max ${Math.round(off.max)} · moy ${Math.round(off.avg)} ns`}</span>
          <span className="nw-sp" />
          <span className="mq-legend">
            <i className="warn" />±{WARN} <i className="bad" />±{BAD} ns
          </span>
          <Segmented<'15' | '60'>
            value={span}
            onChange={setSpan}
            options={[
              { value: '15', label: '15 min' },
              { value: '60', label: '1 h' },
            ]}
          />
        </header>
        <Chart pts={h.map((x) => [x[0], x[1]])} band={h.map((x) => [x[0], x[3], x[4]])} unit="ns" bands={[[WARN, 'warn'], [BAD, 'bad']]} />
        <header className="mq-sub">
          Délai moyen
          <span className="mq-stats nw-mono">{dl && `min ${Math.round(dl.min)} · max ${Math.round(dl.max)} · moy ${Math.round(dl.avg)} ns`}</span>
        </header>
        <Chart pts={h.map((x) => [x[0], x[2]])} unit="ns" />
      </section>
      <div className="mq-ptp-two">
        <section className="nw-card mq-box">
          <header>Ports</header>
          <table>
            <thead>
              <tr>
                <th>Port</th>
                <th>Équipement</th>
                <th>État</th>
                <th>Depuis</th>
              </tr>
            </thead>
            <tbody>
              {d.ports.map((p) => (
                <tr key={p.name} className="nw-still">
                  <td className="nw-mono">{p.name}</td>
                  <td>{p.device || devName(p.name)}</td>
                  <td>
                    <span className={`nw-tag mq-ps ${p.state.toLowerCase()}`}>{p.state.toUpperCase()}</span>
                  </td>
                  <td className="nw-mono nw-muted">{sinceText(p.since)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
        <section className="nw-card mq-box">
          <header>Réseaux A et B</header>
          <table>
            <thead>
              <tr>
                <th>Switch</th>
                <th>Grandmaster</th>
                <th>Classe</th>
                <th>Sauts</th>
                <th>Écart</th>
              </tr>
            </thead>
            <tbody>
              {d.peers.map((p) => (
                <tr key={p.id} className={`nw-still ${p.id === id ? 'picked' : ''}`}>
                  <td>
                    <span className="nw-ab">
                      <NetDot net={p.side} />
                      {p.name}
                    </span>
                  </td>
                  <td className="nw-mono">{p.gm.slice(-8)}</td>
                  <td className="nw-mono">{p.cls}</td>
                  <td className="nw-mono">{p.steps ?? '—'}</td>
                  <td>
                    <span className="nw-st">
                      <Dot tone={level(p.offset)} />
                      <span className="nw-mono">{ns(p.offset)}</span>
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      </div>
      <section className="nw-card mq-box">
        <header>Contrôles</header>
        <table className="nw-checks">
          <tbody>
            {[...d.checks]
              .sort((a, b) => order[a.level] - order[b.level])
              .map((c) => (
                <tr key={c.id} className="nw-still">
                  <td className="mq-cl">
                    <span className="nw-st">
                      <Dot tone={c.level} />
                      {CHECK[c.id]}
                      {c.args.length > 0 && <span className="nw-muted nw-mono">{c.args.join(', ')}</span>}
                    </span>
                    {c.level !== 'ok' && <small className="nw-muted">{TIP[c.id]}</small>}
                  </td>
                  <td className="mq-cmd">
                    <button
                      type="button"
                      className="nw-cmd"
                      title={t('Copy')}
                      onClick={() => {
                        void navigator.clipboard?.writeText(c.cmd);
                        toast(t('Copied'));
                      }}
                    >
                      <code>{c.cmd}</code>
                      <Copy size={12} />
                    </button>
                  </td>
                </tr>
              ))}
          </tbody>
        </table>
      </section>
      <section className="nw-card mq-box">
        <header>Événements</header>
        <table>
          <tbody>
            {d.events.map((e, k) => (
              <tr key={k} className="nw-still">
                <td className="nw-mono nw-muted mq-at">{clock(e.at, null, true)}</td>
                <td className="nw-mono mq-at">{e.port || '—'}</td>
                <td>{EV[e.kind](e.value)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </div>
  );
}
