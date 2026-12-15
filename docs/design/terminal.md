# Le terminal de Silex : rustty comme application

État : conception, rien n'est construit. Ce document dit ce qu'il faut de
chaque projet pour que rustty tourne dans Silex comme une application dans
son propre processus, et ce que Jaspe fait en attendant.

Lu pour l'écrire : rustty à `fe3fe12` (0.1.0-alpha.199), en lecture seule ;
le journal de Basalte jusqu'à « ABI PUBLIÉE : 7fc4266 0.8.1 ». Ce qui est
dit de rustty vient de ses `Cargo.toml` et de la surface publique de ses
crates, pas d'une lecture ligne à ligne de ses 36 680 lignes.

## 1. Ce qu'est rustty aujourd'hui

Six crates :

| Crate | Lignes | Rôle | Dépend de l'hôte par |
|---|---|---|---|
| `rustty-vt` | 7 251 | l'émulateur : `Term::new(cols, rows, scrollback)`, `input(&[u8])`, `grid()`, `cursor()`, `modes()`, `title()`, `drain_events()`, `drain_responses()` | `std` (collections, `Arc`, `io::Cursor`) ; `vte`, `unicode-width`, `bitflags`, `base64`, `image` (images en ligne) |
| `rustty-layout` | 1 440 | onglets et panneaux partagés | rien (aucune dépendance) |
| `rustty-pty` | 1 238 | pseudo-terminal, lecteur et écrivain en fils | `portable-pty`, fils, `Read`/`Write`, `/proc` pour le dossier courant |
| `rustty-render` | 8 211 | rendu : polices, atlas de glyphes, barre de titre, flou | `wgpu`, `fontdb`, `swash`, `bytemuck`, `pollster` |
| `rustty-config` | 2 841 | configuration TOML | `serde`, `toml`, `directories` |
| `rustty` | 15 699 | l'application : fenêtre, clavier, souris, presse-papiers, menus, surveillance de la configuration | `winit`, `wgpu`, `arboard`, `notify`, `ureq`, `parking_lot`, fils, fichiers |

La frontière utile est déjà là : `rustty-vt` ne connaît ni fenêtre, ni
processus, ni rendu. On lui donne des octets, il tient une grille. C'est
la seule crate à porter telle quelle ; `rustty-layout` suit sans effort.
Tout le reste est à remplacer, pas à porter : `winit`, `wgpu`, `arboard`,
`notify`, `portable-pty` et `directories` n'ont pas de sens sur Silex.

## 2. La forme visée

```
 rustty-silex (un processus isolé)
 ├─ rustty-vt        l'émulateur, inchangé dans ses règles
 ├─ jaspe-wire       cliente : surface partagée, entrées, titre, fermeture
 ├─ jaspe-raster + jaspe-text ou jaspe-atlas   dessin de la grille
 └─ un lien « pseudo-terminal »  ⇄  l'interpréteur de commandes (autre processus)
```

Le terminal est le **premier client isolé** du bureau : il dessine sa
grille dans une surface en mémoire partagée et la remet au compositeur
par `jaspe-wire` ; il reçoit clavier, pointeur, redimensionnement et
demande de fermeture par le même lien. Le rendu se fait sur processeur,
avec les crates de Jaspe ; `rustty-render` et ses effets (flou,
transparence) attendent le rendu sur carte graphique
(`docs/design/rendu-accelere.md`, à écrire).

## 3. Ce qu'il faut de Jaspe

| Besoin | État |
|---|---|
| **Protocole d'affichage hors processus** (`jaspe-wire`) : surface partagée, `Commit` avec zone abîmée, `Configure` (taille, échelle, thème), entrées, focus, demande de fermeture | livré et testé sur l'hôte avec un faux transport (0.61.0) ; côté bureau, `jaspe_desktop::RemoteClient` (0.62.0), essayé avec une application d'essai dans un autre fil, jamais dans un autre processus ni sur Basalte. Le titre changé par l'application, les touches brutes et le presse-papiers n'y sont pas encore |
| **Titre de fenêtre changé par l'application** (`OSC 0/2`) | fait dans le bureau (0.60.0, `ClientRequest::Title`) ; à porter dans `jaspe-wire` |
| **Fermeture consultée** (« un programme tourne encore ») | fait dans le bureau (0.60.0, `Client::may_close`) ; à porter dans `jaspe-wire` |
| **Texte à chasse fixe** : une police à chasse fixe embarquée, ou un atlas pré-rendu (`jaspe-atlas`) pour ne pas embarquer le moteur de polices dans chaque terminal | la police existe : JetBrains Mono (variable, 187 208 octets, SIL Open Font License 1.1) est dans `assets/fonts/` depuis les premières versions, et le moteur de `jaspe-text` la lit dans ses essais. Aucune application ne s'en sert encore, et son poids dans un binaire de terminal n'est pas mesuré ; reste à choisir entre l'embarquer et un atlas pré-rendu |
| **Dessin de grille** : cellules de taille fixe, fond et encre par cellule, gras, souligné, inversé, curseur (bloc, barre, souligné), 16 + 256 couleurs et couleurs directes | `jaspe-raster` remplit et pose des glyphes ; rien n'est écrit pour une grille. La console minimale (§ 8) le fera une première fois |
| **Clavier complet** : touches de fonction, Inser, pavé numérique, Ctrl+lettre livré tel quel, Alt comme préfixe | manque : `jaspe_ui::Key` ne connaît que F2 ; `Input::Text` porte le texte saisi. Il faut une touche brute (usage HID + modificateurs) dans les entrées remises par `jaspe-wire`, que rustty encode lui-même (il a déjà `keyboard/encode.rs`) |
| **Pointeur** : boutons, molette, position en cellules (rapport de souris xterm) | les entrées existent ; la molette est à vérifier de bout en bout |
| **Presse-papiers** entre applications : copier une sélection, coller (avec collage encadré) | manque : `NoClipboard` dans le bureau. Un presse-papiers tenu par le compositeur, lu et écrit par `jaspe-wire`, texte seulement d'abord |
| **Répétition des touches** | faite par le bureau pour ce qu'il livre ; à garder pour les touches brutes |
| **Heure et échéances** (clignotement du curseur, s'il y en a ; pas d'animation sur processeur) | `Platform::wait(deadline)` côté bureau ; rien côté client de `jaspe-wire` |

## 4. Ce qu'il faut de Basalte

Ce que l'ABI offre déjà et qui sert : processus lancés d'après un
manifeste, mémoire partagée (`memory_create`, poignée passée, `memory_map`),
points de service (`call`/`reply`, `receive`), horloge et attente à
échéance, relance et mort des descendants.

Ce qui manque pour un terminal :

1. **Lancer un processus enfant à la demande**, depuis un processus qui
   n'est pas `init` : l'interpréteur lance des commandes, le terminal lance
   l'interpréteur. Aujourd'hui tout est câblé par `init` au démarrage. Il
   faut ou bien un appel de création de processus (image, capacités
   déléguées, bornées par celles du parent), ou bien un service lanceur
   (Géode, à terme) à qui on demande.
2. **Un tube d'octets entre deux processus**, à sens unique, borné,
   bloquant ou à notification : entrée et sortie standard de
   l'interpréteur et de ses commandes. Peut se bâtir en espace utilisateur
   sur la mémoire partagée et une notification (anneau à un écrivain et un
   lecteur) ; il faut alors savoir attendre sur plusieurs sources à la
   fois (lien du bureau et tube) — à dire par Basalte : `wait` sur un
   ensemble, ou une notification commune.
3. **Savoir qu'un enfant est mort**, et son code de sortie : pour
   « [processus terminé] » et pour `$?`.
4. **Arrêter un enfant** : au moins le tuer (Ctrl+C sans discipline de
   ligne = tuer la commande au premier plan). Les signaux POSIX ne sont
   pas demandés.
5. **Pas de pseudo-terminal dans le noyau.** La discipline de ligne
   (écho, mode canonique, Ctrl+C, taille de fenêtre) vit en espace
   utilisateur, dans une petite bibliothèque que le terminal et
   l'interpréteur partagent : un « tube avec en-tête » qui porte les
   octets, la taille (`cols × rows`) et quelques événements (redimensionné,
   interrompre). C'est moins que POSIX et suffit tant qu'aucun programme
   plein écran venu d'ailleurs n'est porté.

Non demandé : sessions, groupes de processus, `ioctl`, `termios`.

## 5. Ce qu'il faut de Quartz

Rien de neuf pour un premier terminal : clavier et pointeur passent par
le bureau. À prévoir : la **molette** dans le rapport du pilote de souris,
si elle n'y est pas, et les **touches hors bloc principal** (fonction,
pavé numérique) dans les rapports du clavier — les pilotes livrent des
usages HID, donc a priori déjà là ; à vérifier sur matériel.

## 6. Ce que rustty doit changer

1. **`rustty-vt` en `no_std` + `alloc`** : remplacer `std::collections`
   par `alloc::collections::BTreeMap` (une table triée suffit à ces
   tailles), `std::sync::Arc` par `alloc::sync::Arc`, `std::io::Cursor`
   par une tranche. `vte`, `unicode-width` et `bitflags` savent déjà se
   construire sans `std`. Mettre `base64` et `image` (images en ligne)
   derrière une fonctionnalité éteinte sur Silex.
2. **Un trait de pseudo-terminal** dans `rustty-pty` : écrire des octets,
   lire ce qui est prêt sans bloquer, redimensionner, savoir si l'enfant
   est mort, le tuer. L'implémentation Unix (`portable-pty`, fils) reste
   pour l'hôte ; celle de Silex parle au tube du § 4. L'application ne
   voit que le trait.
3. **Une boucle sans fils** : sur Silex, un processus, une boucle qui
   attend le bureau ou le tube. Les fils lecteur et écrivain et
   `parking_lot` restent à l'implémentation Unix.
4. **Un trait de rendu de grille** : « voici la grille, le curseur, la
   sélection, la zone changée ». `rustty-render` (wgpu) en est une
   réalisation ; le rendu processeur sur `jaspe-raster` en est une autre.
5. **Un trait de fenêtre et d'entrées** à la place de `winit` : taille en
   cellules, touches brutes et texte, pointeur, focus, presse-papiers,
   titre, fermeture. `winit` + `arboard` d'un côté, `jaspe-wire` de
   l'autre.
6. **Configuration** : valeurs par défaut compilées sur Silex au début ;
   lecture d'un fichier par le service de fichiers ensuite. `notify`,
   `directories`, `ureq` et le correcteur orthographique hors de la
   construction pour Silex.
7. **Dépendances tierces** : Jaspe n'en a aucune, rustty en a. C'est une
   application dans son processus, pas la boîte à outils : `vte`,
   `unicode-width` et `bitflags` peuvent y rester. À décider par
   l'utilisateur si la règle de Jaspe doit s'y étendre.

Un binaire `rustty-silex` minimal — `rustty-vt`, un trait de
pseudo-terminal, `jaspe-wire`, un rendu de grille sur processeur, un
onglet, pas de panneaux — est la première cible. Onglets, panneaux,
menus, liens et images viennent après.

## 7. Un interpréteur de commandes minimal

Il n'existe pas. Il faut un programme qui lit une ligne, la découpe en
mots, connaît quelques commandes internes (`aide`, `echo`, `ls`, `cd`,
`cat`, `clear`, `exit`) sur le service de fichiers d'Ardoise, et lance un
programme quand Basalte le permettra. Tant que le § 4.1 manque, un
interpréteur aux seules commandes internes suffit à éprouver toute la
chaîne : clavier, discipline de ligne, tube, émulateur, grille, surface
partagée, compositeur.

À qui il revient (Géode, un projet neuf, ou une application de plus dans
Jaspe en attendant) : au coordinateur de le dire.

## 8. En attendant, dans Jaspe

Une **console texte minimale**, testée sur l'hôte, derrière un trait de
pseudo-terminal avec un faux en mémoire :

- une grille de caractères à chasse fixe, avec défilement et historique
  borné ;
- un sous-ensemble d'ANSI : retour chariot, saut de ligne, retour arrière,
  tabulation, `CSI` de déplacement du curseur, d'effacement (`J`, `K`) et
  de couleurs (`SGR` 0, 1, 7, 30–37, 40–47, 90–97) ; le reste est ignoré
  sans rien casser ;
- la saisie d'une ligne, envoyée au pseudo-terminal à Entrée.

Ce n'est pas un émulateur de terminal et ne le deviendra pas : rustty le
remplace dès qu'il tourne sur Silex. Elle sert à avoir une sortie de texte
dans le bureau et à éprouver `jaspe-wire` avec un vrai client.

## 9. Ordre proposé

1. Jaspe : `jaspe-wire` compilé et testé (faux transport), avec titre et
   fermeture consultée.
2. Basalte : dire comment attendre sur plusieurs sources, et le tube
   d'octets (§ 4.2) ; puis lancer et tuer un enfant (§ 4.1, 4.3, 4.4).
3. Jaspe : touches brutes et presse-papiers dans `jaspe-wire` ; police à
   chasse fixe ; console minimale.
4. rustty : `rustty-vt` sans `std` ; traits de pseudo-terminal, de rendu
   et de fenêtre ; `rustty-silex`.
5. Un interpréteur aux commandes internes.

État à 0.62.1 : du point 1, `jaspe-wire` est compilé et testé avec un faux
transport, demande de fermeture comprise ; le titre changé par
l'application n'y est pas. Le point 3 n'est pas livré : la police existe
dans le dépôt (§ 3) mais rien ne s'en sert, et la console minimale est un
travail commencé, jamais compilé, rangé sur une branche locale hors de
toute version. Les points 2, 4 et 5 ne sont pas de ce dépôt.
6. Assemblage : terminal au manifeste, scénario « taper `echo`, lire la
   réponse ».

## 10. Ce qui n'est pas su

- Le poids de `rustty-vt` et de ses dépendances dans un binaire de Silex :
  non mesuré.
- Si `vte` 0.15 se construit pour `x86_64-unknown-none` sans retouche :
  son `Cargo.toml` le prévoit, personne ne l'a essayé ici.
- Le coût du rendu d'une grille pleine sur processeur à 2880 × 1800 : non
  mesuré ; le défilement d'un `cat` long en dépend.
- Ce que Basalte choisira pour l'attente sur plusieurs sources : tout le
  § 4.2 en dépend.
