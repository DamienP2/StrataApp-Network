// Ce que renvoie le serveur de Network.
import type { EssKey } from './plan';
/** Le réseau multicast d'un switch : A, B, ou aucun (`g`). */
export type Side = 'a' | 'b' | 'g';
export type Cell = 'none' | 'fixed' | 'unset' | 'dhcp' | 'diff' | 'conflict';
/** Le badge d'une adresse : calculé, ou choisi (DHCP : sans IP fixe). */
export type Mode = 'auto' | 'fixed' | 'dhcp';
/** D'où vient un nom trouvé sur le réseau. */
export type NameSrc = 'lldp' | 'dns' | 'mdns' | 'netbios';

export interface Me {
  user: { id: string; name: string; display: string; admin: boolean; lang: string; theme: string };
  /** Ce que la personne peut faire (`view` : lire la configuration d'un switch ; `switches` : leurs fiches). */
  rights: Record<'access' | 'manage' | 'delete' | 'scan' | 'ranges' | 'export' | 'multicast' | 'convention' | 'view' | 'ports' | 'switches', boolean>;
  version: string;
  server: string;
  timezone: string | null;
  now: number;
  demo: boolean;
  cockpit: string | null;
}

/** Une plage : le réseau d'une carte du serveur. */
export interface IpRange {
  cidr: string;
  iface: string;
  /** L'adresse du serveur dans la plage (null : la carte n'est plus là). */
  ip: string | null;
  here: boolean;
  /** Le nombre d'IP libres : ni vues, ni déclarées, ni au serveur, ni réseau, ni diffusion. */
  free: number;
  /** Les IP libres, en intervalles `[première, dernière]`, dans l'ordre. */
  gaps: [string, string][];
  /** Son nom saisi. */
  name: string;
  /** Créée à la main (sinon : vue sur une carte du serveur). */
  manual: boolean;
  /** Ses équipements sont ST 2110. */
  st2110: boolean;
  /** Le nombre d'adresses. */
  size: number;
}

/** Une adresse d'un équipement. */
export interface AddrView {
  /** Sa plage ("" : aucune). */
  range: string;
  mac: string;
  ip: string;
  want: string;
  seen: number;
  at: string;
  mode: Mode;
  /** L'IP fixe par une réservation DHCP. */
  reserve: boolean;
  cell: Cell;
  /** Le switch dont le snooping DHCP a vu le bail. */
  by: string;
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
  manual: boolean;
  known: boolean;
  seen: number;
  first: number;
  online: boolean;
  nofix: boolean;
  dhcp: boolean;
  conflict: boolean;
  with: string[];
  /** Les plages des équipements ST 2110 où il n'a rien. */
  absent: string[];
  /** Ses adresses, dans l'ordre des IP. */
  addrs: AddrView[];
  flows: number;
  /** Ses ports TCP ouverts (vus au dernier scan), dans l'ordre. */
  ports: OpenPort[];
}

/** Un port ouvert : son IP, son numéro, le service reconnu ; `web` : une page à ouvrir. */
export interface OpenPort {
  ip: string;
  port: number;
  service: string;
  web?: 'http' | 'https';
}

export interface Devices {
  ranges: IpRange[];
  devices: Device[];
  scanning: boolean;
  scanned: number;
  dhcp: number;
  now: number;
}

export interface PtpView {
  /** on : PTP répond ; off : commandes refusées (`feature ptp` absente) ; unread : réponse illisible ; '' : pas lu. */
  status: '' | 'on' | 'off' | 'unread';
  /** Les commandes PTP illisibles et pourquoi. */
  unread: string[];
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
  net: Side;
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
  duplex?: string;
  /** Le module (`25Gbase-SR`…). */
  media?: string;
}

/** La configuration d'un port (`show running-config interface`), ce qui y est écrit. */
export interface PortCfg {
  desc: string;
  shutdown: boolean;
  mode: string;
  accessVlan: number | null;
  nativeVlan: number | null;
  allowed: string;
  mtu: number | null;
  speed: string;
  duplex: string;
  fec: string;
  channel: number | null;
  channelMode: string;
  policies: string[];
  ptp: boolean;
  ptpOpts: string[];
  ip: string[];
  vrf: string;
  pim: boolean;
  stp: string[];
  lldpOff: string[];
}

/** Un voisin LLDP. */
export interface Neighbor {
  local: string;
  name: string;
  port: string;
  chassis: string;
  mgmt: string | null;
  desc: string;
}

export interface PortDetail {
  history: [number, number, number][];
  groups: string[];
  config: PortCfg | null;
  lldp: Neighbor | null;
}

export interface McastGroup {
  group: string;
  vlan: string;
  source: string | null;
  iif: string;
  ports: string[];
  /** L'essence du plan : son émetteur, sa norme, son flux (0 : hors flux), sa place. */
  flow: { name: string; part: number; n: number; slot: EssKey | 'extra' } | null;
  convention: boolean;
}

export interface SwEvent {
  at: number;
  port: string;
  kind: string;
  value: string;
}

/** Un VLAN d'un switch : ses ports sans étiquette (accès, natif) et avec (trunk). */
export interface Vlan {
  id: number;
  name: string;
  state: string;
  untagged: string[];
  tagged: string[];
}

export interface SwitchFull extends SwitchSum {
  ports: Port[];
  mcast: McastGroup[];
  log: SwEvent[];
  ptpPorts: [string, string][];
  vlans?: Vlan[];
  faceplate?: Faceplate;
  /** Un switch média (réseau A ou B, ou dans une plage ST 2110) : l'onglet 2110. */
  st2110?: boolean;
}

/** La façade d'un switch : celle de son modèle (catalogue), sinon bâtie d'après ses ports. */
export interface Faceplate {
  model: string | null;
  id: string;
  vendor: string;
  part: string;
  source: string;
  portsSource: string;
  driver: boolean;
  verified: { ports: boolean; layout: boolean } | null;
  note: string;
  units: { name: string; blocks: FaceBlock[] }[];
}

export interface FaceBlock {
  kind: string;
  rows: number;
  order: string;
  group: number;
  uplink: boolean;
  slots: { label: string; port: string | null; subs: string[] }[];
}

export interface TNode {
  id: string;
  kind: string;
  name: string;
  ip: string;
  ips: { range: string; ip: string }[];
  side: Side | null;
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
  /** Les plages qui passent par ce lien. */
  ranges: string[];
  /** Le switch joint par son port de gestion. */
  mgmt: string | null;
  conflict: boolean;
  load: number;
  count: number;
  speed: number;
  offline: boolean;
  ports: string[];
}

/** Un équipement à choisir : de quoi le chercher. */
export interface PickItem {
  id: string;
  name: string;
  mac: string;
  ip: string;
  ips: string[];
  vendor: string;
  kind: string;
  id2110: number;
}

/** Une essence d'un flux : sa norme, ses adresses A (rouge) et B (bleu), son port. */
export interface Ess {
  part: number;
  /** Son n° dans l'essence (le 4e octet, au-delà de 254 sur l'ID suivant). */
  f: number;
  /** null : pas envoyée sur ce réseau (un flux du Core). */
  a: string | null;
  b: string | null;
  port: number;
  usedBy: string[];
  seen: boolean;
  /** Une adresse du Core saisie à la main, hors de la convention. */
  manual?: boolean;
  /** Ce qui est saisi à la main (un flux de Network). */
  hand?: ('a' | 'b' | 'port')[];
}

/** Un flux d'un émetteur, comme dans le Core : une vidéo, deux audios, l'ANC. */
export interface Flow {
  n: number;
  name: string;
  /** null : absente (un plan d'avant 0.5.0, un audio seul). */
  video: Ess | null;
  audio: [Ess | null, Ess | null];
  anc: Ess | null;
}

export interface Emitter extends Omit<PickItem, 'id'> {
  device: string;
  /** Le nom saisi ("" : celui trouvé sur le réseau). */
  label: string;
  id: number;
  reserved: [number, number];
  flows: Flow[];
  /** Ses données hors flux (2110-41, -43). */
  extras: (Ess | null)[];
  count: number;
  /** Ses écarts. */
  gaps: number;
  /** L'émetteur du Core : ses flux envoyés, réglés dans le Core (lecture seule). */
  core: boolean;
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
  /** La convention tenue par Network (celle du Core avant son import). */
  convention: Convention;
  /** Son motif : « 239.{E}{R}.{ID}.{F} ». */
  pattern: string;
  /** Le Core répond (ses flux envoyés sont dans le plan). */
  fromCore: boolean;
  problems: Problem[];
  deviations: Deviation[];
  total: number;
  candidates: PickItem[];
  freeId: number;
  parts: number[];
  core: boolean;
}

export interface Preview {
  count: number;
  flows: Flow[];
  error: { id: number } | null;
  clash: number[];
  reserve: [number, number] | null;
}

/** La convention d'adressage : {prefix}.{E}{R}.{ID}.{F}, un port par norme. */
export interface Convention {
  prefix: number;
  /** Le chiffre E de chaque essence. */
  e: { video: number; audio: number; data: number };
  /** Le chiffre R de chaque réseau. */
  r: { a: number; b: number };
  /** Le port de chaque norme ST 2110 (« 20 », « 22 »…). */
  ports: Record<string, number>;
  /** La plage des ID d'équipement. */
  ids: [number, number];
  /** L'ID du Core (ses flux envoyés). */
  core: number;
}
