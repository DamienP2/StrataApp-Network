// La page Équipements : ce que le scan voit sur les réseaux du serveur (gestion, média A, média B),
// les équipements déclarés à la main, le plan des IP fixes, ses écarts et ses conflits. Les colonnes
// se déplacent (glisser l'en-tête) et se trient (clic) ; l'ordre et le tri sont gardés par personne.
import { useEffect, useMemo, useState, type DragEvent, type ReactNode } from 'react';
import { ArrowDown, ArrowUp, Download, Pin, RefreshCw, RotateCcw } from 'lucide-react';
import { Dropdown, Field, Modal, Segmented, confirmDialog, openContextMenu, t, tc, toast } from '@strata/ui';
import { api } from './api';
import { friendly } from './errors';
import { usePoll } from './poll';
import { usePref } from './prefs';
import { fixOrder, ipNum, move, sortBy, type SortKey } from './sort';
import type { Device, Devices as DevicesT, Me, Mode, NameSrc, Net, NetInfo } from './types';
import { BottomTabs, Dot, KINDS, KindIcon, Kpi, NETS, NetDot, ago, clock, download, kindName, netName } from './ui';

type Filter = '' | '2110' | 'other' | 'new' | 'nofix' | 'dhcp' | 'conf' | 'off';

function keep(d: Device, f: Filter): boolean {
  switch (f) {
    case '2110':
      return d.st2110;
    case 'other':
      return !d.st2110;
    case 'new':
      return !d.known;
    case 'nofix':
      return d.nofix;
    case 'dhcp':
      return d.dhcp;
    case 'conf':
      return d.conflict;
    case 'off':
      return !d.online;
    default:
      return true;
  }
}

/** Les colonnes, dans l'ordre par défaut : les adresses d'abord. */
type Col = Net | 'name' | 'type' | 'vendor' | 'mac' | 'id' | 'seen';
const COLS: readonly Col[] = ['g', 'a', 'b', 'name', 'type', 'vendor', 'mac', 'id', 'seen'];
interface Sort {
  col: Col;
  dir: 1 | -1;
}

const SRC: Record<NameSrc, string> = { lldp: 'LLDP', dns: 'DNS', mdns: 'mDNS', netbios: 'NetBIOS' };

/** Le nom montré : saisi à la main, sinon trouvé sur le réseau. */
const label = (d: Device) => d.name || d.auto?.name || '';
const shownIp = (d: Device, n: Net) => d.ifs[n]?.ip || d.ifs[n]?.want || '';

function sortKey(d: Device, c: Col): SortKey {
  switch (c) {
    case 'g':
    case 'a':
    case 'b':
      return ipNum(shownIp(d, c));
    case 'name':
      return label(d) || null;
    case 'type':
      return d.kind === 'q' ? null : kindName(d.kind);
    case 'vendor':
      return d.vendor || null;
    case 'mac':
      return d.mac || null;
    case 'id':
      return d.st2110 && d.id2110 ? d.id2110 : null;
    case 'seen':
      return d.seen || null;
  }
}

function colName(c: Col): string {
  switch (c) {
    case 'g':
    case 'a':
    case 'b':
      return netName(c);
    case 'name':
      return t('Name');
    case 'type':
      return t('Type');
    case 'vendor':
      return t('Vendor');
    case 'mac':
      return 'MAC';
    case 'id':
      return t('ID 2110');
    case 'seen':
      return t('Seen');
  }
}

/** Un badge choisi à la main (repère discret : l'épingle, « Manuel » en infobulle). */
function ModeTag({ mode }: { mode: Mode }) {
  return (
    <span className="nw-tag nw-forced" title={tc('badge', 'Manual')}>
      {mode === 'dhcp' ? 'DHCP' : t('Fixed')}
      <Pin size={9} />
    </span>
  );
}

function IpCell({ d, n }: { d: Device; n: Net }) {
  const i = d.ifs[n];
  const cell = d.cells[n];
  if (cell === 'absent') return <span className="nw-tag warn">{t('Absent')}</span>;
  const ip = shownIp(d, n);
  if (!ip) return <span className="nw-muted">—</span>;
  const forced = i && i.mode && i.mode !== 'auto' ? <ModeTag mode={i.mode} /> : null;
  if (cell === 'conflict')
    return (
      <>
        <span className="nw-mono nw-bad-text">{ip}</span> <span className="nw-tag bad">{t('Conflict')}</span> {forced}
      </>
    );
  if (cell === 'diff')
    return (
      <span title={`${t('Fixed IP')} ${i?.want}`}>
        <span className="nw-mono nw-t2">{ip}</span> <span className="nw-tag warn nw-mono">{i?.want}</span> {forced}
      </span>
    );
  if (cell === 'unset')
    return (
      <>
        <span className="nw-mono nw-t2">{ip}</span> <span className="nw-tag">{t('Not fixed')}</span>
      </>
    );
  if (cell === 'dhcp')
    return (
      <>
        <span className="nw-mono nw-t2">{ip}</span>{' '}
        {forced ?? (
          <span className="nw-tag" title={`DHCP snooping · ${d.dhcpBy[n] ?? ''}`}>
            DHCP
          </span>
        )}
      </>
    );
  return (
    <>
      <span className="nw-mono">{ip}</span> {forced}
    </>
  );
}

function NameCell({ d }: { d: Device }) {
  const auto = !d.name && d.auto;
  return (
    <span className="nw-st">
      {label(d) ? <b className="nw-name">{label(d)}</b> : <span className="nw-muted">{t('No name')}</span>}
      {auto && (
        <small className="nw-src" title={SRC[auto.src]}>
          {SRC[auto.src]}
        </small>
      )}
      {!d.known && <span className="nw-tag new">{tc('tag', 'New')}</span>}
    </span>
  );
}

function cellOf(d: Device, c: Col, now: number): ReactNode {
  switch (c) {
    case 'g':
    case 'a':
    case 'b':
      return <IpCell d={d} n={c} />;
    case 'name':
      return <NameCell d={d} />;
    case 'type':
      return (
        <span className="nw-ty">
          <KindIcon kind={d.kind} />
          <span className="nw-t2">{kindName(d.kind)}</span>
        </span>
      );
    case 'vendor':
      return d.vendor ? <span className="nw-t2">{d.vendor}</span> : <span className="nw-muted">—</span>;
    case 'mac':
      return <span className="nw-mono nw-muted">{d.mac || '—'}</span>;
    case 'id':
      return d.st2110 && d.id2110 ? <span className="nw-mono">{d.id2110}</span> : <span className="nw-muted">—</span>;
    case 'seen':
      return <span className="nw-muted">{d.online ? t('just now') : ago(d.seen, now)}</span>;
  }
}

/** Une case à cocher sobre (bordure neutre). */
function Tick({ on, part, onChange, title }: { on: boolean; part?: boolean; onChange: (v: boolean) => void; title?: string }) {
  return (
    <input
      type="checkbox"
      className={`nw-tick ${part ? 'part' : ''}`}
      checked={on}
      title={title}
      aria-label={title}
      onClick={(e) => e.stopPropagation()}
      onChange={(e) => onChange(e.target.checked)}
    />
  );
}

/** Retire des équipements, après confirmation ; s'ils ont des flux, avec eux ou rien. */
async function removeDevices(list: Device[]): Promise<boolean> {
  if (!list.length) return false;
  const flows = list.reduce((n, d) => n + d.flows, 0);
  const one = list.length === 1 ? label(list[0]) || list[0].mac || t('this device') : '';
  const ok = await confirmDialog({
    title: one ? t('Remove {name}?', { name: one }) : t('Remove {n} devices?', { n: list.length }),
    message: flows ? t('{n} flows', { n: flows }) : undefined,
    confirm: flows ? t('Remove with flows') : t('Remove'),
    danger: true,
  });
  if (!ok) return false;
  try {
    await api('POST', '/api/devices/remove', { ids: list.map((d) => d.id), flows: flows > 0 });
    return true;
  } catch (e) {
    toast(friendly(e), 'error');
    return false;
  }
}

export function Devices({ me, focus }: { me: Me; focus?: string }) {
  const [data, refresh] = usePoll<DevicesT>('/api/devices', 5000);
  const [net, setNet] = useState<'' | Net>('');
  const [filter, setFilter] = useState<Filter>('');
  const [open, setOpen] = useState<Device | 'new' | null>(null);
  const [sel, setSel] = useState<string | null>(focus ?? null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [savedOrder, setOrder] = usePref<Col[] | null>('devices.cols', null);
  const [sort, setSort] = usePref<Sort | null>('devices.sort', null);
  const [drag, setDrag] = useState<Col | null>(null);
  const [over, setOver] = useState<{ col: Col; after: boolean } | null>(null);
  const order = useMemo(() => fixOrder(savedOrder, COLS), [savedOrder]);
  const custom = !!sort || order.some((c, i) => c !== COLS[i]);
  const devices = data?.devices ?? [];
  const manage = me.rights.manage;
  useEffect(() => {
    if (!focus || !data) return;
    const d = data.devices.find((x) => x.id === focus);
    if (d) {
      setSel(d.id);
      setOpen(d);
    }
  }, [focus, data === null]);
  // Les équipements retirés quittent la sélection.
  useEffect(() => {
    if (!data || !picked.size) return;
    const ids = new Set(data.devices.map((d) => d.id));
    if ([...picked].some((id) => !ids.has(id))) setPicked(new Set([...picked].filter((id) => ids.has(id))));
  }, [data]);
  const inNet = devices.filter((d) => !net || d.ifs[net]);
  const kept = inNet.filter((d) => keep(d, filter));
  const rows = sort && COLS.includes(sort.col) ? sortBy(kept, (d) => sortKey(d, sort.col), sort.dir) : kept;
  const count = (f: Filter) => inNet.filter((d) => keep(d, f)).length;
  const scan = async () => {
    try {
      await api('POST', '/api/scan');
      refresh();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const nets = data?.nets ?? [];
  const now = data?.now ?? Date.now();
  const toggleSort = (c: Col) => setSort(sort?.col === c ? { col: c, dir: sort.dir === 1 ? -1 : 1 } : { col: c, dir: 1 });
  const dropAt = (e: DragEvent, c: Col) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return { col: c, after: e.clientX > r.left + r.width / 2 };
  };
  const pickedRows = rows.filter((d) => picked.has(d.id));
  const allPicked = rows.length > 0 && pickedRows.length === rows.length;
  const pickAll = (on: boolean) => {
    const next = new Set(picked);
    for (const d of rows) {
      if (on) next.add(d.id);
      else next.delete(d.id);
    }
    setPicked(next);
  };
  return (
    <section className="nw-page">
      <div className="nw-bar">
        <div className="nw-seg">
          <button type="button" className={net === '' ? 'on' : ''} onClick={() => setNet('')}>
            {t('All')}
          </button>
          {NETS.map((n) => {
            const info = nets.find((x) => x.net === n);
            return (
              <button key={n} type="button" className={net === n ? 'on' : ''} onClick={() => setNet(n)}>
                <NetDot net={n} />
                {netName(n)}
                {info && <small className="nw-mono">{`${info.iface} · ${info.cidr}`}</small>}
              </button>
            );
          })}
        </div>
        <div className="nw-sp" />
        {manage && pickedRows.length > 0 && (
          <button
            type="button"
            className="st-btn"
            onClick={() =>
              void removeDevices(pickedRows).then((ok) => {
                if (!ok) return;
                setPicked(new Set());
                refresh();
              })
            }
          >
            {t('Remove')} <span className="nw-mono">{pickedRows.length}</span>
          </button>
        )}
        {data && data.scanned > 0 && <span className="nw-muted">{clock(data.scanned)}</span>}
        {data && data.dhcp > 0 && (
          <button
            type="button"
            className="st-btn"
            title={t('DHCP reservations')}
            onClick={(e) =>
              openContextMenu(e, [
                { label: 'dnsmasq', onClick: () => download('/api/dhcp/dnsmasq') },
                { label: 'ISC dhcpd', onClick: () => download('/api/dhcp/isc') },
              ])
            }
          >
            <Download size={15} />
            DHCP
          </button>
        )}
        {manage && (
          <>
            <button type="button" className="st-btn" onClick={() => setOpen('new')}>
              + {t('Device')}
            </button>
            <button type="button" className="st-btn primary" disabled={data?.scanning} onClick={() => void scan()}>
              <RefreshCw size={15} className={data?.scanning ? 'nw-spin' : ''} />
              {t('Scan')}
            </button>
          </>
        )}
      </div>
      <div className="nw-scroll">
        <div className="nw-kpis">
          <Kpi label={t('Devices')} value={inNet.length} />
          <Kpi label={t('Online')} value={inNet.filter((d) => d.online).length} unit={`/ ${inNet.length}`} />
          <Kpi label={t('New')} value={count('new')} />
          <Kpi label={t('No fixed IP')} value={count('nofix')} />
          <Kpi label={t('Conflicts')} value={count('conf')} />
        </div>
        <div className="nw-card">
          <table className="nw-devs">
            <thead>
              <tr>
                <th className="nw-lead">
                  <span className="nw-st">
                    {manage && <Tick on={allPicked} part={!allPicked && pickedRows.length > 0} onChange={pickAll} title={t('All')} />}
                    {custom && (
                      <button
                        type="button"
                        className="nw-reset"
                        title={t('Default order')}
                        aria-label={t('Default order')}
                        onClick={() => {
                          setOrder(null);
                          setSort(null);
                        }}
                      >
                        <RotateCcw size={11} />
                      </button>
                    )}
                  </span>
                </th>
                {order.map((c) => (
                  <th
                    key={c}
                    draggable
                    data-col={c}
                    className={`nw-th ${sort?.col === c ? 'sorted' : ''} ${drag === c ? 'drag' : ''} ${over?.col === c && drag !== c ? (over.after ? 'drop-r' : 'drop-l') : ''}`}
                    onClick={() => toggleSort(c)}
                    onDragStart={(e) => {
                      setDrag(c);
                      e.dataTransfer.effectAllowed = 'move';
                      e.dataTransfer.setData('text/plain', c);
                    }}
                    onDragOver={(e) => {
                      if (!drag) return;
                      e.preventDefault();
                      e.dataTransfer.dropEffect = 'move';
                      const o = dropAt(e, c);
                      if (o.col !== over?.col || o.after !== over?.after) setOver(o);
                    }}
                    onDragLeave={() => setOver((o) => (o?.col === c ? null : o))}
                    onDrop={(e) => {
                      e.preventDefault();
                      if (drag) setOrder(move(order, drag, c, dropAt(e, c).after));
                      setDrag(null);
                      setOver(null);
                    }}
                    onDragEnd={() => {
                      setDrag(null);
                      setOver(null);
                    }}
                  >
                    <span className="nw-thl">
                      {(c === 'g' || c === 'a' || c === 'b') && <NetDot net={c} />}
                      {colName(c)}
                      {sort?.col === c && (sort.dir === 1 ? <ArrowUp size={11} /> : <ArrowDown size={11} />)}
                    </span>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((d) => (
                <tr
                  key={d.id}
                  className={`${d.id === sel ? 'sel' : ''} ${picked.has(d.id) ? 'picked' : ''}`}
                  onClick={() => {
                    setSel(d.id);
                    setOpen(d);
                  }}
                >
                  <td className="nw-lead">
                    <span className="nw-st">
                      {manage && (
                        <Tick
                          on={picked.has(d.id)}
                          onChange={(on) => {
                            const next = new Set(picked);
                            if (on) next.add(d.id);
                            else next.delete(d.id);
                            setPicked(next);
                          }}
                        />
                      )}
                      <Dot tone={d.online ? 'ok' : undefined} hollow={!d.seen} />
                    </span>
                  </td>
                  {order.map((c) => (
                    <td key={c}>{cellOf(d, c, now)}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
      <BottomTabs<Filter>
        value={filter}
        onChange={setFilter}
        tabs={[
          { value: '', label: t('All'), count: inNet.length },
          { value: '2110', label: '2110', count: count('2110') },
          { value: 'other', label: t('Others'), count: count('other') },
          { value: 'new', label: t('New'), count: count('new') },
          { value: 'nofix', label: t('No fixed IP'), count: count('nofix') },
          ...(count('dhcp') > 0 || filter === 'dhcp' ? [{ value: 'dhcp' as Filter, label: 'DHCP', count: count('dhcp') }] : []),
          { value: 'conf', label: t('Conflicts'), count: count('conf') },
          { value: 'off', label: t('Offline'), count: count('off') },
        ]}
      />
      {open && (
        <DeviceDialog
          d={open === 'new' ? null : open}
          all={devices}
          nets={nets}
          readOnly={!manage}
          onClose={() => setOpen(null)}
          onDone={() => {
            setOpen(null);
            refresh();
          }}
        />
      )}
    </section>
  );
}

/** Le réseau d'une carte (`192.168.10.0/24` → `192.168.10.`), pour proposer une IP. */
function base(n: NetInfo | undefined): string | null {
  if (!n || n.prefix < 24) return null;
  return n.cidr.split('/')[0].split('.').slice(0, 3).join('.') + '.';
}

function DeviceDialog({ d, all, nets, readOnly, onClose, onDone }: { d: Device | null; all: Device[]; nets: NetInfo[]; readOnly: boolean; onClose: () => void; onDone: () => void }) {
  const fresh = !d || !d.known;
  const last = (d?.ifs.g?.ip || d?.ifs.g?.want || '').split('.')[3] ?? '';
  const [name, setName] = useState(d?.name ?? '');
  const [kind, setKind] = useState(d?.kind ?? 'q');
  const [mac, setMac] = useState(d?.mac ?? '');
  const [st, setSt] = useState(d ? d.st2110 : false);
  const freeId = useMemo(() => {
    const used = new Set(all.filter((x) => x.st2110).map((x) => x.id2110));
    for (let i = 1; i <= 254; i++) if (!used.has(i)) return i;
    return 0;
  }, [all]);
  const [id, setId] = useState(String(d?.id2110 || ''));
  const suggest = (n: Net): string => {
    const i = d?.ifs[n];
    if (i?.want) return i.want;
    if (d && fresh && i?.ip) return i.ip;
    const b = base(nets.find((x) => x.net === n));
    return d && fresh && b && last && n !== 'g' ? b + last : '';
  };
  const [want, setWant] = useState<Record<Net, string>>({ g: suggest('g'), a: suggest('a'), b: suggest('b') });
  const [assign, setAssign] = useState<'dhcp' | 'manual'>(d?.assign ?? 'dhcp');
  const [modes, setModes] = useState<Record<Net, Mode>>({ g: d?.ifs.g?.mode ?? 'auto', a: d?.ifs.a?.mode ?? 'auto', b: d?.ifs.b?.mode ?? 'auto' });
  const [busy, setBusy] = useState(false);
  const seenMac = !!d && d.seen > 0 && !!d.mac;
  const at = NETS.map((n) => d?.ifs[n]?.at).filter(Boolean) as string[];
  const save = async () => {
    setBusy(true);
    const body = { name, kind, mac: seenMac ? '' : mac, st2110: st, id2110: st ? Number(id) || 0 : 0, assign, want, modes };
    try {
      if (d) await api('PUT', `/api/devices/${d.id}`, body);
      else await api('POST', '/api/devices', body);
      onDone();
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  const remove = async () => {
    if (d && (await removeDevices([d]))) onDone();
  };
  const title = (
    <span className="nw-mh">
      <span>{(d && label(d)) || t('New device')}</span>
      {d?.mac && <span className="nw-tag nw-mono">{d.mac}</span>}
      {d && !d.seen && <span className="nw-tag">{t('Never seen')}</span>}
    </span>
  );
  return (
    <Modal
      title={title}
      icon={<KindIcon kind={kind} />}
      onClose={onClose}
      onSubmit={readOnly ? undefined : () => void save()}
      footer={
        <>
          {d && !readOnly && (
            <button type="button" className="st-btn" onClick={() => void remove()}>
              {t('Remove')}
            </button>
          )}
          <span className="nw-sp" />
          <button type="button" className="st-btn" onClick={onClose}>
            {readOnly ? t('Close') : t('Cancel')}
          </button>
          {!readOnly && (
            <button type="submit" className="st-btn primary" disabled={busy}>
              {t('Save')}
            </button>
          )}
        </>
      }
    >
      <fieldset className="nw-form" disabled={readOnly}>
        <div className="nw-row3">
          <Field label={t('Name')}>
            <span className="nw-named">
              <input value={name} onChange={(e) => setName(e.target.value)} placeholder={d?.auto?.name || 'CAM 5'} autoFocus={!d} />
              {d?.auto && !name && <small className="nw-src">{SRC[d.auto.src]}</small>}
            </span>
          </Field>
          <Field label={t('Type')} group>
            <Dropdown value={kind} options={KINDS.map(([k, l]) => ({ value: k, label: t(l), icon: <KindIcon kind={k} size={14} /> }))} onChange={setKind} disabled={readOnly} />
          </Field>
          <Field label="MAC">
            <input className="nw-mono" value={mac} readOnly={seenMac} onChange={(e) => setMac(e.target.value)} placeholder="—" />
          </Field>
        </div>
        <div className="nw-row2">
          <Field label="ST 2110" group>
            <Segmented
              value={st ? '1' : '0'}
              options={[
                { value: '1', label: t('Yes') },
                { value: '0', label: t('No') },
              ]}
              onChange={(v) => {
                setSt(v === '1');
                if (v === '1' && !id) setId(String(freeId || ''));
              }}
            />
          </Field>
          <Field label={t('ID 2110')} className={st ? '' : 'nw-hidden'}>
            <input className="nw-mono" value={id} inputMode="numeric" onChange={(e) => setId(e.target.value.replace(/\D/g, ''))} />
          </Field>
        </div>
        <Field label={t('Fixed IPs')} group>
          <div className="nw-ifs">
            {NETS.filter((n) => n === 'g' || st).map((n) => {
              const i = d?.ifs[n];
              const bad = d?.cells[n] === 'conflict';
              return (
                <div key={n} className="nw-ifr">
                  <span className="nw-st">
                    <NetDot net={n} />
                    {netName(n)}
                  </span>
                  <input className="nw-mono" value={want[n]} placeholder="—" onChange={(e) => setWant({ ...want, [n]: e.target.value })} />
                  <span className={`nw-mono ${bad ? 'nw-bad-text' : 'nw-muted'}`} title={bad && d ? d.with.join(', ') : undefined}>
                    {i?.ip || (d ? '—' : '')}
                  </span>
                  <Segmented
                    className="nw-mode"
                    value={modes[n]}
                    options={[
                      { value: 'auto', label: t('Auto') },
                      { value: 'fixed', label: t('Fixed') },
                      { value: 'dhcp', label: 'DHCP' },
                    ]}
                    onChange={(v) => setModes({ ...modes, [n]: v })}
                  />
                </div>
              );
            })}
          </div>
        </Field>
        <div className="nw-row2">
          <Field label={t('Assignment')} group>
            <Segmented
              value={assign}
              options={[
                { value: 'dhcp', label: t('DHCP reservation') },
                { value: 'manual', label: t('Manual') },
              ]}
              onChange={setAssign}
            />
          </Field>
          <Field label="Switch" group>
            <div className="nw-t2 nw-at">{at.length ? at.map((x, k) => <span key={k} className="nw-mono">{x}</span>) : <span className="nw-muted">—</span>}</div>
          </Field>
        </div>
      </fieldset>
    </Modal>
  );
}
