// L'onglet « 2110 » d'un switch média : PTP, multicast, QoS, MTU en bref, puis des vérifications
// (ok, à vérifier, problème), chacune avec un conseil court et la commande NX-OS à regarder. En
// lecture seule : d'après l'état relevé et la configuration (lue à l'ouverture).
import { t } from '@strata/ui';
import { Check, Copy } from 'lucide-react';
import { useState } from 'react';
import { usePoll } from './poll';
import { Dot, NetDot } from './ui';

export interface Check2110 {
  id: string;
  level: 'ok' | 'warn' | 'bad';
  items: string[];
  cmd: string;
}

export interface View2110 {
  side: 'a' | 'b' | 'g';
  config: boolean;
  ptp: { clock: string; domain: string; grandmaster: string; offset: number | null; delay: number | null; priority1: string | null; profiles: string[]; roles: Record<string, number> };
  mcast: { groups: number; snooping: boolean | null; queriers: { vlan: string; ip: string }[] | null; igmpV3: boolean | null; pim: boolean | null; ssm: string | null; nbm: boolean | null; nbmMode: string | null };
  qos: { dscp: number[] | null; ports: number | null };
  mtu: { jumbo: number | null; ports: number[] };
  storm: number | null;
  checks: Check2110[];
}

/** Le titre d'une vérification selon son état, et son conseil. */
const TEXT: Record<string, { ok: string; ko: string; tip: string }> = {
  'ptp-off': { ok: 'PTP on', ko: 'PTP off', tip: 'feature ptp, and ptp on media ports.' },
  'ptp-lock': { ok: 'PTP locked to {v}', ko: 'PTP not locked to a grandmaster', tip: 'No Slave port: check the link to the grandmaster and the domain.' },
  'ptp-offset': { ok: 'PTP corrections {v} ns', ko: 'PTP corrections {v} ns', tip: 'Aim under 500 ns: check load and PTP QoS.' },
  'ptp-ports': { ok: 'PTP ports stable', ko: 'PTP ports not stable: {v}', tip: 'Expected: Master, Slave or Passive.' },
  'ptp-missing': { ok: 'PTP on media ports', ko: 'Flows without PTP: {v}', tip: 'Enable ptp on 2110 device ports.' },
  'ptp-domain': { ok: 'PTP domain', ko: 'PTP domain {v}', tip: 'SMPTE 2059-2 / AES67: domain 127 as a rule.' },
  'igmp-snooping': { ok: 'IGMP snooping on', ko: 'IGMP snooping off', tip: 'Without snooping, multicast floods every port.' },
  'igmp-querier': { ok: 'IGMP querier on media VLANs', ko: 'No IGMP querier: VLAN {v}', tip: 'Without a querier, joins expire: flows stop or flood.' },
  'qos-ports': { ok: 'Ingress QoS on media ports', ko: 'No ingress QoS: {v}', tip: 'An ingress QoS policy on every port, PTP first.' },
  'qos-ptp': { ok: 'DSCP 46 class (PTP)', ko: 'No DSCP 46 class (PTP)', tip: 'PTP in DSCP 46 (EF), media in 34 (AF41).' },
  storm: { ok: 'No multicast storm-control', ko: 'Multicast storm-control: {v}', tip: 'It drops 2110 packets: remove it from media ports.' },
  load: { ok: 'Links under 80 %', ko: 'Busy links: {v}', tip: 'Keep headroom for redundancy and bursts.' },
  errors: { ok: 'No recent errors', ko: 'Recent errors: {v}', tip: 'Check cable, module or optics.' },
  mtu: { ok: 'Jumbo MTU between switches', ko: 'MTU between switches: {v}', tip: 'Jumbo (9216) on links between switches.' },
  redblue: { ok: 'Network {side} kept apart', ko: 'Link to the other network: {v}', tip: 'ST 2022-7: networks A and B never meet.' },
};

export function checkTitle(c: Check2110, side: string): string {
  const x = TEXT[c.id];
  if (!x) return c.id;
  const v = c.items.join(', ');
  return t(c.level === 'ok' ? x.ok : x.ko, { v, side: side.toUpperCase() });
}

export function CopyCmd({ cmd }: { cmd: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="nw-cmd nw-mono"
      title={t('Copy')}
      onClick={() =>
        void navigator.clipboard?.writeText(cmd).then(() => {
          setDone(true);
          setTimeout(() => setDone(false), 1200);
        })
      }
    >
      {cmd}
      {done ? <Check size={11} /> : <Copy size={11} />}
    </button>
  );
}

const yes = (b: boolean | null | undefined) => (b === null || b === undefined ? '—' : b ? t('Yes') : t('No'));

function Card({ title, rows }: { title: string; rows: [string, React.ReactNode][] }) {
  return (
    <div className="nw-2110c">
      <b>{title}</b>
      <dl>
        {rows.map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd className="nw-mono" title={typeof v === 'string' || typeof v === 'number' ? String(v) : undefined}>
              {v ?? '—'}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

export function St2110({ id }: { id: string }) {
  const [v] = usePoll<View2110>(`/api/switches/${id}/st2110`, 30_000);
  if (!v) return null;
  const order = { bad: 0, warn: 1, ok: 2 };
  const checks = [...v.checks].sort((a, b) => order[a.level] - order[b.level]);
  const roles = Object.entries(v.ptp.roles)
    .map(([r, n]) => `${r} ${n}`)
    .join(' · ');
  const tone = { ok: 'ok', warn: 'warn', bad: 'bad' } as const;
  return (
    <div className="nw-2110">
      <div className="nw-2110s">
        <Card
          title="PTP"
          rows={[
            [t('Clock'), v.ptp.clock || 'Boundary clock'],
            [t('Domain'), v.ptp.domain || '—'],
            ['Grandmaster', v.ptp.grandmaster || '—'],
            [t('Profiles'), v.ptp.profiles.length ? v.ptp.profiles.join(' · ') : '—'],
            ['Priority1', v.ptp.priority1 ?? '—'],
            ['Offset · ' + t('Delay'), v.ptp.offset !== null ? `${v.ptp.offset} ns · ${v.ptp.delay ?? '—'} ns` : '—'],
            [t('Ports'), roles || '—'],
          ]}
        />
        <Card
          title="Multicast"
          rows={[
            [t('Groups'), v.mcast.groups],
            ['IGMP snooping', yes(v.mcast.snooping)],
            ['Querier', v.mcast.queriers ? v.mcast.queriers.map((q) => `VLAN ${q.vlan}`).join(' · ') || '—' : '—'],
            ['IGMPv3', yes(v.mcast.igmpV3)],
            ['PIM', v.mcast.pim ? `sparse-mode${v.mcast.ssm ? ` · SSM ${v.mcast.ssm}` : ''}` : yes(v.mcast.pim)],
            ['NBM', v.mcast.nbm ? v.mcast.nbmMode || t('Yes') : yes(v.mcast.nbm)],
          ]}
        />
        <Card
          title="QoS"
          rows={[
            ['DSCP', v.qos.dscp ? v.qos.dscp.join(' · ') || '—' : '—'],
            [t('Ports with a policy'), v.qos.ports ?? '—'],
            ['Storm-control', v.storm === null ? '—' : v.storm ? `${v.storm} ${t('ports')}` : t('No')],
          ]}
        />
        <Card
          title={t('Network')}
          rows={[
            [
              t('Network'),
              v.side === 'g' ? (
                '—'
              ) : (
                <span className="nw-ab">
                  <NetDot net={v.side} />
                  {v.side.toUpperCase()}
                </span>
              ),
            ],
            ['MTU', v.mtu.ports.join(' · ') || '—'],
            ['Jumbo', v.mtu.jumbo ?? '—'],
          ]}
        />
      </div>
      <table className="nw-checks">
        <tbody>
          {checks.map((c) => (
            <tr key={c.id}>
              <td className="nw-ck-s">
                <Dot tone={tone[c.level]} />
              </td>
              <td>
                <span className={c.level === 'ok' ? 'nw-t2' : ''}>{checkTitle(c, v.side)}</span>
                {c.level !== 'ok' && <small className="nw-muted nw-ck-tip">{t(TEXT[c.id]?.tip ?? '')}</small>}
              </td>
              <td className="nw-ck-c">
                <CopyCmd cmd={c.cmd} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
