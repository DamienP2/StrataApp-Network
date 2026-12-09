// npm test : les IP libres d'une plage (leur écriture, la première à proposer).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { firstFree, gapCopy, gapText, ipStr, isFree, type Gap } from '../src/free.ts';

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
