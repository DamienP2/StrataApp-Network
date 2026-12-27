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
  Nexus a vu le bail (`show ip dhcp snooping binding`, même IP et même MAC). Chaque adresse dit
  comment elle est donnée : « Fixe » (l'IP réglée dans l'équipement), « Réservation » (l'IP fixe
  donnée par le serveur DHCP du site : exportée) ou « DHCP » (sans IP fixe : pas de champ, l'IP
  vue est montrée) ; les écarts et conflits restent signalés. Export des réservations, une par
  adresse (suffixes `-1`, `-2` si l'équipement en a plusieurs), pour dnsmasq ou ISC dhcpd (pas de
  serveur DHCP intégré). Migration 0.5.3 : l'ancienne « Attribution » de l'équipement (Réservation
  DHCP, Manuelle) passe à chacune de ses IP fixes ; le badge choisi à la main (Auto, Fixe, DHCP)
  ne sert plus qu'à « DHCP ».
- **Plages** : celles des cartes du serveur, et celles créées à la main (« Plages » : un réseau
  `10.0.20.0/24` ou de … à … `10.0.0.100-199`, un nom), même jamais scannées ; une plage à la main
  se modifie et se supprime (les équipements restent). Une adresse va à la plus petite plage qui
  la contient. Une plage peut être ST 2110 : tout équipement qui y a une adresse devient ST 2110
  (au scan, à la création de la plage ou de l'équipement ; jamais l'inverse).
- **Types** : par famille, avec une icône (Réseau : switch, routeur, pare-feu, point d'accès
  Wi-Fi ; Vidéo : caméra, tête PTZ, CCU, mélangeur vidéo, multiviewer, moniteur, passerelle,
  carte, convertisseur, encodeur, décodeur, enregistreur ; Audio : console, interface
  Dante/AES67, intercom ; Synchro : horloge / grandmaster PTP, générateur de synchro ;
  Informatique : serveur, poste de travail, stockage, KVM, imprimante, téléphone IP, onduleur ;
  Autre : contrôleur, tally, autre). Les codes d'avant restent (`aud` : console audio).
- **Ports ouverts** : après chaque scan, une liste fixe de ports TCP courants (21, 22, 23, 80, 443,
  554, 3211, 3212, 5000, 8000, 8080, 8443, 9990) est essayée sur chaque équipement en ligne, à son
  IP dans la plage de gestion du serveur (`network.management` du Core), sinon à sa première IP
  vue ; connexion de 400 ms, 32 équipements à la fois. Une page web est reconnue à sa réponse
  (`HTTP/…` en clair ; une alerte TLS, ou 443 / 8443 muets : HTTPS). Colonne « Ports » (la page
  web, puis les numéros) et détail IP par IP dans la fenêtre de l'équipement ; « Page web » ouvre
  la page dans un nouvel onglet du navigateur.
- **Migration 0.2.0** : au premier démarrage, les IP Gestion / Média A / Média B de chaque
  équipement deviennent ses adresses (rangées dans la plage qui les contient), sans rien perdre ;
  le fichier d'origine est gardé dans `devices-0.2.json`.
- **Noms** : le nom saisi à la main passe avant tout ; sinon le sysName LLDP vu par les Nexus (MAC
  du châssis ou du port, ou adresse de gestion annoncée), le DNS inverse (résolveur du système),
  le mDNS (PTR `x.x.x.x.in-addr.arpa` vers 224.0.0.251:5353, réponse unicast, depuis l'adresse du
  serveur sur ce réseau) puis le NetBIOS (node status, UDP 137). Sans root ; questions en
  parallèle limitées, délai < 1 s, réponses gardées 30 min (10 min sans nom). Le registre NMOS
  n'est pas utilisé : le Core ne l'expose pas aux plugins.
- **Tableau** : toute la largeur de la page (noms, types, ports et étiquettes passent à la ligne
  pour tenir ; un défilement en dernier recours). Un groupe « Adresses IP », une sous-colonne par
  plage (plusieurs IP l'une sous l'autre), en premier par défaut ; le groupe se déplace d'un bloc, ses sous-colonnes entre elles.
  Colonnes déplaçables (glisser l'en-tête) et triables (clic ; une sous-colonne IP sur sa première
  IP, en ordre numérique) ; ordre et tri gardés dans le navigateur, par utilisateur, quel que soit
  le nombre de plages (l'ordre des plages par CIDR : une nouvelle à la fin, une disparue oubliée ;
  les filtres et la fenêtre d'un équipement le suivent ; ↺ remet tout par défaut).
  Chaque colonne a son filtre (l'entonnoir de l'en-tête) : un texte (nom, MAC, IP d'une plage) ou
  des valeurs à cocher avec leur nombre (état des adresses : Fixe, DHCP, Non fixée, Écart,
  Conflit, Absent, Libres ; type ; constructeur ; ID 2110 ; ports ; vu : en ligne, hors ligne,
  nouveaux, jamais vu) ; un bouton les retire tous. En bas, les onglets des plages : « Tous » puis
  une plage (nom ou CIDR, interface, 2110, nombre d'équipements), qui ne montre que ses
  adresses. Sans tri choisi, le tableau suit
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
  LIBRE sans filtre (toutes plages ou la plage choisie), ou avec « Libres » coché dans le filtre
  des adresses (seul : rien qu'elles). Un clic sur une IP libre
  crée un équipement à cette IP, un bouton copie l'IP ou l'intervalle ; pas de case à cocher. Dans
  la fenêtre d'un équipement, « + IP » et le champ de l'IP déclarée proposent la première IP libre
  de la plage ; une IP déjà prise est signalée.
- **Choix d'un équipement** : un champ de recherche (nom, MAC avec ou sans séparateurs, toutes les
  IP, constructeur, type, ID 2110), plusieurs mots, résultats classés (début de champ, puis début
  de mot), partie trouvée surlignée, flèches, Entrée, Échap.
- **Switchs** : Cisco Nexus relevés en SSH toutes les 10 s (NX-OS, commandes `| json`) : version,
  interfaces et erreurs, groupes IGMP et routes multicast, PTP, voisins LLDP, table MAC,
  ressources, températures, VLAN (`show vlan brief`, `show interface trunk`). PTP : les champs
  de NX-OS 9.3 et 10.x (`show ptp brief` : `ptp-ifindex` et l'état en minuscules, en lignes ou en
  colonnes selon la version, ou en texte ; `show ptp clock` : `domain-id`,
  `mean-path-delay-to-master`, `clock-state` ; `show ptp parent` : `gm-id`, `gm-class`). Une
  réponse refusée ou pas en JSON est gardée et notée une fois dans le journal du service
  (« WARN switch … : show ptp brief : … ») ; la colonne PTP dit l'état du port, « Désactivé »
  (port listé coupé), « — » (pas de PTP sur le port) ou « PTP désactivé » (pas de `feature ptp`
  sur le switch). Façade des ports,
  journal, coupure d'un port. La façade : les cages comme sur l'appareil (blocs, rangées,
  numéros au-dessus et au-dessous, uplinks à part, une façade par membre de pile ou module),
  remplies de la couleur de leur VLAN (une couleur fixe par n° ; trunk : rayures de ses VLAN et
  « T », gris au-delà de 4 ; lien coupé : vide), un point pour les erreurs ; infobulle (port,
  état, mode, VLAN, natif, voisin) ; la légende des VLAN (n°, nom, nombre de ports) met les ports
  d'un VLAN en avant. La façade prend toute la largeur (une représentation : les cages
  s'élargissent, chaque bloc selon ses colonnes ; une taille minimale, puis un défilement). Un
  clic sur un port ouvre sa fiche, en lecture seule : état
  (admin, lien), description, vitesse, duplex, MTU, module, FEC ; mode (accès, trunk, routé), VLAN
  ou VLAN natif et permis, agrégat, spanning-tree ; adresses IP, VRF, PIM d'un port routé ; PTP
  (état, réglages) ; politiques QoS ; voisin LLDP ; groupes multicast ; erreurs. La configuration
  vient de `show running-config interface …` lue à l'ouverture, l'état de la dernière relève ; ce
  qui manque n'est pas montré. Onglet « VLAN » : n°, nom, état (s'il n'est pas actif), ports non
  tagués (accès d'après `show interface status`, VLAN natif d'un trunk) et tagués (trunk, VLAN
  permis), en plages (`Eth1/1-48`). « Configuration » (droit `network.switches.view`) : la
  `show running-config` lue à l'ouverture, en lecture seule, rangée par sections (Général,
  Fonctions, Accès, PTP, VLAN, Routage, Interfaces) avec recherche ; mots de passe, clés,
  empreintes et communautés SNMP masqués (`******`) par le serveur. Un switch média (réseau A ou
  B, ou dans une plage ST 2110) a un onglet « PTP » pour suivre le signal (lecture seule, relu
  toutes les 10 s) : le grandmaster (identité, classe en clair, précision, priorité, source du
  temps de `show ptp time-property`), l'horloge du switch (type, état, domaine, sauts), le parent
  (horloge, port esclave, équipement) ; l'écart au maître et le délai moyen sur 15 min ou 1 h
  (courbes, survol, min, max, moyenne ; l'écart min et max entre deux relèves vient des
  corrections nouvelles de `show ptp corrections`), l'historique d'une heure gardé par le
  service ; les seuils de l'écart : au-delà de 500 ns à surveiller (guide PTP Cisco IPFM),
  au-delà de 1 µs un problème (SMPTE ST 2059-2) ; la façade colorée par état PTP (légende par
  état), les ports et depuis quand ils sont dans leur état, les réseaux A et B comparés
  (grandmaster, classe, sauts, écart), des contrôles (écart sur 15 min, classe du GM, source du
  temps, même GM par réseau et même classe sur A et B, états des ports, domaine 127) avec la
  commande NX-OS, et les événements (nouveau grandmaster, état d'un port, seuil franchi, état de
  l'horloge). Il a aussi un onglet « 2110 » : PTP (horloge, domaine, grandmaster,
  profils SMPTE 2059-2 / AES67 des ports, priority1, offset et délai, rôles des ports), multicast
  (groupes, IGMP snooping, queriers, IGMPv3, PIM et plage SSM, NBM), QoS (DSCP des classes, ports
  avec une politique en entrée, storm-control), réseau et MTU ; puis des vérifications (ok, à
  vérifier, problème), chacune avec un conseil court et la commande NX-OS à regarder (copiée d'un
  clic) : PTP calé, corrections sous 500 ns, ports PTP en Master / Slave / Passive, flux sans
  PTP, domaine 127, IGMP snooping, querier sur chaque VLAN qui porte des flux (ou PIM), QoS en
  entrée et classe DSCP 46, pas de storm-control multicast, charge des liens (80 %, 95 %),
  erreurs récentes, MTU jumbo entre switchs, aucun lien vers l'autre réseau (ST 2022-7). D'après
  l'état relevé et la `show running-config` (lue à l'ouverture, avec le droit
  `network.switches.view` ; sans lui, l'état seul) ; rien n'est modifié. L'infobulle et la fiche d'un
  port y ajoutent l'état PTP, les groupes, la charge, le MTU, les erreurs et le réseau. Sources :
  Cisco « Precision Time Protocol for Timing in IP Fabric for Media », Cisco IP Fabric for Media
  Design Guide, AES67, SMPTE ST 2059-2 et ST 2022-7.
- **Topologie** : déduite des voisins LLDP entre switchs et des tables MAC pour les équipements ;
  une vue par plage (les liens qui portent une adresse de la plage) ou tout. Un switch peut porter
  le réseau multicast A ou B (placement, écarts multicast) ; le rouge et le bleu sont réservés au
  multicast 239.x.
- **Multicast** : le plan ST 2110 par émetteur, par flux comme dans le Core : chaque flux a une
  vidéo (2110-20 ou -22), Audio 1 et Audio 2 (2110-30 ou -31) et l'ANC (2110-40), au choix (au
  moins une ; migration 0.5.2 : l'ANC de chaque flux qui a une vidéo, sauf si une donnée 2110-41 ou
  -43 tient son F). Une ligne par flux : Flux, Nom (étroit, « … », en entier en infobulle), puis une colonne
  par essence, l'adresse A et son port (`239.21.23.1:20000`) au-dessus de l'adresse B : le plan
  complet tient sans défilement à 1280 px, ou à côté d'un panneau de 700 px. Une norme autre que
  celle par défaut en petit après l'adresse A ; norme,
  port et « Utilisé par » (les flux du Core, `/api/hardware/shared`) en infobulle, un point quand
  l'essence est vue. Les onglets Vidéo / Audio / ANC ne gardent que leurs colonnes. Un flux se
  nomme en place (clic, Entrée ; Échap annule ; vide : sans nom) ; l'adresse A, B et le port aussi,
  chacun à part (vide : selon la convention ; crayon gris : saisi à la main). Le serveur refuse
  une adresse hors de 224.0.0.0/4 ou dans 224.0.0.0/24, un port hors de 1 à 65535, A = B, une
  adresse déjà à une autre essence (de Network ou du Core) ; une adresse saisie passe avant la
  convention partout (contrôles, doublons, écarts vus sur les switchs, CSV) et ne bouge pas quand
  l'ID ou la convention change. « Convention » (s'il y a des saisies ; un flux par son menu) remet
  adresses et ports selon la convention, après confirmation ; refusé si une adresse de la
  convention est prise. Le menu d'un flux le renomme, change ses essences (celles retirées perdent leurs saisies ; une
  essence ajoutée prend l'adresse de la convention, refusée si elle est prise), le supprime (son numéro est repris par le
  prochain flux ajouté). « + Flux » : un nombre, un nom (« Nom 1 », « Nom 2 »… pour plusieurs), les
  essences cochées (Vidéo, Audio 1 + 2, ANC ; toutes d'office) et leur norme, avec aperçu des
  adresses des seules essences choisies. Un ajout ou un nouvel ID qui prendrait une
  adresse déjà au plan est refusé. Les
  données 2110-41 et -43 restent hors des flux (un tableau « Données »). Les contrôles, l'export
  CSV (une ligne par essence) et les écarts (groupes vus sur les switchs hors convention ou hors
  plan, avec l'adresse proposée ; « Corriger » met l'essence dans son flux) suivent le plan.
  « + Équipement » fait émetteur un équipement vu (marqué ST 2110, sans ID) ou un nouveau, pas
  encore vu sur le réseau (nom, type, IP s'il en a une, ID). Les colonnes ont une largeur fixe
  (un texte trop long : « … », en entier en infobulle). Un émetteur se modifie (nom, ID ; un ID
  changé recalcule ses adresses, après confirmation) ou se retire du plan (ses ID sont libérés,
  l'équipement reste). Le motif de la convention est montré, avec (droit `network.convention`) une
  roue vers ses réglages dans le Core (`/reglages/applis/network/convention`) ; qui n'est pas
  administrateur ouvre la même page seule (`/?p=cv&embed=1`). L'émetteur du Core (l'équipement du
  serveur, l'ID `core`) montre les flux envoyés du Core tels que le Core les envoie, en lecture
  seule (ni « + Flux », ni menu, ni saisie ; un cadenas et « Core ↗ » vers sa page ; une adresse
  saisie à la main dans le Core porte un crayon gris et compte dans le plan) ; il n'est pas
  choisi d'office : la page ouvre le premier émetteur modifiable.
- **Migration 0.5.0** : au premier démarrage, le plan d'avant (des suites par norme) devient des
  flux sans qu'aucune adresse ne change : la vidéo n° n au flux n, l'audio n° n au flux ⌈n/2⌉
  (Audio 1 si n est impair), l'ANC n° n au flux n, 2110-41 et -43 hors flux ; le nom de la ligne n
  va au flux n. Un équipement audio seul a des flux sans vidéo. Le fichier d'origine est gardé dans
  `devices-0.4.json`.

## Convention multicast

Tenue par Network (Core 0.5.148 ou plus), que le Core suit pour ses flux envoyés. Elle se règle
dans les réglages de Network, dans le Core (*Réglages › Network › Convention multicast*,
administrateurs ; sinon la même page seule, avec le droit `network.convention`) : `settings = "/strata/settings"` donne une section `page` qui montre
`/?p=cv&embed=1` en cadre. Préfixe, plage des ID des équipements, ID du Core, E par essence, R
par réseau, port par norme, l'aperçu d'un flux d'un émetteur ; les mêmes contrôles que le Core
(préfixe 224 à 239, E de 1 à 9 et distincts, R de 0 à 9 et distincts, ports pairs, distincts, de
1024 à 65535, l'ID du Core dans la plage et pas pris par un équipement). Enregistrer dit d'abord,
par émetteur, combien d'adresses changent (les saisies à la main restent).

- **Gardée** dans `convention.json` ; lue par une seule fonction (`App::convention`).
- **Donnée au Core** : `convention = "/strata/convention"` dans la fiche ; `GET /strata/convention`
  → `{"convention": {prefix, e, r, ports, ids, core}}` (503 tant qu'elle n'est pas importée : le
  Core garde la sienne). À chaque changement, `POST $STRATA_CORE_URL/api/hardware/convention/changed`
  (sans corps) : le Core la relit aussitôt (sinon dans les 30 s) et réattribue ses flux envoyés.
- **Migration** : au premier lancement, celle du Core (`GET /api/hardware/convention`) est reprise
  telle quelle : rien ne change.
- Les flux envoyés du Core (son émetteur, l'ID `core`) sont relus toutes les 3 s par la même
  lecture ; sans réponse du Core trois fois de suite, son émetteur n'est plus montré.
- Après un changement, les adresses de la convention d'avant encore vues sur les switchs
  deviennent des écarts, avec leur nouvelle adresse (une réattribution ; rien n'est poussé aux
  équipements).

Par défaut : `239.{E}{R}.{ID}.{F}`, port = partie ST 2110 × 1000.

| | |
|---|---|
| E | 2 vidéo (2110-20, -22), 3 audio (-30, -31), 4 données (-40, -41, -43) |
| R | 1 réseau A, 2 réseau B |
| ID | l'équipement émetteur, 1 à 254, le même sur A et B |
| F | le n° dans l'essence, 1 à 254 : flux n → vidéo n, Audio 1 2n − 1, Audio 2 2n, ANC n |

Au-delà de F 254 : 3e octet = ID + (F − 1) div 254, 4e = (F − 1) mod 254 + 1 ; chaque ID ainsi
pris est réservé à l'équipement. Exemple : ID 30, flux 150 → Audio 2 F 300 →
`239.31.31.46` / `239.32.31.46`, port 30000.

## Catalogue des façades

`catalog/switches.json` (lu à la compilation) : 24 modèles courants en régie (Cisco Nexus et
Catalyst, Arista, Juniper EX, Netgear AV M4250 / M4300 / M4350, Aruba CX), chacun avec ses blocs
de ports dans l'ordre de la façade (type, nom des interfaces, numéros, rangées, ordre colonne ou
rangée, groupes, uplink, module facultatif), la fiche du constructeur et la source des ports
(NetBox device-type library, ou la fiche). `verified.ports` : nombre, type et noms vérifiés à la
source ; `verified.layout` : rangées et ordre vus sur une image de la façade (Nexus 93180YC-FX/FX3, 93240YC-FX2 sur trois rangées,
93108TC-FX3P, 9348GC-FXP, 9336C-FX2, Catalyst 9300-48P, 9200L-48P-4X, Arista 7050SX3-48YC8,
7050CX3-32S) ; les autres sont marqués « ≈ ». Le modèle est reconnu d'après le texte que le switch
donne (`show version`, plus tard sysDescr / LLDP) : la plus longue correspondance, non suivie d'une
lettre ou d'un chiffre. Un modèle inconnu : une façade bâtie d'après ses ports (un module par
préfixe, interfaces éclatées dans leur cage, un bloc par débit). Seul NX-OS a un pilote : les
autres marques s'affichent si on les branche un jour, sans pouvoir s'y connecter aujourd'hui.

## Identifiants des switchs

Mot de passe ou clé privée (OpenSSH ou PEM), gardés dans le dossier de données du plugin
(`secrets.json`, droits 0600), jamais renvoyés au navigateur. SSH en Rust (russh) ; la clé du
switch est retenue à la première connexion et vérifiée ensuite. Droit `network.switches`.

## Droits

Chaque route demande `network.access` (voir) et le droit de son geste ; un administrateur les a tous.

| Droit | Geste |
|---|---|
| `network.manage` | ajouter et modifier un équipement |
| `network.delete` | retirer des équipements (avec leurs flux, s'ils en ont) |
| `network.scan` | lancer un scan |
| `network.ranges` | ajouter, changer, retirer une plage |
| `network.export` | l'export CSV du plan, les réservations DHCP |
| `network.multicast` | les émetteurs, leurs flux et leurs adresses, corriger un écart |
| `network.convention` | lire et changer la convention multicast |
| `network.switches.view` | la `show running-config` d'un switch |
| `network.ports` | activer ou couper un port |
| `network.switches` | ajouter, modifier, tester, retirer un switch et ses identifiants |

Donner, changer ou retirer l'ID 2110 d'un équipement (il devient, change ou cesse d'être un
émetteur du plan) demande aussi `network.multicast`.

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
libres (intervalles, lignes LIBRE parmi les équipements), le plan par flux.
