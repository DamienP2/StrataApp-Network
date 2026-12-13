// npm test : le plan d'un émetteur par flux (vidéo, Audio 1, Audio 2, ANC) et la convention.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ESS_KEYS, essOf, lineName, pattern, portOf } from '../src/plan.ts';

test('les essences d\'un flux, une absente', () => {
  const f = { video: 'v', audio: ['a1', null] as [string | null, string | null], anc: null };
  assert.deepEqual(
    ESS_KEYS.map((k) => essOf(f, k)),
    ['v', 'a1', null, null],
  );
});

test('la convention : le motif, le port par norme', () => {
  const c = { prefix: 239, ports: { 20: 20000, 30: 5004 } as Record<string, number> };
  assert.equal(pattern(c), '239.{E}{R}.{ID}.{F}');
  assert.equal(portOf(c, 30), 5004);
  assert.equal(portOf(c, 40), 40000);
});

test('le nom des flux ajoutés', () => {
  assert.equal(lineName('Caméra', 1, 0), 'Caméra');
  assert.equal(lineName(' Caméra ', 3, 2), 'Caméra 3');
  assert.equal(lineName('  ', 3, 0), '');
});
