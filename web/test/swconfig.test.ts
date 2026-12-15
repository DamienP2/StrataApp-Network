// npm test : les VLAN (ports en plages) et la configuration d'un switch en sections.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { configSections, filterBlocks, portRanges } from '../src/swconfig.ts';

test('des ports en plages', () => {
  assert.equal(portRanges(['Eth1/1', 'Eth1/2', 'Eth1/3', 'Eth1/5', 'Eth1/49', 'Po10', 'Po11']), 'Eth1/1-3, Eth1/5, Eth1/49, Po10-11');
  assert.equal(portRanges([]), '');
  assert.equal(portRanges(['mgmt0']), 'mgmt0');
});

test('la configuration en sections', () => {
  const text = [
    '!Command: show running-config',
    '!Time: Tue Dec 15',
    '',
    'version 10.4(3)',
    'hostname leaf-a1',
    'feature ptp',
    'username admin password 5 ****** role network-admin',
    'ptp domain 127',
    'vlan 110',
    '  name MEDIA-A',
    'ip igmp snooping',
    'vrf context management',
    '  ip route 0.0.0.0/0 10.0.0.254',
    'interface Ethernet1/1',
    '  description CAM_1',
    '  no shutdown',
    'interface Ethernet1/2',
    '  shutdown',
    'line vty',
  ].join('\n');
  const s = configSections(text);
  assert.deepEqual(
    s.General.map((b) => b.lines[0]),
    ['version 10.4(3)', 'hostname leaf-a1'],
  );
  assert.equal(s.Features.length, 1);
  assert.deepEqual(s.Access.map((b) => b.lines[0]), ['username admin password 5 ****** role network-admin', 'line vty']);
  assert.deepEqual(s.VLAN[0].lines, ['vlan 110', '  name MEDIA-A']);
  assert.equal(s.Routing.length, 2);
  assert.equal(s.Interfaces.length, 2);
  assert.deepEqual(filterBlocks(s.Interfaces, 'cam_1').map((b) => b.lines[0]), ['interface Ethernet1/1']);
  assert.equal(filterBlocks(s.Interfaces, ' ').length, 2);
});
