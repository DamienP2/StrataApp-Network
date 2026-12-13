// La page Switchs : les Cisco Nexus relevés en SSH, leur façade, leurs ports, leurs groupes
// multicast, leur PTP et leur journal.
import { useEffect, useState } from 'react';
import { Empty, Field, Modal, Segmented, confirmDialog, t, toast } from '@strata/ui';
import { api } from './api';
import { friendly } from './errors';
import { usePoll } from './poll';
import { ESS_LABEL } from './plan';
import type { McastGroup, Me, Port, Role, Side, SwEvent, SwitchFull, SwitchSum } from './types';
import { BottomTabs, Dot, Kpi, SwitchIcon, clock, gbps, speedText, uptime } from './ui';

type Tab = 'ports' | 'mc' | 'ptp' | 'log';

const portTone = (p: Port) => (p.state === 'up' ? 'ok' : p.state === 'err' ? 'bad' : p.state === 'warn' ? 'warn' : undefined);

function portNo(name: string): string {
  return name.split('/').slice(1).join('/') || name;
}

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
  useEffect(() => {
    if (focus) setSel(focus);
  }, [focus]);
  const full = sw && current && sw.id === current.id ? sw : null;
  const refresh = () => {
    refreshList();
    refreshSw();
  };
  return (
    <section className="nw-page two">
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
        <div className="nw-right">
          {!current ? (
            list && <Empty icon={SwitchIcon} text={t('No switch')} />
          ) : (
            <SwitchView s={full ?? { ...current, ports: [], mcast: [], log: [], ptpPorts: [] }} tab={tab} me={me} port={port} onPort={setPort} onEdit={() => setEdit(current)} />
          )}
        </div>
      </div>
      <BottomTabs<Tab>
        value={tab}
        onChange={setTab}
        tabs={[
          { value: 'ports', label: t('Ports'), count: full?.ports.filter((p) => p.state !== 'down').length },
          { value: 'mc', label: 'Multicast', count: full?.mcast.length },
          { value: 'ptp', label: 'PTP' },
          { value: 'log', label: t('Log') },
        ]}
      />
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
      {port && full && <PortDialog sw={full} name={port} me={me} onClose={() => setPort(null)} onChanged={refresh} />}
    </section>
  );
}

function SwitchView({ s, tab, me, port, onPort, onEdit }: { s: SwitchFull; tab: Tab; me: Me; port: string | null; onPort: (p: string) => void; onEdit: () => void }) {
  const eth = s.ports.filter((p) => p.name.startsWith('Eth'));
  const big = eth.filter((p) => p.speed >= 40e9 || Number(portNo(p.name)) > 48);
  const small = eth.filter((p) => !big.includes(p));
  const cell = (p: Port) => (
    <div key={p.name} className={`nw-prt ${big.includes(p) ? 'q' : ''} ${p.state} ${p.name === port ? 'sel' : ''}`} title={[p.name, p.device].filter(Boolean).join(' · ')} onClick={() => onPort(p.name)}>
      {portNo(p.name)}
    </div>
  );
  const ptp = s.ptp;
  const ptpText = ptp.clock ? `${ptp.clock}${ptp.slave ? ` · ${ptp.locked ? t('locked') : t('unlocked')}` : ''}` : '—';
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
                  <td>{p.ptp ? <span className="nw-tag">{p.ptp.toUpperCase()}</span> : <span className="nw-muted">—</span>}</td>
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
  if (tab === 'ptp') {
    const dev = (name: string) => s.ports.find((p) => p.name === name)?.device ?? '';
    body = (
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
                  <span className="nw-tag">{state.toUpperCase()}</span>
                </td>
                <td className="nw-mono">{slave && ptp.offset !== null ? `${ptp.offset} ns` : '—'}</td>
                <td className="nw-mono">{slave && ptp.delay !== null ? `${ptp.delay} ns` : '—'}</td>
                <td className="nw-mono">{ptp.domain ?? '—'}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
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
      {eth.length > 0 && (
        <div className="nw-front">
          {small.length > 0 && <div className="nw-grp">{small.map(cell)}</div>}
          {big.length > 0 && <div className="nw-grp">{big.map(cell)}</div>}
          <div className="nw-lg">
            <span>
              <i className="up" />
              {t('Active')}
            </span>
            <span>
              <i className="warn" />
              {t('Warning')}
            </span>
            <span>
              <i className="err" />
              {t('Errors')}
            </span>
            <span>
              <i />
              {t('Free')}
            </span>
          </div>
        </div>
      )}
      {body && <div className="nw-card">{body}</div>}
    </>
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

function PortDialog({ sw, name, me, onClose, onChanged }: { sw: SwitchFull; name: string; me: Me; onClose: () => void; onChanged: () => void }) {
  const p = sw.ports.find((x) => x.name === name);
  const [detail] = usePoll<{ history: [number, number, number][]; groups: string[] }>(`/api/switches/${sw.id}/port?name=${encodeURIComponent(name)}`, 10_000);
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
  return (
    <Modal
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
      <dl className="nw-kv">
        <dt>{t('Speed')}</dt>
        <dd className="nw-mono">{`${speedText(p.speed)}${p.mtu ? ` · MTU ${p.mtu}` : ''}`}</dd>
        <dt>VLAN</dt>
        <dd className="nw-mono">{p.vlan || '—'}</dd>
        <dt>PTP</dt>
        <dd>{p.ptp ? <span className="nw-tag">{p.ptp.toUpperCase()}</span> : '—'}</dd>
        <dt>{t('Groups')}</dt>
        <dd className="nw-mono nw-t2 nw-wrap">{groups.length ? groups.slice(0, 8).join(' · ') + (groups.length > 8 ? ` · +${groups.length - 8}` : '') : '—'}</dd>
        <dt>{t('Description')}</dt>
        <dd className="nw-mono nw-t2">{p.desc || '—'}</dd>
      </dl>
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
