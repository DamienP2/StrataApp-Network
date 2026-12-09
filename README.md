# Strata Network

Le réseau d'un serveur Strata : les équipements, les switchs Cisco Nexus, la topologie et le plan
d'adressage multicast ST 2110. Plugin du Core (port 8110), ouvert depuis Strata Core.

- **Équipements** : scan des réseaux des cartes du serveur (Gestion, Média A, Média B : les rôles
  `management`, `media1`, `media2` réglés dans le Core, Matériel › Réseau). Ping ICMP « datagram »
  sans root (repli : connexion TCP), puis la table ARP du noyau pour les MAC ; constructeur d'après
  l'OUI. Les équipements hors ligne restent (dernier passage), ceux déclarés à la main aussi.
  Le plan des IP fixes par réseau, ses écarts et ses conflits (une IP, deux MAC). Badge de chaque
  IP : « Fixe » (vue = déclarée), « Non fixée » (aucune IP fixe déclarée), « DHCP » seulement si
  le DHCP snooping d'un Nexus a vu le bail (`show ip dhcp snooping binding`, même IP et même MAC) ;
  un badge peut être choisi à la main (Auto | Fixe | DHCP), les écarts et conflits restent
  signalés. Attribution « Réservation DHCP » : export des réservations pour dnsmasq ou ISC dhcpd
  (pas de serveur DHCP intégré) ; « Manuelle » : rien de plus.
- **Noms** : le nom saisi à la main passe avant tout ; sinon le sysName LLDP vu par les Nexus (MAC
  du châssis ou du port, ou adresse de gestion annoncée), le DNS inverse (résolveur du système),
  le mDNS (PTR `x.x.x.x.in-addr.arpa` vers 224.0.0.251:5353, réponse unicast, depuis l'adresse du
  serveur sur ce réseau) puis le NetBIOS (node status, UDP 137). Sans root ; questions en
  parallèle limitées, délai < 1 s, réponses gardées 30 min (10 min sans nom). Le registre NMOS
  n'est pas utilisé : le Core ne l'expose pas aux plugins.
- **Tableau** : colonnes déplaçables (glisser l'en-tête) et triables (clic) ; ordre et tri gardés
  dans le navigateur, par utilisateur. Suppression d'un ou de plusieurs équipements (avec leurs
  flux du plan s'ils en ont) ; encore sur le réseau, ils reviennent au scan suivant comme nouveaux.
- **Switchs** : Cisco Nexus relevés en SSH toutes les 10 s (NX-OS, commandes `| json`) : version,
  interfaces et erreurs, groupes IGMP et routes multicast, PTP, voisins LLDP, table MAC,
  ressources, températures. Façade des ports, journal, coupure d'un port.
- **Topologie** : déduite des voisins LLDP entre switchs et des tables MAC pour les équipements.
- **Multicast** : le plan ST 2110 par émetteur, ses contrôles, l'export CSV et les écarts (groupes
  vus sur les switchs hors convention ou hors plan, avec l'adresse proposée). « Utilisé par » : les
  flux du Core (`/api/hardware/shared`).

## Convention multicast

`239.{E}{R}.{ID}.{F}`, port = partie ST 2110 × 1000.

| | |
|---|---|
| E | 2 vidéo (2110-20, -22), 3 audio (-30, -31), 4 données (-40, -41, -43) |
| R | 1 réseau A, 2 réseau B |
| ID | l'équipement émetteur, 1 à 254, le même sur A et B |
| F | le n° du flux dans son essence, 1 à 254 |

Au-delà de 254 flux d'une essence : 3e octet = ID + (n − 1) div 254, 4e = (n − 1) mod 254 + 1 ;
chaque ID ainsi pris est réservé à l'équipement. Exemple : ID 30, audio n° 300 →
`239.31.31.46` / `239.32.31.46`, port 30000.

## Identifiants des switchs

Mot de passe ou clé privée (OpenSSH ou PEM), gardés dans le dossier de données du plugin
(`secrets.json`, droits 0600), jamais renvoyés au navigateur. SSH en Rust (russh) ; la clé du
switch est retenue à la première connexion et vérifiée ensuite. Droit `network.switches`.

## Droits

`network.access` (voir), `network.manage` (équipements, plan, scan), `network.switches` (switchs,
identifiants, couper un port).

## Développement

```sh
cd web && npm ci && npm run build && cd ..
STRATA_NETWORK_DEMO=1 STRATA_NETWORK_DEV=1 STRATA_APP_DATA=data cargo run --release
```

`STRATA_NETWORK_DEMO=1` simule un réseau (5 switchs, une trentaine d'équipements) qui répond aux
mêmes commandes NX-OS que de vrais switchs, avec des noms trouvés (LLDP, DNS, mDNS, NetBIOS) et
des baux DHCP vus par le snooping. `STRATA_NETWORK_DEV=1` : un utilisateur de
développement sans le Core. Interface : `cd web && npm run dev` (http://localhost:5173) ;
`npm test` : le tri des colonnes.
