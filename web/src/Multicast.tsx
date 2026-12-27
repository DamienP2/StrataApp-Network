// La page Multicast : le plan d'adressage ST 2110 par émetteur, flux par flux comme dans le Core
// (une vidéo, Audio 1, Audio 2, l'ANC), chaque essence avec ses adresses A et B et son port
// (`239.21.23.1:20000`), selon la convention tenue par Network (montrée ici, réglée dans ses
// réglages, dans le Core : Réglages › Network › Convention multicast ; le Core la suit) ; une
// adresse ou un port se saisit en place, « Convention » les remet.
// Ajouter, renommer, supprimer un flux ; un émetteur modifié (nom, ID) ou retiré du plan ; l'export
// CSV et les écarts vus sur les switchs. L'émetteur du Core montre ses flux envoyés, en lecture
// seule (signalé : un cadenas, le lien vers le Core), et n'est pas choisi d'office. Le tableau a des
// colonnes de largeur fixe (un texte trop long : « … », en entier en infobulle). « + Équipement »
// fait émetteur un équipement vu, ou un nouveau, pas encore vu sur le réseau.
import { useEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import { Ellipsis, Lock, Pencil, Radio, RotateCcw, Settings } from 'lucide-react';
import { Dropdown, Empty, Field, Modal, Segmented, confirmDialog, openContextMenu, t, tn, toast, type MenuItem } from '@strata/ui';
import { api } from './api';
import { DevicePick } from './DevicePick';
import { friendly } from './errors';
import { ESS_KEYS, ESS_LABEL, NORMS, editable, essOf, handOf, lineName, mcastOk, pattern, portIn, shownEmitter, type EssKey, type HandField } from './plan';
import { usePoll } from './poll';
import type { Deviation, Emitter, Ess, Flow, Mcast, Me, Preview, Problem } from './types';
import { BottomTabs, Dot, NetDot, PART_NAME, download, kindOptions } from './ui';

type Tab = '' | 'video' | 'audio' | 'anc' | 'x';

/** Les essences montrées par onglet. */
const KEYS: Record<Exclude<Tab, 'x'>, readonly EssKey[]> = { '': ESS_KEYS, video: ['video'], audio: ['audio1', 'audio2'], anc: ['anc'] };
/** La norme par défaut de chaque essence (une autre est marquée dans sa case). */
const DEF: Record<EssKey, number> = { video: 20, audio1: 30, audio2: 30, anc: 40 };

const reservedText = (e: Emitter) => (e.reserved[1] > e.reserved[0] ? `${e.reserved[0]}–${e.reserved[1]}` : `${e.reserved[0]}`);

/** Les essences saisies à la main d'un flux. */
const handCount = (f: Flow) => ESS_KEYS.filter((k) => handOf(essOf(f, k) ?? {}).length > 0).length;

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
  const [essFlow, setEssFlow] = useState<Flow | null>(null);
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<Emitter | null>(null);
  const emitters = data?.emitters ?? [];
  // D'office, le premier émetteur modifiable (celui du Core est en lecture seule).
  const e = shownEmitter(emitters, sel);
  const devs = data?.deviations ?? [];
  const call = async (method: string, path: string, body?: unknown) => {
    try {
      await api(method, path, body);
      refresh();
      return true;
    } catch (err) {
      toast(friendly(err), 'error');
      return false;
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
    if (await call('DELETE', `/api/multicast/emitters/${encodeURIComponent(x.device)}`)) {
      if (sel === x.device) setSel(null);
    }
  };
  /** Le menu d'un émetteur : le modifier, le retirer du plan. */
  const menu = (x: Emitter): MenuItem[] => [
    { label: t('Edit'), onClick: () => setEditing(x) },
    { label: t('Remove from the plan'), danger: true, onClick: () => void drop(x) },
  ];
  const flowPath = (x: Emitter, n: number) => `/api/multicast/emitters/${encodeURIComponent(x.device)}/flows/${n}`;
  return (
    <section className="nw-page side">
      <div className="nw-split" style={{ gridTemplateColumns: '260px 1fr' }}>
        <div className="nw-list">
          <div className="nw-listh">
            <b>{t('EMITTERS')}</b>
            <span className="nw-sp" />
            {me.rights.multicast && (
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
              onContextMenu={me.rights.multicast && !x.core ? (ev) => openContextMenu(ev, menu(x)) : undefined}
            >
              <span className="id">{reservedText(x).replace('–', '-')}</span>
              <b title={x.name}>
                <span className="nw-ell">{x.name}</span>
                {x.core && <Lock size={11} className="nw-lock" aria-label="Core" />}
              </b>
              <span className="s">{t('{n} flows', { n: x.flows.length })}</span>
            </div>
          ))}
        </div>
        <div className="nw-col">
          <div className="nw-right">
            {tab === 'x' ? (
              <Gaps devs={devs} manage={me.rights.multicast} onFix={(fixes) => void call('POST', '/api/multicast/fix', { fixes })} />
            ) : !e ? (
              data && <Empty icon={Radio} text={t('No emitter')} />
            ) : (
              <Plan
                e={e}
                data={data!}
                tab={tab}
                rights={me.rights}
                admin={me.user.admin}
                manage={editable(e, me.rights.multicast)}
                core={me.cockpit ?? ''}
                onFlow={() => setFlow(true)}
                onMenu={(ev) => openContextMenu(ev, menu(e))}
                onName={(n, name) => call('PUT', flowPath(e, n), { name }).then(() => undefined)}
                onAddr={(n, k, field, v) => {
                  if (field === 'port') {
                    const p = portIn(v);
                    if (p === null) {
                      toast(`${t('Bad port')} ${v}`, 'error');
                      return Promise.resolve(false);
                    }
                    return call('PUT', `${flowPath(e, n)}/${k}`, { port: p });
                  }
                  if (v.trim() && !mcastOk(v)) {
                    toast(`${t('Bad address')} ${v}`, 'error');
                    return Promise.resolve(false);
                  }
                  return call('PUT', `${flowPath(e, n)}/${k}`, { [field]: v.trim() });
                }}
                onConvention={async (f) => {
                  const n = f ? handCount(f) : e.flows.reduce((s, x) => s + handCount(x), 0);
                  const ok = await confirmDialog({
                    title: f ? t('Flow {n} back to the convention?', { n: f.name ? `${f.n} · ${f.name}` : f.n }) : t('Back to the convention?'),
                    message: tn(n, '{n} essence set by hand', '{n} essences set by hand'),
                    confirm: t('Convention'),
                  });
                  if (ok) await call('POST', `/api/multicast/emitters/${encodeURIComponent(e.device)}/convention`, f ? { n: f.n } : {});
                }}
                onDelete={async (f) => {
                  const ok = await confirmDialog({
                    title: t('Delete flow {n}?', { n: f.name ? `${f.n} · ${f.name}` : f.n }),
                    confirm: t('Delete'),
                    danger: true,
                  });
                  if (ok) await call('DELETE', flowPath(e, f.n));
                }}
                onEss={setEssFlow}
              />
            )}
          </div>
          <BottomTabs<Tab>
            value={tab}
            onChange={setTab}
            tabs={[
              { value: '', label: t('All') },
              { value: 'video', label: t('Video') },
              { value: 'audio', label: t('Audio') },
              { value: 'anc', label: 'ANC' },
              { value: 'x', label: t('Gaps'), count: devs.length || undefined },
            ]}
          />
        </div>
      </div>
      {flow && e && data && (
        <FlowDialog
          e={e}
          onClose={() => setFlow(false)}
          onDone={() => {
            setFlow(false);
            refresh();
          }}
        />
      )}
      {essFlow && e && (
        <EssDialog
          e={e}
          f={essFlow}
          onClose={() => setEssFlow(null)}
          onDone={() => {
            setEssFlow(null);
            refresh();
          }}
        />
      )}
      {editing && data && (
        <EmitterEdit
          e={editing}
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
          canNew={me.rights.manage}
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

/** Les largeurs des colonnes d'un plan (px), quel que soit le contenu : N°, nom étroit (« … », en
 * entier en infobulle) et menu fixes ; les essences (A au-dessus de B) se partagent le reste de la
 * largeur, au moins `ess` chacune : le plan complet tient sans défilement à 1280 px, ou à côté
 * d'un panneau de 700 px. */
const W = { n: 60, name: 110, ess: 164, act: 36 };
const planWidth = (keys: readonly EssKey[], menu?: boolean) => W.n + W.name + keys.length * W.ess + (menu ? W.act : 0);

function PlanCols({ keys, menu }: { keys: readonly EssKey[]; menu?: boolean }) {
  return (
    <colgroup>
      <col style={{ width: W.n }} />
      <col style={{ width: W.name }} />
      {keys.map((k) => (
        <col key={k} />
      ))}
      {menu && <col style={{ width: W.act }} />}
    </colgroup>
  );
}

/** L'en-tête d'un plan : N°, Nom, puis une colonne par essence. */
function PlanHead({ keys, menu }: { keys: readonly EssKey[]; menu?: boolean }) {
  return (
    <thead>
      <tr>
        <th>{t('Flow')}</th>
        <th>{t('Name')}</th>
        {keys.map((k) => (
          <th key={k} className="nw-ess nw-l">
            {t(ESS_LABEL[k])}
          </th>
        ))}
        {menu && <th className="nw-act" />}
      </tr>
    </thead>
  );
}

/** Le détail discret d'une essence : sa norme, ses adresses et son port, qui l'utilise, si elle
 * est vue. */
const essTip = (r: Ess) =>
  [
    `2110-${r.part} · ${t(PART_NAME[r.part] ?? '')}`,
    `A ${r.a ?? '—'}:${r.port}`,
    `B ${r.b ?? '—'}:${r.port}`,
    r.usedBy.length ? `${t('Used by')} : ${r.usedBy.join(', ')}` : '',
    r.seen ? t('Seen') : '',
    r.manual ? t('Set by hand') : '',
  ]
    .filter(Boolean)
    .join('\n');

/** Une valeur saisie en place (clic ; Entrée ou la sortie enregistre, Échap annule), montrée
 * tout de suite en attendant la prochaine lecture du plan. */
function Ed({ value, cls, onSave }: { value: string; cls: string; onSave?: (v: string) => Promise<boolean> }) {
  const [open, setOpen] = useState(false);
  const [pend, setPend] = useState<string | null>(null);
  useEffect(() => setPend(null), [value]);
  const v = pend ?? value;
  if (open)
    return (
      <NameInput
        className={`nw-inl ${cls}`}
        value={v}
        placeholder="—"
        onDone={(x) => {
          setOpen(false);
          if (x === null || x === v || !onSave) return;
          setPend(x);
          void onSave(x).then((ok) => !ok && setPend(null));
        }}
      />
    );
  return (
    <span className={onSave ? 'nw-ed' : undefined} onClick={onSave ? () => setOpen(true) : undefined}>
      {v || '—'}
    </span>
  );
}

/** Une essence : l'adresse A et son port (`239.21.23.1:20000`) au-dessus de l'adresse B ; une
 * norme autre que celle par défaut en petit. Avec `onSave`, chaque adresse et le port se
 * saisissent en place (vide : selon la convention). */
function Pair({ k, r, onSave }: { k: EssKey; r: Ess | null; onSave?: (field: HandField, v: string) => Promise<boolean> }) {
  if (!r) return <td className="nw-l" />;
  const hand = handOf(r);
  const sv = (f: HandField) => (onSave ? (v: string) => onSave(f, v) : undefined);
  return (
    <td className="nw-l nw-mono nw-stack" title={essTip(r)}>
      <div>
        <NetDot net="a" />
        <Ed value={r.a ?? ''} cls="nw-ipin" onSave={sv('a')} />
        <span className="nw-port">
          :<Ed value={String(r.port)} cls="nw-portin" onSave={sv('port')} />
        </span>
        {r.part !== DEF[k] && <small className="nw-pn">{r.part}</small>}
        {hand.length > 0 && <Pencil size={10} className="nw-manual" aria-label={t('Set by hand')} />}
      </div>
      <div>
        <NetDot net="b" />
        <Ed value={r.b ?? ''} cls="nw-ipin" onSave={sv('b')} />
        {r.seen && <Dot tone="ok" />}
      </div>
    </td>
  );
}

function Plan({
  e,
  data,
  tab,
  rights,
  admin,
  manage,
  core,
  onFlow,
  onMenu,
  onName,
  onAddr,
  onConvention,
  onDelete,
  onEss,
}: {
  e: Emitter;
  data: Mcast;
  tab: Exclude<Tab, 'x'>;
  rights: Me['rights'];
  admin: boolean;
  manage: boolean;
  /** L'adresse du Core (sa page de convention). */
  core: string;
  onFlow: () => void;
  onMenu: (ev: MouseEvent) => void;
  onName: (n: number, name: string) => Promise<void>;
  onAddr: (n: number, k: EssKey, field: HandField, v: string) => Promise<boolean>;
  /** Remettre selon la convention un flux, ou tous (null). */
  onConvention: (f: Flow | null) => void;
  onDelete: (f: Flow) => void;
  onEss: (f: Flow) => void;
}) {
  const keys = KEYS[tab];
  const [edit, setEdit] = useState<number | null>(null);
  // Un nom enregistré, montré tout de suite (en attendant la prochaine lecture du plan).
  const [pending, setPending] = useState<Record<number, string>>({});
  useEffect(() => {
    setEdit(null);
    setPending({});
  }, [e.device]);
  useEffect(() => setPending({}), [data]);
  const problems = data.problems;
  const dup = problems.filter((p) => p.kind === 'duplicate').length;
  const nameOf = (f: Flow) => pending[f.n] ?? f.name;
  const extras = e.extras.filter((x): x is Ess => !!x);
  const rowMenu = (f: Flow): MenuItem[] => [
    { label: t('Rename'), onClick: () => setEdit(f.n) },
    { label: t('Essences'), onClick: () => onEss(f) },
    ...(handCount(f) ? [{ label: t('To the convention'), onClick: () => onConvention(f) }] : []),
    { label: t('Delete'), danger: true, onClick: () => onDelete(f) },
  ];
  const hands = manage && e.flows.some((f) => handCount(f) > 0);
  const cols = 2 + keys.length + (manage ? 1 : 0);
  return (
    <>
      <div className="nw-swh nw-under">
        <h2>{e.name}</h2>
        <span className="nw-tag nw-mono">ID {reservedText(e)}</span>
        {e.core && (
          <a className="nw-tag nw-coretag" href={`${core}/reglages/flux`} target="_blank" rel="noopener noreferrer" title={t('Set in the Core')}>
            <Lock size={10} />
            Core ↗
          </a>
        )}
        <span className="nw-muted">{t('{n} flows', { n: e.flows.length })}</span>
        <span className="nw-sp" />
        {rights.export && (
          <button type="button" className="st-btn small" onClick={() => download('/api/multicast/plan.csv')}>
            {t('Export CSV')}
          </button>
        )}
        {hands && (
          <button type="button" className="st-btn small" onClick={() => onConvention(null)}>
            <RotateCcw size={13} />
            {t('Convention')}
          </button>
        )}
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
        <span className="nw-sp" />
        <span className="nw-mono nw-muted">{data.pattern || pattern(data.convention)}</span>
        {/* Les réglages du Core sont aux administrateurs : les autres ouvrent la même page, seule. */}
        {rights.convention && (
          <a className="nw-corelink" href={admin ? `${core}/reglages/applis/network/convention` : '/?p=cv&embed=1'} target="_blank" rel="noopener noreferrer" title={t('Multicast convention')}>
            <Settings size={13} />
          </a>
        )}
      </div>
      <div className="nw-card nw-full">
        <table className="nw-plan nw-fixed" style={{ minWidth: planWidth(keys, manage) }}>
          <PlanCols keys={keys} menu={manage} />
          <PlanHead keys={keys} menu={manage} />
          <tbody>
            {e.flows.map((f) => (
              <tr key={f.n} onContextMenu={manage ? (ev) => openContextMenu(ev, rowMenu(f)) : undefined}>
                <td className="nw-mono nw-t2">{f.n}</td>
                <td className={`nw-fname ${manage ? 'edit' : ''}`} title={edit === f.n ? undefined : nameOf(f) || undefined} onClick={manage && edit !== f.n ? () => setEdit(f.n) : undefined}>
                  {edit === f.n ? (
                    <NameInput
                      value={nameOf(f)}
                      placeholder={`${t('Flow')} ${f.n}`}
                      onDone={(v) => {
                        setEdit(null);
                        if (v === null || v === nameOf(f)) return;
                        setPending({ ...pending, [f.n]: v });
                        void onName(f.n, v);
                      }}
                    />
                  ) : nameOf(f) ? (
                    nameOf(f)
                  ) : (
                    <span className="nw-muted">—</span>
                  )}
                </td>
                {keys.map((k) => (
                  <Pair key={k} k={k} r={essOf(f, k)} onSave={manage ? (field, v) => onAddr(f.n, k, field, v) : undefined} />
                ))}
                {manage && (
                  <td className="nw-act">
                    <button
                      type="button"
                      className="nw-reset"
                      aria-label={t('Edit')}
                      onClick={(ev) => {
                        ev.stopPropagation();
                        openContextMenu(ev, rowMenu(f));
                      }}
                    >
                      <Ellipsis size={14} />
                    </button>
                  </td>
                )}
              </tr>
            ))}
            {e.flows.length === 0 && (
              <tr className="nw-still">
                <td colSpan={cols} className="nw-muted">
                  {manage ? (
                    <button type="button" className="st-btn small" onClick={onFlow}>
                      + {t('Flow')}
                    </button>
                  ) : (
                    '—'
                  )}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
      {(tab === '' || tab === 'anc') && extras.length > 0 && (
        <div className="nw-card">
          <table className="nw-plan">
            <thead>
              <tr>
                <th>{t('Data')}</th>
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
              </tr>
            </thead>
            <tbody>
              {extras.map((x) => (
                <tr key={`${x.part}-${x.f}`} className="nw-still">
                  <td className="nw-mono nw-t2">2110-{x.part}</td>
                  <td className="nw-l nw-mono" title={essTip(x)}>
                    {x.a}
                    <span className="nw-port">:{x.port}</span>
                  </td>
                  <td className="nw-mono" title={essTip(x)}>
                    {x.b}
                    <span className="nw-port">:{x.port}</span>
                    {x.seen && <Dot tone="ok" />}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}

/** Les essences choisies d'un flux : la vidéo, les deux audios (avec leur norme), l'ANC. */
interface EssSel {
  v: boolean;
  video: string;
  a: boolean;
  audio: string;
  anc: boolean;
}

/** Ce qu'attend le serveur : la norme de la vidéo et des audios (0 : sans), l'ANC. */
const essBody = (s: EssSel) => ({ video: s.v ? Number(s.video) : 0, audio: s.a ? Number(s.audio) : 0, anc: s.anc });
const essAny = (s: EssSel) => s.v || s.a || s.anc;
/** Les colonnes des essences choisies. */
const essKeys = (s: EssSel) => ESS_KEYS.filter((k) => (k === 'video' ? s.v : k === 'anc' ? s.anc : s.a));
/** Les essences d'un flux existant. */
const essSelOf = (f: Flow): EssSel => ({
  v: !!f.video,
  video: String(f.video?.part ?? 20),
  a: !!(f.audio[0] ?? f.audio[1]),
  audio: String((f.audio[0] ?? f.audio[1])?.part ?? 30),
  anc: !!f.anc,
});

/** Choisir les essences : Vidéo, Audio 1 + 2 et ANC, chacune cochée ou non (au moins une). */
function EssPick({ s, onChange }: { s: EssSel; onChange: (s: EssSel) => void }) {
  const norm = (k: number) => NORMS[k].map((x) => ({ value: String(x), label: `2110-${x} · ${t(PART_NAME[x] ?? '')}` }));
  const chip = (on: boolean, label: string, flip: (on: boolean) => void, pick?: ReactNode) => (
    <div className={`nw-chip ${on ? '' : 'off'}`}>
      <label className="nw-chiph">
        <input type="checkbox" className="nw-tick" checked={on} onChange={(ev) => flip(ev.target.checked)} />
        <b>{label}</b>
      </label>
      {pick}
    </div>
  );
  return (
    <div className="nw-chips three">
      {chip(s.v, t('Video'), (v) => onChange({ ...s, v }), <Dropdown value={s.video} options={norm(2)} onChange={(video) => onChange({ ...s, video })} disabled={!s.v} />)}
      {chip(s.a, `${t('Audio')} 1 + 2`, (a) => onChange({ ...s, a }), <Dropdown value={s.audio} options={norm(3)} onChange={(audio) => onChange({ ...s, audio })} disabled={!s.a} />)}
      {chip(s.anc, 'ANC', (anc) => onChange({ ...s, anc }))}
    </div>
  );
}

/** Changer les essences d'un flux (celles retirées perdent leurs saisies à la main). */
function EssDialog({ e, f, onClose, onDone }: { e: Emitter; f: Flow; onClose: () => void; onDone: () => void }) {
  const [s, setS] = useState(() => essSelOf(f));
  const [busy, setBusy] = useState(false);
  const b = essBody(s);
  const same = JSON.stringify(b) === JSON.stringify(essBody(essSelOf(f)));
  const save = async () => {
    if (busy || same || !essAny(s)) return;
    setBusy(true);
    try {
      await api('PUT', `/api/multicast/emitters/${encodeURIComponent(e.device)}/flows/${f.n}`, { ess: [b.video, b.audio, b.anc] });
      onDone();
    } catch (err) {
      toast(friendly(err), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      title={
        <span className="nw-mh">
          <span>{f.name || `${t('Flow')} ${f.n}`}</span>
          <span className="nw-tag nw-mono">{e.name}</span>
        </span>
      }
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <span className="nw-sp" />
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={busy || same || !essAny(s)}>
            {t('Save')}
          </button>
        </>
      }
    >
      <EssPick s={s} onChange={setS} />
    </Modal>
  );
}

/** Ajouter des flux à l'émetteur, avec les essences choisies, aux premiers numéros libres ;
 * l'aperçu de leurs adresses. */
function FlowDialog({ e, onClose, onDone }: { e: Emitter; onClose: () => void; onDone: () => void }) {
  const [s, setS] = useState<EssSel>({ v: true, video: '20', a: true, audio: '30', anc: true });
  const [count, setCount] = useState('1');
  const [name, setName] = useState('');
  const n = Math.max(1, Math.min(500, Number(count) || 1));
  const b = essBody(s);
  const q = `device=${encodeURIComponent(e.device)}&count=${n}&video=${b.video}&audio=${b.audio}&anc=${b.anc}`;
  const [p] = usePoll<Preview>(essAny(s) ? `/api/multicast/preview?${q}` : null, 60_000);
  const [busy, setBusy] = useState(false);
  const blocked = !essAny(s) || !p || !!p.error || p.clash.length > 0;
  const add = async () => {
    if (blocked || busy) return;
    setBusy(true);
    try {
      await api('POST', '/api/multicast/flows', { device: e.device, count: n, ...b, name });
      onDone();
    } catch (err) {
      toast(friendly(err), 'error');
      setBusy(false);
    }
  };
  const msgs: [string, string][] = [];
  if (p?.error) msgs.push(['bad', t('ID {id} out of 1-254', { id: p.error.id })]);
  else if (p && p.clash.length) msgs.push(['bad', t('ID {id} already taken', { id: p.clash.join(', ') })]);
  if (p && !p.error && p.reserve) msgs.push(['warn', t('Reserves IDs {a}–{b}', { a: p.reserve[0], b: p.reserve[1] })]);
  const keys = essKeys(s);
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
      <div className="nw-row-pick">
        <Field label={t('Name')}>
          <input value={name} onChange={(ev) => setName(ev.target.value)} placeholder="—" autoFocus />
        </Field>
        <Field label={t('Count')}>
          <input className="nw-mono" type="number" min={1} max={500} value={count} onChange={(ev) => setCount(ev.target.value)} />
        </Field>
      </div>
      <EssPick s={s} onChange={setS} />
      {essAny(s) && p && p.flows.length > 0 && (
        <div className="nw-prev">
          <table className="nw-plan nw-fixed" style={{ minWidth: planWidth(keys) }}>
            <PlanCols keys={keys} />
            <PlanHead keys={keys} />
            <tbody>
              {p.flows.map((f, k) => (
                <tr key={f.n}>
                  <td className="nw-mono nw-t2">{f.n}</td>
                  <td className="nw-t2">{lineName(name, p.count, k) || <span className="nw-muted">—</span>}</td>
                  {keys.map((x) => (
                    <Pair key={x} k={x} r={essOf(f, x)} />
                  ))}
                </tr>
              ))}
              {p.count > p.flows.length && !p.error && (
                <tr>
                  <td colSpan={2 + keys.length} className="nw-muted">
                    + {p.count - p.flows.length}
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

/** Modifier un émetteur : son nom, son ID (ses adresses suivent, avec confirmation). */
function EmitterEdit({ e, onClose, onDone }: { e: Emitter; onClose: () => void; onDone: () => void }) {
  const [name, setName] = useState(e.label);
  const [id, setId] = useState(String(e.id));
  const [busy, setBusy] = useState(false);
  const save = async () => {
    const body = { name, id: Number(id) || 0 };
    const path = `/api/multicast/emitters/${encodeURIComponent(e.device)}`;
    setBusy(true);
    try {
      const dry = await api<{ moved: number }>('PUT', path, { ...body, dry: true });
      if (dry.moved && !(await confirmDialog({ title: t('Change the plan?'), message: t('{n} flows change address', { n: dry.moved }), confirm: t('Save') }))) {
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
    </Modal>
  );
}

/** Un texte saisi en place (un nom, une adresse, un port) : Entrée enregistre, Échap annule. */
function NameInput({ value, placeholder, className = 'nw-inl', onDone }: { value: string; placeholder: string; className?: string; onDone: (v: string | null) => void }) {
  const [v, setV] = useState(value);
  const done = useRef(false);
  const end = (x: string | null) => {
    if (done.current) return;
    done.current = true;
    onDone(x);
  };
  return (
    <input
      className={className}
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

/** Un émetteur : un équipement vu (marqué ST 2110, sans ID), ou un nouveau, pas encore vu sur le
 * réseau (son nom, son type, son IP s'il en a une) ; `canNew` : le droit d'ajouter l'équipement. */
function EmitterDialog({ data, canNew, onClose, onDone }: { data: Mcast; canNew: boolean; onClose: () => void; onDone: (device: string) => void }) {
  const [fresh, setFresh] = useState(canNew && data.candidates.length === 0);
  const [device, setDevice] = useState(data.candidates[0]?.id ?? '');
  const [id, setId] = useState(String(data.freeId || ''));
  const [name, setName] = useState('');
  const [kind, setKind] = useState('cam');
  const [ip, setIp] = useState('');
  const [busy, setBusy] = useState(false);
  const ok = fresh ? !!name.trim() : !!device;
  const add = async () => {
    if (!ok || busy) return;
    setBusy(true);
    try {
      if (fresh) {
        const addrs = ip.trim() ? [{ want: ip.trim(), mode: 'auto', reserve: false }] : [];
        const r = await api<{ id: string }>('POST', '/api/devices', { name: name.trim(), kind, st2110: true, id2110: Number(id) || 0, addrs });
        onDone(r.id);
      } else {
        await api('POST', '/api/multicast/emitters', { device, id: Number(id) || 0 });
        onDone(device);
      }
    } catch (err) {
      toast(friendly(err), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t('New emitter')}
      onClose={onClose}
      onSubmit={() => void add()}
      footer={
        <>
          <span className="nw-sp" />
          <button type="button" className="st-btn" onClick={onClose}>
            {t('Cancel')}
          </button>
          <button type="submit" className="st-btn primary" disabled={!ok || busy}>
            {t('Add')}
          </button>
        </>
      }
    >
      <Segmented
        value={fresh ? 'new' : 'seen'}
        options={[
          { value: 'seen', label: t('Seen on the network') },
          ...(canNew ? [{ value: 'new', label: t('New device') }] : []),
        ]}
        onChange={(v) => setFresh(v === 'new')}
      />
      {fresh ? (
        <>
          <div className="nw-row-pick">
            <Field label={t('Name')}>
              <input value={name} onChange={(ev) => setName(ev.target.value)} placeholder="CAM 5" autoFocus />
            </Field>
            <Field label={t('Type')} group>
              <Dropdown value={kind} options={kindOptions()} onChange={setKind} />
            </Field>
          </div>
          <div className="nw-row-pick">
            <Field label="IP">
              <input className="nw-mono" value={ip} onChange={(ev) => setIp(ev.target.value)} placeholder="—" />
            </Field>
            <Field label="ID">
              <input className="nw-mono" value={id} inputMode="numeric" onChange={(ev) => setId(ev.target.value.replace(/\D/g, ''))} />
            </Field>
          </div>
        </>
      ) : (
        <div className="nw-row-pick">
          <Field label={t('Device')} group>
            <DevicePick value={device} items={data.candidates} onChange={setDevice} empty={t('No device')} autoFocus />
          </Field>
          <Field label="ID">
            <input className="nw-mono" value={id} inputMode="numeric" onChange={(ev) => setId(ev.target.value.replace(/\D/g, ''))} />
          </Field>
        </div>
      )}
    </Modal>
  );
}
