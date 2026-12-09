// npm test : le plan d'un émetteur en lignes (une par n° de flux), avec des trous.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { byFlow, essence, lineName, perEssence } from '../src/plan.ts';

const rows = [
  { part: 20, n: 1 },
  { part: 30, n: 1 },
  { part: 30, n: 2 },
  { part: 30, n: 3 },
  { part: 22, n: 4 },
  { part: 31, n: 4 },
  { part: 43, n: 4 },
];

test('une ligne par numéro, une case par essence, les trous vides', () => {
  assert.deepEqual([20, 22, 30, 31, 40, 41, 43].map(essence), [2, 2, 3, 3, 4, 4, 4]);
  const all = byFlow(rows, [2, 3, 4]);
  assert.deepEqual(
    all.map((l) => [l.n, Object.keys(l.cells).join('')]),
    [
      [1, '23'],
      [2, '3'],
      [3, '3'],
      [4, '234'],
    ],
  );
  assert.equal(all[3].cells[2].part, 22);
  // L'onglet d'une essence : seulement ses lignes.
  assert.deepEqual(
    byFlow(rows, [2]).map((l) => l.n),
    [1, 4],
  );
  assert.deepEqual(byFlow(rows, [4]).map((l) => l.n), [4]);
  assert.deepEqual(perEssence(rows), { 2: 2, 3: 4, 4: 1 });
});

test('le nom des lignes ajoutées', () => {
  assert.equal(lineName('Caméra', 1, 0), 'Caméra');
  assert.equal(lineName(' Caméra ', 3, 2), 'Caméra 3');
  assert.equal(lineName('  ', 3, 0), '');
});
