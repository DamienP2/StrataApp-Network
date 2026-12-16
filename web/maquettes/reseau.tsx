// Maquette : Strata Network (0.5.2) avec ses vrais composants et son vrai CSS, sans serveur. Les
// réponses de l'API viennent de la démo (`STRATA_NETWORK_DEMO=1`, reseau-data.json) ; le plan
// multicast se modifie ici comme sur le serveur (adresse ou port saisi en place, doublon refusé,
// retour à la convention). Deux switchs d'autres marques (Netgear M4250, Aruba CX 6300M), que la
// démo ne simule pas, montrent leur façade du catalogue (reseau-faces.json). Données reprises par
// docs/maquettes/capture-reseau.mjs ; construite par docs/maquettes/build-reseau.mjs en un seul
// fichier : docs/maquettes/reseau.html. Les plages y sont nommées (Média A et B en ST 2110, une plage
// « PTZ Plateau » créée à la main) ; les plages, un nouvel émetteur et le plan se modifient ici.
// L'onglet PTP des switchs : la relève de la démo, son historique prolongé à une heure (un écart
// passager sur Leaf B1 il y a 8 min, pour les seuils et les événements).
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '@strata/ui/styles.css';
import '../src/network.css';
import { ContextMenuHost, DialogHost, Toasts, addTranslations, installEscape, installTooltips } from '@strata/ui';
import { fr } from '../src/fr';
import { App } from '../src/App';
import type { Convention, Device, Devices, Emitter, Ess, Faceplate, Flow, IpRange, Mcast, SwitchFull, SwitchSum } from '../src/types';
import { rangeSpan } from '../src/devfilter';
import captured from './reseau-data.json';
import faces from './reseau-faces.json';

type Json = Record<string, unknown>;

// Les dates de la démo ramenées à maintenant.
const shift = Date.now() - (captured['/api/me'] as { now: number }).now;
const fresh = (v: unknown): unknown => {
  if (typeof v === 'number') return v > 1.7e12 && v < 1.9e12 ? v + shift : v;
  if (Array.isArray(v)) return v.map(fresh);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, fresh(x)]));
  return v;
};
const db = fresh(captured) as Record<string, unknown>;
const mc = db['/api/multicast'] as Mcast;
const conv: Convention = mc.convention;

/** Un switch d'une autre marque : celui de la démo (Leaf A1), ses ports renommés, sa façade. */
function other(id: string, name: string, model: string, host: string, rename: (p: string) => string | null, speed: (p: string) => number, face: Faceplate): [SwitchSum, SwitchFull] {
  const leaf = db['/api/switches/leaf-a1'] as SwitchFull;
  const ren = (l: string[]) => l.map(rename).filter((x): x is string => !!x);
  const ports = leaf.ports.flatMap((p) => {
    const n = rename(p.name);
    return n ? [{ ...p, name: n, ptp: '', speed: Math.min(p.speed, speed(p.name)) }] : [];
  });
  const vlans = (leaf.vlans ?? []).map((v) => ({ ...v, untagged: ren(v.untagged), tagged: ren(v.tagged) }));
  for (const p of leaf.ports) {
    const d = db[`/api/switches/leaf-a1/port?name=${p.name}`];
    const n = rename(p.name);
    if (d && n) db[`/api/switches/${id}/port?name=${n}`] = d;
  }
  const full: SwitchFull = { ...leaf, ptp: { ...leaf.ptp, status: '', unread: [] }, id, name, model, host, os: '', hostname: name, role: 'access', net: 'g', st2110: false, ports, vlans, faceplate: face, mcast: [], log: [], ptpPorts: [], active: ports.filter((p) => p.up).length, total: ports.length };
  const { ports: _p, mcast: _m, log: _l, ptpPorts: _t, vlans: _v, faceplate: _f, st2110: _s, ...sum } = full;
  return [sum as SwitchSum, full];
}
// Une démo qui vient de démarrer n'a que quelques mesures par port : on prolonge la courbe.
for (const [k, v] of Object.entries(db)) {
  const h = (v as { history?: [number, number, number][] } | null)?.history;
  if (!k.includes('/port?') || !h?.length || h.length >= 30) continue;
  const [t, i, o] = h[h.length - 1];
  const w = (x: number, k: number) => Math.max(0, Math.round(x * (1 + 0.06 * Math.sin(k / 3) + 0.03 * Math.sin(k * 1.7))));
  (v as { history: [number, number, number][] }).history = Array.from({ length: 60 }, (_, k) => [t - (59 - k) * 10000, w(i, k), w(o, k + 5)]);
}

// L'onglet PTP : une heure d'historique (la démo n'en a que quelques minutes), recalé sur
// maintenant ; un écart passager sur Leaf B1 il y a 8 min (au-delà de 500 ns puis de 1 µs).
type PtpPoint = [number, number, number | null, number, number];
for (const [k, v] of Object.entries(db)) {
  const d = v as { hist?: PtpPoint[]; events?: { at: number; port: string; kind: string; value: string }[] } | null;
  if (!k.endsWith('/ptp') || !d?.hist?.length) continue;
  const last = d.hist[d.hist.length - 1];
  const delay = last[2] ?? 412;
  const seed = k.length;
  const bump = [180, 520, 1420, 1260, 880, 540, 260, 120, 40];
  d.hist = Array.from({ length: 360 }, (_, i) => {
    const at = Date.now() - (359 - i) * 10_000;
    const j = i - (359 - 48);
    const o = -4 + 9 * Math.sin(i / 7 + seed) + 4 * Math.sin(i * 1.3) + (k.includes('leaf-b1') && j >= 0 && j < 9 ? bump[j] : 0);
    const w = 6 + 8 * Math.abs(Math.sin(i * 2.1));
    return [at, Math.round(o), Math.round(delay + 4 * Math.sin(i / 40 + seed)), Math.round(o - w), Math.round(o + w)];
  });
  if (k.includes('leaf-b1')) {
    const at = (m: number) => Date.now() - m * 1000;
    d.events = [
      { at: at(400), port: '', kind: 'ptpoffset', value: 'ok -38' },
      { at: at(460), port: '', kind: 'ptpoffset', value: 'bad 1420' },
      { at: at(470), port: '', kind: 'ptpoffset', value: 'warn 520' },
      ...(d.events ?? []),
    ];
    const c = (d as { checks?: { id: string; level: string; args: string[] }[] }).checks?.find((x) => x.id === 'ptp-offset');
    if (c) [c.level, c.args] = ['bad', ['max 1420 ns · 15 min']];
  }
}

// Les plages de la maquette : nommées, les réseaux média ST 2110, une plage créée à la main.
const devs = db['/api/devices'] as Devices;
const NAMES: Record<string, [string, boolean]> = {
  '10.0.0.0/24': ['Gestion', false],
  '10.0.1.0/24': ['Serveurs', false],
  '192.168.10.0/24': ['Média A', true],
  '192.168.20.0/24': ['Média B', true],
};
for (const r of devs.ranges) [r.name, r.st2110] = NAMES[r.cidr] ?? [r.name, r.st2110];
const ptz: IpRange = { cidr: '10.0.0.160-10.0.0.199', iface: '', ip: null, here: false, free: 40, gaps: [['10.0.0.160', '10.0.0.199']], name: 'PTZ Plateau', manual: true, st2110: false, size: 40 };
devs.ranges.splice(1, 0, ptz);
// Ses IP libres ne le sont plus dans le réseau qui la contient.
for (const r of devs.ranges.filter((x) => x.cidr === '10.0.0.0/24')) {
  const out: [string, string][] = [];
  const ip = (n: number) => `10.0.0.${n}`;
  for (const [a, b] of r.gaps) {
    const x = Number(a.split('.')[3]);
    const y = Number(b.split('.')[3]);
    if (y < 160 || x > 199) out.push([a, b]);
    else {
      if (x < 160) out.push([a, ip(159)]);
      if (y > 199) out.push([ip(200), b]);
    }
  }
  r.gaps = out;
  r.free -= 40;
}

/** Une plage créée ou modifiée (nom, ST 2110 ; une plage à la main, aussi ses adresses). */
function setRange(b: Json) {
  const was = devs.ranges.find((r) => r.cidr === b.was);
  const key = String(b.range ?? '').trim();
  const span = rangeSpan(key.replace(/^(\d+\.\d+\.\d+\.)(\d+)-(\d+)$/, '$1$2-$1$3'));
  if ((!was || was.manual) && !span) throw new Refused(400, `bad range ${key}`);
  const cidr = was && !was.manual ? was.cidr : key.includes('-') ? key.replace(/^(\d+\.\d+\.\d+\.)(\d+)-(\d+)$/, '$1$2-$1$3') : key;
  if (devs.ranges.some((r) => r !== was && r.cidr === cidr)) throw new Refused(409, `range ${cidr} already exists`);
  const size = span ? span[1] - span[0] + 1 : (was?.size ?? 0);
  const next: IpRange = { ...(was ?? { iface: '', ip: null, here: false, gaps: [], free: size, manual: true, size }), cidr, name: String(b.name ?? ''), st2110: !!b.st2110 };
  if (was) devs.ranges[devs.ranges.indexOf(was)] = next;
  else devs.ranges.push(next);
}

/** Un équipement créé (par exemple un émetteur pas encore vu sur le réseau). */
function newDevice(b: Json): string {
  const id = `new${devs.devices.length}`;
  const want = ((b.addrs as { want?: string }[] | undefined) ?? [])[0]?.want ?? '';
  const d: Device = {
    id, name: String(b.name ?? ''), auto: null, kind: String(b.kind ?? 'q'), vendor: '', mac: '', st2110: !!b.st2110, id2110: Number(b.id2110) || 0, manual: true, known: true,
    seen: 0, first: Date.now(), online: false, nofix: false, dhcp: false, conflict: false, with: [], absent: [], flows: 0, ports: [],
    addrs: want ? [{ range: '', mac: '', ip: '', want, seen: 0, at: '', mode: 'auto', reserve: false, cell: 'fixed', by: '' }] : [],
  };
  devs.devices.push(d);
  if (d.st2110 && d.id2110) {
    mc.emitters.push({ device: id, name: d.name, label: d.name, id: d.id2110, reserved: [d.id2110, d.id2110], flows: [], extras: [], count: 0, gaps: 0, core: false, mac: '', ip: want, ips: want ? [want] : [], vendor: '', kind: d.kind, id2110: d.id2110 });
    mc.emitters.sort((a, b) => Number(b.core) - Number(a.core) || a.id - b.id);
    recount();
  }
  return id;
}

const eth = (p: string) => Number(/^Eth1\/(\d+)$/.exec(p)?.[1] ?? 0);
const others = [
  other('netgear-av', 'AV Plateau', 'M4250-40G8XF-PoE+', '10.0.0.7', (p) => (eth(p) && eth(p) <= 48 ? `0/${eth(p)}` : null), (p) => (eth(p) <= 40 ? 1e9 : 1e10), faces.netgear as unknown as Faceplate),
  other('aruba-cx', 'Accès Régie', 'CX 6300M (JL659A)', '10.0.0.8', (p) => (eth(p) && eth(p) <= 52 ? `1/1/${eth(p)}` : null), (p) => (eth(p) <= 48 ? 1e9 : 5e10), faces.aruba as unknown as Faceplate),
];
const list = db['/api/switches'] as { switches: SwitchSum[] };
list.switches = [...list.switches, ...others.map((o) => o[0])];
for (const [s, f] of others) db[`/api/switches/${s.id}`] = f;

class Refused extends Error {
  constructor(public status: number, message: string) {
    super(message);
  }
}

/** L'adresse et le port de la convention d'une essence. */
function convOf(id: number, r: Ess): { a: string; b: string; port: number } {
  const e = r.part < 30 ? conv.e.video : r.part < 40 ? conv.e.audio : conv.e.data;
  const idEff = id + Math.floor((r.f - 1) / 254);
  const f = ((r.f - 1) % 254) + 1;
  const at = (net: number) => `${conv.prefix}.${e * 10 + net}.${idEff}.${f}`;
  return { a: at(conv.r.a), b: at(conv.r.b), port: conv.ports[String(r.part)] ?? r.part * 1000 };
}

const slotOf = (f: Flow, slot: string): Ess | null => (slot === 'video' ? f.video : slot === 'audio1' ? f.audio[0] : slot === 'audio2' ? f.audio[1] : slot === 'anc' ? f.anc : null);
const essences = (f: Flow) => [f.video, f.audio[0], f.audio[1], f.anc].filter((x): x is Ess => !!x);

/** Qui porte déjà une de ces adresses (une autre essence du plan). */
function ownerOf(skip: Ess[], ips: string[]): [string, string] | null {
  for (const o of mc.emitters) {
    for (const f of o.flows)
      for (const x of essences(f)) {
        if (skip.includes(x)) continue;
        const ip = ips.find((i) => i === x.a || i === x.b);
        if (ip) return [ip, `${o.name} · ${f.name || f.n}`];
      }
    for (const x of o.extras) {
      if (!x || skip.includes(x)) continue;
      const ip = ips.find((i) => i === x.a || i === x.b);
      if (ip) return [ip, o.name];
    }
  }
  return null;
}

function mcastIp(v: string): string {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(v.trim());
  const o = m ? m.slice(1).map(Number) : [];
  if (!m || o.some((x) => x > 255) || o[0] < 224 || o[0] > 239 || (o[0] === 224 && o[1] === 0 && o[2] === 0)) throw new Refused(400, `${v.trim()} is not a multicast group`);
  return o.join('.');
}

const HAND = ['a', 'b', 'port'] as const;
const handFrom = (id: number, r: Ess) => {
  const c = convOf(id, r);
  return HAND.filter((k) => (k === 'port' ? r.port !== c.port : r[k] !== c[k]));
};

function emitter(device: string): Emitter {
  const e = mc.emitters.find((x) => x.device === device);
  if (!e) throw new Refused(404, 'no such emitter');
  return e;
}

function flowOf(e: Emitter, n: number): Flow {
  const f = e.flows.find((x) => x.n === n);
  if (!f) throw new Refused(404, `no flow ${n}`);
  return f;
}

/** Une adresse ou un port saisi à la main (vide, ou la valeur de la convention : remis). */
function setAddr(e: Emitter, n: number, slot: string, b: { a?: string; b?: string; port?: number }) {
  const r = slotOf(flowOf(e, n), slot);
  if (!r) throw new Refused(404, `no such essence in flow ${n}`);
  const c = convOf(e.id, r);
  const next = { a: r.a ?? c.a, b: r.b ?? c.b, port: r.port };
  if (b.a !== undefined) next.a = b.a.trim() ? mcastIp(b.a) : c.a;
  if (b.b !== undefined) next.b = b.b.trim() ? mcastIp(b.b) : c.b;
  if (b.port !== undefined) {
    if (b.port > 65535) throw new Refused(400, `port ${b.port} out of 1-65535`);
    next.port = b.port || c.port;
  }
  if (next.a === next.b) throw new Refused(400, `${next.a} on both A and B`);
  const who = ownerOf([r], [next.a, next.b]);
  if (who) throw new Refused(409, `${who[0]} already used by ${who[1]}`);
  Object.assign(r, next);
  r.hand = handFrom(e.id, r);
}

/** Remet selon la convention un flux, ou tout l'émetteur ; refusé si une adresse est prise. */
function toConvention(e: Emitter, n?: number) {
  const back = e.flows.filter((f) => n === undefined || f.n === n).flatMap(essences);
  const mine = e.flows.flatMap(essences);
  for (const r of back) {
    const c = convOf(e.id, r);
    const who = ownerOf(mine, [c.a, c.b]);
    if (who) throw new Refused(409, `${who[0]} already used by ${who[1]}`);
  }
  for (const r of back) {
    Object.assign(r, convOf(e.id, r));
    r.hand = [];
  }
}

function ess(e: Emitter, part: number, f: number): Ess {
  const r: Ess = { part, f, a: null, b: null, port: 0, usedBy: [], seen: false, hand: [] };
  return Object.assign(r, convOf(e.id, r));
}

/** Les essences d'un flux : la norme de la vidéo et des audios (0 : sans), l'ANC ; au moins une. */
function setEss(e: Emitter, f: Flow, video: number, audio: number, anc: boolean) {
  if (!video && !audio && !anc) throw new Refused(400, 'a flow needs at least one essence');
  const keep = (r: Ess | null, part: number, fn: number) => (!part ? null : r && r.part === part ? r : ess(e, part, fn));
  f.video = keep(f.video, video, f.n);
  f.audio = [keep(f.audio[0], audio, 2 * f.n - 1), keep(f.audio[1], audio, 2 * f.n)];
  f.anc = anc ? (f.anc ?? ess(e, 40, f.n)) : null;
}

/** Les flux qu'ajouterait « + Flux » : aux premiers numéros libres, selon la convention. */
function newFlows(e: Emitter, count: number, video: number, audio: number, anc: boolean, name: string): Flow[] {
  const used = new Set(e.flows.map((f) => f.n));
  const out: Flow[] = [];
  for (let n = 1; out.length < count; n++) {
    if (used.has(n)) continue;
    const k = out.length;
    const f: Flow = { n, name: !name.trim() ? '' : count > 1 ? `${name.trim()} ${k + 1}` : name.trim(), video: null, audio: [null, null], anc: null };
    setEss(e, f, video, audio, anc);
    out.push(f);
  }
  return out;
}

function recount() {
  for (const e of mc.emitters) e.count = e.flows.length;
  mc.total = mc.emitters.reduce((s, e) => s + e.flows.length, 0);
}

function route(method: string, url: URL, body: Json): unknown {
  const p = url.pathname.replace(/^.*?(\/api\/)/, '/api/');
  if (method === 'GET') {
    if (p === '/api/me') return { ...(db[p] as Json), now: Date.now() };
    if (p === '/api/multicast') return mc;
    if (p === '/api/multicast/preview') {
      const q = url.searchParams;
      const e = emitter(q.get('device') ?? '');
      const count = Number(q.get('count')) || 1;
      return { count, flows: newFlows(e, Math.min(count, 8), Number(q.get('video')), Number(q.get('audio')), q.get('anc') !== 'false', ''), error: null, clash: [], reserve: null };
    }
    const key = p + decodeURIComponent(url.search);
    if (key in db) return db[key];
    if (p.endsWith('/port')) return { history: [], groups: [] };
    throw new Refused(404, 'not found');
  }
  let m = /^\/api\/multicast\/emitters\/([^/]+)\/flows\/(\d+)\/(\w+)$/.exec(p);
  if (m && method === 'PUT') return setAddr(emitter(decodeURIComponent(m[1])), Number(m[2]), m[3], body), { ok: true };
  m = /^\/api\/multicast\/emitters\/([^/]+)\/flows\/(\d+)$/.exec(p);
  if (m) {
    const e = emitter(decodeURIComponent(m[1]));
    const f = flowOf(e, Number(m[2]));
    if (method === 'PUT' && Array.isArray(body.ess)) setEss(e, f, Number(body.ess[0]), Number(body.ess[1]), !!body.ess[2]);
    if (method === 'PUT' && typeof body.name === 'string') f.name = body.name.trim();
    if (method === 'DELETE') e.flows = e.flows.filter((x) => x !== f);
    recount();
    return { ok: true };
  }
  m = /^\/api\/multicast\/emitters\/([^/]+)\/convention$/.exec(p);
  if (m) return toConvention(emitter(decodeURIComponent(m[1])), body.n as number | undefined), { ok: true };
  if (p === '/api/multicast/flows' && method === 'POST') {
    const e = emitter(String(body.device));
    const add = newFlows(e, Number(body.count) || 1, Number(body.video), Number(body.audio), body.anc !== false, String(body.name ?? ''));
    e.flows = [...e.flows, ...add].sort((a, b) => a.n - b.n);
    recount();
    return { added: add.length };
  }
  m = /^\/api\/multicast\/emitters\/([^/]+)$/.exec(p);
  if (m && method === 'DELETE') {
    mc.emitters = mc.emitters.filter((x) => x.device !== decodeURIComponent(m![1]));
    recount();
    return { ok: true };
  }
  if (m && method === 'PUT') {
    const e = emitter(decodeURIComponent(m[1]));
    if (body.dry) return { moved: 0 };
    if (typeof body.name === 'string' && body.name.trim()) e.name = e.label = body.name.trim();
    return { ok: true };
  }
  if (p === '/api/switches/test') return { ok: true, model: 'Nexus 93180YC-FX3', os: '10.4(3)' };
  if (p === '/api/ranges' && method === 'POST') return setRange(body), { ok: true };
  if (p === '/api/ranges/remove' && method === 'POST') {
    devs.ranges = devs.ranges.filter((r) => !(r.manual && r.cidr === body.range));
    return { ok: true };
  }
  if (p === '/api/devices' && method === 'POST') return { id: newDevice(body) };
  return { ok: true };
}

window.fetch = async (input: RequestInfo | URL, init?: RequestInit) => {
  const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://maquette');
  const method = (init?.method ?? 'GET').toUpperCase();
  const body = typeof init?.body === 'string' ? (JSON.parse(init.body) as Json) : {};
  await new Promise((r) => setTimeout(r, 40));
  try {
    const out = route(method, url, body);
    return new Response(JSON.stringify(structuredClone(out)), { status: 200, headers: { 'Content-Type': 'application/json' } });
  } catch (e) {
    return new Response(e instanceof Refused ? e.message : String(e), { status: e instanceof Refused ? e.status : 500 });
  }
};

// Les téléchargements (export CSV) : rien à télécharger ici.
const click = HTMLAnchorElement.prototype.click;
HTMLAnchorElement.prototype.click = function (this: HTMLAnchorElement) {
  if (this.getAttribute('href')?.startsWith('/api/')) return;
  click.call(this);
};

try {
  if (!new URLSearchParams(location.search).get('p') && !localStorage.getItem('network.page')) localStorage.setItem('network.page', 'mc');
} catch {
  /* rien */
}

addTranslations('fr', fr);
installTooltips();
installEscape();

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
    <Toasts />
    <DialogHost />
    <ContextMenuHost />
  </StrictMode>,
);
