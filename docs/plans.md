# Jaspe et l'étape 6 de Silex : découpage en jalons

Rédigé le 9 décembre 2026, mis à jour quand la boîte à outils est devenue le projet Jaspe : les tâches des crates `jaspe-*` se font dans ce dépôt (vérification : `./check.sh`), le reste dans Silex (`cargo xtask check`). Reprend les jalons d'É6 17 (versions 0.34.0 à 0.41.0, locales jusqu'à la preuve de 6.8), les détaille en tâches TDD et dit ce que chacun **prouve**. Références : `architecture.md` (« A § n »), `questions-ouvertes.md` (« Q n »). Chaque tâche suit le même cycle : test qui échoue, code minimal, refactorisation, `cargo xtask check` vert depuis la racine ; chaque jalon se termine par son scénario QEMU, la mise à jour du manuel (`docs/manual/`), l'entrée du CHANGELOG et le bump de version dans le même commit.

La piste préalable **6.0 sur l'hôte** (Q 18) est devenue le projet Jaspe ; l'état de chaque crate est dans `README.md`.

---

## 6.0 (Jaspe, sur l'hôte) — Les crates pures

**Prouve** : la pile de rendu et de mise en page tient ses propriétés et produit des images de référence stables, sans noyau.

| Tâche | Tests d'abord |
|---|---|
| `jaspe-geom` : `Rect`, `Region` (≤ 16, fusion), `Edges` logiques, miroir | union/fusion bornée ; `mirror(mirror(r)) == r` ; intersection vide |
| `jaspe-raster` : `Canvas`, aplat, polygone à pans, contour à pans, filets, strate | `pan_stairs_match_reference` (p = 2, 4, 6) ; `p(p+1)/2` pixels retirés par coin ; aucun pixel hors rognage |
| `jaspe-raster` : chemins, couverture signée, non nul / pair-impair | aire = somme des couvertures ; translation entière exacte ; aplatissement ≤ 1/4 px |
| `jaspe-raster` : bandes et tuiles | rendu découpé = rendu entier (octets identiques) ; Miri ; `loom` sur la répartition |
| PPM/PGM, `--bless`, image de différence | lecture/écriture aller-retour ; somme FNV-1a stable |
| `jaspe-svg-subset`, `jaspe-iconpark` | chaque SVG recopié se lit (les 73) après retouches et règle du cœur ; élément inconnu → erreur nommant l'icône ; banc de mutation |
| `xtask tokens` : lecteur TOML réduit, dérivation OKLCH, contrastes, `.tokens` | mêmes valeurs que `construire.py` sur `sources.toml` ; échec sous le seuil |
| `xtask icons` : retouches, règle du cœur, 4 masques de poids, atlas | 3 couleurs pour toute icône multicolore ; teinte par poids = SVG recoloré rendu directement |
| `jaspe-theme`, `jaspe-icons` | `AppPalette` n'a pas `cadre_systeme` (test de compilation négatif) ; LRU borné |
| `silex-proto-*` : types, codage, décodage | aller-retour ; bornes ; mutation sans panique |

## 6.1 — 0.34.0 — Faisabilité de notre pile

**Prouve** : texte correctement mis en forme (accents, ligature, mot arabe), un bouton, arbre sémantique, rectangle abîmé limité, < 2 ms clic → pixels, mémoire et binaire mesurés — sur Silex, par le protocole `display`.

| Tâche | Tests d'abord |
|---|---|
| Mise en forme maison par paliers (D 1) : latin, grec, cyrillique (fait), bidirectionnel UAX #9 (fait : 100 % des deux fichiers de conformité), puis arabe ; aucune dépendance tierce | `BidiTest.txt` et `BidiCharacterTest.txt` d'Unicode ; formes contextuelles arabes |
| `jaspe-text` : magasin de polices, cache de mise en forme | « fi » → ligature ; « é » composé = précomposé ; mot arabe en ordre visuel attendu |
| bidi, isolats, retrait des contrôles du texte non fiable | U+202E retiré ; texte cité ne retourne pas la phrase hôte |
| repli par caractère, glyphe manquant, espaces fines | cadre hexadécimal pour un point de code absent ; U+202F = 0,2 em |
| UAX 14 (tables par `xtask`), troncature début/milieu/fin | jeux de tests Unicode `LineBreakTest.txt` ; « CHANGELO….md » |
| `GlyphCache` par fil, quart de pixel | LRU borné à 1 Mio ; mêmes pixels quel que soit le fil |
| `jaspe-layout` : ligne, colonne, pile, min/max, fraction, miroir (fait en 0.19.0, sur l'hôte : trois passes visitant chacune un nœud au plus une fois, incrémental prouvé par compteur, miroir exact) | travail linéaire prouvé par compteur ; RTL = miroir exact ; incrémental ≡ complet |
| `jaspe-ui` : `WidgetId`, état, focus, liste d'affichage, dégâts, arbre sémantique (fait en 0.20.0, sur l'hôte : arbre retenu sur `jaspe-layout`, capture, tabulation, révélation, dégâts minimaux prouvés, rendu en bandes sur plusieurs fils, aucune allocation en régime établi) | même `ui()` deux fois → aucun dégât ; changer un libellé → dégât = son rectangle |
| `Label`, `Button` (faits en 0.21.0 avec `CheckBox`, `Switch` en segment, `TextField`, `List` virtualisée et sa barre) | états repos/survol/pressé/focus/inactif en images de référence ; `ui-tree:` attendu |
| démonstration `ui-feasibility` (protocole `display`) | scénario QEMU d'É6 17 ; mesures consignées |

## 6.2 — 0.35.0 — Compositeur minimal

**Prouve** : deux clients, focus au clic, frappes au seul client focalisé, surfaces partagées sans faute si un client meurt.

| Tâche | Tests d'abord |
|---|---|
| `silex-comp-core` : arbre, couches, z-ordre, élimination des surfaces cachées | une surface entièrement couverte n'est pas peinte ; ordre des couches respecté |
| routage des entrées, saisie implicite, séries | frappe livrée au seul focalisé ; appui commencé ici, relâché ailleurs → même surface |
| dégâts : `commit`, déplacement, union ≤ 16 | un `commit` par fenêtre et par trame ; les suivants remplacent |
| `silex-proto-window` 1.0 côté serveur : `hello`, `create_window`, `attach`, `commit`, époque | `handle_info` refuse une `Memory` trop petite ; époque périmée → `Restarted` |
| binaire `compositor` : fils d'entrée et de composition, instantané atomique, tuiles | `loom` sur l'instantané et le canal ; sommes égales sous `-smp 1` et `-smp 4` |
| `jaspe-ui-window` | client qui détruit sa `Memory` : pas de faute du compositeur |
| curseur matériel | déplacer le pointeur ne compose rien (zéro `present`) |

## 6.3 — 0.36.0 — Décorations, thèmes, icônes, tous les widgets

**Prouve** : barres de titre infalsifiables, gestion des fenêtres, six schémas × deux thèmes à chaud, tous les widgets d'É6 7.5 dans `gallery`. (Jalon lourd : Q 11 propose de le couper en deux.)

| Tâche | Tests d'abord |
|---|---|
| décorations : barre de 36, identité vérifiée, titre tronqué d'abord, boutons 32 × 32 (Q 6), arête active, état « en demande » | nom d'application ≥ 96 px conservé ; titre fourni par le client jamais en tête |
| déplacer, redimensionner, agrandir, réduire, `Super`+flèches, `Ctrl+Alt+Retour arrière` | `close_requested` au clic sur fermer ; raccourcis réservés jamais transmis |
| `theme_changed` de bout en bout | après bascule, même somme qu'un démarrage dans ce schéma |
| atlas IconPark chargé paresseusement | chaque icône à chaque taille ; changement de schéma sans re-rastérisation |
| widgets : `TextInput`, `Segment`, `Checkbox`, `Counter`, `Slider`, `Gauge`, `PortChip`, `List` (virtualisée), `Table`, `IconGrid`, `Tabs`, `Menu`, `Tooltip`, `ScrollArea`, `Dialog`, `Breadcrumb`, `Notification`, `TerminalView` | une image de référence par état de la planche `composants.html` ; `ui-tree` par widget ; `List` de 10 000 lignes : `ui()` < 2 ms (R5) |
| `gallery` | scénario `ui-gallery` |

## 6.4 — 0.37.0 — Session, bureau, démarrage

**Prouve** : démarrage sur le bureau < 1 s, < 64 Mio au repos, lanceur, Alt+Tab, pannes du tableau d'É6 4.3.

| Tâche | Tests d'abord |
|---|---|
| `session` : lancement (identité, quotas, trois dossiers, étiquette), surveillance, `sync_clients` | une application ne reçoit que `config cache data resources fonts locale` + fenêtre + `permd` |
| fond peint par le compositeur (Q 2) ; panneau 56 px ; horloge réveillée à la minute | au repos : ≤ 1 réveil par minute du `desktop` |
| lanceur (liste, recherche, Entrée, Échap), Alt+Tab sans vignettes | `ui-tree` du lanceur ; aucune surface d'autrui lue par `desktop` |
| notifications (`silex-proto-notify`) : en-tête vérifié, 5 par minute, 8 s ou jusqu'à fermeture | la sixième en une minute est refusée ; jamais retirée sous le pointeur |
| relances : compositeur, bureau, session, application | scénarios `comp-restart`, `app-crash` |

## 6.5 — 0.38.0 — Autorisations, quotas, pare-feu en interface

**Prouve** : demandes infalsifiables et non pilotables, sélecteur = accord, indicateurs obligatoires, Réglages par application avec les cinq quotas et la consommation en direct, pare-feu jusqu'au port.

| Tâche | Tests d'abord |
|---|---|
| automate de la demande dans `silex-comp-core` : focus sur « Refuser », Entrée sans effet, armement 500 ms + geste, une à la fois | clic à 499 ms ignoré ; frappe en cours ignorée ; fermeture de la fenêtre = refus |
| demande dessinée : bande, repère, citation isolée, portée, conséquence, quatre choix | images de référence fr/en ; texte de l'application jamais hors guillemets |
| `picker` (couche système, segment « Accès donné », « Se souvenir ») | accès réduit possible, jamais élargi ; annulation non mémorisée |
| puces de capacité, groupe « en cours d'utilisation », bulle « Couper » | un flux ne s'ouvre pas sans confirmation d'affichage de l'indicateur |
| `fwd`, `silex-proto-netpolicy`, `net-stub` | scénario `perm-net` d'É6 17 |
| Réglages : autorisations, accès récents, réseau et pare-feu, stockage, ressources, « En ce moment » | quotas appliqués au prochain lancement + « Relancer maintenant » (Q 1) ; jauge ≥ 90 % → `danger` et « Presque plein » |
| scénarios `perm-cover`, `perm-picker`, `sandbox-gui`, `indicator`, `quota-gui` | É6 17 |

## 6.6 — 0.39.0 — Terminal graphique, presse-papiers

**Prouve** : latence frappe → caractère < 16 ms, sortie massive sans blocage, collage sur geste seulement.

| Tâche | Tests d'abord |
|---|---|
| `TerminalView` sur `silex-term` : grille, 16 couleurs, curseur `encre` (Q 3), sélection | images de référence ; la grille ne se retourne pas en RTL |
| fil de lecture + `Mutex` court ; défilement par copie de bloc | 10 Mo de sortie : l'interface répond (p99 < 16 ms) |
| onglets, débordement, titres non fiables tronqués | titre de 4 Kio avec contrôles bidi : tronqué, nettoyé |
| `Ctrl+Maj+C` / `Ctrl+Maj+V`, collage encadré | coller sans geste refusé |
| curseur clignotant désactivé par défaut (Q 12) | au repos, zéro réveil du terminal |

## 6.7 — 0.40.0 — Gestionnaire de fichiers, localisation complète

**Prouve** : navigation, opérations longues annulables sur fils dédiés, « Ouvrir avec » donnant un seul fichier ; tout le bureau en `fr`, `en`, pseudo-langue et miroir RTL sans redémarrage.

| Tâche | Tests d'abord |
|---|---|
| lecture des dossiers sur fils dédiés, grille 104 × 96, liste, troncature au milieu | l'interface ne bloque jamais sur `fs` ; « notes-de…2026.txt » garde l'extension |
| nouveau dossier, renommer, couper/copier/coller interne, supprimer avec confirmation | vérifié par `xtask disk ls` |
| copie par blocs de 1 Mio, progression, annulation, conflits | annuler laisse un état cohérent ; jamais d'appel > 1 Mio |
| « Ouvrir avec », `viewer` | l'application ouverte n'a que ce fichier, « pendant l'exécution » |
| catalogues `fr`/`en` de toutes les applications ; `qps-ploc` ; miroir | scénarios `ui-locale`, `ui-pseudo-locale`, `ui-rtl` |

## 6.8 — 0.41.0 — Robustesse et cibles

**Prouve** : pannes injectées de chaque composant avec retour à un écran de même somme ; mesures finales d'É6 16 consignées ; manuel complet. Ensuite seulement : premier envoi, intégration continue, étiquettes, versions publiées, vitrines.

| Tâche | Tests d'abord |
|---|---|
| scénario `stage6` | É6 17 |
| mesures en 1280 × 800 **et** 1920 × 1080 (Q 7) | tableau de mesures dans le CHANGELOG ; écart expliqué, pas masqué |
| manuel `docs/manual/` (utilisateur, administrateur, développeur) | relu contre les maquettes |
