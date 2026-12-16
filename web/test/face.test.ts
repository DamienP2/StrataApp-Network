// npm test : la façade d'un switch (couleurs des VLAN, VLAN d'un port, place des cages).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { groups, place, portFill, portVlans, vlanColor } from '../src/face.ts';

const VL = [
  { id: 1, untagged: ['Eth1/49'], tagged: [] },
  { id: 110, untagged: ['Eth1/1'], tagged: ['Eth1/49'] },
  { id: 130, untagged: [], tagged: ['Eth1/49'] },
];

test('une couleur stable par VLAN', () => {
  assert.equal(vlanColor(110), vlanColor(110));
  assert.notEqual(vlanColor(110), vlanColor(120));
  assert.equal(vlanColor(1), '#7a8190');
});

test('les VLAN d\'un port', () => {
  assert.deepEqual(portVlans('Eth1/1', '110', VL), { mode: 'access', vlans: [110], native: null });
  assert.deepEqual(portVlans('Eth1/49', 'trunk', VL), { mode: 'trunk', vlans: [1, 110, 130], native: 1 });
  assert.deepEqual(portVlans('Eth1/7', '20', []), { mode: 'access', vlans: [20], native: null });
  assert.equal(portVlans('Eth1/8', 'routed', VL).mode, 'routed');
  assert.equal(portFill([]), '');
  assert.equal(portFill([110]), vlanColor(110));
  assert.match(portFill([1, 110]), /^repeating-linear-gradient/);
  assert.match(portFill([1, 2, 3, 4, 5]), /#6b7280/);
});

test('la place des cages', () => {
  // 1 en haut, 2 en bas, 3 en haut…
  assert.deepEqual([0, 1, 2, 3].map((k) => place(k, 4, 2, 'col')), [{ row: 0, col: 0 }, { row: 1, col: 0 }, { row: 0, col: 1 }, { row: 1, col: 1 }]);
  // La rangée du haut d'abord, sur trois rangées.
  assert.deepEqual([0, 3, 4, 8].map((k) => place(k, 9, 3, 'row')), [{ row: 0, col: 0 }, { row: 1, col: 0 }, { row: 1, col: 1 }, { row: 2, col: 2 }]);
  assert.deepEqual(groups([1, 2, 3, 4, 5], 2), [[1, 2], [3, 4], [5]]);
  assert.deepEqual(groups([1, 2], 0), [[1, 2]]);
});
