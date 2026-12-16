// npm test : le plan d'un émetteur par flux (vidéo, Audio 1, Audio 2, ANC) et la convention.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ESS_KEYS, essOf, handOf, lineName, mcastOk, pattern, portIn, portOf, shownEmitter, editable } from '../src/plan.ts';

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

test('une adresse et un port saisis à la main', () => {
  assert.ok(mcastOk('239.21.23.1'));
  assert.ok(mcastOk(' 224.1.0.1 '));
  for (const v of ['10.0.0.1', '224.0.0.5', '240.0.0.1', '239.256.0.1', '239.21.23', '']) assert.ok(!mcastOk(v), v);
  assert.equal(portIn('5004'), 5004);
  assert.equal(portIn(''), 0);
  for (const v of ['0', '70000', 'abc', '50.4']) assert.equal(portIn(v), null, v);
  assert.deepEqual(handOf({ hand: ['port'] }), ['port']);
  assert.deepEqual(handOf({ manual: true }), ['a', 'b']);
  assert.deepEqual(handOf({}), []);
});

test("l'émetteur montré d'office : pas celui du Core (en lecture seule)", () => {
  const list = [
    { device: 'core', core: true },
    { device: 'cam', core: false },
  ];
  assert.equal(shownEmitter(list, null)?.device, 'cam');
  assert.equal(shownEmitter(list, 'core')?.device, 'core');
  assert.equal(shownEmitter(list, 'gone')?.device, 'cam');
  assert.equal(shownEmitter([{ device: 'core', core: true }], null)?.device, 'core');
  assert.equal(shownEmitter([], null), null);
  assert.ok(editable({ core: false }, true));
  assert.ok(!editable({ core: true }, true) && !editable({ core: false }, false));
});
