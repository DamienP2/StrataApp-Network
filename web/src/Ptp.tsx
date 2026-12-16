// L'onglet PTP d'un switch (lecture seule), lu toutes les 10 s (`/api/switches/{id}/ptp`) : le
// grandmaster (identité, classe, précision, priorité, source du temps), l'horloge du switch (type,
// état, domaine, sauts), le parent ; l'écart au maître et le délai moyen sur 15 min ou 1 h
// (courbes, min, max, moyenne ; seuils 500 ns à surveiller, 1 µs problème) ; l'état de chaque port
// et depuis quand (la façade aussi, colorée par état) ; les réseaux A et B comparés ; des
// contrôles avec la commande NX-OS ; les événements PTP.
import { useState, type ReactNode } from 'react';
import { Segmented, t } from '@strata/ui';
import { usePoll } from './poll';
import { CopyCmd } from './St2110';
import type { SwEvent } from './types';
import { Dot, NetDot, clock } from './ui';

export interface PtpDetail {
  status: '' | 'on' | 'off' | 'unread';
  side: 'a' | 'b' | 'g';
  clock: { kind: string; state: string; domain: string; id: string; priority1: string; priority2: string; steps: number | null };
  parent: { id: string; port: string };
  gm: { id: string; cls: string; accuracy: string; priority1: string; priority2: string; source: string; traceable: boolean | null };
  offset: number | null;
  delay: number | null;
  /** [instant, écart, délai, écart min, écart max] à chaque relève (10 s), la dernière heure. */
  hist: [number, number, number | null, number, number][];
  ports: { name: string; state: string; since: number | null }[];
  events: SwEvent[];
  peers: { id: string; name: string; side: 'a' | 'b'; gm: string; cls: string; steps: number | null; offset: number | null; state: string }[];
  checks: { id: string; level: 'ok' | 'warn' | 'bad'; args: string[]; cmd: string }[];
  /** Les seuils de l'écart (ns) : à surveiller, problème. */
  thresholds: [number, number];
}

type Tone = 'ok' | 'warn' | 'bad';

const levelOf = (o: number | null, [warn, bad]: [number, number]): Tone | undefined => (o === null ? undefined : Math.abs(o) > bad ? 'bad' : Math.abs(o) > warn ? 'warn' : 'ok');

/** La classe d'horloge d'un grandmaster (IEEE 1588, SMPTE ST 2059-2), en clair. */
export function classText(c: string): [string, Tone] {
  const n = Number(c);
  if (n === 6) return ['Locked to its reference', 'ok'];
  if (n === 13 || n === 14) return ['Application reference', 'ok'];
  if (n === 7) return ['Holdover', 'warn'];
  if ([52, 58, 187, 193].includes(n)) return ['Degraded', 'warn'];
  if (n === 248) return ['No reference', 'bad'];
  if (n === 255) return ['Slave only', 'bad'];
  return ['', 'warn'];
}

const ns = (v: number | null) => (v === null ? '—' : `${Math.round(v)} ns`);

/** Depuis quand : l'heure dans la journée, sinon le nombre de jours. */
const sinceText = (at: number | null) => (!at ? '—' : Date.now() - at > 86_400_000 ? `${Math.floor((Date.now() - at) / 86_400_000)} ${t('d')}` : clock(at, null, true));

function Kv({ k, v, mono }: { k: string; v: ReactNode; mono?: boolean }) {
  return (
    <div className="nw-pkv">
      <span>{k}</span>
      <b className={mono ? 'nw-mono' : undefined}>{v || '—'}</b>
    </div>
  );
}

/** Une courbe sur le temps, une seule échelle ; `band` : min et max entre deux relèves ; `limits` :
 *  les seuils (±), en pointillés. Survol : l'instant et la valeur. */
function Chart({ pts, band, limits }: { pts: [number, number][]; band?: [number, number, number][]; limits?: [number, Tone][] }) {
  const [hover, setHover] = useState<number | null>(null);
  const W = 720;
  const H = 150;
  const L = 52;
  const R = 8;
  const T = 8;
  const B = 26;
  if (pts.length < 2) return <div className="nw-chart nw-muted">—</div>;
  const t0 = pts[0][0];
  const t1 = pts[pts.length - 1][0];
  const vals = [...pts.map((p) => p[1]), ...(band ?? []).flatMap((b) => [b[1], b[2]])];
  let lo = Math.min(...vals);
  let hi = Math.max(...vals);
  if (limits) {
    const top = Math.max(...limits.map((b) => b[0]));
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
  const ticks = limits ? [0, ...limits.flatMap((b) => [b[0], -b[0]])] : [lo + pad, (lo + hi) / 2, hi - pad].map((v) => Math.round(v));
  const h = hover !== null ? pts[hover] : null;
  return (
    <div className="nw-chart">
      <svg
        viewBox={`0 0 ${W} ${H}`}
        preserveAspectRatio="none"
        onMouseMove={(ev) => {
          const r = ev.currentTarget.getBoundingClientRect();
          const tm = t0 + ((((ev.clientX - r.left) / r.width) * W - L) / (W - L - R)) * (t1 - t0);
          let k = 0;
          pts.forEach((p, i) => Math.abs(p[0] - tm) < Math.abs(pts[k][0] - tm) && (k = i));
          setHover(k);
        }}
        onMouseLeave={() => setHover(null)}
      >
        {limits?.map(([v, tone]) => (
          <g key={v} className={`nw-lim ${tone}`}>
            <line x1={L} x2={W - R} y1={y(v)} y2={y(v)} />
            <line x1={L} x2={W - R} y1={y(-v)} y2={y(-v)} />
          </g>
        ))}
        {ticks.map((v) => (
          <g key={v} className="nw-grid">
            {(!limits || v === 0) && <line x1={L} x2={W - R} y1={y(v)} y2={y(v)} />}
            <text x={L - 6} y={y(v) + 3}>
              {v}
            </text>
          </g>
        ))}
        {area && <path className="nw-band" d={area} />}
        <path className="nw-curve" d={line} />
        {h && (
          <g className="nw-cross">
            <line x1={x(h[0])} x2={x(h[0])} y1={T} y2={H - B} />
            <circle cx={x(h[0])} cy={y(h[1])} r={4} />
          </g>
        )}
        <text className="nw-axis start" x={L} y={H - 6}>
          {clock(t0, null)}
        </text>
        <text className="nw-axis" x={W - R} y={H - 6}>
          {clock(t1, null)}
        </text>
      </svg>
      {h && (
        <div className="nw-ctip" style={{ left: `${(x(h[0]) / W) * 100}%` }}>
          <span className="nw-mono">{clock(h[0], null, true)}</span>
          <b className="nw-mono">{Math.round(h[1])} ns</b>
        </div>
      )}
    </div>
  );
}

const stats = (v: number[]) => (v.length ? { min: Math.min(...v), max: Math.max(...v), avg: v.reduce((a, b) => a + b, 0) / v.length } : null);
const statText = (s: ReturnType<typeof stats>) => s && `min ${Math.round(s.min)} · max ${Math.round(s.max)} · ${t('avg')} ${Math.round(s.avg)} ns`;

const CHECK: Record<string, string> = {
  'ptp-offset': 'Offset from master',
  'ptp-gm': 'Grandmaster locked',
  'ptp-source': 'Time source',
  'ptp-ab': 'Networks A and B',
  'ptp-ports': 'Port states',
  'ptp-domain': 'Domain 127',
};
const TIP: Record<string, string> = {
  'ptp-offset': 'Under 500 ns when settled; beyond 1 µs, devices are no longer aligned (ST 2059-2).',
  'ptp-gm': 'Class 6 expected. 7: the GM lost its reference; 248: no reference.',
  'ptp-source': 'A GNSS (GPS) reference; an internal oscillator drifts.',
  'ptp-ab': 'The same grandmaster class on A and B, through separate paths (ST 2022-7).',
  'ptp-ports': 'A port Listening or Faulty for long: announces lost or a loop. A disabled port carries flows.',
  'ptp-domain': 'SMPTE ST 2059-2 profile: domain 127.',
};

function eventText(e: SwEvent): string {
  if (e.kind === 'gm') return t('New grandmaster {id}', { id: e.value });
  if (e.kind === 'ptp') return t('State {s}', { s: e.value });
  if (e.kind === 'ptpclock') return t('Clock {s}', { s: e.value });
  const [lvl, v] = e.value.split(' ');
  return `${t('Offset')} ${v} ns · ${t(lvl === 'bad' ? 'beyond 1 µs' : lvl === 'warn' ? 'beyond 500 ns' : 'back under 500 ns')}`;
}

/** L'onglet PTP d'un switch. `device` : l'équipement branché sur un port. */
export function PtpMonitor({ id, device }: { id: string; device: (port: string) => string }) {
  const [d] = usePoll<PtpDetail>(`/api/switches/${id}/ptp`, 10000);
  const [span, setSpan] = useState<'15' | '60'>('15');
  if (!d) return null;
  if (d.status === 'off')
    return (
      <div className="nw-line">
        <Dot />
        {t('PTP disabled on this switch')}
      </div>
    );
  const th = d.thresholds;
  const since = Date.now() - Number(span) * 60000;
  const h = d.hist.filter((x) => x[0] >= since);
  const off = stats(h.map((x) => x[1]));
  const dl = stats(h.flatMap((x) => (x[2] === null ? [] : [x[2]])));
  const [ctext, ctone] = classText(d.gm.cls);
  const order = { bad: 0, warn: 1, ok: 2 };
  return (
    <div className="nw-ptp">
      <div className="nw-ptp-3">
        <section className="nw-card nw-box">
          <header>Grandmaster</header>
          <Kv k={t('Identity')} v={d.gm.id} mono />
          <Kv
            k={t('Class')}
            v={
              d.gm.cls && (
                <span className="nw-st">
                  <Dot tone={ctone} />
                  {ctext ? `${d.gm.cls} · ${t(ctext)}` : d.gm.cls}
                </span>
              )
            }
          />
          <Kv k={t('Accuracy')} v={d.gm.accuracy} mono />
          <Kv k={t('Priority')} v={d.gm.priority1 && `${d.gm.priority1}/${d.gm.priority2}`} mono />
          <Kv k="Source" v={d.gm.source && `${d.gm.source}${d.gm.traceable ? ` · ${t('traceable')}` : ''}`} />
        </section>
        <section className="nw-card nw-box">
          <header>{t('Clock')}</header>
          <Kv
            k={t('State')}
            v={
              d.clock.state && (
                <span className="nw-st">
                  <Dot tone={d.clock.state === 'Locked' ? 'ok' : 'warn'} />
                  {t(d.clock.state)}
                </span>
              )
            }
          />
          <Kv k={`Type · ${t('Domain')}`} v={[d.clock.kind, d.clock.domain].filter(Boolean).join(' · ')} />
          <Kv k={t('Steps to GM')} v={d.clock.steps ?? ''} mono />
          <Kv k={t('Priority')} v={d.clock.priority1 && `${d.clock.priority1}/${d.clock.priority2}`} mono />
          <Kv k={t('Identity')} v={d.clock.id} mono />
        </section>
        <section className="nw-card nw-box">
          <header>Parent</header>
          <Kv k={t('Clock')} v={d.parent.id} mono />
          <Kv k={t('Slave port')} v={d.parent.port} mono />
          <Kv k={t('Towards')} v={d.parent.port ? device(d.parent.port) : ''} />
          <Kv
            k={t('Offset')}
            v={
              <span className="nw-st">
                <Dot tone={levelOf(d.offset, th)} />
                {ns(d.offset)}
              </span>
            }
          />
          <Kv k={t('Mean delay')} v={ns(d.delay)} mono />
        </section>
      </div>
      <section className="nw-card nw-box">
        <header>
          {t('Offset from master')}
          <span className="nw-stats nw-mono">{statText(off)}</span>
          <span className="nw-sp" />
          <span className="nw-liml">
            <i className="warn" />±{th[0]} <i className="bad" />±{th[1]} ns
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
        <Chart
          pts={h.map((x) => [x[0], x[1]])}
          band={h.map((x) => [x[0], x[3], x[4]])}
          limits={[
            [th[0], 'warn'],
            [th[1], 'bad'],
          ]}
        />
        <header className="nw-boxsub">
          {t('Mean delay')}
          <span className="nw-stats nw-mono">{statText(dl)}</span>
        </header>
        <Chart pts={h.flatMap((x) => (x[2] === null ? [] : [[x[0], x[2]] as [number, number]]))} />
      </section>
      <div className="nw-ptp-2">
        <section className="nw-card nw-box">
          <header>{t('Ports')}</header>
          <table>
            <thead>
              <tr>
                <th>Port</th>
                <th>{t('Device')}</th>
                <th>{t('State')}</th>
                <th>{t('Since')}</th>
              </tr>
            </thead>
            <tbody>
              {d.ports.map((p) => (
                <tr key={p.name} className="nw-still">
                  <td className="nw-mono">{p.name}</td>
                  <td>{device(p.name)}</td>
                  <td>
                    <span className={`nw-tag nw-ps ${p.state.toLowerCase()}`}>{p.state.toUpperCase()}</span>
                  </td>
                  <td className="nw-mono nw-muted">{sinceText(p.since)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
        <section className="nw-card nw-box">
          <header>{t('Networks A and B')}</header>
          <table>
            <thead>
              <tr>
                <th>Switch</th>
                <th>Grandmaster</th>
                <th>{t('Class')}</th>
                <th>{t('Steps')}</th>
                <th>{t('Offset')}</th>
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
                  <td className="nw-mono" title={p.gm}>
                    {p.gm ? p.gm.slice(-8) : '—'}
                  </td>
                  <td className="nw-mono">{p.cls || '—'}</td>
                  <td className="nw-mono">{p.steps ?? '—'}</td>
                  <td>
                    <span className="nw-st">
                      <Dot tone={levelOf(p.offset, th)} />
                      <span className="nw-mono">{ns(p.offset)}</span>
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      </div>
      <section className="nw-card nw-box">
        <header>{t('Checks')}</header>
        <table className="nw-checks">
          <tbody>
            {[...d.checks]
              .sort((a, b) => order[a.level] - order[b.level])
              .map((c) => (
                <tr key={c.id} className="nw-still">
                  <td className="nw-cl">
                    <span className="nw-st">
                      <Dot tone={c.level} />
                      {t(CHECK[c.id] ?? c.id)}
                      {c.args.length > 0 && <span className="nw-muted nw-mono">{c.args.join(', ')}</span>}
                    </span>
                    {c.level !== 'ok' && TIP[c.id] && <small className="nw-muted">{t(TIP[c.id])}</small>}
                  </td>
                  <td className="nw-cmdc">
                    <CopyCmd cmd={c.cmd} />
                  </td>
                </tr>
              ))}
          </tbody>
        </table>
      </section>
      {d.events.length > 0 && (
        <section className="nw-card nw-box">
          <header>{t('Events')}</header>
          <table>
            <tbody>
              {d.events.map((e, k) => (
                <tr key={k} className="nw-still">
                  <td className="nw-mono nw-muted nw-w1">{clock(e.at, null, true)}</td>
                  <td className="nw-mono nw-w1">{e.port || '—'}</td>
                  <td>{eventText(e)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
    </div>
  );
}
