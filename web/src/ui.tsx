// Les petites pièces communes : icônes des types, points des réseaux multicast, onglets du bas,
// chiffres.
import type { ReactNode } from 'react';
import {
  ArrowLeftRight,
  AudioLines,
  AudioWaveform,
  BatteryCharging,
  Box,
  BrickWall,
  Cctv,
  CircleDot,
  CircleHelp,
  CircuitBoard,
  Clock,
  Database,
  Disc3,
  FileInput,
  FileOutput,
  Gamepad2,
  Headset,
  Keyboard,
  Laptop,
  LayoutGrid,
  Activity,
  Monitor,
  Network,
  Phone,
  Printer,
  Router,
  Server,
  SlidersHorizontal,
  SlidersVertical,
  Video,
  Wifi,
  type LucideIcon,
} from 'lucide-react';
import { locale, t } from '@strata/ui';

/** Un switch : la façade et ses ports. */
export function SwitchIcon({ size = 16 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <rect x="2" y="7" width="20" height="10" rx="2" />
      <path d="M6 12h.01M10 12h.01M14 12h.01M18 12h.01" />
    </svg>
  );
}

/** Les types d'équipements, par famille (code, nom, famille) ; les codes sont ceux du serveur
 * (src/api.rs, KINDS). */
export const KINDS: [string, string, string][] = [
  ['sw', 'Switch', 'Network'],
  ['rtr', 'Router', 'Network'],
  ['fw', 'Firewall', 'Network'],
  ['ap', 'Wi-Fi access point', 'Network'],
  ['cam', 'Camera', 'Video'],
  ['ptz', 'PTZ head', 'Video'],
  ['ccu', 'CCU', 'Video'],
  ['mix', 'Video mixer', 'Video'],
  ['mon', 'Multiviewer', 'Video'],
  ['disp', 'Monitor', 'Video'],
  ['gw', 'Gateway', 'Video'],
  ['card', 'I/O card', 'Video'],
  ['conv', 'Converter', 'Video'],
  ['enc', 'Encoder', 'Video'],
  ['dec', 'Decoder', 'Video'],
  ['rec', 'Recorder / video server', 'Video'],
  ['aud', 'Audio console', 'Audio'],
  ['aif', 'Audio interface', 'Audio'],
  ['icom', 'Intercom', 'Audio'],
  ['clk', 'Clock / PTP grandmaster', 'Sync'],
  ['sync', 'Sync generator', 'Sync'],
  ['srv', 'Server', 'IT'],
  ['pc', 'Workstation', 'IT'],
  ['nas', 'Storage / NAS', 'IT'],
  ['kvm', 'KVM', 'IT'],
  ['prt', 'Printer', 'IT'],
  ['tel', 'IP phone', 'IT'],
  ['ups', 'UPS / PDU', 'IT'],
  ['ctl', 'Controller', 'Other'],
  ['tally', 'Tally', 'Other'],
  ['other', 'Other', 'Other'],
  ['q', 'Unknown', 'Other'],
];

/** Les types en options de liste, groupés par famille. */
export const kindOptions = (size = 14) => KINDS.map(([k, l, g]) => ({ value: k, label: t(l), group: t(g), icon: <KindIcon kind={k} size={size} /> }));

const ICONS: Record<string, LucideIcon> = {
  rtr: Router,
  fw: BrickWall,
  ap: Wifi,
  cam: Video,
  ptz: Cctv,
  ccu: SlidersVertical,
  mix: SlidersHorizontal,
  mon: LayoutGrid,
  disp: Monitor,
  gw: ArrowLeftRight,
  card: CircuitBoard,
  conv: Network,
  enc: FileInput,
  dec: FileOutput,
  rec: Disc3,
  aud: AudioLines,
  aif: AudioWaveform,
  icom: Headset,
  clk: Clock,
  sync: Activity,
  srv: Server,
  pc: Laptop,
  nas: Database,
  kvm: Keyboard,
  prt: Printer,
  tel: Phone,
  ups: BatteryCharging,
  ctl: Gamepad2,
  tally: CircleDot,
  other: Box,
  q: CircleHelp,
};

export function KindIcon({ kind, size = 16 }: { kind: string; size?: number }) {
  if (kind === 'sw') return <SwitchIcon size={size} />;
  const I = ICONS[kind] ?? CircleHelp;
  return <I size={size} />;
}

export function kindName(kind: string): string {
  return t(KINDS.find(([k]) => k === kind)?.[1] ?? 'Unknown');
}

/** Le point d'un réseau multicast de la convention : rouge A, bleu B (seulement là). */
export function NetDot({ net }: { net: 'a' | 'b' }) {
  return <span className={`nw-dot ${net === 'a' ? 'red' : 'blue'}`} />;
}

export function Dot({ tone, hollow }: { tone?: string; hollow?: boolean }) {
  return <span className={`nw-dot ${tone ?? ''} ${hollow ? 'hollow' : ''}`} />;
}

export interface Tab<T extends string> {
  value: T;
  label: ReactNode;
  count?: number;
}

/** Les onglets du bas de page. */
export function BottomTabs<T extends string>({ tabs, value, onChange }: { tabs: Tab<T>[]; value: T; onChange: (v: T) => void }) {
  return (
    <div className="nw-tabs">
      {tabs.map((x) => (
        <button key={x.value} type="button" className={x.value === value ? 'on' : ''} onClick={() => onChange(x.value)}>
          {x.label}
          {x.count !== undefined && <small>{x.count}</small>}
        </button>
      ))}
    </div>
  );
}

export function Kpi({ label, value, unit }: { label: string; value: ReactNode; unit?: ReactNode }) {
  return (
    <div className="nw-kpi">
      <small>{label}</small>
      <b>{value}</b>
      {unit !== undefined && <em>{unit}</em>}
    </div>
  );
}

/** « à l'instant », « il y a 5 min », « Jamais ». */
export function ago(ms: number, now: number): string {
  if (!ms) return t('Never');
  const s = Math.max(0, (now - ms) / 1000);
  if (s < 90) return t('just now');
  const m = Math.round(s / 60);
  if (m < 60) return t('{n} min ago', { n: m });
  const h = Math.round(m / 60);
  if (h < 48) return t('{n} h ago', { n: h });
  return t('{n} d ago', { n: Math.round(h / 24) });
}

/** Un débit en Gb/s, à une décimale. */
export function gbps(bps: number): string {
  const g = bps / 1e9;
  return g >= 100 ? g.toFixed(0) : g.toFixed(1);
}

/** Un débit lisible : G, M ou k. */
export function rate(bps: number): string {
  if (bps >= 1e9) return `${(bps / 1e9).toFixed(1)} G`;
  if (bps >= 1e6) return `${(bps / 1e6).toFixed(0)} M`;
  if (bps >= 1e3) return `${(bps / 1e3).toFixed(0)} k`;
  return `${bps}`;
}

export function speedText(bps: number): string {
  if (!bps) return '—';
  return bps >= 1e9 ? `${bps / 1e9}G` : `${bps / 1e6}M`;
}

export function clock(ms: number, tz?: string | null, seconds = false): string {
  try {
    return new Date(ms).toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit', second: seconds ? '2-digit' : undefined, timeZone: tz ?? undefined });
  } catch {
    return new Date(ms).toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' });
  }
}

export const PART_NAME: Record<number, string> = {
  20: 'Video',
  22: 'JPEG XS video',
  30: 'PCM audio',
  31: 'AES3 audio',
  40: 'ANC',
  41: 'Metadata',
  43: 'Subtitles',
};

export const FAMILY: Record<number, number> = { 20: 2, 22: 2, 30: 3, 31: 3, 40: 4, 41: 4, 43: 4 };

/** Télécharge une adresse de l'API (un fichier). */
export function download(path: string) {
  const a = document.createElement('a');
  a.href = path;
  a.download = '';
  document.body.appendChild(a);
  a.click();
  a.remove();
}

/** Depuis combien de temps un switch tourne : « 41 j », « 5 h ». */
export function uptime(sec: number): string {
  if (!sec) return '';
  const d = Math.floor(sec / 86400);
  return d >= 1 ? t('{n} d', { n: d }) : t('{n} h', { n: Math.floor(sec / 3600) });
}
