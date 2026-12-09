// npm test : le tri des colonnes de la page Équipements.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { colOrder, compare, fixOrder, ipNum, keptOrder, move, rangeOrder, sortBy } from '../src/sort.ts';

test('les IP se trient comme des nombres', () => {
  const ips = ['10.0.0.10', '', '10.0.0.9', '192.168.10.2', '10.0.1.1', '10.0.0.100'];
  const asc = sortBy(ips, ipNum, 1);
  assert.deepEqual(asc, ['10.0.0.9', '10.0.0.10', '10.0.0.100', '10.0.1.1', '192.168.10.2', '']);
  // Décroissant : les vides restent à la fin.
  assert.deepEqual(sortBy(ips, ipNum, -1), ['192.168.10.2', '10.0.1.1', '10.0.0.100', '10.0.0.10', '10.0.0.9', '']);
  assert.equal(ipNum('10.0.0.256'), null);
  assert.equal(ipNum('CAM 1'), null);
  assert.ok(ipNum('9.255.255.255')! < ipNum('10.0.0.0')!);
});

test('textes avec leurs chiffres, dates, vides à la fin', () => {
  assert.deepEqual(sortBy(['CAM 10', 'cam 2', null, 'CAM 1'], (x) => x, 1), ['CAM 1', 'cam 2', 'CAM 10', null]);
  assert.deepEqual(sortBy([0, 1700000000000, 1600000000000].map((x) => (x ? x : null)), (x) => x, -1), [1700000000000, 1600000000000, null]);
  assert.equal(compare(null, null, 1), 0);
  assert.equal(compare('', 'a', -1), 1);
});

test("l'ordre des colonnes", () => {
  const all = ['g', 'a', 'b', 'name'] as const;
  assert.deepEqual(fixOrder(['name', 'x', 'g', 'name'], all), ['name', 'g', 'a', 'b']);
  assert.deepEqual(fixOrder('nope', all), ['g', 'a', 'b', 'name']);
  assert.deepEqual(move(['g', 'a', 'b', 'name'], 'name', 'g', false), ['name', 'g', 'a', 'b']);
  assert.deepEqual(move(['g', 'a', 'b', 'name'], 'g', 'b', true), ['a', 'b', 'g', 'name']);
});

test('les sous-colonnes IP restent un bloc, quel que soit le nombre de plages', () => {
  const all = ['ip', 'name', 'type', 'mac'] as const;
  // L'ordre enregistré par 0.2.0 (g, a, b séparés) : un seul bloc, à la place du premier.
  assert.deepEqual(colOrder(['name', 'g', 'type', 'a', 'b', 'mac'], all), ['name', 'ip', 'type', 'mac']);
  assert.deepEqual(colOrder(['name', 'type', 'mac', 'g'], all), ['name', 'type', 'mac', 'ip']);
  // L'ordre de 0.3.0 ne dépend pas des plages : il reste tel quel.
  assert.deepEqual(colOrder(['mac', 'ip', 'name', 'type'], all), ['mac', 'ip', 'name', 'type']);
  assert.deepEqual(colOrder(null, all), ['ip', 'name', 'type', 'mac']);
});

test("l'ordre des plages : gardé par CIDR, les nouvelles à la fin, les disparues oubliées", () => {
  const all = ['10.0.0.0/24', '10.0.1.0/24', '192.168.10.0/24', ''];
  // Rien de gardé : l'ordre des plages, « Autres » ("") en dernier.
  assert.deepEqual(rangeOrder(null, all), all);
  // Un glisser-déposer : 192.168.10.0/24 avant 10.0.0.0/24.
  const moved = move(rangeOrder(null, all), '192.168.10.0/24', '10.0.0.0/24', false);
  assert.deepEqual(moved, ['192.168.10.0/24', '10.0.0.0/24', '10.0.1.0/24', '']);
  const saved = keptOrder(moved, all);
  assert.deepEqual(saved, moved);
  // Une plage nouvelle se met à la fin ; une disparue est oubliée, le reste garde son ordre.
  const later = ['10.0.0.0/24', '10.0.1.0/24', '172.16.0.0/16', '192.168.10.0/24', ''];
  assert.deepEqual(rangeOrder(saved, later), ['192.168.10.0/24', '10.0.0.0/24', '10.0.1.0/24', '', '172.16.0.0/16']);
  const fewer = ['10.0.1.0/24', '192.168.10.0/24'];
  assert.deepEqual(rangeOrder(saved, fewer), ['192.168.10.0/24', '10.0.1.0/24']);
  assert.deepEqual(keptOrder(rangeOrder(saved, fewer), fewer), ['192.168.10.0/24', '10.0.1.0/24']);
  // Revenu à l'ordre par défaut : plus rien à garder ; un ordre illisible : celui par défaut.
  assert.equal(keptOrder(move(moved, '192.168.10.0/24', '10.0.1.0/24', true), all), null);
  assert.deepEqual(rangeOrder('x', all), all);
  assert.deepEqual(rangeOrder([3, '10.0.1.0/24', '10.0.1.0/24'], all), ['10.0.1.0/24', '10.0.0.0/24', '192.168.10.0/24', '']);
});
