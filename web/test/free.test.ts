// npm test : les IP libres d'une plage (leur écriture, la première à proposer, les lignes LIBRE
// et leur place parmi les équipements).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { FOLD, STEP, firstFree, foldKey, freeRows, gapCopy, gapText, ipStr, isFree, mergeLines, unfold, type FreeRow, type Gap, type Line, type Merge } from '../src/free.ts';
import { ipNum } from '../src/sort.ts';

const gaps: Gap[] = [
  ['10.0.0.2', '10.0.0.10'],
  ['10.0.0.12', '10.0.0.29'],
  ['10.0.0.31', '10.0.0.31'],
  ['10.0.0.200', '10.0.1.4'],
];

test('les intervalles, écrits court', () => {
  assert.deepEqual(gaps.map(gapText), ['10.0.0.2–10', '10.0.0.12–29', '10.0.0.31', '10.0.0.200–10.0.1.4']);
  assert.deepEqual(gaps.map(gapCopy), ['10.0.0.2-10.0.0.10', '10.0.0.12-10.0.0.29', '10.0.0.31', '10.0.0.200-10.0.1.4']);
  assert.equal(ipStr(167772172), '10.0.0.12');
  assert.equal(ipStr(4294967295), '255.255.255.255');
});

test('la première IP libre, sans celles déjà proposées', () => {
  assert.deepEqual(firstFree(gaps), ['10.0.0.2']);
  assert.deepEqual(firstFree(gaps, ['10.0.0.2', 'x', '10.0.0.3']), ['10.0.0.4']);
  assert.deepEqual(firstFree(gaps, [], 3), ['10.0.0.2', '10.0.0.3', '10.0.0.4']);
  const head = Array.from({ length: 9 }, (_, k) => `10.0.0.${k + 2}`);
  assert.deepEqual(firstFree(gaps, head, 2), ['10.0.0.12', '10.0.0.13']);
  assert.deepEqual(firstFree([]), []);
  assert.equal(isFree(gaps, '10.0.0.31'), true);
  assert.equal(isFree(gaps, '10.0.0.30'), false);
  assert.equal(isFree(gaps, '10.0.0.255'), true);
  assert.equal(isFree(gaps, 'nope'), false);
});

const n = (ip: string) => ipNum(ip)!;
/** Une ligne LIBRE écrite court : `10.0.0.12–29` ou l'IP seule. */
const txt = (f: FreeRow) => gapText([ipStr(f.from), ipStr(f.to)]);

test('les lignes LIBRE : une IP par ligne, plus de 4 à la suite en un intervalle', () => {
  const r = '10.0.0.0/24';
  const rows = freeRows(r, gaps, new Set());
  // 2–10 (9 IP) et 12–29 replies, 31 seule, 200–10.0.1.4 replie.
  assert.deepEqual(rows.map(txt), ['10.0.0.2–10', '10.0.0.12–29', '10.0.0.31', '10.0.0.200–10.0.1.4']);
  assert.ok(rows.every((f) => f.range === r && !f.fold));
  // Quatre IP à la suite : quatre lignes ; cinq : un intervalle.
  assert.equal(FOLD, 4);
  assert.deepEqual(freeRows(r, [['10.0.0.1', '10.0.0.4']], new Set()).map(txt), ['10.0.0.1', '10.0.0.2', '10.0.0.3', '10.0.0.4']);
  assert.deepEqual(freeRows(r, [['10.0.0.1', '10.0.0.5']], new Set()).map(txt), ['10.0.0.1–5']);
  // Un clic déplie : chaque IP, la première porte de quoi replier.
  const open = new Set([foldKey(r, n('10.0.0.12'))]);
  const unf = freeRows(r, gaps, open);
  assert.equal(unf.length, 4 - 1 + 18);
  assert.deepEqual(unf.slice(1, 4).map(txt), ['10.0.0.12', '10.0.0.13', '10.0.0.14']);
  assert.deepEqual(unf[1].fold, { key: foldKey(r, n('10.0.0.12')), end: n('10.0.0.29') });
  assert.equal(unf[2].fold, undefined);
  // Replier retire l'intervalle et ses suites dépliées, pas les autres.
  const other = foldKey(r, n('10.0.0.200'));
  assert.deepEqual([...unfold(new Set([...open, other]), r, n('10.0.0.12'), n('10.0.0.29'))], [other]);
  assert.deepEqual(freeRows(r, [['x', '10.0.0.3']], new Set()), []);
});

test('une /16 libre : une ligne, dépliée par paquets de 256', () => {
  const r = '10.1.0.0/16';
  const g: Gap[] = [['10.1.0.1', '10.1.255.254']];
  assert.deepEqual(freeRows(r, g, new Set()).map(txt), ['10.1.0.1–10.1.255.254']);
  const one = freeRows(r, g, new Set([foldKey(r, n('10.1.0.1'))]));
  assert.equal(one.length, STEP + 1);
  assert.equal(txt(one[STEP]), '10.1.1.1–10.1.255.254');
  const two = freeRows(r, g, new Set([foldKey(r, n('10.1.0.1')), foldKey(r, n('10.1.1.1'))]));
  assert.equal(two.length, 2 * STEP + 1);
  assert.equal(two[STEP].fold?.key, foldKey(r, n('10.1.1.1')));
  // Moins de 5 IP restantes : des lignes, pas un intervalle.
  const tail = freeRows(r, [['10.1.0.1', '10.1.1.3']], new Set([foldKey(r, n('10.1.0.1'))]));
  assert.equal(tail.length, 259);
  assert.ok(tail.every((f) => f.from === f.to));
});

interface Dev {
  name: string;
  ips: Record<string, string>;
}
const A = '10.0.0.0/24';
const B = '10.0.1.0/24';
const devs: Dev[] = [
  { name: 'cam', ips: { [A]: '10.0.0.20', [B]: '10.0.1.9' } },
  { name: 'srv', ips: { [A]: '10.0.0.3' } },
  { name: 'nas', ips: { [B]: '10.0.1.2' } },
  { name: 'pc', ips: {} },
];
const free: FreeRow[] = [
  { range: A, from: n('10.0.0.1'), to: n('10.0.0.2') },
  { range: A, from: n('10.0.0.4'), to: n('10.0.0.19') },
  { range: B, from: n('10.0.1.1'), to: n('10.0.1.1') },
  { range: B, from: n('10.0.1.3'), to: n('10.0.1.8') },
];
const by = (sort: Merge<Dev>['sort']): Merge<Dev> => ({
  ranges: [A, B],
  ipIn: (d, r) => ipNum(d.ips[r]),
  key: (d, c) => (c === 'name' ? d.name : null),
  sort,
});
const show = (lines: Line<Dev>[]) => lines.map((l) => (l.dev ? l.dev.name : `${l.free.range === A ? 'A' : 'B'}:${txt(l.free)}`));

test('les lignes LIBRE parmi les équipements, à leur place', () => {
  // Sans tri : plage après plage, par IP ; un équipement à sa première plage ; sans IP, à la fin.
  assert.deepEqual(show(mergeLines(devs, free, by(null))), ['A:10.0.0.1–2', 'srv', 'A:10.0.0.4–19', 'cam', 'B:10.0.1.1', 'nas', 'B:10.0.1.3–8', 'pc']);
  // Tri par la plage B : ses IP libres parmi ses équipements ; les autres à la fin.
  assert.deepEqual(show(mergeLines(devs, free, by({ col: `ip:${B}`, dir: 1 }))), ['B:10.0.1.1', 'nas', 'B:10.0.1.3–8', 'cam', 'A:10.0.0.1–2', 'srv', 'A:10.0.0.4–19', 'pc']);
  assert.deepEqual(show(mergeLines(devs, free, by({ col: `ip:${B}`, dir: -1 }))).slice(0, 4), ['cam', 'B:10.0.1.3–8', 'nas', 'B:10.0.1.1']);
  // Tri par une autre colonne : les équipements, puis les lignes LIBRE (dans les deux sens).
  assert.deepEqual(show(mergeLines(devs, free, by({ col: 'name', dir: 1 }))), ['cam', 'nas', 'pc', 'srv', 'A:10.0.0.1–2', 'A:10.0.0.4–19', 'B:10.0.1.1', 'B:10.0.1.3–8']);
  assert.deepEqual(show(mergeLines(devs, free, by({ col: 'name', dir: -1 }))).slice(3), ['cam', 'A:10.0.0.1–2', 'A:10.0.0.4–19', 'B:10.0.1.1', 'B:10.0.1.3–8']);
  // Sans IP libres, ou sans équipements.
  assert.deepEqual(show(mergeLines(devs, [], by(null))), ['srv', 'cam', 'nas', 'pc']);
  assert.deepEqual(show(mergeLines([], free, by({ col: 'name', dir: 1 }))), ['A:10.0.0.1–2', 'A:10.0.0.4–19', 'B:10.0.1.1', 'B:10.0.1.3–8']);
});
