// npm test : la recherche d'un équipement (DevicePick).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fold, pieces, search } from '../src/search.ts';

const dev = (name: string, mac: string, ips: string[], vendor = '', kind = '', id2110 = 0) => ({ name, mac, ips, vendor, kind, id2110 });
const items = [
  dev('Stockage MAM', '00:11:22:aa:bb:01', ['10.0.0.201'], 'Synology', 'Stockage'),
  dev('CAM 1', '00:0b:72:00:10:01', ['10.0.0.11', '192.168.10.11', '192.168.20.11'], 'Sony', 'Caméra', 11),
  dev('CAM 12', '00:0b:72:00:10:0c', ['10.0.0.12'], 'Sony', 'Caméra', 12),
  dev('Mélangeur', 'AC-DE-48-00-00-41', ['10.0.0.41', '10.0.0.42'], 'Grass Valley', 'Mélangeur', 41),
];
const names = (q: string) => search(items, q).map((f) => f.item.name);

test('vide : tout, dans l’ordre', () => {
  assert.deepEqual(names(''), items.map((x) => x.name));
  assert.deepEqual(names('   '), items.map((x) => x.name));
});

test('majuscules et accents ignorés', () => {
  assert.equal(fold('Mélangeur'), 'melangeur');
  assert.deepEqual(names('MELANG'), ['Mélangeur']);
  assert.deepEqual(names('camera'), ['CAM 1', 'CAM 12']);
});

test('MAC avec ou sans séparateurs', () => {
  assert.deepEqual(names('000b7200100c'), ['CAM 12']);
  assert.deepEqual(names('00:0B:72:00:10:0C'), ['CAM 12']);
  assert.deepEqual(names('ac:de:48'), ['Mélangeur']);
  assert.deepEqual(names('acde48'), ['Mélangeur']);
  const f = search(items, 'de4800')[0];
  assert.equal(f.item.name, 'Mélangeur');
  // La partie surlignée est remise sur la MAC écrite, séparateurs compris.
  assert.deepEqual(f.hits.mac, [[3, 11]]);
});

test('toutes les IP, l’ID, le constructeur', () => {
  assert.deepEqual(names('192.168.20'), ['CAM 1']);
  assert.deepEqual(names('10.0.0.42'), ['Mélangeur']);
  assert.ok(search(items, '10.0.0.42')[0].hits.ip1);
  assert.deepEqual(names('grass'), ['Mélangeur']);
  assert.deepEqual(names('41'), ['Mélangeur']);
});

test('plusieurs mots : tous doivent se trouver', () => {
  assert.deepEqual(names('sony 12'), ['CAM 12']);
  assert.deepEqual(names('cam sony 192'), ['CAM 1']);
  assert.deepEqual(names('sony synology'), []);
  // À cheval sur un séparateur de MAC : 4 caractères au moins (« 0b7 » ne trouve rien).
  assert.deepEqual(names('0b7'), []);
  assert.deepEqual(names('0b72'), ['CAM 1', 'CAM 12']);
});

test('classement : début du champ, puis début de mot, puis ailleurs', () => {
  // « mam » : début d'un mot du nom de Stockage MAM ; « cam » commence CAM 1 et CAM 12.
  assert.deepEqual(names('cam'), ['CAM 1', 'CAM 12']);
  assert.deepEqual(names('mam'), ['Stockage MAM']);
  const two = [dev('Prompteur', '', []), dev('Moniteur', '', []), dev('Monitoring', '', [])];
  assert.deepEqual(search(two, 'mon').map((f) => f.item.name), ['Moniteur', 'Monitoring']);
  const mid = [dev('Salon', '', []), dev('Long', '', []), dev('Lonely', '', [])];
  // « lon » commence Long et Lonely, n'est qu'au milieu de Salon.
  assert.deepEqual(search(mid, 'lon').map((f) => f.item.name), ['Long', 'Lonely', 'Salon']);
  // Le nom passe avant le constructeur.
  const w = [dev('Patch', '', [], 'Sonic'), dev('Sonic 2', '', [])];
  assert.deepEqual(search(w, 'sonic').map((f) => f.item.name), ['Sonic 2', 'Patch']);
});

test('les parties trouvées', () => {
  assert.deepEqual(pieces('CAM 12', [[4, 6]]), [
    { t: 'CAM ', on: false },
    { t: '12', on: true },
  ]);
  assert.deepEqual(pieces('abc', undefined), [{ t: 'abc', on: false }]);
  assert.deepEqual(pieces('abcdef', [[2, 4], [0, 3]]), [
    { t: 'abc', on: true },
    { t: 'd', on: true },
    { t: 'ef', on: false },
  ]);
});
