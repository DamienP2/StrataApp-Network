// Ce que renvoie le serveur de Network.
export type Net = 'g' | 'a' | 'b';
export type Cell = 'none' | 'fixed' | 'unset' | 'dhcp' | 'diff' | 'conflict' | 'absent';
/** Le badge d'une adresse : calculé, ou choisi à la main. */
export type Mode = 'auto' | 'fixed' | 'dhcp';
/** D'où vient un nom trouvé sur le réseau. */
export type NameSrc = 'lldp' | 'dns' | 'mdns' | 'netbios';

export interface Me {
  user: { id: string; name: string; display: string; admin: boolean; lang: string; theme: string };
  rights: { access: boolean; manage: boolean; switches: boolean };
  version: string;
  server: string;
  timezone: string | null;
  now: number;
  demo: boolean;
  cockpit: string | null;
}

export interface NetInfo {
  net: Net;
  iface: string;
  ip: string;
  cidr: string;
  prefix: number;
}

export interface IfaceView {
  mac: string;
  ip: string;
  want: string;
  seen: number;
  at: string;
  mode: Mode;
}

export interface Device {
  id: string;
  /** Le nom saisi à la main ("" : aucun). */
  name: string;
  /** Le nom trouvé sur le réseau. */
  auto: { name: string; src: NameSrc } | null;
  kind: string;
  vendor: string;
  mac: string;
  st2110: boolean;
  id2110: number;
  assign: 'dhcp' | 'manual';
  manual: boolean;
  known: boolean;
  seen: number;
  first: number;
  online: boolean;
  nofix: boolean;
  dhcp: boolean;
  conflict: boolean;
  with: string[];
  cells: Partial<Record<Net, Cell>>;
  /** Le switch dont le snooping DHCP a vu le bail. */
  dhcpBy: Partial<Record<Net, string>>;
  ifs: Partial<Record<Net, IfaceView>>;
  flows: number;
}

export interface Devices {
  nets: NetInfo[];
  devices: Device[];
  scanning: boolean;
  scanned: number;
  dhcp: number;
  now: number;
}

export interface PtpView {
  clock: string;
  domain: number | null;
  grandmaster: string;
  slave: boolean;
  locked: boolean;
  offset: number | null;
  delay: number | null;
  ports: number;
}

export type Role = 'spine' | 'leaf' | 'access';

export interface SwitchSum {
  id: string;
  name: string;
  host: string;
  port: number;
  user: string;
  net: Net;
  role: Role;
  hasSecret: boolean;
  tone: 'ok' | 'warn' | 'bad' | 'off';
  at: number;
  reachable: boolean;
  error: string;
  model: string;
  os: string;
  hostname: string;
  uptime: number;
  cpu: number | null;
  mem: number | null;
  temp: number | null;
  active: number;
  total: number;
  inBps: number;
  groups: number;
  ptp: PtpView;
}

export interface Port {
  name: string;
  state: 'up' | 'down' | 'off' | 'warn' | 'err';
  up: boolean;
  adminUp: boolean;
  speed: number;
  inBps: number;
  outBps: number;
  errors: number;
  recent: number;
  desc: string;
  vlan: string;
  mtu: number;
  ptp: string;
  groups: number;
  device: string;
  load: number;
}

export interface McastGroup {
  group: string;
  vlan: string;
  source: string | null;
  iif: string;
  ports: string[];
  flow: { name: string; part: number; n: number } | null;
  convention: boolean;
}

export interface SwEvent {
  at: number;
  port: string;
  kind: string;
  value: string;
}

export interface SwitchFull extends SwitchSum {
  ports: Port[];
  mcast: McastGroup[];
  log: SwEvent[];
  ptpPorts: [string, string][];
}

export interface TNode {
  id: string;
  kind: string;
  name: string;
  ip: string;
  ips: Partial<Record<Net, string>>;
  net: Net | null;
  role: Role | null;
  tone: string;
  offline: boolean;
  conflict: boolean;
  device: string | null;
  switch: string | null;
}

export interface TLink {
  from: string;
  to: string;
  net: Net;
  load: number;
  count: number;
  speed: number;
  offline: boolean;
  ports: string[];
}

export interface Run {
  part: number;
  count: number;
}

export interface Emitter {
  device: string;
  name: string;
  mac: string;
  ip: string;
  id: number;
  reserved: [number, number];
  runs: Run[];
  count: number;
  gaps: number;
}

export interface Row {
  part: number;
  n: number;
  a: string;
  b: string;
  port: number;
  usedBy: string[];
  seen: boolean;
}

export interface Proposal {
  n: number;
  a: string;
  b: string;
  port: number;
  inPlan: boolean;
}

export interface Deviation {
  device: string | null;
  name: string;
  part: number | null;
  seenA: string | null;
  seenB: string | null;
  seenPort: number | null;
  switches: string[];
  reason: 'convention' | 'plan';
  proposal: Proposal | null;
}

export type Problem =
  | { kind: 'duplicate'; addr: string; a: string; b: string }
  | { kind: 'overlap'; id: number; a: string; b: string }
  | { kind: 'range'; key: string; part: number; flow: number; id: number };

export interface Mcast {
  emitters: Emitter[];
  rows: Record<string, Row[]>;
  problems: Problem[];
  deviations: Deviation[];
  total: number;
  candidates: { id: string; name: string; mac: string; ip: string }[];
  freeId: number;
  parts: number[];
  core: boolean;
}

export interface Preview {
  from: number;
  count: number;
  rows: { n: number; a: string; b: string; port: number }[];
  error: { id: number } | null;
  clash: number[];
  issues: string[];
  reserve: [number, number] | null;
}
