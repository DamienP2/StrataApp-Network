// La page Switchs : les Cisco Nexus relevés en SSH, leur façade, leurs ports, leurs groupes
// multicast, leurs VLAN, leur PTP et leur journal ; leur configuration en lecture seule.
import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { FileText, Search } from 'lucide-react';
import { Empty, Field, Modal, Segmented, confirmDialog, t, toast } from '@strata/ui';
import { api } from './api';
import { friendly } from './errors';
import { Faceplate } from './Faceplate';
import { usePoll } from './poll';
import { ESS_LABEL } from './plan';
import { SECTIONS, configSections, filterBlocks, portRanges } from './swconfig';
import type { McastGroup, Me, Port, PortCfg, PortDetail, PtpView, Role, Side, SwEvent, SwitchFull, SwitchSum } from './types';
import { BottomTabs, Dot, Kpi, NetDot, SwitchIcon, clock, gbps, speedText, uptime } from './ui';
import { St2110 } from './St2110';

type Tab = 'ports' | 'mc' | 'vlan' | 'ptp' | '2110' | 'log';

const portTone = (p: Port) => (p.state === 'up' ? 'ok' : p.state === 'err' ? 'bad' : p.state === 'warn' ? 'warn' : undefined);

/** L'essence du plan d'un groupe : « Mélangeur · Flux 2 · Audio 1 », « … · 2110-41 » hors flux. */
function flowText(f: NonNullable<McastGroup['flow']>): string {
  if (f.slot === 'extra') return `${f.name} · 2110-${f.part}`;
  return `${f.name} · ${t('Flow')} ${f.n} · ${t(ESS_LABEL[f.slot])}`;
}

function eventText(e: SwEvent): string {
  switch (e.kind) {
    case 'up':
      return t('Link up');
    case 'down':
      return t('Link down');
    case 'errors':
      return t('CRC errors rising (+{n} / min)', { n: e.value });
    case 'ptp':
      return t('PTP: {state}', { state: e.value || '—' });
    case 'gm':
      return t('PTP: new grandmaster {id}', { id: e.value });
    case 'lost':
      return t('Switch unreachable');
    case 'back':
      return t('Switch reachable');
    case 'shut':
      return t('Port shut down');
    case 'noshut':
      return t('Port enabled');
    default:
      return e.kind;
  }
}

export function Switches({ me, focus }: { me: Me; focus?: string }) {
  const [list, refreshList] = usePoll<{ switches: SwitchSum[] }>('/api/switches', 5000);
  const [sel, setSel] = useState<string | null>(focus ?? null);
  const ROLE = { spine: 0, leaf: 1, access: 2 };
  const switches = [...(list?.switches ?? [])].sort((a, b) => ROLE[a.role] - ROLE[b.role] || a.name.localeCompare(b.name));
  const current = switches.find((s) => s.id === sel) ?? switches[0] ?? null;
  const [sw, refreshSw] = usePoll<SwitchFull>(current ? `/api/switches/${current.id}` : null, 5000);
  const [tab, setTab] = useState<Tab>('ports');
  const [edit, setEdit] = useState<SwitchSum | 'new' | null>(null);
  const [port, setPort] = useState<string | null>(null);
  const [config, setConfig] = useState(false);
  useEffect(() => {
    if (focus) setSel(focus);
  }, [focus]);
  const full = sw && current && sw.id === current.id ? sw : null;
  const refresh = () => {
    refreshList();
    refreshSw();
  };
  return (
    <section className="nw-page side">
      <div className="nw-split" style={{ gridTemplateColumns: '280px 1fr' }}>
        <div className="nw-list">
          <div className="nw-listh">
            <b>{t('SWITCHES')}</b>
            <span className="nw-sp" />
            {me.rights.switches && (
              <button type="button" className="st-btn small" onClick={() => setEdit('new')}>
                + Switch
              </button>
            )}
          </div>
          {switches.map((s) => (
            <div key={s.id} className={`nw-swi ${current?.id === s.id ? 'on' : ''}`} onClick={() => setSel(s.id)}>
              <Dot tone={s.tone === 'off' ? undefined : s.tone} />
              <b>{s.name}</b>
              <span className="nw-ab">{s.net !== 'g' && <i>{s.net.toUpperCase()}</i>}</span>
              <span className="s nw-mono">{[s.model, s.host].filter(Boolean).join(' · ')}</span>
            </div>
          ))}
        </div>
        <div className="nw-col">
          <div className="nw-right">
            {!current ? (
              list && <Empty icon={SwitchIcon} text={t('No switch')} />
            ) : (
              <SwitchView s={full ?? { ...current, ports: [], mcast: [], log: [], ptpPorts: [] }} tab={tab} me={me} port={port} onPort={setPort} onEdit={() => setEdit(current)} onConfig={() => setConfig(true)} />
            )}
          </div>
          <BottomTabs<Tab>
            value={tab}
            onChange={setTab}
            tabs={[
              { value: 'ports', label: t('Ports'), count: full?.ports.filter((p) => p.state !== 'down').length },
              { value: 'mc', label: 'Multicast', count: full?.mcast.length },
              { value: 'vlan', label: 'VLAN', count: full?.vlans?.length || undefined },
              { value: 'ptp', label: 'PTP' },
              ...(full?.st2110 ? [{ value: '2110' as Tab, label: '2110' }] : []),
              { value: 'log', label: t('Log') },
            ]}
          />
        </div>
      </div>
      {edit && (
        <SwitchDialog
          s={edit === 'new' ? null : edit}
          onClose={() => setEdit(null)}
          onDone={(id) => {
            setEdit(null);
            if (id) setSel(id);
            refresh();
          }}
        />
      )}
      {config && current && <ConfigDialog id={current.id} name={current.name} onClose={() => setConfig(false)} />}
      {port && full && <PortDialog sw={full} name={port} me={me} onClose={() => setPort(null)} onChanged={refresh} />}
    </section>
  );
}

function SwitchView({
  s,
  tab,
  me,
  port,
  onPort,
  onEdit,
  onConfig,
}: {
  s: SwitchFull;
  tab: Tab;
  me: Me;
  port: string | null;
  onPort: (p: string) => void;
  onEdit: () => void;
  onConfig: () => void;
}) {
  const ptp = s.ptp;
  const ptpText = ptp.status === 'off' ? t('PTP disabled') : ptp.status === 'unread' ? t('Unreadable') : ptp.clock ? `${ptp.clock}${ptp.slave ? ` · ${ptp.locked ? t('locked') : t('unlocked')}` : ''}` : '—';
  let body = null;
  if (tab === 'ports')
    body = (
      <table>
        <thead>
          <tr>
            <th>Port</th>
            <th>{t('Device')}</th>
            <th>{t('Speed')}</th>
            <th>{t('In')}</th>
            <th>{t('Out')}</th>
            <th>{t('Load')}</th>
            <th>{t('Errors')}</th>
            <th>{t('Groups')}</th>
            <th>PTP</th>
          </tr>
        </thead>
        <tbody>
          {s.ports
            .filter((p) => p.state !== 'down')
            .map((p) => {
              const u = Math.round(p.load);
              return (
                <tr key={p.name} className={p.name === port ? 'sel' : ''} onClick={() => onPort(p.name)}>
                  <td>
                    <span className="nw-st">
                      <Dot tone={portTone(p)} />
                      <span className="nw-mono">{p.name}</span>
                    </span>
                  </td>
                  <td>{p.device || (p.state === 'off' ? <span className="nw-muted">{t('Shut down')}</span> : '')}</td>
                  <td className="nw-mono nw-t2">{speedText(p.speed)}</td>
                  <td className="nw-mono">{gbps(p.inBps)} G</td>
                  <td className="nw-mono">{gbps(p.outBps)} G</td>
                  <td>
                    <span className="nw-use">
                      <i className={u > 70 ? 'hi' : ''} style={{ width: `${Math.min(100, u)}%` }} />
                    </span>
                    <span className="nw-mono nw-muted">{u} %</span>
                  </td>
                  <td className={`nw-mono ${p.recent > 0 ? 'nw-bad-text' : ''}`}>{p.errors || <span className="nw-muted">0</span>}</td>
                  <td className="nw-mono">{p.groups}</td>
                  <td>
                    <PtpCell state={p.ptp} ptp={ptp} />
                  </td>
                </tr>
              );
            })}
        </tbody>
      </table>
    );
  if (tab === 'mc')
    body = (
      <table>
        <thead>
          <tr>
            <th>{t('Group')}</th>
            <th>{t('Flow')}</th>
            <th>Source</th>
            <th>{t('Source port')}</th>
            <th>{t('Subscribed ports')}</th>
          </tr>
        </thead>
        <tbody>
          {s.mcast.map((g) => (
            <tr key={`${g.group}-${g.vlan}-${g.source}`}>
              <td className="nw-mono">{g.group}</td>
              <td>{g.flow ? flowText(g.flow) : !g.convention ? <span className="nw-tag warn">{t('Out of convention')}</span> : <span className="nw-tag">{t('Out of plan')}</span>}</td>
              <td className="nw-mono">{g.source ?? '—'}</td>
              <td className="nw-mono">{g.iif || '—'}</td>
              <td className="nw-mono nw-t2">{g.ports.join(', ')}</td>
            </tr>
          ))}
        </tbody>
      </table>
    );
  if (tab === 'vlan')
    body = (
      <table>
        <thead>
          <tr>
            <th>VLAN</th>
            <th>{t('Name')}</th>
            <th>{t('Untagged')}</th>
            <th>{t('Tagged')}</th>
          </tr>
        </thead>
        <tbody>
          {(s.vlans ?? []).map((v) => (
            <tr key={v.id} className="nw-still">
              <td className="nw-mono">{v.id}</td>
              <td>
                {v.name || <span className="nw-muted">—</span>}
                {v.state && v.state !== 'active' && <span className="nw-tag nw-vstate">{v.state}</span>}
              </td>
              <td className="nw-mono nw-t2">{portRanges(v.untagged) || <span className="nw-muted">—</span>}</td>
              <td className="nw-mono nw-t2">{portRanges(v.tagged) || <span className="nw-muted">—</span>}</td>
            </tr>
          ))}
        </tbody>
      </table>
    );
  if (tab === 'ptp') {
    const dev = (name: string) => s.ports.find((p) => p.name === name)?.device ?? '';
    body = (
      <>
        {ptp.status !== 'on' && ptp.status !== '' && (
          <div className="nw-line" title={ptp.unread.join('\n') || undefined}>
            <Dot tone={ptp.status === 'off' ? undefined : 'warn'} />
            {ptp.status === 'off' ? t('PTP disabled on this switch') : `${t('Unreadable')} · ${ptp.unread[0] ?? ''}`}
          </div>
        )}
        <table>
          <thead>
            <tr>
              <th>Port</th>
              <th>{t('Device')}</th>
              <th>{t('State')}</th>
              <th>Offset</th>
              <th>{t('Delay')}</th>
              <th>{t('Domain')}</th>
            </tr>
          </thead>
          <tbody>
            {s.ptpPorts.map(([name, state]) => {
              const slave = state.toLowerCase() === 'slave';
              return (
                <tr key={name}>
                  <td className="nw-mono">{name}</td>
                  <td>{dev(name)}</td>
                  <td>
                    <PtpCell state={state} ptp={ptp} />
                  </td>
                  <td className="nw-mono">{slave && ptp.offset !== null ? `${ptp.offset} ns` : '—'}</td>
                  <td className="nw-mono">{slave && ptp.delay !== null ? `${ptp.delay} ns` : '—'}</td>
                  <td className="nw-mono">{ptp.domain ?? '—'}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </>
    );
  }
  if (tab === 'log')
    body = (
      <table>
        <thead>
          <tr>
            <th>{t('Time')}</th>
            <th>Port</th>
            <th>{t('Event')}</th>
          </tr>
        </thead>
        <tbody>
          {s.log.map((e, k) => (
            <tr key={k}>
              <td className="nw-mono nw-muted">{clock(e.at, null, true)}</td>
              <td className="nw-mono">{e.port || '—'}</td>
              <td>{e.kind === 'lost' && e.value ? `${eventText(e)} · ${friendly(new Error(e.value))}` : eventText(e)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    );
  return (
    <>
      <div className="nw-swh">
        <Dot tone={s.tone === 'off' ? undefined : s.tone} />
        <h2>{s.name}</h2>
        {s.model && <span className="nw-tag nw-mono">{s.model}</span>}
        <span className="nw-muted nw-mono">{[s.os && `NX-OS ${s.os}`, s.host, uptime(s.uptime)].filter(Boolean).join(' · ')}</span>
        <span className="nw-sp" />
        {me.rights.switches && s.reachable && (
          <button type="button" className="st-btn small" onClick={onConfig}>
            <FileText size={13} />
            {t('Configuration')}
          </button>
        )}
        {me.rights.switches && (
          <button type="button" className="st-btn small" onClick={onEdit}>
            {t('Edit')}
          </button>
        )}
      </div>
      {!s.reachable && s.at > 0 && (
        <div className="nw-line">
          <Dot tone="bad" />
          {friendly(new Error(s.error || 'the switch does not answer'))}
        </div>
      )}
      {!s.hasSecret && (
        <div className="nw-line">
          <Dot tone="warn" />
          {t('No password or key')}
        </div>
      )}
      <div className="nw-kpis">
        <Kpi label={t('Active ports')} value={s.active} unit={`/ ${s.total}`} />
        <Kpi label={t('Throughput')} value={gbps(s.inBps)} unit="Gb/s" />
        <Kpi label={t('Multicast groups')} value={s.groups} />
        <Kpi label="PTP" value={<span className="nw-kpi-text">{ptpText}</span>} />
        <Kpi label={t('CPU · Temp.')} value={s.cpu !== null ? `${Math.round(s.cpu)} %` : '—'} unit={s.temp !== null ? `${Math.round(s.temp)} °C` : undefined} />
      </div>
      {s.faceplate && s.ports.length > 0 && <Faceplate face={s.faceplate} ports={s.ports} vlans={s.vlans ?? []} sel={port} onPort={onPort} media={s.st2110 ? s.net : undefined} />}
      {tab === '2110' && s.st2110 && <St2110 id={s.id} />}
      {body && <div className="nw-card">{body}</div>}
    </>
  );
}

/** L'état PTP d'un port : son état, « Désactivé » (port listé mais coupé), « — » (pas de PTP sur
 *  le port), « PTP désactivé » (pas de `feature ptp` sur le switch), « ? » (réponse illisible). */
function PtpCell({ state, ptp }: { state: string; ptp: PtpView }) {
  if (ptp.status === 'off') return <span className="nw-muted">{t('PTP disabled')}</span>;
  if (ptp.status === 'unread' && !state)
    return (
      <span className="nw-muted" title={ptp.unread.join('\n')}>
        ?
      </span>
    );
  if (!state) return <span className="nw-muted">—</span>;
  if (state === 'Disabled') return <span className="nw-tag nw-off">{t('PTP port disabled').toUpperCase()}</span>;
  return <span className={`nw-tag ${state === 'Faulty' ? 'bad' : ['Listening', 'Uncalibrated', 'Pre-master'].includes(state) ? 'warn' : ''}`}>{state.toUpperCase()}</span>;
}

/** Un texte avec `q` surligné (sans casse). */
function Mark({ text, q }: { text: string; q: string }) {
  const s = q.trim().toLowerCase();
  if (!s) return <>{text}</>;
  const parts: ReactNode[] = [];
  const low = text.toLowerCase();
  let k = 0;
  for (let i = low.indexOf(s); i >= 0; i = low.indexOf(s, k)) {
    parts.push(text.slice(k, i), <mark key={i}>{text.slice(i, i + s.length)}</mark>);
    k = i + s.length;
  }
  parts.push(text.slice(k));
  return <>{parts}</>;
}

/** La configuration en cours d'un switch, lue à l'ouverture : par sections, recherche. */
function ConfigDialog({ id, name, onClose }: { id: string; name: string; onClose: () => void }) {
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [q, setQ] = useState('');
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    api<{ text: string }>('GET', `/api/switches/${encodeURIComponent(id)}/config`)
      .then((r) => setText(r.text))
      .catch((e) => setError(friendly(e)));
  }, [id]);
  const all = useMemo(() => (text === null ? null : configSections(text)), [text]);
  const shown = SECTIONS.map((k) => ({ k, blocks: all ? filterBlocks(all[k], q) : [] })).filter((x) => x.blocks.length > 0);
  const go = (k: string) => body.current?.querySelector(`[data-sec="${k}"]`)?.scrollIntoView({ block: 'start' });
  return (
    <Modal wide title={`${name} · ${t('Configuration')}`} onClose={onClose}>
      <div className="nw-cfg">
        <div className="nw-cfg-nav">
          <label className="nw-cfg-q">
            <Search size={14} />
            <input value={q} onChange={(ev) => setQ(ev.target.value)} placeholder={t('Search')} autoFocus />
          </label>
          {shown.map(({ k, blocks }) => (
            <button key={k} type="button" className="nw-cfg-sec" onClick={() => go(k)}>
              <span>{t(k)}</span>
              <span className="nw-muted nw-mono">{blocks.length}</span>
            </button>
          ))}
        </div>
        <div className="nw-cfg-body" ref={body}>
          {error ? (
            <div className="nw-line">
              <Dot tone="bad" />
              {error}
            </div>
          ) : text === null ? (
            <div className="nw-muted nw-cfg-wait">…</div>
          ) : shown.length === 0 ? (
            <div className="nw-muted nw-cfg-wait">—</div>
          ) : (
            shown.map(({ k, blocks }) => (
              <Fragment key={k}>
                <h3 data-sec={k}>{t(k)}</h3>
                <div className="nw-cfg-text">
                  {blocks.map((b, i) => (
                    <div key={i} className="nw-cfg-blk">
                      {b.lines.map((l, j) => (
                        <div key={j} className={j === 0 ? 'top' : 'sub'}>
                          <Mark text={l} q={q} />
                        </div>
                      ))}
                    </div>
                  ))}
                </div>
              </Fragment>
            ))
          )}
        </div>
      </div>
    </Modal>
  );
}

function Spark({ points }: { points: [number, number, number][] }) {
  const w = 420;
  const h = 96;
  if (points.length < 2) return <svg className="nw-spark" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" />;
  const max = Math.max(1, ...points.map(([, i, o]) => Math.max(i, o)));
  const t0 = points[0][0];
  const span = Math.max(1, points[points.length - 1][0] - t0);
  const path = (k: 1 | 2) => points.map((p, j) => `${j ? 'L' : 'M'}${(((p[0] - t0) / span) * w).toFixed(1)} ${(h - 6 - (p[k] / max) * (h - 12)).toFixed(1)}`).join('');
  return (
    <svg className="nw-spark" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none">
      <path d={path(2)} className="out" />
      <path d={path(1)} className="in" />
    </svg>
  );
}

/** Une ligne de la fiche d'un port (rien si la valeur manque). */
function Row({ k, v, mono }: { k: string; v: ReactNode; mono?: boolean }) {
  if (v === null || v === undefined || v === '' || v === false) return null;
  return (
    <>
      <dt>{k}</dt>
      <dd className={mono ? 'nw-mono' : undefined}>{v}</dd>
    </>
  );
}

/** Une section de la fiche d'un port ; cachée par CSS quand elle n'a aucune ligne. */
function Sec({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="nw-psec">
      <h3>{title}</h3>
      <dl className="nw-kv">{children}</dl>
    </div>
  );
}

/** Le mode d'un port : écrit dans sa configuration, sinon d'après `show interface status`. */
export function portMode(p: Port, cfg?: PortCfg | null): 'access' | 'trunk' | 'routed' {
  const m = cfg?.mode || (p.vlan === 'trunk' ? 'trunk' : p.vlan === 'routed' ? 'routed' : 'access');
  return m === 'trunk' || m === 'routed' ? m : 'access';
}

const MODE: Record<string, string> = { access: 'Access', trunk: 'Trunk', routed: 'Routed' };

function PortDialog({ sw, name, me, onClose, onChanged }: { sw: SwitchFull; name: string; me: Me; onClose: () => void; onChanged: () => void }) {
  const p = sw.ports.find((x) => x.name === name);
  const [detail] = usePoll<PortDetail>(`/api/switches/${sw.id}/port?name=${encodeURIComponent(name)}`, 10_000);
  const [busy, setBusy] = useState(false);
  if (!p) return null;
  const toggle = async () => {
    const on = !p.adminUp;
    if (!on && !(await confirmDialog({ title: t('Shut down {port}?', { port: `${sw.name} · ${p.name}` }), confirm: t('Shut down'), danger: true }))) return;
    setBusy(true);
    try {
      await api('POST', `/api/switches/${sw.id}/port`, { name: p.name, on });
      onChanged();
    } catch (e) {
      toast(friendly(e), 'error');
    }
    setBusy(false);
  };
  const groups = detail?.groups ?? [];
  const c = detail?.config ?? null;
  const n = detail?.lldp ?? null;
  const mode = portMode(p, c);
  const vlanName = (id: number) => {
    const v = sw.vlans?.find((x) => x.id === id);
    return v?.name ? `${id} · ${v.name}` : String(id);
  };
  const access = c?.accessVlan ?? (/^\d+$/.test(p.vlan) ? Number(p.vlan) : null);
  const tagged = (sw.vlans ?? []).filter((v) => v.tagged.includes(p.name)).map((v) => v.id);
  const state = (
    <span className="nw-tags">
      <span className="nw-tag">{p.adminUp ? 'Admin up' : 'Admin down'}</span>
      <span className="nw-tag">{p.up ? t('Link up') : t('Link down')}</span>
    </span>
  );
  const join = (v?: string[]) => (v && v.length ? v.join(' · ') : null);
  return (
    <Modal
      wide
      title={
        <span className="nw-mh">
          <span className="nw-mono">{`${sw.name} · ${p.name}`}</span>
          <span className="nw-t2 nw-normal">{p.device || t('Free')}</span>
        </span>
      }
      icon={<Dot tone={portTone(p)} />}
      onClose={onClose}
      footer={
        <>
          {me.rights.switches && (
            <button type="button" className="st-btn" disabled={busy} onClick={() => void toggle()}>
              {p.adminUp ? t('Shut down the port') : t('Enable the port')}
            </button>
          )}
          <span className="nw-sp" />
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Close')}
          </button>
        </>
      }
    >
      <div className="nw-row3">
        <Kpi label={t('In')} value={gbps(p.inBps)} unit="Gb/s" />
        <Kpi label={t('Out')} value={gbps(p.outBps)} unit="Gb/s" />
        <Kpi label={t('Errors')} value={p.errors} unit="CRC" />
      </div>
      <Spark points={detail?.history ?? []} />
      <div className="nw-pcfg">
        <Sec title="Port">
          <Row k={t('State')} v={state} />
          <Row k={t('Description')} v={c?.desc || p.desc} mono />
          <Row k={t('Speed')} v={[speedText(p.speed), c?.speed && c.speed !== 'auto' ? `(${c.speed})` : ''].filter(Boolean).join(' ')} mono />
          <Row k="Duplex" v={c?.duplex || p.duplex} mono />
          <Row k="MTU" v={c?.mtu ?? (p.mtu || null)} mono />
          {sw.st2110 && p.up && <Row k={t('Load')} v={`${Math.round(p.load)} %`} mono />}
          {sw.st2110 && sw.net !== 'g' && (
            <Row
              k={t('Network')}
              v={
                <span className="nw-ab">
                  <NetDot net={sw.net} />
                  {sw.net.toUpperCase()}
                </span>
              }
            />
          )}
          <Row k="Module" v={p.media} mono />
          <Row k="FEC" v={c?.fec} mono />
        </Sec>
        <Sec title={t('Switching')}>
          <Row k="Mode" v={<span className="nw-tag">{t(MODE[mode])}</span>} />
          {mode === 'access' && <Row k="VLAN" v={access !== null ? vlanName(access) : null} mono />}
          {mode === 'trunk' && <Row k={t('Native VLAN')} v={vlanName(c?.nativeVlan ?? 1)} mono />}
          {mode === 'trunk' && <Row k={t('Allowed VLANs')} v={c?.allowed || (tagged.length ? tagged.map(vlanName).join(', ') : t('All'))} mono />}
          <Row k={t('Port-channel')} v={c && c.channel !== null ? `Po${c.channel}${c.channelMode ? ` · ${c.channelMode}` : ''}` : null} mono />
          <Row k="Spanning-tree" v={join(c?.stp)} mono />
        </Sec>
        {mode === 'routed' && (
          <Sec title="IP">
            <Row k={t('Addresses')} v={join(c?.ip)} mono />
            <Row k="VRF" v={c?.vrf} mono />
            <Row k="PIM" v={c?.pim ? 'sparse-mode' : null} mono />
          </Sec>
        )}
        <Sec title="PTP">
          <Row k={t('State')} v={p.ptp ? <span className="nw-tag">{p.ptp.toUpperCase()}</span> : c?.ptp ? <span className="nw-tag">{t('Enabled')}</span> : null} />
          <Row k={t('Settings')} v={join(c?.ptpOpts)} mono />
        </Sec>
        <Sec title="QoS">
          <Row k={t('Policies')} v={join(c?.policies)} mono />
        </Sec>
        <Sec title="LLDP">
          <Row k={t('Neighbor')} v={n?.name} />
          <Row k="Port" v={n?.port} mono />
          <Row k="IP" v={n?.mgmt} mono />
          <Row k={t('Disabled')} v={join(c?.lldpOff)} mono />
        </Sec>
        <Sec title="Multicast">
          <Row k={t('Groups')} v={groups.length ? groups.slice(0, 12).join(' · ') + (groups.length > 12 ? ` · +${groups.length - 12}` : '') : null} mono />
        </Sec>
        <Sec title={t('Counters')}>
          <Row k={t('Errors')} v={p.errors || null} mono />
          <Row k={t('Last 5 min')} v={p.recent || null} mono />
        </Sec>
      </div>
    </Modal>
  );
}

function SwitchDialog({ s, onClose, onDone }: { s: SwitchSum | null; onClose: () => void; onDone: (id?: string) => void }) {
  const [name, setName] = useState(s?.name ?? '');
  const [net, setNet] = useState<Side>(s?.net ?? 'a');
  const [host, setHost] = useState(s ? (s.port && s.port !== 22 ? `${s.host}:${s.port}` : s.host) : '');
  const [role, setRole] = useState<Role>(s?.role ?? 'leaf');
  const [user, setUser] = useState(s?.user ?? '');
  const [secret, setSecret] = useState('');
  const [busy, setBusy] = useState(false);
  const [test, setTest] = useState<{ ok: boolean; text: string } | null>(s && s.reachable ? { ok: true, text: [s.model, s.os && `NX-OS ${s.os}`].filter(Boolean).join(' · ') } : null);
  const body = () => {
    const m = /^(.*?)(?::(\d+))?$/.exec(host.trim())!;
    return { id: s?.id ?? '', name, net, host: m[1], port: Number(m[2] ?? 22), role, user, secret };
  };
  const save = async () => {
    setBusy(true);
    try {
      if (s) {
        await api('PUT', `/api/switches/${s.id}`, body());
        onDone();
      } else {
        const r = await api<{ id: string }>('POST', '/api/switches', body());
        onDone(r.id);
      }
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  const tryIt = async () => {
    setBusy(true);
    setTest(null);
    try {
      const r = await api<{ ok: boolean; model?: string; os?: string; error?: string }>('POST', '/api/switches/test', body());
      setTest(r.ok ? { ok: true, text: [r.model, r.os && `NX-OS ${r.os}`].filter(Boolean).join(' · ') || 'OK' } : { ok: false, text: friendly(new Error(r.error ?? '')) });
    } catch (e) {
      setTest({ ok: false, text: friendly(e) });
    }
    setBusy(false);
  };
  const remove = async () => {
    if (!s || !(await confirmDialog({ title: t('Remove {name}?', { name: s.name }), confirm: t('Remove'), danger: true }))) return;
    try {
      await api('DELETE', `/api/switches/${s.id}`);
      onDone();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  return (
    <Modal
      title={s ? s.name : t('New switch')}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          {s && (
            <button type="button" className="st-btn" onClick={() => void remove()}>
              {t('Remove')}
            </button>
          )}
          <span className="nw-sp" />
          <button type="button" className="st-btn" disabled={busy} onClick={() => void tryIt()}>
            {t('Test')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy}>
            {t('Save')}
          </button>
        </>
      }
    >
      <div className="nw-row2">
        <Field label={t('Name')}>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="Leaf A2" />
        </Field>
        <Field label="Multicast" group>
          <Segmented<Side>
            value={net}
            onChange={setNet}
            options={[
              { value: 'a', label: 'A' },
              { value: 'b', label: 'B' },
              { value: 'g', label: t('None') },
            ]}
          />
        </Field>
      </div>
      <div className="nw-row2">
        <Field label={t('SSH address')}>
          <input className="nw-mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder="10.0.0.6" />
        </Field>
        <Field label={t('Role')} group>
          <Segmented<Role>
            value={role}
            onChange={setRole}
            options={[
              { value: 'spine', label: 'Spine' },
              { value: 'leaf', label: 'Leaf' },
              { value: 'access', label: t('Access') },
            ]}
          />
        </Field>
      </div>
      <div className="nw-row2">
        <Field label={t('User')}>
          <input className="nw-mono" value={user} onChange={(e) => setUser(e.target.value)} autoComplete="off" />
        </Field>
        <Field label={t('Password or key')}>
          <input type="password" value={secret} onChange={(e) => setSecret(e.target.value)} placeholder={s?.hasSecret ? '••••••••••' : ''} autoComplete="new-password" />
        </Field>
      </div>
      {test && (
        <div className="nw-t2 nw-st">
          <Dot tone={test.ok ? 'ok' : 'bad'} />
          {test.text}
        </div>
      )}
      {busy && !test && <div className="nw-muted">…</div>}
    </Modal>
  );
}
