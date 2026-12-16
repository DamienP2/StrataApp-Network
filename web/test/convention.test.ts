import { test } from 'node:test';
import assert from 'node:assert/strict';
import { address, badFields, issues, secondBytes } from '../src/convention.ts';
import type { Convention } from '../src/types.ts';

const base = (): Convention => ({ prefix: 239, e: { video: 2, audio: 3, data: 4 }, r: { a: 1, b: 2 }, ports: { 20: 20000, 22: 22000, 30: 30000, 31: 31000, 40: 40000, 41: 41000, 43: 43000 }, ids: [1, 254], core: 1 });

test('la convention par défaut est bonne', () => {
  assert.deepEqual(issues(base()), []);
  assert.equal(badFields(base()).size, 0);
  assert.deepEqual(secondBytes(base()), [21, 22, 31, 32, 41, 42]);
});

test('les fautes et leurs champs', () => {
  const c = base();
  c.e.audio = 2;
  c.r.b = 1;
  c.ports[30] = 30001;
  c.core = 0;
  assert.deepEqual(issues(c), ['Two essences have the same E', 'A and B have the same R', 'A port is odd', 'The Core ID is out of the device IDs']);
  assert.deepEqual([...badFields(c)].sort(), ['core', 'e.audio', 'e.video', 'ports.30', 'r.a', 'r.b']);
});

test('l’adresse d’une essence', () => {
  const c = base();
  assert.equal(address(c, 20, 'a', 30, 1), '239.21.30.1');
  assert.equal(address(c, 30, 'b', 30, 2), '239.32.30.2');
  assert.equal(address(c, 20, 'a', 30, 300), '239.21.31.46');
  assert.equal(address(c, 40, 'a', 254, 255), null);
});
