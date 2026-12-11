# Strata Network

Le réseau d'un serveur Strata : les équipements, les switchs Cisco Nexus, la topologie et le plan
d'adressage multicast ST 2110. Plugin du Core (port 8110), ouvert depuis Strata Core.

- **Équipements** : scan des plages IPv4 des cartes du serveur (réseau, masque et interface lus
  sur la machine : eno1, ens1f0…, hors `lo` et interfaces virtuelles, préfixe /8 à /30 ; une plage
  qui n'est plus sur la machine reste tant qu'elle a des adresses). Ping ICMP « datagram » sans
  root (repli : connexion TCP), puis la table ARP du noyau pour les MAC ; constructeur d'après
  l'OUI. Les équipements hors ligne restent (dernier passage), ceux déclarés à la main aussi.
  Un équipement a une liste d'adresses (MAC, IP vue, IP déclarée) : plusieurs ports, plusieurs IP,
  même dans une seule plage ; chacune est rangée dans la plage qui la contient. Écarts (vue ≠
  déclarée) et conflits (une IP, deux MAC) IP par IP. Badge de chaque IP : « Fixe » (vue =
  déclarée), « Non fixée » (aucune IP déclarée), « DHCP » seulement si le DHCP snooping d'un
  Nexus a vu le bail (`show ip dhcp snooping binding`, même IP et même MAC) ; un badge peut être
  choisi à la main par IP (Auto | Fixe | DHCP), les écarts et conflits restent signalés.
  Attribution « Réservation DHCP » : export des réservations, une par adresse (suffixes `-1`, `-2`
  si l'équipement en a plusieurs), pour dnsmasq ou ISC dhcpd (pas de serveur DHCP intégré) ;
  « Manuelle » : rien de plus.
- **Migration 0.2.0** : au premier démarrage, les IP Gestion / Média A / Média B de chaque
  équipement deviennent ses adresses (rangées dans la plage qui les contient), sans rien perdre ;
  le fichier d'origine est gardé dans `devices-0.2.json`.
- **Noms** : le nom saisi à la main passe avant tout ; sinon le sysName LLDP vu par les Nexus (MAC
  du châssis ou du port, ou adresse de gestion annoncée), le DNS inverse (résolveur du système),
  le mDNS (PTR `x.x.x.x.in-addr.arpa` vers 224.0.0.251:5353, réponse unicast, depuis l'adresse du
  serveur sur ce réseau) puis le NetBIOS (node status, UDP 137). Sans root ; questions en
  parallèle limitées, délai < 1 s, réponses gardées 30 min (10 min sans nom). Le registre NMOS
  n'est pas utilisé : le Core ne l'expose pas aux plugins.
- **Tableau** : un groupe « Adresses IP », une sous-colonne par plage (plusieurs IP l'une sous
  l'autre), en premier par défaut ; le groupe se déplace d'un bloc, ses sous-colonnes entre elles.
  Colonnes déplaçables (glisser l'en-tête) et triables (clic ; une sous-colonne IP sur sa première
  IP, en ordre numérique) ; ordre et tri gardés dans le navigateur, par utilisateur, quel que soit
  le nombre de plages (l'ordre des plages par CIDR : une nouvelle à la fin, une disparue oubliée ;
  les filtres et la fenêtre d'un équipement le suivent ; ↺ remet tout par défaut).
  Filtres : « Tous » puis une plage, avec son nombre d'IP libres. Sans tri choisi, le tableau suit
  les IP, plage après plage (une plage choisie d'abord). Suppression d'un ou de plusieurs
  équipements (avec leurs flux du plan s'ils en ont) ; encore sur le réseau, ils reviennent au
  scan suivant comme nouveaux.
- **IP libres** : ni vues au scan (un équipement hors ligne, peut-être éteint, garde sa dernière IP
  vue), ni déclarées (fixes ou réservations DHCP) sur un équipement, ni adresse du réseau ou de
  diffusion, ni IP du serveur. Calculées par le serveur en intervalles (d'après les IP prises,
  pas la taille de la plage : une /16 ou une /8 sans lenteur). Dans le tableau, chaque IP libre est
  une ligne « LIBRE » (texte atténué, IP dans la sous-colonne de sa plage, à sa place dans l'ordre
  des IP ; triée par une autre colonne, à la fin) ; plus de 4 à la suite tiennent en une ligne
  d'intervalle (`10.0.0.12–29`, avec leur nombre) qu'un clic déplie, 256 IP à la fois. Lignes
  LIBRE dans « Tous » (toutes plages ou la plage choisie) ; l'onglet « Libres », toujours là avec
  leur nombre, ne garde qu'elles ; les autres onglets n'en montrent pas. Un clic sur une IP libre
  crée un équipement à cette IP, un bouton copie l'IP ou l'intervalle ; pas de case à cocher. Dans
  la fenêtre d'un équipement, « + IP » et le champ de l'IP déclarée proposent la première IP libre
  de la plage ; une IP déjà prise est signalée.
- **Choix d'un équipement** : un champ de recherche (nom, MAC avec ou sans séparateurs, toutes les
  IP, constructeur, type, ID 2110), plusieurs mots, résultats classés (début de champ, puis début
  de mot), partie trouvée surlignée, flèches, Entrée, Échap.
- **Switchs** : Cisco Nexus relevés en SSH toutes les 10 s (NX-OS, commandes `| json`) : version,
  interfaces et erreurs, groupes IGMP et routes multicast, PTP, voisins LLDP, table MAC,
  ressources, températures. Façade des ports, journal, coupure d'un port.
- **Topologie** : déduite des voisins LLDP entre switchs et des tables MAC pour les équipements ;
  une vue par plage (les liens qui portent une adresse de la plage) ou tout. Un switch peut porter
  le réseau multicast A ou B (placement, écarts multicast) ; le rouge et le bleu sont réservés au
  multicast 239.x.
- **Multicast** : le plan ST 2110 par émetteur, une ligne par n° de flux F : Flux, Nom, puis
  Vidéo, Audio, Données (leur nombre en tête), chacune en A et B ; une norme autre que celle par
  défaut (22, 31, 41, 43) en petit après l'adresse A ; norme, port et « Utilisé par » (les flux du
  Core, `/api/hardware/shared`) en infobulle, un point quand le flux est vu. Les onglets Vidéo /
  Audio / Données ne gardent que leur essence. Une ligne se nomme en place (clic, Entrée ; Échap
  annule ; vide : sans nom), un nom par (émetteur, F), repris dans l'export CSV. « + Flux » ajoute à
  l'émetteur choisi : **liés** (les essences choisies sous les mêmes numéros, à partir du premier
  libre pour toutes ; une essence en retard garde ses numéros d'avant vides, « Commence au flux
  N ») ou **séparés** (une essence, à la suite de ses flux), un nombre, un nom (« Nom 1 »,
  « Nom 2 »… pour plusieurs), une norme par essence, avec aperçu. Les contrôles, l'export CSV et
  les écarts (groupes vus sur les switchs hors convention ou hors plan, avec l'adresse proposée)
  tiennent compte des trous. Seuls les équipements marqués ST 2110 sont proposés. Un émetteur se
  modifie (nom, ID, nombre de flux par norme ; un ID changé recalcule ses adresses, après
  confirmation) ou se retire du plan (ses ID et ses noms sont libérés, l'équipement reste).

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
`npm test` : le tri et l'ordre des colonnes (et des plages), la recherche d'un équipement, les IP
libres (intervalles, lignes LIBRE parmi les équipements), le plan en lignes.
