// La page Multicast : le plan d'adressage ST 2110 par émetteur (239.{E}{R}.{ID}.{F}, port =
// partie × 1000), l'ajout de flux avec aperçu, l'export CSV et les écarts vus sur les switchs.
import { useEffect, useState } from 'react';
import { Radio } from 'lucide-react';
import { Dropdown, Empty, Field, Modal, openContextMenu, t, tn, toast } from '@strata/ui';
import { api } from './api';
import { DevicePick } from './DevicePick';
import { friendly } from './errors';
import { usePoll } from './poll';
import type { Deviation, Emitter, Mcast, Me, Preview, Problem } from './types';
import { BottomTabs, Dot, FAMILY, NetDot, PART_NAME, download } from './ui';

type Tab = '' | '2' | '3' | '4' | 'x';

const ISSUE: Record<string, string> = {
  convention: 'Out of convention',
  network: 'Wrong network',
  pair: 'A and B differ',
  port: 'Wrong port',
  essence: 'Wrong essence',
};

const reservedText = (e: Emitter) => (e.reserved[1] > e.reserved[0] ? `${e.reserved[0]}–${e.reserved[1]}` : `${e.reserved[0]}`);

function problemText(p: Problem): string {
  if (p.kind === 'duplicate') return t('{addr} used twice ({a}, {b})', { addr: p.addr, a: p.a, b: p.b });
  if (p.kind === 'overlap') return t('ID {id} shared by {a} and {b}', { id: p.id, a: p.a, b: p.b });
  return t('ID {id} out of 1-254', { id: p.id });
}

export function Multicast({ me }: { me: Me }) {
  const [data, refresh] = usePoll<Mcast>('/api/multicast', 5000);
  const [sel, setSel] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>('');
  const [flow, setFlow] = useState(false);
  const [adding, setAdding] = useState(false);
  const emitters = data?.emitters ?? [];
  const e = emitters.find((x) => x.device === sel) ?? emitters[0] ?? null;
  const devs = data?.deviations ?? [];
  const run = async (path: string, body: unknown) => {
    try {
      await api('POST', path, body);
      refresh();
    } catch (err) {
      toast(friendly(err), 'error');
    }
  };
  return (
    <section className="nw-page two">
      <div className="nw-split" style={{ gridTemplateColumns: '300px 1fr' }}>
        <div className="nw-list">
          <div className="nw-listh">
            <b>{t('EMITTERS')}</b>
            <span className="nw-sp" />
            {me.rights.manage && (
              <button type="button" className="st-btn small" onClick={() => setAdding(true)}>
                + {t('Device')}
              </button>
            )}
          </div>
          {emitters.map((x) => (
            <div key={x.device} className={`nw-eqi ${e?.device === x.device ? 'on' : ''}`} onClick={() => setSel(x.device)}>
              <span className="id">{reservedText(x).replace('–', '-')}</span>
              <b>
                {x.name}
                {x.gaps > 0 && <span className="nw-tag warn">{x.gaps}</span>}
              </b>
              <span className="s">{x.runs.map((r) => `${r.count} × ${r.part}`).join(' · ') || '—'}</span>
            </div>
          ))}
        </div>
        <div className="nw-right">
          {tab === 'x' ? (
            <Gaps devs={devs} manage={me.rights.manage} onFix={(fixes) => void run('/api/multicast/fix', { fixes })} />
          ) : !e ? (
            data && <Empty icon={Radio} text={t('No emitter')} />
          ) : (
            <Plan
              e={e}
              data={data!}
              tab={tab}
              manage={me.rights.manage}
              onFlow={() => setFlow(true)}
              onCut={(part, from) => void run('/api/multicast/cut', { device: e.device, part, from })}
            />
          )}
        </div>
      </div>
      <BottomTabs<Tab>
        value={tab}
        onChange={setTab}
        tabs={[
          { value: '', label: t('All') },
          { value: '2', label: t('Video') },
          { value: '3', label: t('Audio') },
          { value: '4', label: t('Data') },
          { value: 'x', label: t('Gaps'), count: devs.length || undefined },
        ]}
      />
      {flow && e && data && (
        <FlowDialog
          e={e}
          emitters={emitters}
          parts={data.parts}
          onClose={() => setFlow(false)}
          onDone={(id) => {
            setFlow(false);
            setSel(id);
            refresh();
          }}
        />
      )}
      {adding && data && (
        <EmitterDialog
          data={data}
          onClose={() => setAdding(false)}
          onDone={(id) => {
            setAdding(false);
            setSel(id);
            refresh();
          }}
        />
      )}
    </section>
  );
}

function Plan({ e, data, tab, manage, onFlow, onCut }: { e: Emitter; data: Mcast; tab: Tab; manage: boolean; onFlow: () => void; onCut: (part: number, from: number) => void }) {
  const all = data.rows[e.device] ?? [];
  const rows = all.filter((r) => !tab || String(FAMILY[r.part]) === tab);
  const [more, setMore] = useState(false);
  useEffect(() => setMore(false), [e.device, tab]);
  const shown = more ? rows : rows.slice(0, 100);
  const problems = data.problems;
  const dup = problems.filter((p) => p.kind === 'duplicate').length;
  return (
    <>
      <div className="nw-swh nw-under">
        <h2>{e.name}</h2>
        <span className="nw-tag nw-mono">ID {reservedText(e)}</span>
        <span className="nw-muted">{t('{n} flows', { n: e.count })}</span>
        <span className="nw-sp" />
        <button type="button" className="st-btn small" onClick={() => download('/api/multicast/plan.csv')}>
          {t('Export CSV')}
        </button>
        {manage && (
          <button type="button" className="st-btn small primary" onClick={onFlow}>
            + {t('Flow')}
          </button>
        )}
      </div>
      <div className="nw-okline">
        {problems.length === 0 ? (
          <span>
            <Dot tone="ok" />
            {t('Valid plan')}
          </span>
        ) : (
          <span title={problems.map(problemText).join('\n')}>
            <Dot tone="bad" />
            {problemText(problems[0])}
            {problems.length > 1 && ` · +${problems.length - 1}`}
          </span>
        )}
        <span className="nw-muted">{tn(dup, '{n} duplicate', '{n} duplicates')}</span>
        <span className="nw-muted">{`${t('{n} flows', { n: data.total })} · ${tn(data.emitters.length, '{n} emitter', '{n} emitters')}`}</span>
      </div>
      <div className="nw-card">
        <table>
          <thead>
            <tr>
              <th>{t('Standard')}</th>
              <th>{t('Flow')}</th>
              <th>
                <span className="nw-ab">
                  <NetDot net="a" />
                  {t('Network A')}
                </span>
              </th>
              <th>
                <span className="nw-ab">
                  <NetDot net="b" />
                  {t('Network B')}
                </span>
              </th>
              <th>Port</th>
              <th>{t('Used by')}</th>
              <th>{t('Seen')}</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((r) => (
              <tr
                key={`${r.part}-${r.n}`}
                onContextMenu={
                  manage
                    ? (ev) =>
                        openContextMenu(ev, [
                          { label: t('Remove from flow {n}', { n: r.n }), danger: true, onClick: () => onCut(r.part, r.n) },
                        ])
                    : undefined
                }
              >
                <td>
                  <span className="nw-tag">2110-{r.part}</span> <span className="nw-t2">{t(PART_NAME[r.part] ?? '')}</span>
                </td>
                <td className="nw-mono">{r.n}</td>
                <td className="nw-mono">{r.a}</td>
                <td className="nw-mono">{r.b}</td>
                <td className="nw-mono nw-t2">{r.port}</td>
                <td className="nw-t2">{r.usedBy.join(', ')}</td>
                <td>
                  <Dot tone={r.seen ? 'ok' : undefined} />
                </td>
              </tr>
            ))}
            {rows.length > shown.length && (
              <tr onClick={() => setMore(true)}>
                <td colSpan={7} className="nw-muted">
                  + {rows.length - shown.length}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </>
  );
}

function Gaps({ devs, manage, onFix }: { devs: Deviation[]; manage: boolean; onFix: (f: { device: string; part: number; n: number }[]) => void }) {
  const fixable = (d: Deviation) => !!d.device && !!d.part && !!d.proposal && !d.proposal.inPlan;
  const fix = (d: Deviation) => ({ device: d.device!, part: d.part!, n: d.proposal!.n });
  const out = devs.filter((d) => d.reason === 'convention').length;
  const where = [...new Set(devs.flatMap((d) => d.switches))].join(', ');
  if (!devs.length)
    return (
      <div className="nw-okline">
        <span>
          <Dot tone="ok" />
          {t('No gap')}
        </span>
      </div>
    );
  return (
    <>
      <div className="nw-okline">
        <span>
          <Dot tone="warn" />
          {out === devs.length ? t('{n} flows out of convention seen on {sw}', { n: devs.length, sw: where }) : t('{n} flows out of plan seen on {sw}', { n: devs.length, sw: where })}
        </span>
        <span className="nw-sp" />
        {manage && devs.some(fixable) && (
          <button type="button" className="st-btn small primary" onClick={() => onFix(devs.filter(fixable).map(fix))}>
            {t('Fix all')}
          </button>
        )}
      </div>
      <div className="nw-card">
        <table>
          <thead>
            <tr>
              <th>{t('Device')}</th>
              <th>{t('Standard')}</th>
              <th>{t('Seen A')}</th>
              <th>{t('Seen B')}</th>
              <th>Port</th>
              <th>{t('Proposed A')}</th>
              <th>{t('Proposed B')}</th>
              <th>Port</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {devs.map((d, k) => (
              <tr key={k}>
                <td>{d.name || <span className="nw-muted">{t('Unknown')}</span>}</td>
                <td>{d.part ? <span className="nw-tag">2110-{d.part}</span> : <span className="nw-muted">—</span>}</td>
                <td className="nw-mono nw-warn-text">{d.seenA ?? '—'}</td>
                <td className="nw-mono nw-warn-text">{d.seenB ?? '—'}</td>
                <td className="nw-mono nw-warn-text">{d.seenPort ?? '—'}</td>
                <td className="nw-mono">{d.proposal?.a ?? '—'}</td>
                <td className="nw-mono">{d.proposal?.b ?? '—'}</td>
                <td className="nw-mono">{d.proposal?.port ?? '—'}</td>
                <td>
                  {d.proposal?.inPlan && <span className="nw-tag">{t('In the plan')}</span>}
                  {manage && fixable(d) && (
                    <button type="button" className="st-btn small" onClick={() => onFix([fix(d)])}>
                      {t('Fix')}
                    </button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

function FlowDialog({ e: first, emitters, parts, onClose, onDone }: { e: Emitter; emitters: Emitter[]; parts: number[]; onClose: () => void; onDone: (device: string) => void }) {
  const [dev, setDev] = useState(first.device);
  const e = emitters.find((x) => x.device === dev) ?? first;
  const [part, setPart] = useState(String(parts[0] ?? 20));
  const [count, setCount] = useState('2');
  const n = Math.max(1, Math.min(5000, Number(count) || 1));
  const [p] = usePoll<Preview>(`/api/multicast/preview?device=${encodeURIComponent(e.device)}&part=${part}&count=${n}`, 60_000);
  const [busy, setBusy] = useState(false);
  const blocked = !p || !!p.error || p.clash.length > 0;
  const add = async () => {
    if (blocked) return;
    setBusy(true);
    try {
      await api('POST', '/api/multicast/flows', { device: e.device, part: Number(part), count: n });
      onDone(e.device);
    } catch (err) {
      toast(friendly(err), 'error');
      setBusy(false);
    }
  };
  let msg = null;
  if (p?.error) msg = <><Dot tone="bad" />{t('ID {id} out of 1-254', { id: p.error.id })}</>;
  else if (p && p.clash.length) msg = <><Dot tone="bad" />{t('ID {id} already taken', { id: p.clash.join(', ') })}</>;
  else if (p && p.issues.length) msg = <><Dot tone="bad" />{p.issues.map((i) => t(ISSUE[i] ?? i)).join(' · ')}</>;
  else if (p?.reserve) msg = <><Dot tone="warn" />{t('Reserves IDs {a}–{b}', { a: p.reserve[0], b: p.reserve[1] })}</>;
  return (
    <Modal
      title={
        <span className="nw-mh">
          <span>{e.name}</span>
          <span className="nw-tag nw-mono">ID {e.id}</span>
        </span>
      }
      onClose={onClose}
      onSubmit={() => void add()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || blocked}>
            {t('Add')}
          </button>
        </>
      }
    >
      <Field label={t('Emitter')} group>
        <DevicePick value={dev} items={emitters.map((x) => ({ id: x.device, name: x.name, mac: x.mac, ip: x.ip }))} onChange={setDev} />
      </Field>
      <div className="nw-row3">
        <Field label={t('Standard')} group>
          <Dropdown value={part} options={parts.map((x) => ({ value: String(x), label: `2110-${x} · ${t(PART_NAME[x] ?? '')}` }))} onChange={setPart} />
        </Field>
        <Field label={t('Count')}>
          <input className="nw-mono" type="number" min={1} max={5000} value={count} onChange={(ev) => setCount(ev.target.value)} />
        </Field>
        <Field label={t('From flow')}>
          <input className="nw-mono" readOnly value={p?.from ?? ''} />
        </Field>
      </div>
      <div className="nw-prev">
        <table>
          <thead>
            <tr>
              <th>{t('Flow')}</th>
              <th>
                <span className="nw-ab">
                  <NetDot net="a" />A
                </span>
              </th>
              <th>
                <span className="nw-ab">
                  <NetDot net="b" />B
                </span>
              </th>
              <th>Port</th>
            </tr>
          </thead>
          <tbody>
            {(p?.rows ?? []).map((r) => (
              <tr key={r.n}>
                <td className="nw-mono">{r.n}</td>
                <td className="nw-mono">{r.a}</td>
                <td className="nw-mono">{r.b}</td>
                <td className="nw-mono nw-t2">{r.port}</td>
              </tr>
            ))}
            {p && p.count > p.rows.length && !p.error && (
              <tr>
                <td colSpan={4} className="nw-muted">
                  + {p.count - p.rows.length}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
      {msg && <div className="nw-st nw-t2">{msg}</div>}
    </Modal>
  );
}

function EmitterDialog({ data, onClose, onDone }: { data: Mcast; onClose: () => void; onDone: (device: string) => void }) {
  const [device, setDevice] = useState(data.candidates[0]?.id ?? '');
  const [id, setId] = useState(String(data.freeId || ''));
  const add = async () => {
    if (!device) return;
    try {
      await api('POST', '/api/multicast/emitters', { device, id: Number(id) || 0 });
      onDone(device);
    } catch (err) {
      toast(friendly(err), 'error');
    }
  };
  return (
    <Modal
      title={t('New emitter')}
      onClose={onClose}
      onSubmit={() => void add()}
      footer={
        <>
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!device}>
            {t('Add')}
          </button>
        </>
      }
    >
      <div className="nw-row-pick">
        <Field label={t('Device')} group>
          <DevicePick value={device} items={data.candidates} onChange={setDevice} />
        </Field>
        <Field label="ID">
          <input className="nw-mono" value={id} inputMode="numeric" onChange={(ev) => setId(ev.target.value.replace(/\D/g, ''))} />
        </Field>
      </div>
    </Modal>
  );
}
