// La page Équipements : ce que le scan voit sur les réseaux du serveur (gestion, média A, média B),
// les équipements déclarés à la main, le plan des IP fixes, ses écarts et ses conflits.
import { useEffect, useMemo, useState } from 'react';
import { Download, RefreshCw } from 'lucide-react';
import { Dropdown, Field, Modal, Segmented, confirmDialog, openContextMenu, t, tc, toast } from '@strata/ui';
import { api } from './api';
import { friendly } from './errors';
import { usePoll } from './poll';
import type { Device, Devices as DevicesT, Me, Net, NetInfo } from './types';
import { BottomTabs, Dot, KINDS, KindIcon, Kpi, NETS, NetDot, ago, clock, download, kindName, netName } from './ui';

type Filter = '' | '2110' | 'other' | 'new' | 'nofix' | 'conf' | 'off';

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
    case 'conf':
      return d.conflict;
    case 'off':
      return !d.online;
    default:
      return true;
  }
}

function IpCell({ d, n }: { d: Device; n: Net }) {
  const i = d.ifs[n];
  const cell = d.cells[n];
  if (cell === 'absent') return <span className="nw-tag warn">{t('Absent')}</span>;
  const ip = i?.ip || i?.want || '';
  if (!ip) return <span className="nw-muted">—</span>;
  if (cell === 'conflict')
    return (
      <>
        <span className="nw-mono nw-bad-text">{ip}</span> <span className="nw-tag bad">{t('Conflict')}</span>
      </>
    );
  if (cell === 'dhcp')
    return (
      <>
        <span className="nw-mono nw-t2">{ip}</span> <span className="nw-tag">DHCP</span>
      </>
    );
  if (cell === 'diff')
    return (
      <span title={`${t('Fixed IP')} ${i?.want}`}>
        <span className="nw-mono nw-t2">{ip}</span> <span className="nw-tag warn nw-mono">{i?.want}</span>
      </span>
    );
  return <span className="nw-mono">{ip}</span>;
}

export function Devices({ me, focus }: { me: Me; focus?: string }) {
  const [data, refresh] = usePoll<DevicesT>('/api/devices', 5000);
  const [net, setNet] = useState<'' | Net>('');
  const [filter, setFilter] = useState<Filter>('');
  const [open, setOpen] = useState<Device | 'new' | null>(null);
  const [sel, setSel] = useState<string | null>(focus ?? null);
  const devices = data?.devices ?? [];
  useEffect(() => {
    if (!focus || !data) return;
    const d = data.devices.find((x) => x.id === focus);
    if (d) {
      setSel(d.id);
      setOpen(d);
    }
  }, [focus, data === null]);
  const inNet = devices.filter((d) => !net || d.ifs[net]);
  const rows = inNet.filter((d) => keep(d, filter));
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
        {me.rights.manage && (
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
          <table>
            <thead>
              <tr>
                <th>{t('Name')}</th>
                <th>{t('Type')}</th>
                <th>{t('Vendor')}</th>
                <th>MAC</th>
                <th>{t('Management')}</th>
                <th>{t('Media A')}</th>
                <th>{t('Media B')}</th>
                <th>{t('ID 2110')}</th>
                <th>{t('Seen')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((d) => (
                <tr
                  key={d.id}
                  className={d.id === sel ? 'sel' : ''}
                  onClick={() => {
                    setSel(d.id);
                    setOpen(d);
                  }}
                >
                  <td>
                    <span className="nw-st">
                      <Dot tone={d.online ? 'ok' : undefined} hollow={!d.seen} />
                      {d.name ? <b className="nw-name">{d.name}</b> : <span className="nw-muted">{t('No name')}</span>}
                      {!d.known && <span className="nw-tag new">{tc('tag', 'New')}</span>}
                    </span>
                  </td>
                  <td>
                    <span className="nw-ty">
                      <KindIcon kind={d.kind} />
                      <span className="nw-t2">{kindName(d.kind)}</span>
                    </span>
                  </td>
                  <td className="nw-t2">{d.vendor || <span className="nw-muted">—</span>}</td>
                  <td className="nw-mono nw-muted">{d.mac || '—'}</td>
                  {NETS.map((n) => (
                    <td key={n}>
                      <IpCell d={d} n={n} />
                    </td>
                  ))}
                  <td className="nw-mono">{d.st2110 && d.id2110 ? d.id2110 : <span className="nw-muted">—</span>}</td>
                  <td className="nw-muted">{d.online ? t('just now') : ago(d.seen, now)}</td>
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
          { value: 'conf', label: t('Conflicts'), count: count('conf') },
          { value: 'off', label: t('Offline'), count: count('off') },
        ]}
      />
      {open && (
        <DeviceDialog
          d={open === 'new' ? null : open}
          all={devices}
          nets={nets}
          readOnly={!me.rights.manage}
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
  const [busy, setBusy] = useState(false);
  const seenMac = !!d && d.seen > 0 && !!d.mac;
  const at = NETS.map((n) => d?.ifs[n]?.at).filter(Boolean) as string[];
  const save = async () => {
    setBusy(true);
    const body = { name, kind, mac: seenMac ? '' : mac, st2110: st, id2110: st ? Number(id) || 0 : 0, assign, want };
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
    if (!d) return;
    if (!(await confirmDialog({ title: t('Remove {name}?', { name: d.name || d.mac || t('this device') }), confirm: t('Remove'), danger: true }))) return;
    try {
      await api('DELETE', `/api/devices/${d.id}`);
      onDone();
    } catch (e) {
      toast(friendly(e), 'error');
    }
  };
  const title = (
    <span className="nw-mh">
      <span>{d?.name || t('New device')}</span>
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
          {d && !fresh && !readOnly && (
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
            <input value={name} onChange={(e) => setName(e.target.value)} placeholder="CAM 5" autoFocus={!d} />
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
                  <span className={`nw-mono ${bad ? 'nw-bad-text' : 'nw-muted'}`} title={bad && d ? d.with.map((w) => all.find((x) => x.id === w)?.name || w).join(', ') : undefined}>
                    {i?.ip || (d ? '—' : '')}
                  </span>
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
