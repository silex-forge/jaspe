# Protocole d'affichage de Jaspe (version 2)

Une application de Silex est un processus isolé. Elle ne touche ni l'écran
ni le tampon de sa fenêtre : elle dessine dans une **surface** qu'elle a
créée en mémoire partagée, et le compositeur (le bureau), qui n'en reçoit
qu'une vue **en lecture seule**, en recopie les parties annoncées dans le
tampon de la fenêtre. Les événements de la fenêtre reviennent à
l'application un par un, quand elle les demande.

Le protocole est réalisé par la crate `jaspe-wire` (`crates/jaspe-wire`),
qui ne dépend d'aucun noyau :

| Module | Rôle |
|---|---|
| `message` | codage des demandes, réponses et événements |
| `client` | côté application : `Remote` fait tourner une `App` au-dessus d'un `Transport` |
| `server` | côté compositeur : une `Window` par fenêtre, au-dessus d'un `Port` |

**État.** Le codage et les deux côtés sont essayés sur l'hôte, reliés par
un faux transport (`crates/jaspe-wire/tests/wire.rs`). Depuis 0.62.0 le
bureau ouvre une fenêtre pour une application jointe par un `Port`
(`jaspe_desktop::RemoteClient`, § 7), essayé sur l'hôte avec une
application dans le même fil puis dans un autre fil
(`crates/jaspe-desktop/tests/remote.rs`). Rien n'a tourné sur Basalte :
ni `Transport` ni `Port` n'y ont de réalisation, et aucune application
ne vit encore dans son propre processus (voir « Ce qui reste »).

## 1. Ce que le noyau doit offrir

Le protocole tient dans ce que Basalte publie : un appel synchrone de
quatre mots de 64 bits avec au plus une poignée, des pages partagées en
lecture seule chez le receveur, une notification.

| Besoin | Côté application (`Transport`) | Côté compositeur (`Port`) |
|---|---|---|
| Mémoire partagée | `share(pixels)` crée la mémoire ; l'application y écrit (`SharedWrite`) | reçoit la poignée avec `Attach`, lit seulement (`SharedRead`) |
| Appel synchrone | `call(mots, mémoire)` envoie et attend la réponse | `receive()` (ne bloque jamais), `reply(mots)` |
| Notification | `wait()` attend le signal | `signal()` : un événement attend |

Un canal par fenêtre. Une application à plusieurs fenêtres ouvre
plusieurs canaux (non couvert par la version 2 : une application, une
fenêtre).

## 2. Messages

Un message est quatre mots de 64 bits. Les entiers de 32 bits vont par
deux dans un mot, le premier dans la moitié basse. Les coordonnées
signées sont en complément à deux. Tout bit non décrit vaut zéro : un
message qui en porte un est refusé.

### 2.1 Demandes (application → compositeur)

Octet bas du mot 0 : l'opération.

| Op. | Nom | Mot 0 | Mot 1 | Mot 2 | Poignée | Réponse |
|---|---|---|---|---|---|---|
| 1 | `Hello` | octet 1 : version (2) | 0 | 0 | — | `Ok` + configuration (mots 1 et 2, comme l'événement `Configure`) |
| 2 | `Attach` | — | largeur, hauteur de la surface en pixels | 0 | mémoire de la surface | `Ok`, `BadMemory`, `BadSize` |
| 3 | `Commit` | — | x0, y0 | x1, y1 (pixels de la surface) | — | `Ok`, `NoSurface`, `BadSize`, `BadMemory` |
| 4 | `NextEvent` | — | 0 | 0 | — | `Ok` + événement, ou `Empty` |
| 5 | `Bye` | — | 0 | 0 | — | `Ok` |

La surface est un tableau de pixels de 32 bits `0xAARRVVBB`, rangée après
rangée, sans marge : le pixel (x, y) est au rang `y × largeur + x`. Le
côté d'une surface ne dépasse pas 16 384 pixels. L'octet de transparence
est ignoré : une fenêtre est opaque.

### 2.2 Réponses

Octet bas du mot 0 : l'état ; les mots 1 à 3 portent la charge.

| N° | État | Sens |
|---|---|---|
| 0 | `Ok` | servi |
| 1 | `Empty` | `NextEvent` : rien n'attend |
| 2 | `BadRequest` | demande hors du format, ou venue avant `Hello` |
| 3 | `BadVersion` | version que le compositeur ne parle pas |
| 4 | `BadSize` | la surface n'a pas la taille de la fenêtre |
| 5 | `NoSurface` | `Commit` sans surface attachée |
| 6 | `BadMemory` | poignée absente, mémoire trop petite ou illisible |
| 7 | `Closed` | la fenêtre n'existe plus |

### 2.3 Événements (charge de la réponse à `NextEvent`)

Octet bas du premier mot de charge : le genre.

| Genre | Nom | Premier mot | Deuxième | Troisième |
|---|---|---|---|---|
| 1 | `Configure` | — | octet 0 : échelle (1 à 8) ; octet 1 : thème ; octet 2 : sens (0 gauche à droite, 1 droite à gauche) ; octet 3 : schéma de couleurs | largeur, hauteur de la zone cliente en unités |
| 2 | `Input` | octet 1 : genre d'entrée ; octet 2 : bouton ; octet 3 : modificateurs ; bits 32 à 47 : touche | selon l'entrée | selon l'entrée |
| 3 | `Focused` | — | 0 | 0 |
| 4 | `CloseRequested` | — | 0 | 0 |

Thème et schéma sont le rang dans `Theme::ALL` et `Scheme::ALL` de
`jaspe-theme` (engendrés de `tokens.toml`).

Entrées (`jaspe_ui::Input`), positions en unités de l'interface dans la
zone cliente :

| Genre | Entrée | Deuxième mot | Troisième mot | Autres champs |
|---|---|---|---|---|
| 1 | `PointerMove` | x, y | 0 | |
| 2 | `PointerDown` | x, y | 0 | bouton : 0 principal, 1 secondaire, 2 milieu |
| 3 | `PointerUp` | x, y | 0 | bouton |
| 4 | `PointerLeave` | 0 | 0 | |
| 5 | `Wheel` | x, y | dx, dy | |
| 6 | `KeyDown` | caractère (touche 15) ou 0 | 0 | modificateurs : bit 0 Maj, 1 Ctrl, 2 Alt, 3 Silex, 4 appui répété (version 2) ; touche : 1 Tab, 2 Entrée, 3 Espace, 4 Échap, 5 Gauche, 6 Droite, 7 Haut, 8 Bas, 9 Début, 10 Fin, 11 Page préc., 12 Page suiv., 13 Retour arrière, 14 Suppr, 15 caractère |
| 7 | `Text` | caractère | 0 | |
| 8 | `Blur` | 0 | 0 | |

Un caractère est une valeur scalaire Unicode ; toute autre valeur est
refusée.

## 3. Déroulement

```
application                               compositeur
    Hello(1)                  ──────────►
                              ◄──────────  Ok + Configure(taille, échelle, allure)
    crée la surface (taille × échelle), dessine tout
    Attach(taille en pixels) + poignée ─►
                              ◄──────────  Ok
    écrit les rangées, Commit(rect) ────►  copie rect dans le tampon de la fenêtre
                              ◄──────────  Ok
    NextEvent                 ──────────►
                              ◄──────────  Empty
    attend le signal                       … une touche arrive : file, signal
    NextEvent                 ──────────►
                              ◄──────────  Ok + Input(KeyDown …)
    redessine, Commit(rect)   ──────────►  copie
    …
    NextEvent                 ──────────►
                              ◄──────────  Ok + CloseRequested
    Bye                       ──────────►  ferme la fenêtre
```

Règles :

- **La copie se fait pendant `Commit`**, avant la réponse : l'application
  est alors arrêtée dans son appel, elle n'écrit pas pendant que le
  compositeur lit. Entre deux `Commit` elle dessine librement : rien de
  ce qu'elle écrit n'est montré avant d'être annoncé.
- **Changement de taille ou d'échelle.** Le compositeur oublie la surface
  attachée et met un `Configure` en file (un seul : le dernier remplace
  celui qui attendait). Jusqu'au nouvel `Attach`, `Commit` rend
  `NoSurface` et un `Attach` à l'ancienne taille rend `BadSize` : rien de
  périmé n'est montré. Pour l'application ce ne sont pas des fautes ;
  elle les ignore et trouvera le `Configure` à son prochain `NextEvent`.
- **Fermeture.** `CloseRequested` est une demande ; l'application répond
  par `Bye`. La bibliothèque cliente l'accorde toujours (pas encore de
  « documents non enregistrés »). Après `Bye`, toute demande rend
  `Closed`.

## 4. Ce que le compositeur garantit, quoi que fasse l'application

Tout ce qui vient d'une application est tenu pour hostile.

- Une demande hors du format reçoit `BadRequest` ; rien n'est interprété.
- La mémoire est vérifiée à l'`Attach` (au moins largeur × hauteur
  pixels) et chaque lecture peut encore échouer (`BadMemory`) : la copie
  s'arrête, la fenêtre garde ce qu'elle montrait.
- Le rectangle de `Commit` est rogné à la surface.
- La file d'événements est bornée à 64 entrées : deux déplacements du
  pointeur de suite n'en font qu'un, une entrée en trop est perdue et
  comptée (`Window::lost`). `Configure`, `Focused` et `CloseRequested`
  entrent toujours, une fois chacun.
- Le compositeur n'attend jamais une application : `Window::serve` sert au
  plus 256 demandes déjà arrivées et rend la main. Une application muette
  garde sa dernière image.

Ce que la version 2 ne garantit pas : une application qui ne répond pas à
`CloseRequested` garde sa fenêtre (au bureau de la tuer — non écrit) ; le
compositeur ne mesure pas le temps passé à copier une grande surface.

## 5. Écrire une application

```rust
use jaspe_wire::{App, Event, Remote};

struct Hello;

impl App for Hello {
    fn event(&mut self, event: Event, buffer: &mut Surface) -> Rect {
        match event {
            // Tampon neuf : tout redessiner, à la taille et à l'échelle dites.
            Event::Configure(c) => { /* … */ Rect::from_origin_size(Point::ORIGIN, c.size) }
            Event::Input(input) => { /* … */ Rect::EMPTY }
            Event::Focused | Event::CloseRequested => Rect::EMPTY,
        }
    }
}

Remote::connect(transport, Hello)?.run()?;
```

`buffer` est une `Surface` à l'échelle de la fenêtre : on y dessine en
unités de l'interface, comme dans le bureau. Le rectangle rendu, en
unités, est recopié dans la mémoire partagée puis annoncé par `Commit`.
La copie locale coûte une surface de plus par application ; elle évite
qu'une image à moitié dessinée soit jamais visible et que le dessin lise
de la mémoire partagée.

## 6. Ce qui reste

- **Réalisation sur Basalte** de `Transport` (application) et de `Port`
  (bureau) : à l'assemblage, avec l'ABI publiée (§ 7).
- **Le réveil du bureau** quand une application appelle hors de toute
  entrée : `Platform::wait` doit rendre la main (§ 7).
- Titre et icône de la fenêtre, taille minimale souhaitée, fermeture
  refusée par l'application (« un programme tourne encore »), touches
  brutes, presse-papiers, curseur du pointeur, plusieurs fenêtres : pas
  dans la version 2.

## 7. Le bureau et la plateforme

`jaspe_desktop::RemoteClient<P: Port>` est une `Client` comme une autre :
le lanceur (`Shell::launch`) la rend dans `Launched::client`, avec le nom,
la taille et la taille minimale de la fenêtre, pour une application qu'il
vient de lancer dans un autre processus.

| Ce que fait `RemoteClient` | Quand |
|---|---|
| configure la fenêtre du protocole (taille, échelle, thème, schéma, sens) | au premier événement et à chaque changement du tampon ou de l'allure |
| met en file `Input`, `Focused`, `CloseRequested` | à chaque événement que le bureau livre à la fenêtre |
| sert les demandes en attente et recopie les zones validées | à chaque événement, et à chaque tour du bureau (`Client::poll`, appelé par `Session::poll`, que `Session::run` fait avant de dessiner) |
| demande au bureau de fermer la fenêtre | quand l'application est partie (`Bye`) |
| laisse fermer une fenêtre dont l'application ne répond pas | à la seconde demande de fermeture restée sans réponse |

Ce que la plateforme doit fournir, par fenêtre d'application isolée :

1. **Un point d'appel** propre à cette application, dont le bureau tient
   le côté receveur : `Port::receive` rend, sans attendre, le prochain
   appel de quatre mots et la poignée qui l'accompagne ; `Port::reply` y
   répond. Un seul appel est en cours à la fois (l'application attend sa
   réponse).
2. **La mémoire partagée de la surface**, créée par l'application, que
   le bureau reçoit en lecture seule avec `Attach` et projette :
   `SharedRead::len` et `SharedRead::read`. Une par configuration ;
   l'ancienne est lâchée quand la fenêtre change de taille. Sa taille est
   `largeur × hauteur × 4` octets, en pixels de l'écran.
3. **Un réveil vers l'application** : `Port::signal`, sans bloquer, que
   l'application attend dans `Transport::wait`. Plusieurs signaux avant
   une attente n'en valent qu'un.
4. **Un réveil du bureau** : quand un appel arrive sur un de ces points,
   `Platform::wait` rend la main, que la session fasse son tour
   (`Session::run` appelle `Session::poll`). Sans lui, ce qu'une
   application dessine d'elle-même n'apparaît qu'à la prochaine entrée de
   l'utilisateur ou à la prochaine échéance de l'horloge.
5. **La mort de l'application** : le lanceur le sait par le noyau ; à lui
   de faire fermer la fenêtre. `RemoteClient` ne la voit pas : un port
   muet n'est pas un port mort. *Manque* : le bureau n'a pas encore
   d'entrée « ferme la fenêtre de cette application » venue de la
   plateforme — la seconde demande de fermeture de l'utilisateur est le
   seul recours aujourd'hui.

Côté application, `Transport` demande : créer une mémoire partagée
(`share`), l'appel synchrone avec une poignée en lecture seule (`call`),
attendre le signal (`wait`).
