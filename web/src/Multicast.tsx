// La page Multicast : le plan d'adressage ST 2110 par émetteur (239.{E}{R}.{ID}.{F}, port =
// partie × 1000), une ligne par n° de flux (vidéo, audio, données côte à côte, chaque ligne
// nommée), l'ajout de flux liés ou séparés avec aperçu, un émetteur modifié (nom, ID, flux par
// norme) ou retiré du plan, l'export CSV et les écarts vus sur les switchs.
import { Fragment, useEffect, useRef, useState, type MouseEvent } from 'react';
import { Ellipsis, Radio } from 'lucide-react';
import { Dropdown, Empty, Field, Modal, Segmented, confirmDialog, openContextMenu, t, tn, toast, type MenuItem } from '@strata/ui';
import { api } from './api';
import { DevicePick } from './DevicePick';
import { friendly } from './errors';
import { DEFAULT_PART, ESSENCES, NORMS, byFlow, essence, lineName, perEssence } from './plan';
import { usePoll } from './poll';
import type { Deviation, Emitter, Mcast, Me, Preview, Problem, Row } from './types';
import { BottomTabs, Dot, NetDot, PART_NAME, download } from './ui';

type Tab = '' | '2' | '3' | '4' | 'x';

const ISSUE: Record<string, string> = {
  convention: 'Out of convention',
  network: 'Wrong network',
  pair: 'A and B differ',
  port: 'Wrong port',
  essence: 'Wrong essence',
};

const reservedText = (e: Emitter) => (e.reserved[1] > e.reserved[0] ? `${e.reserved[0]}–${e.reserved[1]}` : `${e.reserved[0]}`);

/** Ses flux par norme : « 2 × 20 · 4 × 30 ». */
function runsText(e: Emitter): string {
  const c = new Map<number, number>();
  for (const r of e.runs) c.set(r.part, (c.get(r.part) ?? 0) + r.count);
  return [...c].sort((a, b) => a[0] - b[0]).map(([p, n]) => `${n} × ${p}`).join(' · ') || '—';
}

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
  const [editing, setEditing] = useState<Emitter | null>(null);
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
  const drop = async (x: Emitter) => {
    const freed = x.reserved[1] > x.reserved[0] ? t('IDs {a}–{b} freed', { a: x.reserved[0], b: x.reserved[1] }) : t('ID {a} freed', { a: x.reserved[0] });
    const ok = await confirmDialog({
      title: t('Remove {name} from the plan?', { name: x.name }),
      message: `${t('{n} flows', { n: x.count })} · ${freed}`,
      confirm: t('Remove'),
      danger: true,
    });
    if (!ok) return;
    try {
      await api('DELETE', `/api/multicast/emitters/${encodeURIComponent(x.device)}`);
      if (sel === x.device) setSel(null);
      refresh();
    } catch (err) {
      toast(friendly(err), 'error');
    }
  };
  /** Le menu d'un émetteur : le modifier, le retirer du plan. */
  const menu = (x: Emitter): MenuItem[] => [
    { label: t('Edit'), onClick: () => setEditing(x) },
    { label: t('Remove from the plan'), danger: true, onClick: () => void drop(x) },
  ];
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
            <div
              key={x.device}
              className={`nw-eqi ${e?.device === x.device ? 'on' : ''}`}
              onClick={() => setSel(x.device)}
              onContextMenu={me.rights.manage ? (ev) => openContextMenu(ev, menu(x)) : undefined}
            >
              <span className="id">{reservedText(x).replace('–', '-')}</span>
              <b>
                {x.name}
                {x.gaps > 0 && <span className="nw-tag warn">{x.gaps}</span>}
              </b>
              <span className="s">{runsText(x)}</span>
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
              onMenu={(ev) => openContextMenu(ev, menu(e))}
              onCut={(part, from) => void run('/api/multicast/cut', { device: e.device, part, from })}
              onName={async (n, name) => {
                try {
                  await api('PUT', `/api/multicast/emitters/${encodeURIComponent(e.device)}/names`, { n, name });
                  refresh();
                } catch (err) {
                  toast(friendly(err), 'error');
                }
              }}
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
      {flow && e && (
        <FlowDialog
          e={e}
          onClose={() => setFlow(false)}
          onDone={() => {
            setFlow(false);
            refresh();
          }}
        />
      )}
      {editing && data && (
        <EmitterEdit
          e={editing}
          parts={data.parts}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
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

/** L'en-tête d'un plan : Flux, Nom, puis un groupe par essence (A et B). */
function PlanHead({ fams, counts }: { fams: number[]; counts?: Record<number, number> }) {
  return (
    <thead>
      <tr>
        <th rowSpan={2}>{t('Flow')}</th>
        <th rowSpan={2}>{t('Name')}</th>
        {fams.map((f) => (
          <th key={f} colSpan={2} className="nw-ess">
            {t(ESSENCES.find(([x]) => x === f)?.[1] ?? '')}
            {counts && <small className="nw-mono">{counts[f] || ''}</small>}
          </th>
        ))}
      </tr>
      <tr>
        {fams.map((f) => (
          <Fragment key={f}>
            <th className="nw-l">
              <span className="nw-ab">
                <NetDot net="a" />A
              </span>
            </th>
            <th>
              <span className="nw-ab">
                <NetDot net="b" />B
              </span>
            </th>
          </Fragment>
        ))}
      </tr>
    </thead>
  );
}

/** Les adresses A et B d'un flux ; une norme autre que celle par défaut en petit. */
function Pair({ f, part, a, b, title, seen }: { f: number; part: number; a: string; b: string; title?: string; seen?: boolean }) {
  return (
    <>
      <td className="nw-l nw-mono" title={title}>
        {a}
        {part !== DEFAULT_PART[f] && <small className="nw-pn">{part}</small>}
      </td>
      <td className="nw-mono" title={title}>
        {b}
        {seen && <Dot tone="ok" />}
      </td>
    </>
  );
}

/** Le détail discret d'un flux : sa norme, son port, qui l'utilise, s'il est vu. */
const rowTip = (r: Row) =>
  [`2110-${r.part} · ${t(PART_NAME[r.part] ?? '')}`, `Port ${r.port}`, r.usedBy.length ? `${t('Used by')} : ${r.usedBy.join(', ')}` : '', r.seen ? t('Seen') : '']
    .filter(Boolean)
    .join('\n');

/** Le nom d'une ligne, saisi en place : Entrée enregistre, Échap annule. */
function NameInput({ value, placeholder, onDone }: { value: string; placeholder: string; onDone: (v: string | null) => void }) {
  const [v, setV] = useState(value);
  const done = useRef(false);
  const end = (x: string | null) => {
    if (done.current) return;
    done.current = true;
    onDone(x);
  };
  return (
    <input
      className="nw-inl"
      value={v}
      placeholder={placeholder}
      autoFocus
      onFocus={(ev) => ev.currentTarget.select()}
      onChange={(ev) => setV(ev.target.value)}
      onClick={(ev) => ev.stopPropagation()}
      onKeyDown={(ev) => {
        if (ev.key === 'Enter') {
          ev.preventDefault();
          end(v.trim());
        } else if (ev.key === 'Escape') {
          ev.preventDefault();
          ev.stopPropagation();
          end(null);
        }
      }}
      onBlur={() => end(v.trim())}
    />
  );
}

function Plan({
  e,
  data,
  tab,
  manage,
  onFlow,
  onMenu,
  onCut,
  onName,
}: {
  e: Emitter;
  data: Mcast;
  tab: Tab;
  manage: boolean;
  onFlow: () => void;
  onMenu: (ev: MouseEvent) => void;
  onCut: (part: number, from: number) => void;
  onName: (n: number, name: string) => Promise<void>;
}) {
  const all = data.rows[e.device] ?? [];
  const counts = perEssence(all);
  // Les essences montrées : celle de l'onglet, sinon celles qui ont des flux.
  const has = ESSENCES.map(([f]) => f).filter((f) => counts[f]);
  const fams = tab ? [Number(tab)] : has.length ? has : ESSENCES.map(([f]) => f);
  const lines = byFlow(all, fams);
  const [more, setMore] = useState(false);
  const [edit, setEdit] = useState<number | null>(null);
  // Un nom enregistré, montré tout de suite (en attendant la prochaine lecture du plan).
  const [pending, setPending] = useState<Record<number, string>>({});
  useEffect(() => setMore(false), [e.device, tab]);
  useEffect(() => {
    setEdit(null);
    setPending({});
  }, [e.device]);
  useEffect(() => setPending({}), [data]);
  const shown = more ? lines : lines.slice(0, 100);
  const problems = data.problems;
  const dup = problems.filter((p) => p.kind === 'duplicate').length;
  const nameOf = (n: number) => pending[n] ?? e.names[n] ?? '';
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
          <>
            <button type="button" className="st-btn small primary" onClick={onFlow}>
              + {t('Flow')}
            </button>
            <button type="button" className="st-btn small" aria-label={t('Edit')} title={t('Edit')} onClick={onMenu}>
              <Ellipsis size={15} />
            </button>
          </>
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
        <table className="nw-plan">
          <PlanHead fams={fams} counts={counts} />
          <tbody>
            {shown.map((l) => (
              <tr
                key={l.n}
                onContextMenu={
                  manage
                    ? (ev) =>
                        openContextMenu(
                          ev,
                          fams
                            .filter((f) => l.cells[f])
                            .map((f) => ({
                              label: `${t(ESSENCES.find(([x]) => x === f)?.[1] ?? '')} · ${t('Remove from flow {n}', { n: l.n })}`,
                              danger: true,
                              onClick: () => onCut(l.cells[f].part, l.n),
                            })),
                        )
                    : undefined
                }
              >
                <td className="nw-mono nw-t2">{l.n}</td>
                <td className={`nw-fname ${manage ? 'edit' : ''}`} onClick={manage && edit !== l.n ? () => setEdit(l.n) : undefined}>
                  {edit === l.n ? (
                    <NameInput
                      value={nameOf(l.n)}
                      placeholder={`${t('Flow')} ${l.n}`}
                      onDone={(v) => {
                        setEdit(null);
                        if (v === null || v === nameOf(l.n)) return;
                        setPending({ ...pending, [l.n]: v });
                        void onName(l.n, v);
                      }}
                    />
                  ) : nameOf(l.n) ? (
                    nameOf(l.n)
                  ) : (
                    <span className="nw-muted">—</span>
                  )}
                </td>
                {fams.map((f) => {
                  const r = l.cells[f];
                  return r ? (
                    <Pair key={f} f={f} part={r.part} a={r.a} b={r.b} title={rowTip(r)} seen={r.seen} />
                  ) : (
                    <Fragment key={f}>
                      <td className="nw-l" />
                      <td />
                    </Fragment>
                  );
                })}
              </tr>
            ))}
            {lines.length > shown.length && (
              <tr onClick={() => setMore(true)}>
                <td colSpan={2 + fams.length * 2} className="nw-muted">
                  + {lines.length - shown.length}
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

/** Ajouter des flux à l'émetteur : liés (les essences choisies sous les mêmes numéros, à partir
 * du premier libre pour toutes) ou séparés (une essence, à la suite de ses flux). */
function FlowDialog({ e, onClose, onDone }: { e: Emitter; onClose: () => void; onDone: () => void }) {
  const [mode, setMode] = useState<'link' | 'sep'>('link');
  const [on, setOn] = useState<Record<number, boolean>>({ 2: true, 3: true, 4: true });
  const [norm, setNorm] = useState<Record<number, string>>({ 2: '20', 3: '30', 4: '40' });
  const [count, setCount] = useState('1');
  const [name, setName] = useState('');
  const fams = ESSENCES.map(([f]) => f).filter((f) => on[f]);
  const parts = fams.map((f) => Number(norm[f]));
  const n = Math.max(1, Math.min(5000, Number(count) || 1));
  const [p] = usePoll<Preview>(parts.length ? `/api/multicast/preview?device=${encodeURIComponent(e.device)}&parts=${parts.join(',')}&count=${n}` : null, 60_000);
  const [busy, setBusy] = useState(false);
  const blocked = !p || !parts.length || !!p.error || p.clash.length > 0;
  const pick = (f: number) => {
    if (mode === 'sep') setOn({ 2: f === 2, 3: f === 3, 4: f === 4 });
    else setOn({ ...on, [f]: !on[f] });
  };
  const switchMode = (m: 'link' | 'sep') => {
    setMode(m);
    if (m === 'link') setOn({ 2: true, 3: true, 4: true });
    else {
      const first = fams[0] ?? 3;
      setOn({ 2: first === 2, 3: first === 3, 4: first === 4 });
    }
  };
  const add = async () => {
    if (blocked || busy) return;
    setBusy(true);
    try {
      await api('POST', '/api/multicast/flows', { device: e.device, parts, count: n, name });
      onDone();
    } catch (err) {
      toast(friendly(err), 'error');
      setBusy(false);
    }
  };
  const msgs: [string, string][] = [];
  if (p?.error) msgs.push(['bad', t('ID {id} out of 1-254', { id: p.error.id })]);
  else if (p && p.clash.length) msgs.push(['bad', t('ID {id} already taken', { id: p.clash.join(', ') })]);
  else if (p && p.issues.length) msgs.push(['bad', p.issues.map((i) => t(ISSUE[i] ?? i)).join(' · ')]);
  if (p && !p.error && p.late && mode === 'link') msgs.push(['warn', t('Starts at flow {n}', { n: p.from })]);
  if (p && !p.error && p.reserve) msgs.push(['warn', t('Reserves IDs {a}–{b}', { a: p.reserve[0], b: p.reserve[1] })]);
  // L'aperçu, dans les essences demandées (une réponse d'avant peut en avoir d'autres).
  const pfams = fams.filter((f) => p?.rows[0]?.cells.some((c) => essence(c.part) === f) ?? false);
  return (
    <Modal
      wide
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
          <span className="nw-sp" />
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || blocked}>
            {t('Add')}
          </button>
        </>
      }
    >
      <div className="nw-row2">
        <Field label={t('Flow')} group>
          <Segmented
            value={mode}
            options={[
              { value: 'link', label: t('Linked') },
              { value: 'sep', label: t('Separate') },
            ]}
            onChange={switchMode}
          />
        </Field>
        <Field label={t('Count')}>
          <input className="nw-mono" type="number" min={1} max={5000} value={count} onChange={(ev) => setCount(ev.target.value)} />
        </Field>
      </div>
      <Field label={t('Name')}>
        <input value={name} onChange={(ev) => setName(ev.target.value)} placeholder="—" autoFocus />
      </Field>
      <div className="nw-chips">
        {ESSENCES.map(([f, label]) => (
          <div key={f} className={`nw-chip ${on[f] ? '' : 'off'}`} onClick={() => pick(f)}>
            <b>{t(label)}</b>
            <span onClick={(ev) => ev.stopPropagation()}>
              <Dropdown
                value={norm[f]}
                options={NORMS[f].map((x) => ({ value: String(x), label: `2110-${x} · ${t(PART_NAME[x] ?? '')}` }))}
                onChange={(v) => {
                  setNorm({ ...norm, [f]: v });
                  if (!on[f]) pick(f);
                }}
              />
            </span>
          </div>
        ))}
      </div>
      {pfams.length > 0 && p && (
        <div className="nw-prev">
          <table className="nw-plan">
            <PlanHead fams={pfams} />
            <tbody>
              {p.rows.map((r, k) => (
                <tr key={r.n}>
                  <td className="nw-mono nw-t2">{r.n}</td>
                  <td className="nw-t2">{lineName(name, p.count, k) || <span className="nw-muted">—</span>}</td>
                  {pfams.map((f) => {
                    const c = r.cells.find((x) => essence(x.part) === f);
                    return c ? (
                      <Pair key={f} f={f} part={c.part} a={c.a} b={c.b} />
                    ) : (
                      <Fragment key={f}>
                        <td className="nw-l" />
                        <td />
                      </Fragment>
                    );
                  })}
                </tr>
              ))}
              {p.count > p.rows.length && !p.error && (
                <tr>
                  <td colSpan={2 + pfams.length * 2} className="nw-muted">
                    + {p.count - p.rows.length}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      )}
      {msgs.length > 0 && (
        <div className="nw-msgs">
          {msgs.map(([tone, m]) => (
            <span key={m} className="nw-st nw-t2">
              <Dot tone={tone} />
              {m}
            </span>
          ))}
        </div>
      )}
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
          <DevicePick value={device} items={data.candidates} onChange={setDevice} empty={t('No device')} autoFocus />
        </Field>
        <Field label="ID">
          <input className="nw-mono" value={id} inputMode="numeric" onChange={(ev) => setId(ev.target.value.replace(/\D/g, ''))} />
        </Field>
      </div>
    </Modal>
  );
}

/** Modifier un émetteur : son nom, son ID (ses adresses suivent), ses flux par norme. Un ID changé
 * ou des flux retirés : confirmation avec le nombre de flux touchés. */
function EmitterEdit({ e, parts, onClose, onDone }: { e: Emitter; parts: number[]; onClose: () => void; onDone: () => void }) {
  const [name, setName] = useState(e.label);
  const [id, setId] = useState(String(e.id));
  const [counts, setCounts] = useState<Record<number, string>>(() => {
    const c: Record<number, string> = {};
    for (const p of parts) c[p] = String(e.runs.filter((r) => r.part === p).reduce((n, r) => n + r.count, 0));
    return c;
  });
  const [busy, setBusy] = useState(false);
  const save = async () => {
    const body = { name, id: Number(id) || 0, counts: Object.fromEntries(parts.map((p) => [p, Math.max(0, Math.min(5000, Number(counts[p]) || 0))])) };
    const path = `/api/multicast/emitters/${encodeURIComponent(e.device)}`;
    setBusy(true);
    try {
      const dry = await api<{ moved: number; removed: number }>('PUT', path, { ...body, dry: true });
      const lines = [dry.moved ? t('{n} flows change address', { n: dry.moved }) : '', dry.removed ? t('{n} flows removed', { n: dry.removed }) : ''].filter(Boolean);
      if (lines.length && !(await confirmDialog({ title: t('Change the plan?'), message: lines.join(' · '), confirm: t('Save'), danger: dry.removed > 0 }))) {
        setBusy(false);
        return;
      }
      await api('PUT', path, body);
      onDone();
    } catch (err) {
      toast(friendly(err), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      title={e.name}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <span className="nw-sp" />
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy}>
            {t('Save')}
          </button>
        </>
      }
    >
      <div className="nw-row-pick">
        <Field label={t('Name')}>
          <input value={name} onChange={(ev) => setName(ev.target.value)} placeholder={e.name} autoFocus />
        </Field>
        <Field label="ID">
          <input className="nw-mono" value={id} inputMode="numeric" onChange={(ev) => setId(ev.target.value.replace(/\D/g, ''))} />
        </Field>
      </div>
      <div className="nw-parts">
        {parts.map((p) => (
          <label key={p} className="nw-part">
            <span>
              <span className="nw-tag">2110-{p}</span> <span className="nw-t2">{t(PART_NAME[p] ?? '')}</span>
            </span>
            <input className="nw-mono" type="number" min={0} max={5000} value={counts[p] ?? '0'} onChange={(ev) => setCounts({ ...counts, [p]: ev.target.value })} />
          </label>
        ))}
      </div>
    </Modal>
  );
}
