// npm test : les plages (réseau, de … à …) et les filtres des colonnes des équipements.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { keeps, rangeOf, rangeSpan } from '../src/devfilter.ts';

test('les plages : un réseau ou de … à …', () => {
  assert.deepEqual(rangeSpan('10.0.0.0/24'), [167772160, 167772415]);
  assert.deepEqual(rangeSpan('10.0.0.100-10.0.0.101'), [167772260, 167772261]);
  assert.equal(rangeSpan('10.0.0.9-10.0.0.1'), null);
  const ranges = [{ cidr: '10.0.0.0/24' }, { cidr: '10.0.0.100-10.0.0.199' }, { cidr: '10.0.0.0/16' }];
  assert.equal(rangeOf('10.0.0.150', ranges), '10.0.0.100-10.0.0.199');
  assert.equal(rangeOf('10.0.0.20', ranges), '10.0.0.0/24');
  assert.equal(rangeOf('10.0.7.20', ranges), '10.0.0.0/16');
  assert.equal(rangeOf('192.168.1.1', ranges), '');
});

test('les filtres des colonnes', () => {
  const f = { text: { name: ['Caméra 1'], 'ip:10.0.0.0/24': ['10.0.0.31'] }, values: { type: ['cam'], seen: ['on', 'new'] } };
  assert.ok(keeps(f, {}));
  assert.ok(keeps(f, { name: 'camera', type: ['cam', 'srv'] }));
  assert.ok(keeps(f, { name: '  ', type: [] }));
  assert.ok(!keeps(f, { name: 'srv' }));
  assert.ok(!keeps(f, { type: ['srv'] }));
  assert.ok(keeps(f, { 'ip:10.0.0.0/24': '.31' }));
  assert.ok(!keeps(f, { 'ip:192.168.10.0/24': '.31' }));
  assert.ok(keeps(f, { seen: ['new'] }));
});
