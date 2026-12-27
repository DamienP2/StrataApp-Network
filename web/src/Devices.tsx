// La page Équipements : ce que le scan voit sur les plages du serveur (les réseaux de ses cartes),
// les équipements déclarés à la main, le plan des IP fixes, ses écarts et ses conflits, IP par IP.
// En tête, les adresses : une sous-colonne par plage. Les colonnes se déplacent (glisser l'en-tête ;
// les adresses ensemble, les plages entre elles dans le groupe) et se trient (clic) ; l'ordre et
// le tri sont gardés par personne. Les IP libres sont des lignes LIBRE, à leur place dans l'ordre
// des IP (une suite de plus de 4 en un intervalle qu'un clic déplie). Chaque colonne a son filtre
// (l'entonnoir de l'en-tête : un texte, ou des valeurs) ; un onglet de plage du bas ne montre
// qu'elle. Les plages se créent aussi à la main (« Plages »), et une plage ST 2110 rend ST 2110 ses
// équipements.
import { useEffect, useMemo, useState, type DragEvent, type ReactNode } from 'react';
import { ArrowDown, ArrowUp, Check, ChevronDown, ChevronRight, Copy, Download, ExternalLink, FilterX, Pin, RefreshCw, RotateCcw, Trash2 } from 'lucide-react';
import { Dropdown, Field, Modal, Segmented, confirmDialog, openContextMenu, t, tc, toast } from '@strata/ui';
import { api } from './api';
import { FilterBtn, type Choice } from './ColFilter';
import { isSet, keeps, rangeOf, type ColFilter, type Facts, type Filters } from './devfilter';
import { friendly } from './errors';
import { usePoll } from './poll';
import { usePref } from './prefs';
import { firstFree, foldKey, freeRows, gapCopy, gapEnd, ipStr, isFree, mergeLines, unfold, type FreeRow, type Gap } from './free';
import { colOrder, ipNum, keptOrder, move, rangeOrder, type SortKey } from './sort';
import type { AddrView, Cell, Device, Devices as DevicesT, IpRange, Me, Mode, NameSrc, OpenPort } from './types';
import { BottomTabs, Dot, KindIcon, Kpi, ago, clock, download, kindName, kindOptions } from './ui';

/** Les colonnes, dans l'ordre par défaut : le groupe des adresses (une sous-colonne par plage)
 * d'abord. Le tri se fait sur une colonne ou une plage (`ip:<cidr>`). */
type Col = 'ip' | 'name' | 'type' | 'vendor' | 'mac' | 'id' | 'ports' | 'seen';
const COLS: readonly Col[] = ['ip', 'name', 'type', 'ports', 'vendor', 'mac', 'id', 'seen'];
type SortCol = Exclude<Col, 'ip'> | `ip:${string}`;
interface Sort {
  col: SortCol;
  dir: 1 | -1;
}

const SRC: Record<NameSrc, string> = { lldp: 'LLDP', dns: 'DNS', mdns: 'mDNS', netbios: 'NetBIOS' };

/** Le nom montré : saisi à la main, sinon trouvé sur le réseau. */
const label = (d: Device) => d.name || d.auto?.name || '';
const shown = (a: AddrView) => a.ip || a.want;
/** Ses adresses dans une plage ("" : hors de toute plage), dans l'ordre des IP. */
const inRange = (d: Device, r: string) => d.addrs.filter((a) => a.range === r && shown(a));

function sortKey(d: Device, c: SortCol): SortKey {
  if (c.startsWith('ip:')) return ipNum(inRange(d, c.slice(3)).map(shown)[0]);
  switch (c) {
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
    case 'ports':
      return d.ports.length ? (webOf(d) ? 1000 : 0) + d.ports.length : null;
    case 'seen':
      return d.seen || null;
    default:
      return null;
  }
}

function colName(c: Col): string {
  switch (c) {
    case 'ip':
      return t('IP addresses');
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
    case 'ports':
      return t('Ports');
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

/** Une adresse dans le tableau : son IP et son badge. */
function IpLine({ a, d }: { a: AddrView; d: Device }) {
  const ip = shown(a);
  const forced = a.mode !== 'auto' ? <ModeTag mode={a.mode} /> : null;
  switch (a.cell) {
    case 'conflict':
      return (
        <span className="nw-ipl" title={d.with.join(', ')}>
          <span className="nw-mono nw-bad-text">{ip}</span> <span className="nw-tag bad">{t('Conflict')}</span> {forced}
        </span>
      );
    case 'diff':
      return (
        <span className="nw-ipl" title={`${t('Fixed IP')} ${a.want}`}>
          <span className="nw-mono nw-t2">{ip}</span> <span className="nw-tag warn nw-mono">{a.want}</span> {forced}
        </span>
      );
    case 'unset':
      return (
        <span className="nw-ipl">
          <span className="nw-mono nw-t2">{ip}</span> <span className="nw-tag">{t('Not fixed')}</span>
        </span>
      );
    case 'dhcp':
      return (
        <span className="nw-ipl">
          <span className="nw-mono nw-t2">{ip}</span>{' '}
          {forced ?? (
            <span className="nw-tag" title={`DHCP snooping · ${a.by}`}>
              DHCP
            </span>
          )}
        </span>
      );
    default:
      return (
        <span className="nw-ipl">
          <span className="nw-mono">{ip}</span> {forced}
        </span>
      );
  }
}

function IpCell({ d, r }: { d: Device; r: string }) {
  const list = inRange(d, r);
  if (!list.length) return d.absent.includes(r) ? <span className="nw-tag warn">{t('Absent')}</span> : <span className="nw-muted">—</span>;
  return (
    <>
      {list.map((a, k) => (
        <IpLine key={k} a={a} d={d} />
      ))}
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

/** La page web d'un équipement : HTTPS d'abord, sinon HTTP (null : aucune). */
const webOf = (d: Device): OpenPort | null => d.ports.find((p) => p.web === 'https') ?? d.ports.find((p) => p.web) ?? null;
const urlOf = (p: OpenPort) => `${p.web}://${p.ip}${(p.web === 'http' && p.port === 80) || (p.web === 'https' && p.port === 443) ? '' : `:${p.port}`}`;
const portTip = (d: Device) => d.ports.map((p) => (p.service ? `${p.port} ${p.service}` : String(p.port))).join(' · ');

/** Ouvre la page web de l'équipement dans un nouvel onglet du navigateur. */
function WebLink({ p, label }: { p: OpenPort; label?: ReactNode }) {
  return (
    <a className={label ? 'st-btn small' : 'nw-web'} href={urlOf(p)} target="_blank" rel="noopener noreferrer" title={urlOf(p)} onClick={(e) => e.stopPropagation()}>
      <ExternalLink size={13} />
      {label}
    </a>
  );
}

/** Ses ports ouverts, en bref : la page web, puis les numéros (4 au plus). */
function PortsCell({ d }: { d: Device }) {
  if (!d.ports.length) return <span className="nw-muted">—</span>;
  const web = webOf(d);
  const nums = [...new Set(d.ports.map((p) => p.port))];
  return (
    <span className="nw-ports" title={portTip(d)}>
      {web ? <WebLink p={web} /> : <span className="nw-web none" />}
      {nums.slice(0, 4).map((n) => (
        <span key={n} className="nw-pt nw-mono">
          {n}
        </span>
      ))}
      {nums.length > 4 && <span className="nw-muted nw-mono">+{nums.length - 4}</span>}
    </span>
  );
}

/** Ses ports ouverts en détail, IP par IP ; un port web s'ouvre dans un nouvel onglet. */
function PortsDetail({ d }: { d: Device }) {
  const ips = [...new Set(d.ports.map((p) => p.ip))];
  return (
    <div className="nw-pl">
      {ips.map((ip) => (
        <div key={ip} className="nw-plr">
          <span className="nw-mono nw-t2">{ip}</span>
          <div className="nw-pchips">
            {d.ports
              .filter((p) => p.ip === ip)
              .map((p) =>
                p.web ? (
                  <a key={p.port} className="nw-pchip web" href={urlOf(p)} target="_blank" rel="noopener noreferrer" title={urlOf(p)}>
                    <b className="nw-mono">{p.port}</b>
                    <small>{p.service}</small>
                    <ExternalLink size={11} />
                  </a>
                ) : (
                  <span key={p.port} className="nw-pchip">
                    <b className="nw-mono">{p.port}</b>
                    {p.service && <small>{p.service}</small>}
                  </span>
                ),
              )}
          </div>
        </div>
      ))}
    </div>
  );
}

function cellOf(d: Device, c: Exclude<Col, 'ip'>, now: number): ReactNode {
  switch (c) {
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
    case 'ports':
      return <PortsCell d={d} />;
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

/** Copie un texte (sans HTTPS, par une zone de texte). */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    ta.remove();
    return ok;
  }
}

function CopyBtn({ text }: { text: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="nw-copy"
      title={t('Copy')}
      aria-label={t('Copy')}
      onClick={(e) => {
        e.stopPropagation();
        void copyText(text).then((ok) => {
          if (!ok) return;
          setDone(true);
          setTimeout(() => setDone(false), 1200);
        });
      }}
    >
      {done ? <Check size={13} /> : <Copy size={13} />}
    </button>
  );
}

/** Une ligne LIBRE : une IP (un clic : un équipement à cette IP) ou un intervalle replié (un clic
 * le déplie), dans la sous-colonne de sa plage, le badge à la place du nom ; copier. */
function FreeLine({
  f,
  order,
  rcols,
  onPick,
  onFold,
}: {
  f: FreeRow;
  order: readonly Col[];
  rcols: readonly string[];
  onPick?: (ip: string) => void;
  /** Déplier (true) ou replier (false). */
  onFold: (open: boolean) => void;
}) {
  const one = f.from === f.to;
  const g: Gap = [ipStr(f.from), ipStr(f.to)];
  const ip = (v: string, text = v) =>
    onPick ? (
      <button
        type="button"
        className="nw-ipb"
        onClick={(e) => {
          e.stopPropagation();
          onPick(v);
        }}
      >
        {text}
      </button>
    ) : (
      <span>{text}</span>
    );
  return (
    <tr className={`nw-freer ${one && !onPick ? 'nw-still' : ''}`} onClick={() => (one ? onPick?.(g[0]) : onFold(true))}>
      <td className="nw-lead">
        {!one ? (
          <span className="nw-fold">
            <ChevronRight size={13} />
          </span>
        ) : (
          f.fold && (
            <button
              type="button"
              className="nw-reset nw-fold"
              onClick={(e) => {
                e.stopPropagation();
                onFold(false);
              }}
            >
              <ChevronDown size={13} />
            </button>
          )
        )}
      </td>
      {order.map((c) =>
        c === 'ip' ? (
          rcols.map((r) => (
            <td key={`ip:${r}`} className="nw-ipc">
              {r === f.range && (
                <span className="nw-freeip nw-mono">
                  {one ? (
                    <span>{g[0]}</span>
                  ) : (
                    <>
                      {ip(g[0])}
                      <span>–</span>
                      {ip(g[1], gapEnd(g))}
                    </>
                  )}
                  <CopyBtn text={gapCopy(g)} />
                </span>
              )}
            </td>
          ))
        ) : (
          <td key={c}>
            {c === 'name' && (
              <span className="nw-st">
                <span className="nw-tag nw-free">{tc('tag', 'Free')}</span>
                {!one && <small className="nw-mono">{f.to - f.from + 1}</small>}
              </span>
            )}
          </td>
        ),
      )}
    </tr>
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
  const [net, setNet] = useState('');
  // Les filtres des colonnes (par colonne : `name`, `type`… ; `ip` l'état des adresses ; `ip:<plage>`).
  const [filt, setFilt] = useState<Filters>({});
  const setF = (col: string) => (v: ColFilter) => setFilt((f) => ({ ...f, [col]: v }));
  const [rangesOpen, setRangesOpen] = useState(false);
  const [open, setOpen] = useState<Device | 'new' | null>(null);
  // L'IP d'un nouvel équipement, choisie dans les IP libres.
  const [preset, setPreset] = useState('');
  // Les intervalles d'IP libres dépliés.
  const [unfolded, setUnfolded] = useState<Set<string>>(new Set());
  const [sel, setSel] = useState<string | null>(focus ?? null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [savedOrder, setOrder] = usePref<Col[] | null>('devices.cols', null);
  const [sort, setSort] = usePref<Sort | null>('devices.sort', null);
  const [drag, setDrag] = useState<Col | null>(null);
  const [over, setOver] = useState<{ col: Col; after: boolean } | null>(null);
  // L'ordre des plages dans le groupe des adresses, gardé par CIDR.
  const [savedRanges, setRangeOrder] = usePref<string[] | null>('devices.ranges', null);
  const [rdrag, setRDrag] = useState<string | null>(null);
  const [rover, setROver] = useState<{ r: string; after: boolean } | null>(null);
  // L'ordre gardé ne dépend pas du nombre de plages : le groupe des adresses y est une colonne.
  const order = useMemo(() => colOrder(savedOrder, COLS), [savedOrder]);
  const devices = data?.devices ?? [];
  const ranges = data?.ranges ?? [];
  // Les sous-colonnes : chaque plage, puis « Autres » s'il y a des adresses hors de toute plage ;
  // dans l'ordre gardé (les nouvelles à la fin). Les filtres et la fenêtre suivent cet ordre.
  const base = useMemo(() => {
    const v = ranges.map((r) => r.cidr);
    if (devices.some((d) => d.addrs.some((a) => a.range === '' && shown(a)))) v.push('');
    return v;
  }, [ranges, devices]);
  const allCols = useMemo(() => rangeOrder(savedRanges, base), [savedRanges, base]);
  const ordered = allCols.flatMap((c) => ranges.filter((r) => r.cidr === c));
  const cur = ranges.find((r) => r.cidr === net);
  // Une plage choisie en bas : seulement ses adresses.
  const rcols = net && allCols.includes(net) ? [net] : allCols;
  const validSort = !!sort && (sort.col.startsWith('ip:') ? rcols.includes(sort.col.slice(3)) : COLS.includes(sort.col as Col));
  const custom = !!sort || order.some((c, i) => c !== COLS[i]) || allCols.some((c, i) => c !== base[i]);
  const filtered = Object.values(filt).some(isSet);
  const manage = me.rights.manage;
  useEffect(() => {
    if (!focus || !data) return;
    const d = data.devices.find((x) => x.id === focus);
    if (d) {
      setSel(d.id);
      setOpen(d);
    }
  }, [focus, data === null]);
  // Une plage disparue est oubliée de l'ordre gardé.
  useEffect(() => {
    if (data && savedRanges?.some((c) => !base.includes(c))) setRangeOrder(keptOrder(allCols, base));
    if (data && net && !base.includes(net)) setNet('');
  }, [data]);
  // Les équipements retirés quittent la sélection.
  useEffect(() => {
    if (!data || !picked.size) return;
    const ids = new Set(data.devices.map((d) => d.id));
    if ([...picked].some((id) => !ids.has(id))) setPicked(new Set([...picked].filter((id) => ids.has(id))));
  }, [data]);
  const inNet = devices.filter((d) => !net || d.addrs.some((a) => a.range === net));
  // Les IP libres : de la plage choisie, ou de toutes ; sans filtre, ou « Libres » coché.
  const freeOf = net ? (cur ? [cur] : []) : ordered;
  const freeTotal = freeOf.reduce((n, r) => n + r.free, 0);
  const facts = (d: Device): Facts => {
    const mine = d.addrs.filter((a) => rcols.includes(a.range) && shown(a));
    return {
      text: { name: [label(d)], mac: [d.mac, ...d.addrs.map((a) => a.mac)], ...Object.fromEntries(rcols.map((r) => [`ip:${r}`, inRange(d, r).map(shown)])) },
      values: {
        ip: [...mine.map((a) => a.cell), ...(d.absent.some((r) => rcols.includes(r)) ? ['absent'] : [])],
        type: [d.kind],
        vendor: [d.vendor],
        id: [d.st2110 ? '2110' : 'other'],
        ports: [webOf(d) ? 'web' : '', d.ports.length ? 'open' : 'none'],
        seen: [d.online ? 'on' : 'off', d.known ? '' : 'new', d.seen ? '' : 'never'],
      },
    };
  };
  const ipSel = Array.isArray(filt.ip) ? filt.ip : [];
  const wantFree = ipSel.includes('free');
  const lines = useMemo(() => {
    const devF = { ...filt, ip: ipSel.filter((v) => v !== 'free') };
    const kept = wantFree && ipSel.length === 1 ? [] : inNet.filter((d) => keeps(facts(d), devF));
    const free = wantFree || !filtered ? freeOf.flatMap((r) => freeRows(r.cidr, r.gaps, unfolded)) : [];
    // Une plage choisie : son ordre d'abord.
    return mergeLines(kept, free, {
      ranges: net ? [net, ...rcols.filter((c) => c !== net)] : rcols,
      ipIn: (d, r) => ipNum(inRange(d, r).map(shown)[0]),
      key: (d, c) => sortKey(d, c as SortCol),
      sort: sort && validSort ? sort : null,
    });
  }, [data, net, filt, unfolded, rcols, sort, validSort]);
  const rows = lines.flatMap((l) => (l.dev ? [l.dev] : []));
  // Les valeurs à cocher d'une colonne, avec leur nombre dans la plage choisie.
  const choices = (col: string, list: [string, ReactNode][]): Choice[] =>
    list.map(([value, label]) => ({ value, label, count: col === 'ip' && value === 'free' ? freeTotal : inNet.filter((d) => facts(d).values[col]?.includes(value)).length }));
  const present = (f: (d: Device) => string) => [...new Set(inNet.map(f))].sort((a, b) => a.localeCompare(b));
  const colChoices: Partial<Record<Col, Choice[]>> = {
    ip: choices('ip', [
      ['fixed', t('Fixed')],
      ['dhcp', 'DHCP'],
      ['unset', t('Not fixed')],
      ['diff', t('Gap')],
      ['conflict', t('Conflict')],
      ['absent', t('Absent')],
      ['free', tc('free', 'Free')],
    ]),
    type: choices(
      'type',
      present((d) => d.kind).map((k) => [
        k,
        <>
          <KindIcon kind={k} size={13} />
          {kindName(k)}
        </>,
      ]),
    ),
    vendor: choices('vendor', present((d) => d.vendor).map((v) => [v, v || '—'])),
    id: choices('id', [
      ['2110', '2110'],
      ['other', t('Others')],
    ]),
    ports: choices('ports', [
      ['web', t('Web page')],
      ['open', t('Open ports')],
      ['none', '—'],
    ]),
    seen: choices('seen', [
      ['on', t('Online')],
      ['off', t('Offline')],
      ['new', t('New')],
      ['never', t('Never seen')],
    ]),
  };
  const scan = async () => {
    try {
      await api('POST', '/api/scan');
      refresh();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const now = data?.now ?? Date.now();
  const toggleSort = (c: SortCol) => setSort(sort?.col === c ? { col: c, dir: sort.dir === 1 ? -1 : 1 } : { col: c, dir: 1 });
  const right = (e: DragEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return e.clientX > r.left + r.width / 2;
  };
  const dropAt = (e: DragEvent, c: Col) => ({ col: c, after: right(e) });
  const newDevice = (ip = '') => {
    setPreset(ip);
    setOpen('new');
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
        <div className="nw-sp" />
        {me.rights.delete && pickedRows.length > 0 && (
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
        {me.rights.export && data && data.dhcp > 0 && (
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
        {me.rights.ranges && (
          <button type="button" className="st-btn" onClick={() => setRangesOpen(true)}>
            {t('Ranges')}
          </button>
        )}
        {manage && (
          <button type="button" className="st-btn" onClick={() => newDevice()}>
            + {t('Device')}
          </button>
        )}
        {me.rights.scan && (
          <button type="button" className="st-btn primary" disabled={data?.scanning} onClick={() => void scan()}>
            <RefreshCw size={15} className={data?.scanning ? 'nw-spin' : ''} />
            {t('Scan')}
          </button>
        )}
      </div>
      <div className="nw-scroll">
        <>
          <div className="nw-kpis">
            <Kpi label={t('Devices')} value={inNet.length} />
            <Kpi label={t('Online')} value={inNet.filter((d) => d.online).length} unit={`/ ${inNet.length}`} />
            <Kpi label={t('New')} value={inNet.filter((d) => !d.known).length} />
            <Kpi label={t('No fixed IP')} value={inNet.filter((d) => d.nofix).length} />
            <Kpi label={t('Conflicts')} value={inNet.filter((d) => d.conflict).length} />
          </div>
          <div className="nw-card nw-wide">
            <table className="nw-devs">
              <thead>
                <tr>
                  <th className="nw-lead" rowSpan={2}>
                    <span className="nw-st">
                      {me.rights.delete && rows.length > 0 && <Tick on={allPicked} part={!allPicked && pickedRows.length > 0} onChange={pickAll} title={t('All')} />}
                      {filtered && (
                        <button type="button" className="nw-reset" title={t('No filter')} aria-label={t('No filter')} onClick={() => setFilt({})}>
                          <FilterX size={12} />
                        </button>
                      )}
                      {custom && (
                        <button
                          type="button"
                          className="nw-reset"
                          title={t('Default order')}
                          aria-label={t('Default order')}
                          onClick={() => {
                            setOrder(null);
                            setSort(null);
                            setRangeOrder(null);
                          }}
                        >
                          <RotateCcw size={11} />
                        </button>
                      )}
                    </span>
                  </th>
                  {order.map((c) => {
                    if (c === 'ip' && !rcols.length) return null;
                    const group = c === 'ip';
                    const sorted = !group && sort?.col === c;
                    return (
                      <th
                        key={c}
                        draggable
                        data-col={c}
                        colSpan={group ? rcols.length : undefined}
                        rowSpan={group ? undefined : 2}
                        className={`nw-th ${group ? 'nw-ipg' : ''} ${sorted ? 'sorted' : ''} ${drag === c ? 'drag' : ''} ${over?.col === c && drag !== c ? (over.after ? 'drop-r' : 'drop-l') : ''}`}
                        onClick={group ? undefined : () => toggleSort(c)}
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
                          {colName(c)}
                          {sorted && (sort.dir === 1 ? <ArrowUp size={11} /> : <ArrowDown size={11} />)}
                          <FilterBtn value={filt[c]} onChange={setF(c)} choices={colChoices[c]} />
                        </span>
                      </th>
                    );
                  })}
                </tr>
                {order.includes('ip') && rcols.length > 0 && (
                  <tr className="nw-sub">
                    {rcols.map((r) => {
                      const k = `ip:${r}` as SortCol;
                      return (
                        <th
                          key={r}
                          draggable
                          data-range={r}
                          className={`nw-th ${sort?.col === k ? 'sorted' : ''} ${rdrag === r ? 'drag' : ''} ${rover?.r === r && rdrag !== r ? (rover.after ? 'drop-r' : 'drop-l') : ''}`}
                          onClick={() => toggleSort(k)}
                          onDragStart={(e) => {
                            e.stopPropagation();
                            setRDrag(r);
                            e.dataTransfer.effectAllowed = 'move';
                            e.dataTransfer.setData('text/plain', r || 'others');
                          }}
                          onDragOver={(e) => {
                            if (rdrag === null) return;
                            e.preventDefault();
                            e.dataTransfer.dropEffect = 'move';
                            const after = right(e);
                            if (rover?.r !== r || rover.after !== after) setROver({ r, after });
                          }}
                          onDragLeave={() => setROver((o) => (o?.r === r ? null : o))}
                          onDrop={(e) => {
                            e.preventDefault();
                            if (rdrag !== null) setRangeOrder(keptOrder(move(allCols, rdrag, r, right(e)), base));
                            setRDrag(null);
                            setROver(null);
                          }}
                          onDragEnd={() => {
                            setRDrag(null);
                            setROver(null);
                          }}
                        >
                          <span className="nw-thl">
                            {rangeLabel(ranges.find((x) => x.cidr === r)) || r || t('Others')}
                            {sort?.col === k && (sort.dir === 1 ? <ArrowUp size={11} /> : <ArrowDown size={11} />)}
                            <FilterBtn value={filt[k]} onChange={setF(k)} />
                          </span>
                        </th>
                      );
                    })}
                  </tr>
                )}
              </thead>
              <tbody>
                {lines.map(({ dev: d, free: f }) =>
                  f ? (
                    <FreeLine
                      key={`f:${f.range}|${f.from}`}
                      f={f}
                      order={order}
                      rcols={rcols}
                      onPick={manage ? newDevice : undefined}
                      onFold={(on) =>
                        setUnfolded(on ? new Set(unfolded).add(foldKey(f.range, f.from)) : unfold(unfolded, f.range, f.from, f.fold?.end ?? f.to))
                      }
                    />
                  ) : (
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
                          {me.rights.delete && (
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
                      {order.map((c) =>
                        c === 'ip' ? (
                          rcols.map((r) => (
                            <td key={`ip:${r}`} className="nw-ipc">
                              <IpCell d={d} r={r} />
                            </td>
                          ))
                        ) : (
                          <td key={c}>{cellOf(d, c, now)}</td>
                        ),
                      )}
                    </tr>
                  ),
                )}
              </tbody>
            </table>
          </div>
        </>
      </div>
      <BottomTabs<string>
        value={net}
        onChange={setNet}
        tabs={[
          { value: '', label: t('All'), count: devices.length },
          ...ordered.map((r) => ({
            value: r.cidr,
            label: (
              <>
                {r.name ? <span>{r.name}</span> : <span className="nw-mono">{r.cidr}</span>}
                {r.name ? <span className="nw-mono nw-muted">{r.cidr}</span> : r.iface && <span className="nw-mono nw-muted">{r.iface}</span>}
                {r.st2110 && <span className="nw-tag">2110</span>}
              </>
            ),
            count: devices.filter((d) => d.addrs.some((a) => a.range === r.cidr)).length,
          })),
        ]}
      />
      {rangesOpen && data && (
        <RangesDialog
          ranges={ranges}
          onClose={() => setRangesOpen(false)}
          onDone={() => {
            setRangesOpen(false);
            refresh();
          }}
        />
      )}
      {open && (
        <DeviceDialog
          d={open === 'new' ? null : open}
          preset={open === 'new' ? preset : ''}
          net={net}
          all={devices}
          ranges={ordered}
          readOnly={!manage}
          canDelete={me.rights.delete}
          canId={me.rights.multicast}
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


/** Comment une adresse est donnée : IP fixe réglée dans l'équipement, IP fixe par une réservation
 * DHCP, ou par le DHCP (sans IP fixe). */
type How = 'fixed' | 'reserved' | 'dhcp';

/** Une ligne d'IP de la fenêtre : l'adresse qu'elle était (MAC, IP vue, IP voulue) et ce qu'on veut. */
interface Line {
  key: number;
  mac: string;
  ip: string;
  was: string;
  want: string;
  how: How;
  cell: Cell | null;
}

let lineKey = 0;
const blank = (): Line => ({ key: ++lineKey, mac: '', ip: '', was: '', want: '', how: 'fixed', cell: null });

/** Comment une adresse enregistrée est donnée. */
export function howOf(a: { want: string; mode: Mode; reserve: boolean; cell: Cell }): How {
  if (a.want) return a.reserve ? 'reserved' : 'fixed';
  return a.mode === 'dhcp' || a.cell === 'dhcp' ? 'dhcp' : 'fixed';
}

/** Une plage nommée : son nom ("" : aucun). */
const rangeLabel = (r: IpRange | undefined) => r?.name ?? '';

/** Les IP qu'une adresse occupe (vue et déclarée). */
const ipsOf = (x: { ip: string; want: string }) => [x.ip, x.want].filter(Boolean);

function DeviceDialog({
  d,
  preset,
  net,
  all,
  ranges,
  readOnly,
  canDelete,
  canId,
  onClose,
  onDone,
}: {
  d: Device | null;
  preset: string;
  /** La plage choisie dans les filtres ("" : toutes). */
  net: string;
  all: Device[];
  /** Les plages, dans l'ordre des colonnes. */
  ranges: IpRange[];
  readOnly: boolean;
  canDelete: boolean;
  /** Changer son ID 2110 : son émetteur, dans le plan multicast. */
  canId: boolean;
  onClose: () => void;
  onDone: () => void;
}) {
  const fresh = !d || !d.known;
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
  // Une ligne par adresse, dans l'ordre des plages ; un équipement encore jamais enregistré se
  // voit proposer ses IP vues ; un nouveau, l'IP libre choisie.
  const [lines, setLines] = useState<Line[]>(() => {
    const rank = (l: Line) => {
      const k = ranges.findIndex((r) => r.cidr === rangeOf(l.want || l.ip, ranges));
      return k < 0 ? ranges.length : k;
    };
    const v = (d?.addrs ?? [])
      .filter((a) => a.ip || a.want)
      .map((a) => {
        const how = howOf(a);
        return { key: ++lineKey, mac: a.mac, ip: a.ip, was: a.want, want: a.want || (fresh && how !== 'dhcp' ? a.ip : ''), how, cell: a.cell };
      });
    if (!v.length) return [{ ...blank(), want: preset }];
    return v.map((l, i) => ({ l, i, k: rank(l) })).sort((x, y) => x.k - y.k || x.i - y.i).map((x) => x.l);
  });
  // Les IP libres d'une plage à proposer, sans celles déjà dans la fenêtre.
  const inDialog = lines.flatMap(ipsOf);
  const gapsOf = (cidr: string): Gap[] => ranges.find((r) => r.cidr === cidr)?.gaps ?? [];
  const suggest = (cidr: string, n = 1) => (cidr ? firstFree(gapsOf(cidr), inDialog, n) : []);
  // Une IP déclarée déjà prise : par un autre équipement, une autre ligne, ou hors des IP libres
  // de sa plage (le serveur, l'adresse du réseau, la diffusion). "" : libre ; sinon, par qui.
  const mine = new Set((d?.addrs ?? []).flatMap(ipsOf));
  const clash = (l: Line): string | null => {
    const w = l.want.trim();
    if (l.how === 'dhcp' || !w || w === l.ip || ipNum(w) === null) return null;
    const other = all.find((x) => x.id !== d?.id && x.addrs.some((a) => ipsOf(a).includes(w)));
    if (other) return label(other) || other.mac || w;
    if (lines.some((x) => x.key !== l.key && ipsOf(x).includes(w))) return w;
    const r = rangeOf(w, ranges);
    if (r && !mine.has(w) && !isFree(gapsOf(r), w)) return ranges.find((x) => x.cidr === r)?.ip === w ? t('Server') : w;
    return null;
  };
  const addLine = (want = '') => {
    const n = { ...blank(), want };
    setLines([...lines, n]);
    setAdded(n.key);
  };
  const [added, setAdded] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const seenMac = !!d && d.seen > 0 && !!d.mac;
  const at = [...new Set((d?.addrs ?? []).map((a) => a.at).filter(Boolean))];
  const set = (key: number, x: Partial<Line>) => setLines(lines.map((l) => (l.key === key ? { ...l, ...x } : l)));
  const save = async () => {
    setBusy(true);
    const addrs = lines.map(({ mac: m, ip, was, want, how }) =>
      how === 'dhcp' ? { mac: m, ip, was, want: '', mode: 'dhcp', reserve: false } : { mac: m, ip, was, want, mode: 'auto', reserve: how === 'reserved' },
    );
    const body = { name, kind, mac: seenMac ? '' : mac, st2110: st, id2110: st ? Number(id) || 0 : 0, addrs };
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
  const web = d ? webOf(d) : null;
  return (
    <Modal
      title={title}
      icon={<KindIcon kind={kind} />}
      onClose={onClose}
      onSubmit={readOnly ? undefined : () => void save()}
      footer={
        <>
          {web && <WebLink p={web} label={t('Web page')} />}
          {d && canDelete && (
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
            <Dropdown value={kind} options={kindOptions()} onChange={setKind} disabled={readOnly} />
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
                { value: '0', label: t('No'), disabled: !canId && !!d?.st2110 && !!d.id2110 },
              ]}
              onChange={(v) => {
                setSt(v === '1');
                if (v === '1' && !id && canId) setId(String(freeId || ''));
              }}
            />
          </Field>
          <Field label={t('ID 2110')} className={st ? '' : 'nw-hidden'}>
            <input className="nw-mono" value={id} disabled={!canId} inputMode="numeric" onChange={(e) => setId(e.target.value.replace(/\D/g, ''))} />
          </Field>
        </div>
        <Field label={t('Addresses')} group>
          <div className="nw-ifs">
            {lines.map((l) => {
              const r = rangeOf(l.want || l.ip, ranges);
              const bad = l.cell === 'conflict';
              const by = clash(l);
              // Sans plage, celle des filtres (ou la seule) pour proposer une IP.
              const offer = readOnly ? [] : suggest(r || net || (ranges.length === 1 ? ranges[0].cidr : ''), 6);
              return (
                <div key={l.key} className="nw-ifr">
                  <span className={`nw-mono ${r ? 'nw-t2' : 'nw-muted'}`} title={r}>
                    {rangeLabel(ranges.find((x) => x.cidr === r)) || r || '—'}
                  </span>
                  <Segmented
                    className="nw-mode"
                    value={l.how}
                    options={[
                      { value: 'fixed', label: t('Fixed') },
                      { value: 'reserved', label: t('Reservation') },
                      { value: 'dhcp', label: 'DHCP' },
                    ]}
                    onChange={(v) => set(l.key, { how: v, want: v === 'dhcp' ? '' : l.want || l.was || (fresh ? l.ip : '') })}
                  />
                  {l.how === 'dhcp' ? (
                    <span className="nw-mono nw-t2 nw-dhcpip">{l.ip || '—'}</span>
                  ) : (
                    <input
                      className={`nw-mono ${by !== null ? 'nw-bad-text' : ''}`}
                      value={l.want}
                      placeholder={(!l.want && offer[0]) || '—'}
                      list={offer.length ? `nw-free-${l.key}` : undefined}
                      title={by ?? undefined}
                      autoFocus={added === l.key}
                      onFocus={added === l.key ? (e) => e.currentTarget.select() : undefined}
                      onChange={(e) => set(l.key, { want: e.target.value })}
                    />
                  )}
                  {offer.length > 0 && l.how !== 'dhcp' && (
                    <datalist id={`nw-free-${l.key}`}>
                      {offer.map((ip) => (
                        <option key={ip} value={ip} />
                      ))}
                    </datalist>
                  )}
                  <span className="nw-st">
                    {l.how !== 'dhcp' && (
                      <span className={`nw-mono ${bad ? 'nw-bad-text' : 'nw-muted'}`} title={bad && d ? d.with.join(', ') : undefined}>
                        {l.ip && l.ip !== l.want ? l.ip : ''}
                      </span>
                    )}
                    {by !== null && (
                      <span className="nw-tag bad" title={by}>
                        {t('Conflict')}
                      </span>
                    )}
                    {l.how === 'reserved' && !(l.mac || mac) && <span className="nw-tag warn">MAC</span>}
                  </span>
                </div>
              );
            })}
            {!readOnly && (
              <div>
                <button
                  type="button"
                  className="st-btn small"
                  onClick={(e) => {
                    // Une IP libre de la plage ; plusieurs plages : la plage à choisir.
                    if (ranges.length < 2) return addLine(suggest(ranges[0]?.cidr ?? '')[0]);
                    openContextMenu(
                      e,
                      ranges.map((r) => {
                        const ip = suggest(r.cidr)[0];
                        return { label: r.cidr, side: ip ?? '—', disabled: !ip, onClick: () => addLine(ip) };
                      }),
                    );
                  }}
                >
                  + IP
                </button>
              </div>
            )}
          </div>
        </Field>
        {d && d.ports.length > 0 && (
          <Field label={t('Open ports')} group>
            <PortsDetail d={d} />
          </Field>
        )}
        {at.length > 0 && (
          <Field label="Switch" group>
            <div className="nw-t2 nw-at">
              {at.map((x, k) => (
                <span key={k} className="nw-mono">
                  {x}
                </span>
              ))}
            </div>
          </Field>
        )}
      </fieldset>
    </Modal>
  );
}

/** Les plages : celles vues sur les cartes du serveur (nom, ST 2110) et celles créées à la main
 * (un réseau `10.0.20.0/24`, ou de `10.0.0.100` à `10.0.0.199`). */
function RangesDialog({ ranges, onClose, onDone }: { ranges: IpRange[]; onClose: () => void; onDone: () => void }) {
  interface Row {
    key: number;
    was: string | null;
    range: string;
    name: string;
    st2110: boolean;
    manual: boolean;
    iface: string;
  }
  const [rows, setRows] = useState<Row[]>(() => ranges.map((r) => ({ key: ++lineKey, was: r.cidr, range: r.cidr, name: r.name, st2110: r.st2110, manual: r.manual, iface: r.iface })));
  const [gone, setGone] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [added, setAdded] = useState<number | null>(null);
  const set = (key: number, x: Partial<Row>) => setRows(rows.map((r) => (r.key === key ? { ...r, ...x } : r)));
  const changed = (r: Row) => {
    const o = ranges.find((x) => x.cidr === r.was);
    return !o || o.name !== r.name.trim() || o.st2110 !== r.st2110 || (r.manual && o.cidr !== r.range.trim());
  };
  const save = async () => {
    setBusy(true);
    try {
      for (const k of gone) await api('POST', '/api/ranges/remove', { range: k });
      for (const r of rows.filter((x) => x.range.trim() && changed(x))) {
        await api('POST', '/api/ranges', { was: r.was ?? undefined, range: r.range.trim(), name: r.name, st2110: r.st2110 });
      }
      onDone();
    } catch (e) {
      toast(friendly(e), 'error');
      setBusy(false);
    }
  };
  return (
    <Modal
      wide
      title={t('Ranges')}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <button
            type="button"
            className="st-btn"
            onClick={() => {
              const n: Row = { key: ++lineKey, was: null, range: '', name: '', st2110: false, manual: true, iface: '' };
              setRows([...rows, n]);
              setAdded(n.key);
            }}
          >
            + {t('Range')}
          </button>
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
      <table className="nw-ranges">
        <thead>
          <tr>
            <th>{t('Name')}</th>
            <th>{t('Range')}</th>
            <th>ST 2110</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.key}>
              <td>
                <input value={r.name} placeholder="—" onChange={(e) => set(r.key, { name: e.target.value })} />
              </td>
              <td>
                {r.manual ? (
                  <input className="nw-mono" value={r.range} placeholder="10.0.20.0/24" autoFocus={added === r.key} onChange={(e) => set(r.key, { range: e.target.value })} />
                ) : (
                  <span className="nw-mono nw-t2">
                    {r.range} {r.iface && <span className="nw-muted">{r.iface}</span>}
                  </span>
                )}
              </td>
              <td>
                <input type="checkbox" className="nw-tick" checked={r.st2110} aria-label="ST 2110" onChange={(e) => set(r.key, { st2110: e.target.checked })} />
              </td>
              <td className="nw-act">
                {r.manual && (
                  <button
                    type="button"
                    className="nw-reset"
                    aria-label={t('Remove')}
                    title={t('Remove')}
                    onClick={() => {
                      if (r.was) setGone([...gone, r.was]);
                      setRows(rows.filter((x) => x.key !== r.key));
                    }}
                  >
                    <Trash2 size={13} />
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Modal>
  );
}
