# Interface du bureau : ce que les pilotes et le noyau branchent

État : 0.80.2. Le bureau de Silex est la crate `jaspe-bureau` (`no_std` + `alloc`, sans `unsafe`, sans dépendance tierce, construite pour `x86_64-unknown-none` à chaque vérification). Elle ne connaît ni Basalte ni Quartz : tout ce qu'elle attend du système tient dans **un trait, `Platform`**, et dans ce que le processus hôte doit fournir autour (point d'entrée, allocateur).

Les types sont ceux de `jaspe-desktop`, réexportés par `jaspe-bureau`.

## 1. Le point d'entrée

```rust
pub fn run(platform: &mut dyn Platform, setup: Setup) -> Result<(), BureauError>;

pub struct Setup {
    pub screen: Size,     // taille de l'écran en pixels (jaspe_geom::Size { width, height })
    pub look: Look,       // schéma, thème, sens d'écriture, échelle ; Look::default() convient
    pub layout: Layout,   // disposition du clavier : Layout::Us ou Layout::Fr
    pub autostart: &'static [usize], // applications ouvertes au démarrage ; &[] : bureau vide
}
```

`run` ne rend la main que si `Platform::wait` rend `false` (arrêt demandé) ou sur une erreur (`BureauError`). À chaque tour : il vide `next_event`, lit l'heure (`time`), recompose une fois, présente les zones abîmées, puis appelle `wait` avec son échéance.

### 1.1 Ouvrir une application sans le lanceur

- **Au démarrage** : `Setup::autostart` porte les rangs des applications dans la liste du lanceur, dans l'ordre d'ouverture (la dernière est devant et reçoit le clavier). Les rangs des applications intégrées sont des constantes : `jaspe_bureau::NOTES` et `jaspe_bureau::ABOUT`. La première image présentée montre déjà ces fenêtres. Un rang inconnu n'ouvre rien et n'est pas une erreur.
- **En cours de route** : qui conduit la session lui-même (`jaspe_bureau::session(setup)` puis `Session::feed`, `tick`, `render`) appelle `Session::launch(app) -> Result<Option<WindowId>, DesktopError>`. `Ok(None)` : lancement refusé ou trop de fenêtres. Le lanceur ou le sélecteur ouvert se ferme, comme si l'utilisateur avait choisi l'application.

- **Instance unique** (0.55.0) : une application peut se déclarer à instance unique (`Shell::single(app)`, lu dans son manifeste quand Géode lancera ; aujourd'hui « À propos » l'est, « Notes » non). Tant qu'une fenêtre qu'elle a ouverte par le bureau existe, la relancer — du lanceur, par `Setup::autostart` ou par `Session::launch` — ramène cette fenêtre devant (elle reparaît si elle était réduite et reprend le clavier) au lieu d'en ouvrir une autre ; `Session::launch` rend alors son identifiant. Rien à faire côté plateforme.

### 1.2 L'échelle de l'interface (0.54.0)

Sur un écran dense, tout ce que le bureau dessine est multiplié par une **échelle entière** — ×1, ×2 ou ×3 : police, icônes, panneau, barres de titre, lanceur, sélecteur, curseur, contenu des applications. Rien n'est agrandi après coup : textes et icônes sont rendus à la taille multipliée, nets au pixel.

```rust
pub struct Look {
    pub scheme: Scheme,
    pub theme: Theme,
    pub dir: Dir,
    pub scale: Option<Scale>,   // None : déduite de la hauteur de l'écran
}
```

- **Rien à appeler pour l'obtenir** : avec `Look::default()` (`scale: None`), le bureau déduit l'échelle de `Setup::screen` par `jaspe_bureau::scale_for(screen)` : un cran par 720 px de hauteur, de 1 à 3 — 600, 768, 1 080 et 1 200 → ×1 ; 1 440, 1 600 et **1 800 → ×2** ; 2 160 et plus → ×3. Le bureau garde ainsi entre 720 et 1 439 unités de haut.
- **La plateforme qui sait mieux choisit** (taille physique lue dans l'EDID, réglage de l'utilisateur) : `look: Look { scale: Scale::new(2), ..Look::default() }` (`Scale::new` rend déjà une `Option`). L'échelle choisie est bornée à 3, rien d'autre : qui choisit sait. `jaspe_bureau::fit_scale(3, screen)` rend la plus grande échelle, au plus celle demandée, qui laisse un bureau d'au moins 640 × 400 unités — pour partir d'une envie plutôt que d'une décision. Celle qui est appliquée se lit par `Session::desktop().scale()`. Sans la taille physique, la déduction est une estimation : un écran de 1 920 × 1 200 de 14 pouces mérite ×2, que seule la plateforme peut décider.
- **Ce qui reste en pixels** : `Setup::screen`, `Screen::size`, l'image et les zones données à `Screen::present` (2.1). **Ce qui passe en unités de l'interface** (pixels divisés par l'échelle) : le pointeur — un `Motion { dx: 1 }` le déplace d'une unité, soit `échelle` pixels, si bien qu'il traverse un écran dense dans le même geste qu'un écran ordinaire — et tout ce que les applications voient (taille de leur fenêtre, position du pointeur). `Position` (pointeur absolu) est ramené au bureau comme avant.
- Un écran qui n'est pas un multiple de l'échelle garde, à droite et en bas, une bande de moins d'une unité : le bureau la peint de la couleur du fond et la présente avec ce qui la touche.
- En cours de route : `Session::set_look(look)` ou `Session::resize(screen)` ; si l'échelle change, chaque application reçoit un tampon neuf et redessine.
- **Toujours dans l'écran** (0.78.0) : l'échelle choisie dans Réglages est ramenée par `fit_scale` à ce que l'écran permet, et recalculée quand il change de taille. Une fenêtre qui s'ouvre, ou qui est là quand l'échelle ou l'écran change, est ramenée tout entière dans la zone de travail, rétrécie s'il le faut (`ClientEvent::Resized`) ; elle ne regrandit pas d'elle-même ensuite. L'utilisateur peut toujours en tirer une en partie dehors. À 800 × 600 et 1 024 × 768, seule l'échelle ×1 tient.
- **Un écran qui change de taille (0.57.0)** : `run` relit `Screen::size` à chaque tour et, si elle a changé, appelle `Session::resize` avant de dessiner — l'écran neuf est peint en entier, les fenêtres ramenées à portée. La plateforme n'a rien d'autre à faire que rendre la nouvelle taille et accepter des `present` à cette taille : un bandeau posé au démarrage au-dessus du bureau rend ainsi ses lignes quand sa cause disparaît (réponse à la demande J-9). Le bureau ne voit le changement qu'à un tour de boucle : la plateforme réveille `wait` quand elle change la taille. Essayé sur l'hôte seulement.
- Mémoire : l'image du bureau reste `largeur × hauteur × 4` octets **en pixels** ; le tampon d'une fenêtre coûte `échelle²` fois plus qu'à l'échelle 1 pour la même taille en unités ; les caches de glyphes et d'icônes du bureau grandissent d'autant (3 Mio à ×1, 12 à ×2, 27 à ×3). Le binaire porte les logos pré-rendus aux trois échelles (0,75 Mio de plus).

### 1.3 Les services derrière les applications (0.56.0)

Deux applications du lanceur montrent ce que la plateforme leur donne : « Fichiers » (rang `jaspe_bureau::FILES`) et « Matériel » (rang `jaspe_bureau::HARDWARE`, à instance unique). Le bureau ne connaît ni disque ni matériel : l'hôte lui passe des services.

```rust
use jaspe_bureau::{Services, run_with};

let services = Services {
    files: Some(Rc::new(RefCell::new(MyFiles::new(/* client d'Ardoise */)))),
    inventory: Some(Box::new(MyInventory::new(/* client de Quartz */))),
};
run_with(&mut platform, setup, services)?;
```

`run(platform, setup)` et `session(setup)` valent `Services::default()` : les deux applications s'ouvrent et disent qu'elles n'ont pas de service. `jaspe_bureau::fake::{MemoryFiles, SampleInventory}` sont des faux pour l'hôte (un système de fichiers en mémoire à la place bornée, un inventaire figé) : ce qu'ils montrent est inventé.

**`Files`** ([`crates/jaspe-bureau/src/files.rs`](../crates/jaspe-bureau/src/files.rs)) — appels bornés : `list(dir, entry)` (appelle `entry(nom, Meta)` tant qu'elle rend `true`), `stat`, `read(path, offset, out)`, `create_file`, `create_dir`, `rename(from, to)` (sans rien écraser), `remove` (fichier ou dossier vide). `Meta { kind: File | Dir, size }`. Refus : `FilesError::{NotFound, Exists, NotDir, IsDir, NotEmpty, Denied, Full, QuotaExceeded, ReadOnly, Locked, NoEntropy, BadName, Unavailable, Unconfirmed}` (`QuotaExceeded` et `ReadOnly` depuis 0.68.0 : le pont vers `ardoise-proto` fait correspondre `Status::QuotaExceeded` et `Status::ReadOnly`, qu'il rangeait sous `Full` et `Denied`), chacun avec la phrase montrée. Chemins relatifs au sous-arbre du service : noms séparés par `/`, ni `/` en tête ou en queue, ni `.` ni `..`, chaîne vide pour la racine, 255 octets au plus — les règles du protocole de fichiers d'Ardoise (`ardoise-proto`), dont le `Client` se pose dessous sans traduction de chemin. **`Unconfirmed` (0.82.0) : issue inconnue.** Le pont le rend quand un *changement* (`write`, `create_with`, `create_file`, `create_dir`, `rename`, `remove`) est parti et que sa réponse n'est pas venue à temps ; une lecture sans réponse, ou une demande jamais partie, reste `Unavailable`. Les applications n'annoncent alors ni réussite ni échec. L'explorateur n'envoie que des chemins valides ; il montre 1 024 entrées par dossier au plus et lit 64 Kio d'un fichier au plus, en 1 024 appels au plus. Le service est partagé entre les fenêtres (`Rc<RefCell<dyn Files>>`).

**`Inventory`** ([`crates/jaspe-bureau/src/inventory.rs`](../crates/jaspe-bureau/src/inventory.rs)) — un appel : `read(line)` appelle `line(section, libellé, valeur)` pour chaque ligne connue. `Section` : `Processor` (1), `Memory` (2), `Screen` (3), `Pci` (4), `Acpi` (5), `Usb` (6), `Storage` (7), `Input` (8) — les numéros du protocole d'inventaire de Quartz (`quartz_wire::inventory`, `Section::from_number`) — et `Firmware` (9), que Quartz ne sert pas encore. 128 lignes lues au plus, 96 octets gardés par libellé et par valeur, caractères de contrôle remplacés. L'application traduit les libellés `vendor`, `brand`, `threads`, `total`, `mode`, `scale`, `keyboard`, `pointer`, `version`, `tables` dans leur section ; les autres et toutes les valeurs passent tels quels. Toutes les sections sont montrées, une section sans ligne par un tiret. L'inventaire de Quartz ne dit ni la mémoire, ni l'écran, ni les entrées : l'adaptateur de l'hôte ajoute ces lignes s'il les connaît (`Memory`/`total`, `Screen`/`mode` et `scale`, `Input`/`keyboard` et `pointer`).

**Depuis 0.57.0.** `Services` a un troisième champ, `files_note: Option<String>` : ce que l'utilisateur doit savoir du volume (« Volume en mémoire : rien ne survit à l'arrêt. »), montré par l'explorateur dans la ligne d'état du dossier personnel, et seulement là. Qui écrivait `Services { files, inventory }` ajoute `..Services::default()`. Quand le service de fichiers ne répond pas (`FilesError::Unavailable`), l'explorateur ne garde pas à l'écran la liste d'avant : il relit le dossier, montre ce qui se lit encore (rien, si le service est mort) et le dit ; **Échap**, quand rien n'est en cours, relit le dossier — c'est ainsi qu'on retrouve un service relancé. Un dossier qui n'existe plus ramène au dossier personnel.

**Depuis 0.58.0 : écrire dans un fichier depuis le bureau.**

- **Le trait `Files` gagne `write(path, data)`** : `data` devient le contenu entier du fichier, créé s'il manque. Après un refus le fichier peut être absent, vide ou inchangé : l'application garde ses données et le dit. Sur `ardoise-proto` : `open` avec création, `truncate(0)`, `write`, `close` (et `sync` si le volume est sur disque). **Rupture de source** pour qui réalise `Files`.
- **« Notes » est un texte, ligne par ligne**, derrière le même service que l'explorateur (`Services::files`) : Ctrl+O ouvre (le chemin depuis le dossier personnel se tape, puis Entrée), Ctrl+S enregistre (le chemin est demandé la première fois), Ctrl+Maj+S enregistre sous, Suppr retire la ligne choisie ; les trois outils de la barre font de même à la souris. Un fichier de plus de 65 536 octets, de plus de 4096 lignes ou qui n'est pas un texte n'est pas ouvert ; un refus à l'enregistrement laisse le document et la question en place. Jaspe n'a pas encore d'éditeur à plusieurs lignes : on ajoute des lignes à la fin, on n'en modifie pas une. Fermer la fenêtre ne demande rien : ce qui n'est pas enregistré est perdu. Sans service, le texte reste dans la fenêtre et « Notes » le dit.
- **L'explorateur ouvre un `.txt` dans « Notes »** par Entrée ou par un second clic sur la rangée choisie (les entrées n'ont pas d'heure : pas de délai de double-clic). Tout autre texte reste lu dans l'explorateur.
- **Une application demande un lancement au bureau** : `Client::request() -> Option<ClientRequest>` (rien par défaut), lu après chaque événement ; `ClientRequest::Launch(rang)` ouvre l'application comme le lanceur le ferait.

**Depuis 0.59.0 : « Matériel » nomme ce qu'il montre.** La valeur d'une ligne de la section PCI, au format de Quartz (`vvvv:dddd class bb.ss.ii [driver nom]`), est lue d'après une table embarquée de trente-quatre classes et vingt-six fabricants : « Stockage NVMe, Samsung (144d:a80c, classe 01.08.02), pilote quartz-nvme ». L'identifiant brut reste montré ; une valeur d'une autre forme, ou dont ni la classe ni le fabricant ne sont connus, est montrée telle quelle. L'adaptateur n'a rien à changer. Une section sans ligne dit « Non disponible » (le service manque) ; depuis 0.74.0, une ligne sans libellé de valeur `aucun` s'écrit « Aucun » (le service n'a rien trouvé), les tailles (`MiB`) s'écrivent en Mo et Go, les mots des services (`usable`, `keyboard`, `mouse`, `class`, `driver`) en français, et une ligne de plus de 72 caractères continue à la rangée suivante. La table est courte et écrite à la main : elle ne remplace pas la base des identifiants PCI, et le nom du modèle (« SSD 990 PRO ») n'y est pas.

**Depuis 0.60.0 : une application retient sa fenêtre, et « Notes » ne perd plus un texte sans le demander.**

- **`ClientEvent::CloseRequested` est désormais remis à l'application**, puis le bureau lit `Client::may_close()` (oui par défaut). `false` retient la fenêtre : l'application a une question à poser, et fermera elle-même par `ClientRequest::Close`. **Le bouton d'arrêt** (et Silex+Maj+Q) consulte ainsi toutes les fenêtres : un seul refus retient `Request::PowerOff`, ramène devant la fenêtre qui refuse et ne ferme aucune des autres ; l'utilisateur répond, puis redemande l'arrêt. Une application qui ne répond plus n'est pas consultée par ce chemin : la tuer reste l'affaire du système.
- **`ClientRequest`** gagne `Close` et `Title(String)` (le titre du document dans la barre de titre) et **n'est plus `Copy`** ; `Client::request` est relue jusqu'à `None`, quatre fois au plus par événement. Rupture de source pour qui réalise `Client` en copiant ses demandes.
- **« Notes »** : fermer la fenêtre, arrêter le bureau ou ouvrir un autre fichier (Ctrl+O) alors que le texte est modifié pose la question « Annuler », « Ne pas enregistrer », « Enregistrer » (ordre depuis 0.87.0) — la question au-dessus de trois boutons, « Annuler » ayant le clavier, et les outils grisés tant qu'on n'a pas répondu (Tab, Entrée), Échap annulant. « Enregistrer » demande le chemin si le document n'en a pas ; ce qui attendait (fermer, ouvrir) ne se fait que si l'écriture réussit. Un enregistrement refusé laisse le document « modifié » et le dit. Le titre de la fenêtre porte le nom du fichier et « (modifié) ».
- **Une ligne se corrige** : Entrée sur la ligne choisie, ou un second clic, la met dans le champ (curseur, Début, Fin, insertion, Retour arrière, Suppr, sélection par Maj+flèches) ; Entrée la remplace, Échap abandonne. Une ligne neuve s'insère après la ligne choisie — la dernière tant qu'on n'en choisit pas une autre. Une ligne de plus de 1024 octets ne se corrige pas ici, et « Notes » le dit. Ce n'est toujours pas un éditeur à plusieurs lignes : pas de retour à la ligne au milieu d'une ligne, pas de sélection sur plusieurs lignes, le presse-papiers est celui du bureau (depuis 0.71.0), partagé avec les autres applications de texte.
- **F2** : `jaspe_ui::Key::F2`, seule touche de fonction connue (une variante à donnée, `F(u8)`, coûtait 1 Kio au profil de démarrage) ; dans « Fichiers », F2 renomme (comme Ctrl+R). Suppr demande ; la réponse est Tab puis Entrée, ou un clic (depuis 0.87.0 ; Suppr encore, avant).
- **Écriture** : `Files::write` ne change pas. Tant que le service ne remplace pas le fichier d'un seul geste, un enregistrement coupé au milieu peut laisser un fichier vide ou partiel : « Notes » garde alors le texte en fenêtre, marqué « modifié ».


**Depuis 0.64.0 : les réglages.** `Services` gagne `settings: Option<Rc<RefCell<dyn Settings>>>`, le magasin de réglages (`jaspe_reglages::Settings`, en général un `jaspe_reglages::Client` sur le point d'appel de `reglagesd`), et `about: Vec<(String, String)>`, les lignes qu'« À propos » de Réglages montre après Jaspe. Le bureau suit les clés `bureau.*` et les applique tout de suite (thème, schéma, échelle, disposition du clavier, heure du panneau, touche Silex) ; sans magasin, il en tient un en mémoire qui part du `Setup`. Le lanceur a une cinquième application, « Réglages » (rang `SETTINGS`). Voir `docs/reglages.md`, 7 et 8. Qui écrivait `Services { … }` sans `..Services::default()` doit l'ajouter.

**Depuis 0.65.0 : le réseau.** `Services` gagne `network: Option<Rc<RefCell<dyn jaspe_bureau::Network>>>`, le service réseau que le panneau Réseau de Réglages montre et pilote (en général un `jaspe_reseau::Client` sur le point d'appel du service `reseau`) ; voir `docs/reglages.md`, 9. Une application intégrée peut suivre un service à chaque tour du bureau (`Client::poll`).

**Depuis 0.68.0 : « Fichiers » vers le niveau de Nautilus** (1.4). Le comportement vu de l'utilisateur est celui d'un gestionnaire de fichiers courant ; l'implémentation est originale. Nouveaux raccourcis, la liste ayant le focus :

| Touche | Effet |
|---|---|
| Alt+←, Alt+→ | dossier précédent, suivant (64 dossiers gardés dans chaque sens ; un nouveau chemin efface le « suivant » ; un dossier qui ne s'ouvre plus est oublié) ; la barre d'outils porte les mêmes boutons |
| Alt+↑ | dossier parent (comme Retour arrière) |
| Ctrl+H | montre ou cache les entrées dont le nom commence par un point (cachées par défaut) |
| Ctrl+C, Ctrl+X | retient l'entrée choisie (le presse-papiers des fichiers est partagé entre les fenêtres de « Fichiers ») |
| Ctrl+V | colle dans le dossier montré : copie d'un fichier ou d'un dossier entier, ou déplacement (couper) |

Règles : rien n'est jamais écrasé. Une copie dans le dossier d'origine, ou sur un nom pris, prend un nom libre (« a (copie).txt », « a (copie 2).txt » ; « a (copie) » sans extension). Un déplacement vers un nom pris est refusé ; vers le dossier d'origine, dit « déjà dans ce dossier » ; un dossier ne va ni ne se copie dans lui-même ou dans un de ses descendants. Une copie qui échoue (quota, volume plein, lecture seule, service mort) laisse ce qu'elle a fait sous un nom de travail et le dit avec la phrase du refus (0.83.0) ; l'explorateur ne panique jamais. **Limites de la copie** (le trait `Files` écrit un fichier d'un seul tenant et n'a pas de copie côté service) : 4 Mio par fichier, 4 096 entrées par copie, 1 024 par dossier ; au-delà, la copie est refusée avant d'écrire. Déplacer (couper) n'a pas ces limites : c'est un renommage. La suite du chemin (sélection multiple, colonnes et tri, barre latérale, menu contextuel, corbeille, onglets…) et ce que le service doit encore offrir sont au journal de l'explorateur (section « POUR ARDOISE »).

**Depuis 0.83.0 : la copie ne remplace et ne supprime jamais rien.** `Files` gagne `create_with(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError>`, qui crée le fichier avec son contenu ou répond `Exists`, y compris si le nom vient d'être pris.

- **Ce que le service doit garantir** : `create_with`, `create_file`, `create_dir` et `rename` jugent le nom et le prennent d'un seul geste. Un `stat` suivi d'une écriture laisse passer un autre programme entre les deux. Après un refus autre que `Unconfirmed`, rien n'a été créé. `rename` d'un dossier refuse aussi (`BadName`), sans rien déplacer, si le chemin d'un de ses descendants devait dépasser 255 octets : il deviendrait inaccessible. `MemoryFiles` le fait ; le service réel doit faire de même.
- **Corps par défaut** : `Unavailable`. Le trait n'offre aucun moyen sûr de remplir un fichier créé vide, qui peut être celui d'un autre au moment d'écrire. Sans `create_with`, aucun fichier ne se copie, et la copie d'un dossier qui en contient s'arrête au premier.
- **Déroulement** : la source est parcourue et jugée d'abord (tailles, nombre, longueur des chemins). La copie se fait ensuite dans un objet de travail de la destination, « copie incomplète N » (N de 0 à 63), créé par `create_with` ou `create_dir`, donc refusé s'il existe, et jamais le nom demandé. Un seul `rename` lui donne enfin son nom ; pris entre-temps, le suivant est essayé, huit fois au plus, si tous les chemins y tiennent.
- **Échec** : rien n'est supprimé, l'objet de travail reste et le message le nomme. Le trait ne désigne un objet que par son chemin, qui peut être devenu celui d'un autre.
- **`Unconfirmed`** ne vient que d'une réponse du service, pour une demande partie.
- **Noms de travail** : visibles dans la liste, laissés de côté par la copie d'un dossier (« copie incomplète » et un nombre, quel qu'en soit l'auteur), copiables si l'utilisateur les choisit.

**Limites, sans un service qui nomme les objets autrement que par leur chemin :**

- Un programme qui écrit dans l'objet de travail, ou le remplace par le sien, voit son contenu installé sous le nom voulu à la fin de la copie. Rien n'est effacé ni écrasé, mais la copie n'est alors pas fidèle et rien ne le dit ; la substitution peut aussi la faire échouer.
- Une copie manquée ne se nettoie pas seule et compte dans la place utilisée.
- Un dossier de destination dont le chemin dépasse 234 octets ne laisse pas la place du nom de travail : la copie est refusée avant de commencer. Les éléments copiés doivent eux aussi y tenir sous le nom de travail.

Pour les lever, Ardoise devrait rendre un identifiant d'objet jamais réattribué, puis renommer et supprimer à condition que le chemin le désigne encore :

```rust
pub fn object(&mut self, handle: Handle) -> Result<u64, Error<L::Error>>;
pub fn rename_object(&mut self, from: &[u8], object: u64, to: &[u8]) -> Result<(), Error<L::Error>>;
pub fn remove_object(&mut self, path: &[u8], object: u64) -> Result<(), Error<L::Error>>;
```

**Depuis 0.67.0 : le terminal.** Le lanceur a une sixième application, « Terminal » (rang `TERMINAL`, plusieurs fenêtres possibles), qui émule un terminal VT/xterm (crate `jaspe-vt`, copiée de `rustty-vt`) dans une fenêtre de Jaspe : JetBrains Mono, palette `[theme.*.terminal]` de la charte, curseur en pavé à l'accent (sa forme se règle depuis 0.79.0). `Services` gagne deux champs :

- `terminal: Option<SpawnProgram>`, où `SpawnProgram = Box<dyn FnMut() -> Option<Box<dyn TermSession>>>` : appelé à chaque fenêtre ouverte, il rend la session d'un programme (en général un pty de Basalte avec un shell derrière), ou `None` si aucun ne démarre.
- `journal: Option<OpenJournal>`, où `OpenJournal = Box<dyn FnMut() -> Box<dyn Journal>>` : le journal du système, montré en lecture seule quand aucun programme n'est fourni.

Sans l'un ni l'autre, le terminal ouvre une **session d'écho** (une petite discipline de ligne qui renvoie ce qu'on tape, Ctrl+D la termine), et le dit.

**Depuis 0.77.0 : l'historique du terminal se parcourt.**

| Geste | Effet |
|---|---|
| Molette | trois lignes par cran, ou le nombre choisi dans Réglages (0.78.0) |
| Maj+Page préc. / Page suiv. | une page moins une ligne |
| Maj+Début / Maj+Fin | début de l'historique / écran vivant |
| Barre de défilement à droite | clic dans la piste : une page ; poignée : à glisser |

- **La vue tient** : une sortie du programme ne la déplace pas quand on a remonté (la barre s'allonge) ; ce qui est tapé pour le programme la ramène en bas (deux réglages depuis 0.79.0) ; un redimensionnement garde sa première ligne.
- **Écran alternatif** (programmes plein écran) : pas d'historique, pas de barre ; la molette envoie trois flèches par cran, comme xterm. Un programme qui suit la souris reçoit un rapport par cran, quel que soit le nombre de lignes choisi, sauf quand la vue est remontée : la molette parcourt alors l'historique.
- **Bornes** : 2 000 lignes et 3 Mio par fenêtre (`terminal::HISTORY`, `HISTORY_BYTES`), la première atteinte. À 80 colonnes, 2 000 lignes prennent 2,6 Mio ; au-delà de 95 colonnes, les octets bornent (environ 600 lignes à 320 colonnes). Une cellule garde 16 octets d'accents combinants au plus. Changer de largeur tient l'ancien et le nouvel historique ensemble un instant. La borne du moteur et de ce que le dessin retient est `Term::peak_bytes(colonnes, rangées, lignes, octets)`, dont chaque terme est justifié dans le code et éprouvé par un essai : ce qui est toujours tenu, plus la plus coûteuse des opérations passagères, changer de largeur ou interpréter une séquence (0.81.1 ; aucun forfait). Cela fait 9,7 Mio à 80 × 24 et 27,9 Mio à 320 × 160 si chaque cellule porte ses accents, 2 Mio de liens compris (`LinkTable::MAX_BYTES`) ; mesuré (`essais/memoire-bureau`) : 5,9 Mo au pire pour du texte ordinaire. Avec 64 Kio de lecture et 512 Kio de glyphes, une fenêtre reste sous 42 Mio (`terminal::WINDOW_BYTES`), son image à part (ci-dessous). Une ligne sans fin est redécoupée par morceaux de 8 192 cellules.
- **Effacement** : une ligne est mise à zéro (`jaspe-wipe`) quand elle part, quelle que soit la raison : historique plein, `ESC [ 3 J`, `ESC c`, fenêtre fermée. `Client::volume_locked(true)` efface l'écran, l'historique, le titre, les liens, les glyphes et les octets lus, et ferme le programme (0.78.2) : rien n'en est plus lu ni montré. La fenêtre le dit ; à l'ouverture du volume, elle en relance un neuf (`Services::terminal`), dans un terminal remis à neuf. Ce qu'on y a copié quitte aussi le presse-papiers. `TermSession::shows_volume` (par défaut `true`) dit si la session peut montrer le volume : le journal répond `false` et reste lisible verrouillé. Limites : les copies de passage d'une adresse de lien, et les numéros des glyphes montrés (sans leur ordre), peuvent rester dans le tas rendu.

**Depuis 0.79.0 : le Terminal se règle** (Réglages, « Terminal »). Les réglages sont une copie partagée par toutes les fenêtres (`terminal::Options`), que le bureau tient à jour depuis le magasin ; chaque fenêtre les relit à chaque tour et les applique aussitôt, sans rien demander à l'assemblage. Détail des clés : `docs/reglages.md`, § 1.

- **Taille du texte**, 10 à 24 (13 au départ) : la cellule suit en proportion ; la fenêtre garde sa taille, le programme reçoit son nouveau nombre de colonnes et de lignes (`TermSession::resize`).
- **Curseur** : le réglage donne la forme par défaut ; un programme qui en demande une autre (`ESC [ n SP q`) l'emporte, `ESC [ 0 SP q` et `ESC c` reviennent au réglage. Clignotant, il change toutes les 600 ms dans la fenêtre qui a le clavier seulement ; le bureau se réveille pour cela (`Platform::wait` reçoit l'échéance) et ne redessine que la rangée du curseur. Fixe au départ : aucun réveil.
- **Historique** : aucun, 500, 1 000 ou 2 000 lignes, jamais plus : la borne de 3 Mio par fenêtre ne change pas. Le raccourcir efface tout de suite les lignes en trop.
- **Mémoire** : un texte plus petit met plus de cellules dans la même fenêtre. Une fenêtre tient dans 42 Mio (0.80.2 ; 40 annoncés en 0.80.1, sans compter les liens, et dépassés d'une forme extrême à l'autre). La grille a au plus 4 096 colonnes et 4 096 lignes, et leur produit est borné par `Term::max_rows` ; le bas de la fenêtre reste vide au-delà, et n'y répond à aucun clic. Les rangées en trop partent avant que les autres s'élargissent, l'écran redécoupé reprend les lignes de l'ancien au lieu de les copier, les liens ont 2 Mio, un seul titre attend et les réponses non lues s'arrêtent à 64 Kio. Une copie s'arrête à 768 Kio (`terminal::MAX_COPY`, 0.81.1 : la fin d'un choix plus long est laissée) et un collage à 64 Kio : leur passage tient dans la place comptée au second historique, ce que la compilation vérifie. Le presse-papiers lui-même appartient au bureau et se compte une fois, pas par fenêtre. Un instantané (`Term::snapshot`) que l'hôte garderait n'est pas compté ; le bureau n'en prend pas. Une fenêtre plein écran de 3 840 × 2 160 à 100 % en taille 10 (626 × 140 cellules) y tient tout juste, sans perdre de ligne ; mesuré plein d'accents, écrans et historique, avec liens et titres, dessin et changement de largeur compris : 27,4 Mo ; 27,7 Mo au pire des formes essayées, jusqu'à 480 × 16 384 pixels passés à 16 384 × 480. **L'image de la fenêtre s'ajoute** : quatre octets par pixel, soit 32 Mio sur cet écran, et le double un instant quand la fenêtre change de taille.

  **Le compte, octet par octet** (0.81.2), pour ces 626 × 140 cellules, chaque poste à son pire en même temps que les autres :

  | Poste | Octets |
  |---|---|
  | Trois écrans : le principal, l'alternatif, le redécoupé ou ce que le dessin retient ; 3 × 140 lignes de 80 568 (440 et 128 par cellule, accents compris) | 33 838 560 |
  | Leurs anneaux, 3 × 140 places de 56 | 23 520 |
  | Historique et son anneau de 2 001 places | 3 257 784 |
  | Second historique, deux anneaux et taquets neufs, le temps de changer de largeur | 3 370 466 |
  | Passage du redécoupage | 538 456 |
  | Liens | 2 097 152 |
  | Réponses en attente, tampon doublé | 131 072 |
  | Titres et presse-papiers du moteur, taquets | 37 618 |
  | **Moteur** (`Term::peak_bytes`) | **43 294 628** |
  | Glyphes | 524 288 |
  | Tampon de lecture | 65 536 |
  | Structure de la fenêtre, 2 008, et ses quatre titres de 480 | 3 928 |
  | Rangées dessinées, 48 de plus que leur ligne | 6 720 |
  | **Fenêtre** | **43 895 100** |

  La borne, 42 Mio, fait 44 040 192 octets : il en reste 145 092. Aucun poste n'est un forfait. Le compte est celui des tailles demandées ; ce que l'allocateur ajoute à chaque bloc (en-tête, arrondi) lui appartient et n'y est pas. La session du programme (`TermSession`), que l'assemblage fournit, non plus.
- **Changer de taille garde les lignes** : celles qui ne tiennent plus vont à l'historique, même sous le curseur ou sous un programme plein écran, et reviennent en agrandissant ; une rangée d'espaces colorés ou accentués compte comme écrite (0.80.2). Le curseur, vivant ou sauvegardé, retrouve sa ligne avec elle, sauf si le programme a écrit du texte ou déplacé le curseur entre-temps ; une couleur, un titre ou une demande d'état n'y changent rien (0.81.0). Rétrécir en largeur garde de même les espaces colorés ou accentués, qui passent à la ligne suivante (0.81.0). Une ligne chassée d'un historique plein, ou un historique réglé sur « Aucun », est perdue.
- **Frappe hors de la vue** (0.80.2) : quand la frappe ne ramène pas la vue en bas, la fenêtre pose « ↓ saisie plus bas » au bout de sa dernière rangée, à tous les niveaux de maîtrise. Un clic dessus redescend ; revenir en bas l'efface.
- **Aperçu** : la page montre un vrai terminal (`terminal::Preview`), dessiné par le même code que les fenêtres.

**Depuis 0.80.0 : chaque application s'explique.** Notes, Fichiers, Matériel, Réglages, Terminal et Moniteur portent un « ? » dans leur barre de titre, à gauche de « réduire ». Il ouvre leur aide, comme Silex + H : une fenêtre ordinaire, à instance unique par application, qu'Échap ferme. Ses textes sont dans une table (`help.rs`), écrits pour les trois niveaux de Réglages (`docs/reglages.md`, § 8) ; une aide ouverte suit le niveau. Une surface du système n'a jamais de « ? ». Ni le « ? » ni Silex + H n'ouvrent rien tant qu'une surface du système est là, ni tant que la fenêtre qui a le clavier l'a dans un champ masqué (`Client::typing_secret`) : la suite de la phrase irait ailleurs, en clair. Depuis 0.80.2, cela vaut pour le « ? » de toutes les fenêtres, et cliquer dessus ne donne pas non plus le clavier à la sienne. Une saisie masquée faite par un programme dans le Terminal n'est pas connue du bureau. Le journal du système et la session d'écho, sans programme, ont leur propre aide, qui ne promet aucune commande : la fenêtre donne un numéro (`Client::help_variant`), le shell seul choisit l'aide, et la session refuse qu'une surface du système en serve.

Côté `jaspe-desktop`, un shell déclare l'aide par `Shell::help(app, variante) -> Option<usize>` (par défaut `None`) : le rang de l'application qui la montre. S'ajoutent `Desktop::set_help`, `DesktopEvent::Help`, `Event::Help`, `FrameButton::Help` et `Chrome::help`.

**`TermSession`** ([`crates/jaspe-bureau/src/terminal/session.rs`](../crates/jaspe-bureau/src/terminal/session.rs)) — quatre appels, jamais bloquants :

- `read(&mut self, out: &mut [u8]) -> usize` (**rupture en 0.81.0** : c'était `read(out, max)` sur un `Vec`) : range au début de `out` ce que le programme a écrit et rend le nombre d'octets, 0 s'il n'a rien écrit ; le terminal en lit 64 Kio au plus par tour du bureau et répond aux demandes au fur et à mesure, tous les 4 Kio lus ;
- `write(bytes)` : ce que l'utilisateur tape, déjà encodé comme xterm l'envoie (UTF-8, `\r` pour Entrée, `0x7f` pour Retour arrière, `ESC [ A` pour la flèche haute, `ESC O A` en mode curseur application, Ctrl+lettre en octet de contrôle, Alt en préfixe `ESC`, collage encadré `ESC [ 200~ … ESC [ 201~` si le programme l'a demandé), et les réponses du terminal (position du curseur, attributs du terminal) ;
- `resize(GridSize { cols, rows })` : la taille de la grille, dite à l'ouverture (80 × 24) puis à chaque changement de la fenêtre ;
- `ended()` : le programme est fini ; le terminal écrit « [Programme terminé] » et n'envoie plus rien.

Sans programme, la fenêtre s'appelle « Journal du système » (0.74.0).

**`Journal`** : `read(&mut self, out: &mut [u8]) -> usize` (**rupture en 0.81.1** : c'était `read(out, max)` sur un `Vec`) range au début de `out`, 512 octets au plus à la fois, les octets nouveaux du journal et en rend le nombre ; le terminal remplace les fins de ligne et masque les caractères de contrôle. `MemoryJournal` en est un en mémoire (64 Kio, partagé par clonage). Basalte n'a pas encore d'appel pour relire son journal : l'assemblage le tient, ou n'en branche pas.

**Le réveil.** Le terminal lit sa session à chaque tour du bureau (`Client::poll`). `Platform::wait` doit donc rendre la main quand un programme a écrit (en plus des pilotes), sinon sa sortie n'apparaît qu'au prochain événement.

**Le presse-papiers.** Ctrl+Maj+C copie la sélection, Ctrl+Maj+V et le clic du milieu collent. Le presse-papiers est en mémoire, partagé entre les terminaux du bureau : pas encore de presse-papiers du système.

**Depuis 0.69.0 : le moniteur système.** Le lanceur a une septième application, « Moniteur » (rang `MONITOR`, plusieurs fenêtres possibles), dessinée avec les briques de `jaspe-charts` (`docs/architecture.md`) : opaque, sans animation ni transparence, les valeurs changent une fois par seconde.

| Vue | Contenu |
|---|---|
| Vue d'ensemble | Processeur (courbe du total, une mini-courbe par cœur, cœur au-delà de 85 % en rouge), mémoire (jauge et aire empilée : noyau, services, tampons de fichiers, pilotes), réseau (reçu, émis), disque (lecture, écriture), interruptions et appels IPC |
| Processus | Quatre totaux, puis la liste : nom, processeur avec mini-courbe de 60 s, mémoire résidente, quota utilisé (barre, rouge au-delà de 85 %), capacités |
| Détail | Un processus : cinq valeurs et quatre graphes (processeur, mémoire, appels IPC, quota) sur cinq minutes au plus |

Clavier : Tab passe d'une vue à l'autre ; ← et → règlent la durée (60 s, 5 min, 1 h) dans la vue d'ensemble et le détail, la colonne de tri dans la liste ; R inverse le tri ; ↑, ↓, Début, Fin, Page ↑ et Page ↓ choisissent un processus ; Entrée ouvre le détail ; Échap ou Retour arrière revient à la liste. À la souris : les pastilles, les en-têtes de colonnes (un second clic inverse), une rangée (un second clic ouvre le détail), la molette.

**Les mesures.** `Services` gagne `metrics: Option<OpenMetrics>`, où `OpenMetrics = Box<dyn FnMut() -> Box<dyn MetricsSource>>` : une source par fenêtre. `MetricsSource::sample(now_ms)` rend une `Sample` quand une seconde est écoulée (jamais bloquante, `None` sinon) ; `backlog(now_ms, max)` peut redonner le passé à l'ouverture ; `simulated()` dit si les mesures sont inventées. Les compteurs (octets réseau et disque, interruptions, appels IPC, temps processeur) sont **cumulatifs** : le moniteur en tire les débits, un compteur qui recule donne zéro. Toute valeur est ramenée à un pébioctet, 64 cœurs et 256 processus au plus, noms de 32 caractères. Sans `metrics`, une source simulée et déterministe (`SimulatedMetrics`, 16 cœurs, 14 processus) alimente la fenêtre, qui affiche « Mesures simulées ». Depuis 0.74.0, les mesures qu'une plateforme n'a pas sont `None` (`mem_kernel`, `mem_buffers`, `mem_free`, `net_rx`, `net_tx`, `disk_read`, `disk_write`, `ProcessSample::ipc`) et le moniteur écrit « non mesuré » plutôt que 0 ; `mem_free` est la mémoire libre comptée par le noyau. Ce que Basalte et l'assemblage doivent fournir (mesures exactes, unités, cadence) est écrit dans le journal de l'explorateur, section « POUR BASALTE ».

**L'heure.** Un client n'a pas d'horloge : `Shell::tick(now)` (nouveau, par défaut sans effet) donne l'heure du bureau à l'application et rend l'échéance où se réveiller ; tant qu'un moniteur est ouvert, `Session::tick` demande le début de la seconde suivante, et `Platform::wait(deadline)` doit donc rendre la main à cette échéance.

**Depuis 0.70.0 : le déverrouillage** (1.6). `Services` gagne `keys: Option<Rc<RefCell<dyn Keys>>>`, le service des clés du volume des fichiers. Quand il est donné, `session_with` ouvre la fenêtre « Déverrouillage » (rang `UNLOCK`, hors du lanceur, instance unique) devant le bureau si `Keys::state` rend `Locked` (la phrase) ou `Clear` (première protection : phrase choisie deux fois, puis la clé de secours à noter, avec la case « J'ai noté la clé de secours » avant « Terminer »). `Unlocked`, une erreur de `state` ou l'absence de service : rien ne s'ouvre. L'assemblage branche le client des clés d'Ardoise (`+cles`, demandes 16 à 21) derrière `Keys` ; la clé de secours passe en texte (`ardoise_proto::recovery_text`, `parse_recovery`), le dialogue ne connaît pas son format. (Ce qui suit sur les appels synchrones vaut jusqu'à 0.71 ; le contrat actuel est plus bas, « Depuis 0.81.1 ».) Tant que le volume est fermé, `Files` répond `FilesError::Locked` : « Fichiers » et « Notes » le disent, rien ne tombe, et Échap relit le dossier une fois le volume ouvert. Les appels du service sont synchrones, mais le dialogue dit d'abord « Vérification… » (champs et boutons inactifs) et n'appelle qu'au tour suivant : `BuiltIn` rend alors une échéance immédiate à `Shell::tick`, donc `Platform::wait` ne doit pas dormir au-delà de l'échéance qu'on lui donne. Pendant l'appel (le calcul de la clé d'une phrase, une à deux secondes) la fenêtre ne répond plus ; un trait « demande puis réponse plus tard » le lèverait. Phrase et clé ne passent que par des tranches d'octets mises à zéro dès l'usage, jamais par un texte d'interface, le journal ni `Debug` ; le champ masqué garde la saisie dans un tampon fixe et ne donne au rendu que des puces. Ce qui n'est pas effacé est dit au README (glyphes rastérisés, tampon d'écran).

**Depuis 0.71.0 : l'arrêt demande confirmation, le presse-papiers est partagé.** `Shell::power_dialog()` (par défaut `None`) donne le rang de l'application qui confirme l'arrêt : le bouton d'alimentation et Silex+Maj+Q l'ouvrent au lieu d'éteindre d'un clic ; sans elle, le bouton éteint comme avant (en consultant les fenêtres). `BuiltIn` la rend : « Éteindre » (rang `POWER`, hors du lanceur, surface du système), où « Annuler » a le clavier et où Échap annule. `ClientRequest::PowerOff` n'est écouté que d'une **surface du système** (`Shell::system`) : une application ordinaire qui le demande n'est pas entendue. « Éteindre » demande l'arrêt puis se ferme ; les fenêtres sont alors consultées comme avant, et une application qui a du travail non enregistré le retient. Le presse-papiers du bureau (`Rc<RefCell<dyn Clipboard>>` de `BuiltIn`) est donné à « Fichiers », « Notes », « Réglages » et « Terminal » ; il vit en mémoire (pas de presse-papiers du système) et `SecretField` ne copie ni ne coupe jamais (essai). Les surfaces du système n'y ont pas accès.

**Depuis 0.72.0 : clés sans attente, « Sécurité », relecture des réglages.** Le trait `Keys` garde ses méthodes synchrones et gagne `start(KeysCall) -> Started` et `poll() -> Option<Result<KeysReply, KeysError>>`. `start` envoie la demande sans attendre et rend `Started::Waiting` (ou `Done(résultat)` si le service répond sur place) ; `poll` relève la réponse sans bloquer. **Ce qui change pour l'assembleur : rien d'obligatoire en 0.72.0 ; depuis 0.81.1, `start` est à écrire** (`start` appelle par défaut la méthode synchrone, `poll` ne rend rien) ; pour que la fenêtre ne fige plus, il implémente `start` (copier le secret dans le message, mettre sa copie à zéro, rendre `Waiting`) et `poll` (réception sans attente). Jaspe n'a jamais deux demandes en cours ; il relève toutes les 50 ms (`BuiltIn::tick` rend l'échéance). Trois méthodes s'ajoutent, refusées par défaut (`KeysError::Denied`) : `change_passphrase(ancienne, nouvelle)`, `new_recovery(phrase)` (rend la clé neuve, montrée une fois) et `lock()`. Rang caché `SECURITY` (9), surface du système comme `UNLOCK` et `POWER` : un `Shell` d'assemblage qui a le sien doit la déclarer dans `Shell::system` et `Shell::single`. Réglages gagne la catégorie « Sécurité » (`Context::security`), qui ouvre ce dialogue ou verrouille tout de suite. La taille de chaque écran du dialogue est celle de son contenu (`unlock::Screen::sizes`), le `Shell` ne la donnant qu'à l'ouverture. Quand le volume s'ouvre, le dialogue appelle `Settings::reload()` : `reglagesd` relit alors son fichier (requête `Reload` ; sans effet s'il l'avait déjà lu), les clés changées entre-temps l'emportent, et le fichier n'est jamais écrasé par les valeurs de départ. Le pont du service de fichiers distingue aussi `FilesError::NoEntropy` (machine sans source d'aléa), qu'il ne faut plus montrer comme `ReadOnly`. Après la relecture indépendante : `Shell::may_launch` (une surface du système ne se lance que depuis une autre, sauf exception du shell : « Réglages » pour `UNLOCK` et `SECURITY`) ; « Sécurité » n'est plus à instance unique (elle l'est de nouveau depuis 0.82.0) ; une demande sans réponse est tenue pour perdue au bout de 60 s (`REPLY_DEADLINE_MS`) ; la confirmation « Phrase changée » est une fenêtre neuve. **Le service des clés doit garantir** : une réponse revient toujours (mort du service comprise, sans quoi l'échéance joue) ; `new_recovery` est atomique : la clé neuve ne prend effet qu'une fois rendue, sinon l'ancienne vaut encore ; un `start` est refusé (`KeysError::Busy`) tant qu'une réponse en vol n'est pas rendue : Jaspe relève une demande en retard jusqu'à sa réponse ou son abandon (`Keys::abandon`, 0.81.2) et n'en envoie aucune autre ; `state()` est appelé à chaque tour par « Sécurité » et « Réglages › Sécurité » : il doit être bon marché (état en cache). Côté assemblage : `reglagesd` doit garder son `Backend` quand `load` échoue (c'est fait par `Service::new`) et répondre à `Reload` en rappelant `Service::reload` ; `reseau` relit de même ses réseaux enregistrés quand le volume s'ouvre.

**Depuis 0.76.0 : l'issue d'un changement de clé (rupture pour l'assembleur).** `Keys::change_passphrase` rend `Result<Outcome, KeysError>` et `new_recovery` `Result<(Vec<u8>, Outcome), KeysError>` ; `poll` les rend par `KeysReply::Changed(issue)` et `KeysReply::Renewed(clé, issue)`. `Outcome::Settled` : acquis ; `OldLeft` : acquis, l'ancien secret est resté sur le disque ; `Unconfirmed` : le disque n'a pas confirmé (la clé neuve est montrée quand même). Réponse perdue : `KeysError::Lost`, sans clé. Depuis 0.76.1, une réponse sans issue (`Done` à un changement de phrase, `Recovery` à une clé neuve) vaut `Unconfirmed`, et une réponse à une autre demande vaut `Lost`. Le dialogue a ses mots pour chacune et ne parle de réussite que pour les deux premières : l'assemblage peut retirer son bandeau pour ces cas. « L'ancienne clé ne vaudra plus rien » se dit « une fois la nouvelle confirmée ».

**Depuis 0.73.0 : le verrouillage vide les vues.** Qui décide : le bureau (l'assemblage, qui détient les clés), pas une application ; Jaspe décide de ce que devient chaque vue. Le trait `Client` gagne `volume_locked(locked, buffer, look) -> Rect` (par défaut : rien) ; `Session::volume_locked(bool)` le dit à toutes les fenêtres (idempotent, sans attente ni question) et `ClientRequest::VolumeLocked(bool)` le demande depuis une surface du système (comme `PowerOff` ; une application ordinaire n'est pas écoutée). **Le chemin unique** : l'avis ne dépend d'aucune fenêtre. Le bureau relit l'état du service des clés (`Shell::volume_locked(urgent)`, au plus toutes les 250 ms, et tout de suite avant d'ouvrir une fenêtre, même si ce lancement est perdu) et tout passage à « verrouillé » est dit aux applications avant qu'aucune fenêtre ne s'ouvre ; `Shell::volume_notice(locked)` laisse au poste effacer ce qui est à lui (le presse-papiers partagé). **Ce que l'assembleur doit faire** : appeler `Service::forget()` des réglages au verrouillage ; **appeler `Session::volume_locked(true)` immédiatement après `Keys::lock` reste recommandé** (idempotent, vide les vues dans le même tour) ; le relevé du bureau (au plus 250 ms, réveil demandé par `BuiltIn::tick` : dernier relevé + 250 ms, qu'aucun événement ne repousse ; un `Shell` d'assemblage doit rendre la même échéance dans `Shell::tick` ; quatre réveils par seconde tant qu'un service des clés existe) n'est que le filet pour un verrouillage dont personne n'a prévenu la session. **Limites ajoutées** : la marque « vient du volume » du presse-papiers suit un collage dans un champ de saisie, mais pas un collage dans « Terminal » ; sans horloge, le délai ne compte que les tours du bureau sans essai (une touche tenue ne l'use pas) ; relancer le bureau remet le compte du délai à zéro (seul `Paced` de l'assemblage protège alors). Une fenêtre ouverte sur un volume fermé le sait à l'ouverture. **Ce que la session efface elle-même, dans le même tour** : le titre des fenêtres qui montrent le volume (`Client::shows_volume` ; il redevient le nom de l'application, l'ancien est mis à zéro), les aperçus et les titres du sélecteur d'Alt-Tab (refaits depuis les tampons effacés s'il est ouvert), puis tout l'écran est recomposé. **Le presse-papiers** partagé est effacé s'il a été rempli par une application qui montre le volume (`Clipboard::write_from_volume`) ; une copie d'ailleurs reste. Les applications distantes (`RemoteClient`) ne reçoivent pas l'avis : le protocole d'affichage n'en a pas encore. **« Fichiers »** : liste, noms, historique, chemin, texte lu, presse-papiers de chemins et chemin à ouvrir dans « Notes » sont mis à zéro ; un bandeau « Volume verrouillé » remplace le contenu, outils inactifs, aucun raccourci de fichiers n'agit ; au déverrouillage, la racine est relue. **« Notes »** : un texte intact est effacé (son chemin reste) puis relu ; un texte **modifié et pas enregistré reste en mémoire**, sans être montré (le magasin de textes et le tampon de la fenêtre sont effacés), le bandeau le dit, et il revient tel quel au déverrouillage ; fermer la fenêtre pose la question habituelle, « Ne pas enregistrer » l'efface. Rien de ce qui est tapé verrouillé n'entre dans le document. Le magasin de textes n'en garde aucune copie (`TextStore::set` met toujours l'ancien texte à zéro, `List::set_model` efface les rangées montrées ; les essais cherchent le motif dans toute la réserve). Ce qui reste en mémoire : le texte d'un document modifié ; les glyphes déjà rastérisés (cache par fenêtre) ; les listes transitoires du moteur de texte ; les chemins et noms transitoires d'un événement (libérés sans mise à zéro). Un service des clés qui ne répond plus (`Keys::state` en échec) vaut « verrouillé » : les vues sont vidées, et seule la phrase les rouvre (0.81.1). Un texte du volume collé dans la recherche de « Réglages » est vidé au verrouillage (champ marqué `from_volume`). Le verrouillage ne dépend d'aucune vue : une vue qui ne peut pas se redessiner est quand même vidée. **Délai entre les essais** : aucun avant le premier essai ; après chaque phrase ou clé de secours fausse, la fenêtre refuse de lancer l'essai suivant avant 1 s, puis 2 s, 4 s… 30 s au plus — le calendrier de `pause_after` du service des clés de l'assemblage (`Paced`) ; horloge illisible : le délai maximal, compté en tours du bureau sans essai ni touche (100 ms par tour ; un pointeur qui bouge ou une seconde fenêtre « Sécurité » avance le compteur partagé ; une horloge figée donne une attente qui ne finit pas, du côté sûr), jamais aucun (`Wake::misses`, `Wake::retry_at`, `Wake::seen`, partagés : fermer et rouvrir la fenêtre ne remet rien à zéro ; une réussite remet à zéro) ; il freine la frappe devant la fenêtre, il ne protège pas d'un appel direct au service des clés. **`jaspe_reglages::Service::forget()`** : valeurs de départ (les abonnés l'apprennent et restent abonnés), disque remis en attente (`reload` le relira), choix en attente oubliés ; sans disque, rien. Aucune requête sur le fil : n'importe quel appelant pourrait sinon tout remettre à zéro, seul le détenteur du `Service` l'appelle.

**Depuis 0.81.1 : un seul verrou, et une seule façon de l'ouvrir.**

Le bureau (`BuiltIn`) tient un automate de quatre états, et les vues comme les programmes des terminaux ne vivent que dans le premier :

- **Ouvert** : volume ouvert, ou jamais protégé ;
- **Demandé** : un verrouillage a été demandé, le service ne l'a pas encore constaté ;
- **Constaté** : `Keys::state` a rendu `Locked` ;
- **Indisponible** : `Keys::state` échoue. Rien n'est constaté, tout est traité comme fermé.

Un compteur, la **génération**, avance à chaque verrouillage demandé, quoi qu'en dise le service, et à chaque fermeture que le bureau découvre. Une preuve (phrase, clé de secours, première protection) part au numéro de la génération courante ; sa réponse n'ouvre que si ce numéro est encore le bon, et si `Keys::state` rend alors `Unlocked`. Une réponse plus ancienne n'ouvre rien.

| État | Verrouiller | Service : verrouillé | Service : ouvert | Service : en clair | Service muet | Preuve courante, volume ouvert | Preuve trop tardive, ou perdue | Toute autre réponse |
|---|---|---|---|---|---|---|---|---|
| **Ouvert** | Demandé + ! | Constaté + | Ouvert | Ouvert | Indisponible + | Ouvert | Ouvert | Ouvert |
| **Demandé** | Demandé + ! | Constaté | Demandé + ! ¹ | Ouvert ² | Demandé | Ouvert | Demandé + ! | Demandé |
| **Constaté** | Demandé + ! | Constaté | Demandé + ! ¹ | Ouvert ² | Indisponible | Ouvert | Demandé + ! | Constaté |
| **Indisponible** | Demandé + ! | Constaté | Demandé + ! ¹ | Ouvert ² | Indisponible | Ouvert | Demandé + ! | Indisponible |

`+` : la génération avance. `!` : l'automate demande un verrouillage ; le bureau appelle `Keys::lock` dans le même tour, même si `Keys::state` rend déjà `Locked` : ce peut être une lecture gardée, plus vieille que la preuve en vol (0.81.4). ¹ Une preuve courante est en vol : rien ne change, sa réponse dira. ² Une preuve est en vol : rien ne change. « Trop tardive, ou perdue » : la réponse de la preuve en vol, acceptée sans être de la génération courante ou sans que le volume soit dit ouvert, perdue (`KeysError::Lost`) ou abandonnée ; elle a pu ouvrir le volume. « Toute autre réponse » : refusée, en double, ou sans demande. Le départ d'une preuve ne change pas l'état : elle remplace celle qui était en vol, et une réponse à son numéro, ou son abandon, la retire. `KeysError::Busy` de `state` n'apprend rien.

**Ce que les essais couvrent.** De l'automate pur (`lock.rs`) :

- `every_state_meets_every_event_as_the_table_says` lit cette table et joue ses 252 transitions : quatre états, trois classes de preuve en vol (aucune, de la génération courante, d'une passée), vingt et un événements ;
- `no_sequence_opens_without_a_proof_sent_since_the_last_lock` joue les suites de douze événements au plus depuis le départ, à une équivalence près (même état, mêmes preuves, mêmes écarts de génération). Alphabet : verrouiller, départ d'une preuve, les quatre états du service, et la réponse, à ses quatre issues, des trois dernières preuves, doublée ou dans le désordre. Les plus anciennes ne comptent pas : l'automate n'attend que la dernière.

Au-delà de douze événements, rien n'est joué. L'intégration (`vault.rs`, fenêtres, session, service) n'est essayée que par des scénarios choisis : service muet, revenu, qui refuse, lent, qui ne répond jamais, fenêtre fermée avant la réponse, verrouillage au clavier pendant une opération. Leur combinaison avec l'automate n'est pas parcourue.

- **Verrouiller à tout instant** : Silex + L (`DesktopEvent::Lock`), quoi qu'il y ait à l'écran, surface du système, lanceur et sélecteur compris. Pendant une demande aux clés, « Annuler » ou « Plus tard » devient « Verrouiller ». Réglages demande la même chose par `ClientRequest::VolumeLocked(true)`. Tout passe par `Shell::lock(&mut self) -> Option<usize>`, qui rend l'application à ouvrir ensuite (la phrase, ou, sans rien fermer, l'avis qu'il n'y a rien à verrouiller).
- **Verrouiller pendant qu'une phrase est en vol** (0.81.4) : `Keys::lock` part toujours. La phrase pas encore prise est retirée ; celle qui l'est déjà et qui ouvre est suivie d'un second `Keys::lock`, dans le tour où le bureau l'apprend. Entre les deux, seul le service peut fermer l'intervalle : voir son contrat plus bas. Aucune vue ne se rouvre.
- **Volume sans protection** (0.81.4) : Silex + L ne ferme rien, n'appelle pas `Keys::lock`, n'arrête aucun shell, et ouvre « Rien n'a été verrouillé » (« Ce volume n'est pas protégé : rien n'est chiffré »), écrit aux trois niveaux, avec « Protéger mes fichiers… ». De même sans service des clés, sans ce bouton. Pourquoi ne pas fermer les vues : sans phrase à demander, n'importe qui les rouvrirait ; l'écran vide ferait croire à une protection qui n'existe pas, et les programmes en cours seraient perdus pour rien. Pendant une première protection, en vol, le verrouillage a lieu.
- **Bureau fermé, aucun programme ne se lance** (0.81.4), même si le service dit encore le volume ouvert : le Terminal s'ouvre vide et attend la phrase.
- `Shell::closed(&self) -> bool` : tant que c'est vrai, rien ne rouvre les vues, pas même `Session::volume_locked(false)`.
- **Aucune attente dans la boucle.** La demande en vol appartient à la session : relevée à chaque tour (50 ms), fenêtre ou non. Sans horloge, l'échéance se compte en tours de 50 ms.
- **L'issue d'un changement** (phrase, clé de secours neuve) appartient aussi à la session : elle reste jusqu'à « Terminer ». Échap et la croix ne l'écartent pas ; une fenêtre refusée est retentée toutes les 250 ms (`Shell::wanted`). « Terminer » ne rouvre jamais le volume.
- **Une clé neuve n'est jamais dessinée volume fermé** (0.82.2). `Vault::notice`, seul accès à la clé, ne la rend pas tant que `closed()` est vrai. Au verrouillage, sa fenêtre efface ses textes et se ferme dans le même tour, son image mise à zéro ; un `ClientRequest::Close` demandé pendant `Client::volume_locked` est suivi aussitôt. L'issue reste au coffre et se remontre, identique, après une phrase ou une clé acceptée depuis le dernier verrouillage. Les issues sans secret (phrase changée, clé non reçue) se lisent toujours volume fermé. **Verrouiller avant d'avoir noté la clé** : rien à faire de plus, la phrase la ramène, tant que « Terminer » n'a pas été choisi ; la fenêtre le dit. Phrase oubliée elle aussi, ou machine éteinte avant de l'avoir notée : la clé est perdue, elle n'est qu'en mémoire.
- **Éteindre avec une clé neuve non notée** (0.82.3) : la confirmation d'arrêt devient un avis, bureau ouvert ou verrouillé, avec « Revenir » par défaut et « Éteindre quand même ». `Vault::unsaved_key` lui dit seulement ce que le disque a fait de l'ancienne clé, jamais la neuve. La rotation est acquise dès la réponse du service, pas au « Terminer » : l'ancienne clé n'ouvre plus rien, sauf issue non confirmée, où l'une des deux ouvrira ; la phrase ne change pas. Seule cette fenêtre envoie `Request::PowerOff` ; Jaspe n'a pas de demande de redémarrage. Un arrêt décidé par l'assemblage sans passer par elle (`DesktopEvent::PowerOff`) ne prévient pas.
- **Une seule voie pour toute clé neuve** (0.82.2) : première protection et rotation rendent leur issue à la fenêtre « Sécurité » (rang 9). « Déverrouillage » (rang 7) ne montre jamais de clé et reste libre pour la phrase.
- **Une issue à la fois** (0.82.0) : tant qu'une issue attend « Terminer », aucune demande qui en laisserait une autre ne part (changement de phrase, clé neuve, première protection). Déverrouiller reste permis. L'issue porte le numéro de sa demande ; une réponse n'est rendue qu'à la fenêtre qui l'attend, et seule celle qui montre une issue l'oublie. Demander « Sécurité » ramène devant la fenêtre qui la montre ; `Shell::instead(&mut self, app) -> usize` (par défaut, `app`) en est averti.
- **Une place pour elle** (0.82.0) : les surfaces du système ne comptent pas dans `MAX_WINDOWS` (64) ; elles ont `jaspe_desktop::SYSTEM_WINDOWS` (4) places gardées, une par surface.

**Ce que le service des clés doit garantir.** Verrouiller à tout instant **dépend d'un `Keys` qui n'attend jamais**, fourni par l'assemblage : ces six méthodes sont appelées dans la boucle du bureau, et Jaspe ne peut ni les interrompre ni vérifier qu'elles rendent la main. Avec un `Keys` qui attend, Silex + L attend aussi. De même pour tout autre service appelé dans la boucle (fichiers, réglages) : un appel qui attend le disque retarde le verrouillage d'autant, et son échéance est à la charge de l'assemblage. Signatures attendues :

```rust
fn state(&mut self) -> Result<KeyState, KeysError>;
fn lock(&mut self) -> Result<(), KeysError>;
fn start(&mut self, call: KeysCall<'_>) -> Started; // Started::Waiting
fn poll(&mut self) -> Option<Result<KeysReply, KeysError>>;
fn deadline(&self, call: &KeysCall<'_>) -> Option<u64>;
fn abandon(&mut self) -> bool;
```

- `start` : l'assemblage **doit** écrire la sienne. Celle par défaut appelle la méthode synchrone : une dérivation de clé ou une rotation y arrêterait tout le bureau.
- `lock` est accepté pendant une demande en vol, sans en attendre la fin. Une phrase ou une clé pas encore prise est retirée et répond `Busy` ; si elle est déjà prise, le verrouillage est exécuté juste après elle, avant toute autre demande : c'est ce qui ferme l'intervalle où le volume serait ouvert après « Verrouiller ». Il est redemandé à chaque relevé tant que `state` rend `Unlocked`, et parfois quand il rend `Locked` : il doit être idempotent.
- `state` rend l'état du volume, tel quel. Tant que les shells d'avant le verrouillage ne sont pas vérifiés morts, c'est la **preuve** que le service refuse, quoi que dise `state`. Une réponse « fait » à un déverrouillage n'est rendue qu'une fois que `state` rend `Unlocked` ; sinon elle ne vaut rien et la phrase est redemandée.
- Un volume rouvert sans passer par le dialogue (outil, autre session) est **reverrouillé** : le bureau n'a pas vu de preuve. C'est un choix : un outil qui ouvre le volume ne le fait pas pendant qu'un bureau tourne.
- Un déverrouillage est accepté même si `state` rend encore `Unlocked` (verrouillage refusé juste avant). Un service qui refuse les deux laisse le bureau fermé ; le dialogue le dit et conseille de redémarrer.
- `deadline` : attente permise, en millisecondes, lue juste avant `start` ; `None`, sans limite ; `Some(60_000)` par défaut.
- `abandon` (0.81.2) : **toute demande finit.** L'échéance passée, le bureau dit que la réponse manque et appelle `abandon` à chaque tour. `true` : la demande est oubliée, sa réponse ne viendra jamais par `poll`, la suivante peut partir. `false`, par défaut : le service s'engage à répondre un jour, même par une erreur ; d'ici là aucune demande ne part, et le dialogue dit de patienter ou de redémarrer. Une demande abandonnée a pu aboutir : un volume qu'elle aurait ouvert est reverrouillé, l'issue d'un changement reste « non confirmée ».

**Depuis 0.82.0 : compter ce que gardent les Terminal.** `Session::held(&self, marks: &mut dyn FnMut(&str)) -> Held` parcourt, depuis le fil du bureau, les lignes de chaque Terminal ouvert : les deux écrans, l'historique et la dernière image. `Held { terminals, lines, cells, marked, mark_bytes, bytes }` : cellules, cellules à combinants, octets de ces combinants à leur longueur réelle, octets des tampons à leur capacité (sans la table des combinants ni ce que l'allocateur ajoute). `marks` reçoit les combinants de chaque cellule qui en porte : un essai y vérifie leur contenu. Tout est parcouru : pour un essai ou un diagnostic, pas à chaque tour. Une application à soi l'écrit par `Client::held` (par défaut `None`).

**Depuis 0.81.0 : le tas plein n'arrête plus le bureau pour une image de fenêtre.** Une image (quatre octets par pixel) doit laisser 8 Mio libres (`jaspe_desktop::SPARE_BYTES`). Sinon la fenêtre ne s'ouvre pas, ou garde sa taille d'avant, jamais plus grande que la nouvelle : le cadre et l'image ont toujours la même. Une échelle plus grande n'est prise que si la plus petite image de chaque fenêtre (entière pour une surface du système) tient d'abord ; sinon l'échelle d'avant reste (0.81.1). Une fenêtre qui ne tient alors pas entière prend la moitié de sa taille, et ainsi de suite, jamais sous sa taille minimale. Le panneau dit « Mémoire pleine » dans l'image du même tour, et dix secondes (`DesktopTexts::no_memory`, `Session::short_of_memory`). `Session::open` rend encore l'erreur à l'hôte, `Session::launch` rend `None`. **Ce que cela ne couvre pas** : l'image de l'écran lui-même, qui reste une erreur, et les petites demandes des applications, que Rust ne sait pas refuser. Le tas se compte donc toujours au pire : 42 Mio et une image par Terminal ouvert, plus l'image de l'écran ; deux Terminal plein écran en 3 840 × 2 160 demandent 180 Mio, le reste du bureau à part : 152 Mio ne suffisent pas. **Les 8 Mio sont une réserve ponctuelle, pas une garantie** : ils sont constatés, d'un seul tenant, à l'instant où l'image est prise, puis rendus au tas. Rien n'empêche une application de les prendre l'instant d'après, et une petite demande refusée arrête alors le bureau.

**Depuis 0.81.0 : une seule porte pour les aides.** `Shell::is_help(app) -> bool` (par défaut `false`) dit quels rangs sont des aides. Quel que soit le chemin (« ? », Silex + H, lanceur, `ClientRequest::Launch`, `Session::launch`), une aide ne s'ouvre ni ne revient devant tant qu'un secret se tape ou qu'une surface du système est là ; `Session::launch` rend alors `None`.

**Depuis 0.75.0 : des infobulles.** `Ui::open_tip` ouvre une couche passive (opaque, sans animation) : elle ne prend ni le pointeur, ni le focus, ni la tabulation, une seule à la fois ; un clic, une touche, la molette ou Échap la ferme, un menu qui s'ouvre prend sa place. `Widget::tip` donne le texte d'un widget (un bouton à icône seule donne son libellé) et `jaspe_widgets::Tips` décide quand la montrer : tout de suite au focus clavier, après 500 ms de survol immobile au pointeur, jamais deux fois de suite pour le même widget après une fermeture par une entrée. Chaque fenêtre du bureau en a ; le bureau se réveille 100 ms plus tard tant qu'un survol attend. Le panneau du bureau (`jaspe-desktop`) n'en a pas encore.

**Depuis 0.75.0 : Alt-Tab au clavier.** Le sélecteur ouvert, Gauche, Droite, Début et Fin déplacent le choix et Entrée le valide ; aucune de ces touches n'atteint une application.

Une **surface du système** (le déverrouillage et la confirmation d'arrêt) est décidée par le seul `Shell` (`Shell::system`) : le compositeur la pose au centre, la cadre de 2 px en `cadre_systeme`, et ne lui laisse que le bouton Fermer. Une application ne peut ni se donner ce cadre ni cette allure.

## 2. Le trait à implémenter

```rust
pub trait Platform {
    /// Prochain événement d'un périphérique d'entrée, sans attendre.
    fn next_event(&mut self) -> Option<DeviceEvent>;
    /// L'écran.
    fn screen(&mut self) -> &mut dyn Screen;
    /// L'heure, lue une fois par tour.
    fn time(&mut self) -> Time;
    /// Attend le prochain événement, au plus tard jusqu'à `deadline`. `false` : arrêt.
    fn wait(&mut self, deadline: Option<u64>) -> bool;
    /// Le bureau demande quelque chose au système.
    fn request(&mut self, request: Request);
}

pub enum Request {
    PowerOff,   // le bouton d'arrêt du panneau
}

pub struct Time {
    pub now: u64,          // horloge monotone, en millisecondes, origine quelconque
    pub day: Option<u32>,  // heure locale, en secondes depuis minuit ; None : inconnue
}

pub trait Screen {
    /// Taille de l'écran, en pixels.
    fn size(&self) -> Size;
    /// Montre une image : recopie les zones `rects` de `frame` au même
    /// endroit de l'écran. Un appel par image, jamais plus.
    fn present(&mut self, frame: &Pixels<'_>, rects: &[Rect]);
}
```

### 2.1 Sortie : `Screen::present`

- `frame` est le tampon arrière du bureau, **de la taille de l'écran entier, en pixels**, quelle que soit l'échelle (1.2) ; `rects` sont les zones à recopier, en pixels elles aussi, toujours dans l'écran, jamais vides, de 1 à 16. Le reste de `frame` est à jour aussi : une plateforme peut recopier plus, jamais moins.
- Format de `frame` (`jaspe_raster::Pixels`) : `frame.width()`, `frame.height()` et `frame.pixel_row(y)`, qui rend les `width` pixels de la rangée `y` (de gauche à droite, origine en haut à gauche), chacun un `u32` **`0xAARRGGBB`**. L'alpha vaut toujours `0xFF` : le bureau est opaque.
- Vers un tampon de balayage : pour chaque `rect` de `rects` et chaque `y` de `rect`, prendre `frame.pixel_row(y)`, y découper `rect.x0()..rect.x1()`, convertir chaque pixel par `quartz_fb::Format::encode(argb)` et l'écrire à `y * stride_écran + x`. Avec un format 32 bits X8R8G8B8 (celui de GOP et de QEMU), c'est une copie de rangée.
- **Une image, un appel (0.86.0)** : l'image est composée en entier, puis `present` reçoit d'un coup toutes ses zones. Un appel au pilote peut coûter bien plus que la peinture, et deux appels laisseraient voir une image à moitié faite. À la plateforme de choisir : un seul lot qui porte la liste, ou, si elle ne sait pas grouper, un seul rectangle, leur englobant. Un tour sans rien d'abîmé n'appelle pas `present`. Avec une carte graphique (`Platform::card`), le bureau écrit les zones dans son image puis appelle `Card::present` une fois, avec leur liste, à la fin du tour.
- Pas de synchronisation verticale demandée pour l'instant.

### 2.2 Entrée : `DeviceEvent`

```rust
pub enum DeviceEvent {
    Key { usage: u8, pressed: bool },
    Motion { dx: i32, dy: i32 },
    Position { x: u32, y: u32, max_x: u32, max_y: u32 },
    Button { button: Button, pressed: bool },   // jaspe_ui::Button::{Primary, Secondary, Middle}
    Wheel { dx: i32, dy: i32 },
    KeyboardLost,
    Presence { device: Device, present: bool },  // Device::{Keyboard, Pointer}
}
```

- **Clavier** : `usage` est l'**usage HID de la page 0x07** — exactement `quartz_hid::Key::usage()`. Le pilote ne traduit rien : ni disposition, ni caractère, ni état des modificateurs. Les modificateurs sont des touches comme les autres (0xE0 à 0xE7 ; 0xE3 et 0xE7 sont la touche Silex). Un événement par transition ; **pas de répétition** à envoyer : le bureau répète lui-même une touche tenue (500 ms, puis toutes les 40 ms), par l'échéance de `wait` (2.3). Un pilote qui laisse passer la répétition du matériel (l'appui d'une touche déjà tenue, sans relâchement entre les deux) n'a rien à filtrer : chaque appui est livré, et le bureau cesse de répéter pour ce clavier dès le premier — au pire un caractère en double, une fois. Rien n'est deviné (0.87.0) : un appui est une répétition si le pilote l'envoie en `DeviceEvent::Repeat`, ou si la touche est encore enfoncée et que la plateforme déclare envoyer chaque relâchement (`Platform::sends_releases`, faux par défaut). Sans l'un ni l'autre, il passe pour neuf ; les confirmations n'en dépendent pas (`Confirm`). Le bureau ne répète de lui-même que si les relâchements sont déclarés : rien d'autre ne l'arrêterait. Une touche enfoncée quand le clavier change de destinataire (fenêtre, lanceur, sélecteur) reste muette jusqu'à son relâchement, sans limite de temps ; dans le sélecteur, Tab se presse donc de nouveau pour chaque fenêtre. Les **touches mortes** (« ^ » et « ¨ » de l'AZERTY) sont composées par le bureau : le pilote n'en sait rien.
- **Souris** : `Motion` en pas du périphérique, positif vers la droite et vers le bas, tel qu'il le donne (pas d'accélération attendue) ; un pas déplace le pointeur d'une unité de l'interface (1.2), multipliée depuis 0.78.0 par la vitesse choisie dans Réglages (accélération, main gauche et sens du défilement sont faits par le bureau aussi : le pilote ne change rien). **Tablette** (virtio-input absolu) : `Position` avec les bornes du périphérique (`AbsRange`), le bureau ramène à l'écran.
- **Boutons** : gauche = `Primary`, droit = `Secondary`, milieu = `Middle`. Les boutons 4 et 5 sont ignorés pour l'instant (ne pas les envoyer).
- **Molette** : en crans ; `dy` positif = vers le bas. Le bureau les traduit en pixels (`WHEEL_NOTCH`, 60 par cran, depuis 0.77.0, soit trois lignes ; de une à dix selon les réglages depuis 0.78.0 ; avant, un cran valait un pixel et rien ne semblait défiler). Le défilement à deux doigts d'un pavé tactile arrive par le même événement, si le pilote l'envoie.
- **`KeyboardLost`** : quand le clavier est débranché ou que son pilote repart ; le bureau relâche tout et ferme le sélecteur.
- **`Presence`** : au démarrage, le bureau croit le clavier et la souris là. Le pilote qui n'a **pas** trouvé son périphérique l'annonce une fois (`present: false`) ; s'il le trouve plus tard, il le dit (`present: true`). Le bas du panneau écrit alors « Sans clavier » ou « Sans souris », discrètement ; **sans souris, le curseur n'est pas dessiné** ; un clavier annoncé absent relâche tout, comme `KeyboardLost`. Beaucoup de portables n'ont pas de souris PS/2 : l'annoncer évite un curseur mort au milieu de l'écran.
- Toute valeur est acceptée : aucun événement, même aberrant, ne fait paniquer le bureau (propriété testée sur 100 000 événements hostiles).

Correspondances avec Quartz (0.8.0) :

| Quartz | `DeviceEvent` |
|---|---|
| `quartz_virtio_input::Output::Key { key, transition }`, clavier PS/2 | `Key { usage: key.usage(), pressed }` |
| `quartz_ps2::Motion` (souris) | `Motion { dx, dy }` (attention au signe de `dy` : positif vers le bas), puis un `Button` par bouton qui a changé, puis `Wheel` |
| pointeur absolu de virtio-input | `Position { x, y, max_x, max_y }` |

### 2.3 Attente : `Platform::wait`

Bloque jusqu'à ce qu'un pilote ait un événement (l'appel `wait` de Basalte sur les notifications des pilotes) **ou jusqu'à l'échéance**, puis rend `true`.

- `deadline` est un instant de la même horloge monotone que `Time::now`, en millisecondes : attendre au plus `deadline - now` (zéro si l'échéance est passée). `None` : attendre sans limite.
- Revenir à l'échéance sans événement est normal ; revenir plus tôt aussi (le bureau refait un tour, sans rien présenter si rien n'a changé).
- L'échéance du bureau est la plus proche de deux : le prochain changement de minute de l'horloge du panneau (au plus un réveil par minute, aucun si `Time::day` vaut `None`), et la prochaine répétition d'une touche tenue (un réveil toutes les 40 ms tant qu'elle l'est, aucun sinon). **Une plateforme qui ignore l'échéance n'a ni horloge à l'heure ni répétition des touches** — sauf si son clavier répète lui-même.

### 2.4 Demandes : `Platform::request`

Le bureau ne fait rien au système lui-même : il demande. `request` est appelé dans la boucle, avant la recomposition, une fois par demande.

- `Request::PowerOff` : l'utilisateur a actionné le bouton d'arrêt, en bas du panneau, ou fait Silex + Maj + Q. À la plateforme d'arrêter la machine — puis de faire rendre `false` à `wait` —, de demander confirmation ou de refuser ; le bureau, lui, continue tant que `wait` rend `true`. Une plateforme qui ne sait pas encore arrêter la machine peut ne rien faire : le bouton reste sans effet.
- Qui conduit la session lui-même lit les demandes par `Session::take_requests()`.

### 2.5 Heure : `Platform::time`

- `now` : n'importe quelle horloge qui ne recule pas (le compteur du noyau). Elle ne sert qu'aux échéances.
- `day` : l'heure locale en secondes depuis minuit (0 à 86 399), fuseau compris — le bureau n'en connaît aucun. Le panneau l'écrit au-dessus du bouton d'arrêt, heures puis minutes sur deux lignes. Une valeur plus grande est ramenée dans la journée. Sans horloge murale (pas de RTC lue), rendre `None` : le panneau ne montre pas l'heure et le bureau n'a pas d'échéance.
- Une plateforme sans aucune horloge rend `Time::default()` et ignore `deadline`.

## 3. Ce que le processus hôte fournit

`jaspe-bureau` est une bibliothèque : Jaspe interdit `unsafe`, donc ni `_start`, ni `#[global_allocator]`, ni `#[panic_handler]` ne peuvent y vivre. Le binaire est un enrobage d'une quarantaine de lignes, à écrire dans Basalte (`user/bureau`), sur le modèle de `user/status` :

```rust
#![no_std]
#![no_main]
extern crate alloc;

#[global_allocator]
static HEAP: /* allocateur du runtime de Silex */;

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let mut pilotes = Pilotes::new(/* capacités du manifeste : tampon d'écran, clavier, souris */);
    let screen = pilotes.screen().size();
    let code = match jaspe_bureau::run(&mut pilotes, Setup { screen, look: Look::default(), layout: Layout::Fr, autostart: &[] }) {
        Ok(()) => 0,
        Err(_) => 0xB0_0001,
    };
    process_exit(code)
}
```

Erreurs de `run` et de `session` (`BureauError`) :

- `Desktop(DesktopError::Canvas(CanvasError::Memory))` : **l'image de l'écran ne tient pas dans le tas** (0.53.1 ; avant, le processus s'arrêtait à l'allocation). Rien n'a été présenté. L'hôte peut réessayer avec un écran plus petit (son `Screen` centre alors l'image, ou la rogne), ou dire son échec. Une image coûte `largeur × hauteur × 4` octets d'un seul tenant, plus autant par fenêtre agrandie.
- `Desktop(DesktopError::Canvas(CanvasError::TooLarge))` : un côté de l'écran dépasse 16 384 px.
- `Font`, `Icons` : binaire abîmé.

Besoins du processus :

- **Tas** : un allocateur global. Mesure sur l'hôte à faire à la clôture du jalon ; ordre de grandeur attendu pour 1 280 × 720 : le tampon arrière (3,7 Mio), un tampon par fenêtre (jusqu'à la taille de l'écran chacun), 3 Mio de caches de glyphes et d'icônes, plus 0,5 Mio par application intégrée. Prévoir **32 Mio**.
- **Pile** : la mise en page et le rendu sont récursifs sur la profondeur de l'arbre des widgets (faible ici). Prévoir **256 Kio**.
- **Capacités du manifeste** : le tampon d'écran (écriture), les notifications ou canaux des pilotes d'entrée, l'attente. Rien d'autre : ni fichiers, ni réseau.
- **Pas de flottants requis au-delà de ce que `core` fait en logiciel** : la cible `x86_64-unknown-none` (sans SSE) suffit, c'est celle de la vérification.

## 3 bis. Sans souris

Rien à faire côté plateforme, sinon annoncer la souris absente (`Presence`, 2.2) et respecter l'échéance de `wait` (répétition des touches). Le bureau se conduit alors entièrement au clavier : touche Silex (lanceur), Alt-Tab (fenêtres), et, la touche Silex tenue, flèches (déplacer), Maj + flèches (redimensionner), Entrée (agrandir), R (réduire), Q (fermer), Maj + Q (arrêt). Table complète : charte 6.3 ter.

## 4. Ce qui n'est pas encore dans l'interface

- **Applications dans d'autres processus** : aujourd'hui les applications (`Notes`, `À propos`) sont des `Client` du processus du bureau. Le protocole d'affichage fournira un `Client` qui parle à un autre processus par mémoire partagée ; `Shell::launch` sera alors rendu par Géode. Ni `Platform` ni `Screen` ne changeront.
- Échelles fractionnaires (125 %, 150 %) : la charte les exclut (4.1). Échelle par écran.
- Curseur matériel, plusieurs écrans, changement de mode d'écran à chaud (`Session::resize` existe côté bureau), presse-papiers du système (le terminal en a un en mémoire, partagé entre ses fenêtres), glisser-déposer. Touches de fonction autres que F2, et Insert (absentes de `jaspe_ui::Key` : le terminal ne peut pas les envoyer). Touches mortes : seuls l'accent circonflexe et le tréma de l'AZERTY (ni « ~ » ni « ` » en AltGr, qui tapent leur caractère).

## Finition de l'interface (0.87.0)

- **Réglages** : un résultat de recherche se lit en entier (barre de 276 px) ; son icône dit sa page. Sans résultat, la page le dit, avec le niveau où le réglage se trouve. Aucun nom de bouton n'est coupé dans une fenêtre de taille normale.
- **Réseau** : ce qui ne ferait rien est grisé. « Oublier » demande confirmation. La phrase n'est jamais montrée ; on peut y renoncer, et le verrouillage la vide. Les boutons visent le réseau surligné ; s'il disparaît, la question « Oublier ? » part avec lui. Au moment d'oublier, la liste est relue : un réseau qui n'y est plus n'est pas oublié. Un refus se lit sous le champ.
- **« Fichiers »** : les outils sans effet sont grisés, et un outil rend le clavier à la liste. « Supprimer ? » se répond par deux boutons, ou par Échap ; Suppr n'y répond pas. Un dossier vide le dit.
- **« Notes »** : le chemin n'est montré que s'il dit plus que le titre. « Enregistrer sous » demande avant de remplacer un fichier ; « Annuler » rend le chemin à corriger ; si le service ne sait pas dire que le nom est libre, rien n'est écrit.
- **« Matériel »** : un texte à sections, qui défile ; ses lignes ne se choisissent plus.
- **Lanceur** : moins d'une rangée d'applications se centre ; le pied rappelle les touches.
- **Alt+Tab** : un aperçu réduit fait la moyenne des points qu'il couvre. Une fenêtre protégée (`Client::exposure`, ou rien de déclaré) n'a que son icône : aucun de ses pixels n'est copié.
- **Une touche tenue ne répond à rien** : l'appui répété, par le bureau ou par le clavier, porte `Mods::repeat` ; `UiClient` laisse alors tomber Entrée et Espace partout, et Suppr hors d'un champ. Une application n'a rien à vérifier.
- **Confirmer ce qui détruit** : `jaspe_widgets::Confirm` pose les deux réponses et donne le clavier à la sûre. La touche qui a ouvert la question ne peut donc pas la confirmer, même si la plateforme ne dit ni relâchement ni répétition ; il faut Tab puis Entrée, ou un clic. S'en servent : remplacer et « Ne pas enregistrer » (« Notes »), supprimer (« Fichiers »), oublier un réseau, éteindre. « Effacer et protéger » (phrase tapée deux fois, case à cocher) et le renouvellement de la clé (phrase tapée) gardent leurs propres gardes, plus fortes.
- **Limites assumées, sur une plateforme qui ne déclare ni relâchement ni répétition** : (a) deux touches tenues tour à tour, Tab puis Entrée, ne se distinguent pas d'une réponse voulue : le choix par défaut protège d'une touche tenue, pas de deux ; (b) après un changement de fenêtre, une touche tenue reste muette, faute de relâchement pour la rendre.

  | Plateforme | Relâchements | Marque de répétition | Limites |
  |---|---|---|---|
  | Bureau de Silex, clavier PS/2 (Quartz) | envoyés | connue du pilote, pas encore transmise | aucune, une fois `sends_releases` déclaré |
  | Bureau de Silex, clavier USB (Quartz, xHCI) | envoyés | sans objet : ce clavier ne répète pas | aucune, une fois `sends_releases` déclaré |
  | Bureau de Silex, virtio (machine virtuelle) | envoyés | connue du pilote, pas encore transmise | aucune, une fois `sends_releases` déclaré |
  | UEFI (menu de démarrage) | jamais | non | sans objet : ni fenêtre, ni `Session`, ni `Confirm` |
  | Bancs d'essai de Jaspe | déclarés, sauf un essai qui ne déclare rien exprès | non | cet essai seulement |

  **`Platform::sends_releases` doit donc rendre `true` dans l'assemblage** : sans cette ligne, le bureau livré aurait ces limites, et une touche tenue d'un clavier USB ne se répéterait plus.
- **Une phrase montrée ne l'est que tant que son champ a le clavier** (« Afficher », dans le déverrouillage et « Sécurité ») : elle se remasque quand le champ le perd ou se vide, au verrouillage, à la fermeture, quand une autre fenêtre passe devant et quand la fenêtre est rebâtie. « Afficher » ne montre qu'un champ, le dernier tapé, et lui rend le clavier. Ses glyphes, comme ceux de la clé de secours, sont dessinés sans passer par le cache.
- **Au verrouillage**, ce qu'un bouton enfoncé du pointeur avait commencé est abandonné : relâché après, il ne fait rien. Aucun champ secret ne naît montré, pas même celui de la clé de secours.
- Une zone qui tient en entier n'est plus un arrêt de Tab.

## Ce que le processeur ne peint pas (0.86.0)

- **Ce qui est caché** : une zone est découpée par ce qui la couvre. Le panneau et l'intérieur des fenêtres sont opaques ; dessous, ni fond ni fenêtre n'est peint. Les pans et la strate d'une fenêtre, eux, laissent voir le dessous. Sous 4 096 unités d'aire, une découpe coûterait plus que de peindre : elle n'est pas faite.
- **Ce que l'application couvre** : sous les pixels d'une fenêtre, son aplat de fond n'est plus posé.
- **Ce qui a seulement bougé** : quand le Terminal défile, à la molette ou à la sortie, les rangées déjà dessinées sont déplacées dans l'image de la fenêtre, et seules les nouvelles sont dessinées. Une rangée ne dessine que chez elle : un accent plus haut qu'elle est coupé au lieu de laisser une trace sur la voisine.

`cargo run --release -p jaspe-mesure-peinture` mesure huit scènes en 1 360 × 768 et en 3 840 × 2 160 et donne l'empreinte de la dernière image et le nombre d'appels à `present` par image : un, jamais plus. `check.sh` juge chaque scène contre sa propre borne et échoue sur un recul net. L'unité est une recopie de pixels qui ne doit rien à Jaspe : elle suit la vitesse de la machine, mais pas ses caches. La borne est donc large (0.87.0) : le double de ce que mesure le serveur d'intégration. Sur la machine de mesure, `JASPE_MESURE_STRICTE=1 cargo test --release -p jaspe-mesure-peinture` applique les bornes serrées.

## L'écran en couches (0.76.0)

`Desktop::layers` décrit l'écran au lieu de le peindre, pour un moteur de rendu accéléré. De l'arrière vers l'avant : fond, fenêtres visibles (décorations et strate comprises), panneau, sélecteur s'il est ouvert, curseur dessiné ; lanceur ouvert, il remplace le fond et les fenêtres. Chaque couche a un identifiant stable, un rectangle en pixels, une opacité, la marque `system` (surfaces du système et curseur) et les zones changées depuis la dernière description, dans son repère : une couche neuve ou dont la taille, l'état, le thème ou l'échelle change est entièrement abîmée ; un déplacement ou un changement d'ordre n'abîme rien, le moteur les voit. `Desktop::render`, lui, ne change pas.

Une couche qui déborde de l'écran (fenêtre, curseur) garde son rectangle entier : au moteur de la découper. Le panneau est une couche du système : il porte l'indicateur de confiance.

## Le moteur de rendu (0.84.0, 0.85.0)

Le processeur dessine le bureau par défaut. Si la plateforme donne un moteur (`Platform::engine`, par défaut aucun) et une carte à curseur matériel qui sait montrer ses images (`Card::show_blob`), le bureau lui confie sa scène. Les mots sont ceux du protocole de scène d'Opale 0.13.0 (`jaspe_gpu::engine`). Essayé ici avec un faux moteur seulement. L'assemblage a essayé la 0.84.0 avec Opale : aucune image n'y paraissait, d'où la 0.85.0.

**Ce qui est confié** : des copies des pixels des fenêtres ordinaires, du fond, du panneau et du lanceur, avec leur place et un numéro d'application. Elles passent par une mémoire de transfert que le moteur ne peut que lire. Seules les zones changées sont copiées. Le sélecteur ouvert, la scène est une seule couche : le bureau entier déjà composé. Ni titres en texte, ni noms, ni frappes.

**Une seule sortie, fermée par défaut.** La conduite du moteur (`accel.rs`) ne tient ni la plateforme ni le bureau : tout passe par `exit.rs`, qui interroge `Desktop::may_leave` à chaque demande portant du contenu. La porte est ouverte si, et seulement si :

- le bureau est dit ouvert ;
- aucune surface du système n'est là (phrase, clé de secours, arrêt), même réduite ;
- **chaque** fenêtre est déclarée `Exposure::Shareable` par son application. `Client::exposure` n'a pas de valeur par défaut, une fenêtre dont rien n'est dit est protégée, et un champ masqué l'emporte, même sans le clavier. Le champ retiré, sa fenêtre reste protégée jusqu'à ce qu'elle soit redessinée en entier sans lui : une mise en page manquée ne lève rien. Un client d'un autre processus ne sait pas le dire : protégé. Prêter son tampon à une application (`Desktop::buffer`) remet sa fenêtre à « protégée » jusqu'à ce qu'elle dise de nouveau ce qu'il montre ;
- aucun aperçu du sélecteur n'est protégé. C'est jugé à la sortie, sur la fenêtre source : partie, ou protégée depuis, son aperçu l'est. Un aperçu pris pendant qu'elle l'était le reste, même si elle ne l'est plus : ses pixels sont ceux d'alors.

**Un seul arrêt, un seul ordre.** Verrou, secret à l'écran, réglage coupé, taille changée, condamnation, cinquième échec, fin de `Session::run` (erreur comprise), seuls ou ensemble : `Accel::stop` efface la mémoire de transfert, demande l'oubli (`OP_WIPE`) sans en attendre l'issue, **puis** le processeur présente l'écran, puis la séance est fermée une fois l'oubli confirmé. Fermer n'efface rien chez la carte : l'oubli passe toujours avant. Une ouverture pas encore partie ne part pas ; si rien n'a été confié, la fermeture seule, après l'image. `Session::render`, publique, ne présente donc jamais avant l'oubli demandé. La boucle finie, l'issue n'est lue et la séance fermée qu'à la boucle suivante. **Délai de l'oubli** : 5 s depuis la demande, ou depuis la reprise de `Session::run` si la boucle s'était arrêtée ; atteint, même un `OK` lu ensuite condamne. **Budget** : deux appels au plus pour l'arrêt, un avant l'image, un après ; un doute découvert en plein tour les ajoute aux appels déjà faits. La fin de la boucle peut en ajouter un troisième, si le moteur occupé n'avait encore pris l'oubli ni avant ni après l'image. Dans un tour ordinaire, aucun appel ne part plus de 8 ms après le début de chaque moitié (avant, après la présentation). Avec des appels bornés à 5 ms par la plateforme, cela fait 10 ms pour un arrêt (15 ms si la boucle finit à ce tour), 26 ms pour un tour ordinaire et 31 ms au pire, si un doute y est découvert. Mesuré sous Silex, un appel « borné à 5 ms » en prend jusqu'à 23 : ce sont alors 46, 69, 62 et 85 ms. Présentation et composition en plus, une tranche de remplissage aussi (1 Mio au plus, peint, relu, écrit, puis repeint tel que l'écran le montre ; pour le sélecteur, ce sont deux compositions entières de la zone ; durée non mesurée), ainsi que l'effacement de toute la mémoire de transfert, une fois avant l'image et jusqu'à deux après : sa durée croît avec la taille que l'assemblage prête, et n'a pas été mesurée. C'est la plateforme, pas Jaspe, qui borne un appel.

**Le moindre doute condamne.** Un oubli sans `OK` (refus, échec d'appel, réponse après 5 s), une réponse hors de ses bornes, un `DEVICE` qui dit le transfert peut-être encore projeté, à la fermeture aussi, ou un moteur disparu avec du contenu : l'accélération est **condamnée jusqu'au prochain démarrage du bureau**. Ni le réglage, ni une boucle `Session::run` relancée, ni un moteur relancé n'y changent rien. Réglages le dit, et `EngineNews::Condemned` dit pourquoi au journal : la plateforme devrait alors tuer le moteur. L'état est tenu par la `Session` : la plateforme n'en crée qu'une par processus du bureau.

**Toute réponse reçue est jugée en entier d'abord**, avant l'heure : impossible, elle condamne même lue trop tard. Les refus aussi : chaque demande a sa table de motifs, de rangs et de restes possibles (`Ask::judge`).

**Chaque arrêt ferme une séance**, et la suivante confie tout de nouveau. Verrouillage, phrase ou champ masqué à l'écran, dialogue d'arrêt, fenêtre d'un autre processus, changement de taille, réglage coupé puis remis : tout compte. Il faut Quartz 0.41.0 au moins, dont le pilote réemploie les plages d'une séance fermée ; avant, sa réserve s'épuisait en quelques séances. Si la carte refuse d'ouvrir : cinq essais, puis le processeur garde l'écran, sans condamnation (`EngineState::Unopened`). Réglages dit seulement que le dessin n'a pas pu démarrer : le protocole n'a pas de motif pour le manque de mémoire.

**Ce que rien n'assure**, même un oubli confirmé (`OK`) : l'hôte de la carte garde ce qu'il veut, la pile et les registres du moteur peuvent garder un reste, le noyau n'efface une page rendue qu'en la redonnant. Fermeture, silence ou mort du moteur, `DEVICE` : la carte n'est pas recouverte, son contexte est détruit tel quel. Un moteur malhonnête peut garder ce qu'il a reçu.

**Remplir n'est pas dessiner (0.85.0).** Tant que le moteur n'a pas toutes les surfaces (première image, fenêtre neuve, fermée, agrandie ou rendue, lanceur, sélecteur, changement trop grand pour une image), **chaque tour est au processeur** : il dessine et présente comme sans moteur. La conduite ne demande rien au moteur avant son image ; la seule fonction qui puisse répondre « le moteur peint » exige une échéance d'image, qui n'existe qu'une fois tout confié. Le remplissage avance après l'image, par tranches de 1 Mio au plus. Tout parti, l'écran est décrit de nouveau : s'il ne reste qu'une petite différence, l'image est demandée ; sinon un autre remplissage suit.

- **Petite différence** : 1 Mio au plus, aucune surface neuve ni à oublier, et des copies qui prendraient 80 ms au plus d'après la durée mesurée des dernières. Avec des appels de 23 ms, c'est une copie.
- **Bornes** : 2 s par demande ; **30 s sans qu'une image du moteur paraisse**, si souvent que le remplissage recommence. Les deux sont vérifiées avant chaque envoi et à chaque réponse : une demande expirée ne part pas, signe de vie (`OP_KEEP`) compris, et une image finie après les 30 s est un échec. Au-delà, c'est un échec, dit, et le moteur est prié d'oublier.
- **Une fenêtre se ferme ou se protège pendant un remplissage** (une surface neuve, ou plus de 1 Mio à copier) : aucun chemin à part, c'est l'arrêt, le même que pour le verrou. L'oubli est demandé avant l'image du processeur, tout ce qui était préparé est jeté, la séance est fermée, puis un remplissage neuf repart avec les fenêtres présentes. Ce n'est pas un échec. `MAX_CUTS` vaut 16 : seize fermetures de suite, chacune pendant un remplissage, sans qu'aucun n'aboutisse entre elles ; à la dix-septième, l'accélération est abandonnée, sans condamnation, et c'est dit. Un remplissage qui aboutit efface le compte (pas celui où des copies ont manqué), comme le réglage coupé puis remis.
- **Tout est confié, et une fenêtre se ferme** (au repos, pendant une image, ou pendant l'attente qui suit un échec) : pas d'arrêt, rien n'est compté. La scène sans elle, puis l'oubli de sa surface, avant toute copie et derrière le processeur ; les autres surfaces restent. L'image en route finit d'abord ; s'il lui manque une copie de la fenêtre fermée, elle est laissée au processeur, sans échec, et la copie déjà préparée est effacée sans être envoyée. De même pour une surface remplacée ou une couche qui n'est plus montrée. Une fenêtre qui se protège, elle, arrête toujours tout.
- **De quelles fenêtres dépend une surface** : un seul endroit le dit, `Desktop::sources`, demandé à chaque copie peinte. Une fenêtre ouverte en plein remplissage compte donc dès qu'elle est peinte. Une fenêtre dépend d'elle-même ; le sélecteur, de toutes les fenêtres, puisqu'il porte le bureau composé et les aperçus ; les autres couches, d'aucune. Une surface ne survit à aucune des fenêtres dont elle a porté des pixels.
- **Un remplissage partiel est un contenu confié** : verrou, secret, réglage coupé, mort ou réponse impossible le traitent comme une scène entière.
- **Un contenu qui change sans cesse plus vite que la copie** ne donne jamais d'image du moteur : le processeur dessine, et au bout de cinq fois 30 s l'accélération est abandonnée, et c'est dit. S'il change ainsi par à-coups, l'ombre des fenêtres disparaît puis revient.

**Une image, une échéance.** Scène et dessin, avec les petites copies et ce qui se peint en place avant eux, ont 200 ms à partir de la description de l'écran, vérifiées avant chaque étape et après chaque réponse : une bonne réponse en retard est refusée. Une présentation commencée à temps et finie trop tard ne l'annule pas : l'image est manquée, et le processeur recompose. L'échéance décide qui dessine. **Le moment où l'image paraît n'est pas garanti** : il dépend aussi du dernier appel en cours et de la composition par le processeur, que Jaspe ne borne pas ; 250 ms en tout est une visée, et un changement survenu pendant une image attend la suivante : le double. À l'échéance, comme à tout défaut sans doute, **aucun appel au moteur ne précède l'image du processeur**. **Une image manquée n'efface rien** : le moteur garde ses surfaces et finit derrière le processeur ce qui était en cours ; l'image qui en sort trop tard n'est pas montrée. L'oubli de tout est réservé à l'arrêt, au doute, à un refus, à une borne passée, et à une scène que la carte ne peut pas porter. Seule exception à l'ordre, le cinquième échec : c'est un arrêt, l'oubli part donc avant l'image, un appel de plus. Une image ne remplace la précédente que finie.

**Rien n'est cru.** Chaque réponse est jugée selon la demande (`Ask::judge`) : issue sans attente, mot réservé non nul, limites d'ouverture hors bornes, génération trop petite. « Rien de neuf » n'est accepté que si Jaspe n'a rien confié de visible depuis la dernière image montrée. Les limites annoncées, le huitième du budget réservé au système et le budget restant que dit le moteur servent à renoncer avant de demander : une scène trop grande, ou une carte pleine, passe au processeur sans compter comme un échec (nouvel essai après 1 s ou 16 s).

**Quand il fait défaut** sans laisser de doute (image en retard, refus, ouverture manquée, demande ou remplissage hors de sa borne), le processeur recompose tout l'écran dans le même tour. Nouvel essai après 1, 4, 16 puis 64 s ; au cinquième échec de suite, ou s'il dit que la machine ne sait pas accélérer, plus d'essai avant que le réglage soit coupé puis remis, ou le bureau relancé. Toute image manquée compte, petites copies comprises. Soixante secondes sans échec, comptées depuis la fin du dernier repos, effacent le compte. Réglages, Apparence, dit où il en est (`EngineState`) ; `Platform::engine_news` le dit au journal.

**Le noir au repos** vient du pilote de la carte : quand l'offre d'un moteur mort finit, il met son image neutre, noire. Jaspe ne peut pas l'éviter, seulement l'abréger. Si la plateforme réveille le bureau et répond non à `Engine::is_alive`, le processeur reprend à ce tour ; sinon au battement suivant, prévu toutes les 250 ms. Un moteur mort ne réveille plus le bureau hors du battement.

**Ce qu'un moteur compromis peut faire.** Il compose tout l'écran, panneau et indicateur de confiance compris ; Jaspe ne peut rien dessiner par-dessus. Il voit ce que montrent les fenêtres confiées. Il peut dessiner un faux dialogue de phrase et un faux « Système », impossibles à distinguer des vrais. Il ne reçoit aucune frappe, mais **n'a pas besoin de complice** : la phrase tapée alors va à la fenêtre qui a le clavier ; si celle-ci montre ce qu'on tape (Terminal, Notes), il la relit dans les pixels confiés ensuite. **L'indicateur n'est une preuve que dessiné par le processeur.** **Avant de taper une phrase demandée sans raison : Silex + L.** Le raccourci est traité par le bureau, jamais par le moteur, et mène à l'écran de phrase que le processeur dessine ; l'aide de Réglages le conseille aux trois niveaux. Sur un volume sans protection, il ouvre « Rien n'a été verrouillé » : il n'y a alors aucune phrase à saisir, et l'aide le dit. Il peut aussi dire avoir copié des pixels et montrer les anciens : rien ne permet de le voir.

**Le pointeur** reste à Jaspe, par le curseur matériel ; sans lui, pas de moteur. **L'effet** : une ombre sous les fenêtres, sauf au ras de leurs coins coupés et sélecteur ouvert. Les pixels d'une fenêtre sont toujours opaques : une application ne perce pas l'écran.

`Shell::engine(state)` dit au poste où en est le moteur. `Preference::Accelerated` suit la clé `bureau.rendu-accelere`, **éteinte au départ**, lue **une fois**, au premier tour du bureau. Service muet ou occupé, réglages gardés sur un disque qui ne se lit pas (volume chiffré encore fermé compris) : éteint, et Réglages le dit. Ensuite le magasin n'est plus relu pour cette clé : seul l'interrupteur de Réglages la change. **Conséquence** : sur un volume chiffré ouvert après le démarrage du bureau, il faut l'allumer à chaque démarrage.

## Les surfaces partagées (0.88.0, peintes sans détour en 0.89.0)

Avec un moteur qui prête sa mémoire (Opale 0.14.0, Quartz 0.42.0), le bureau peint les zones changées d'une fenêtre directement là où la carte les lit, puis dit lesquelles (`OP_DAMAGE`). Le défilement d'une fenêtre agrandie reste au moteur, au lieu de repasser au processeur. Ce qui n'est pas partagé se copie toujours, par tranches de 1 Mio au plus. Essayé ici avec un faux moteur et un faux noyau seulement.

**Demandé, jamais supposé.** La plateforme dit si elle sait projeter (`Engine::shares`, faux par défaut). `OP_SHARE` refusé, issue inexacte, mémoire absente ou trop petite, projection manquée, moteur plus ancien : la surface est copiée comme avant, et plus rien n'est demandé jusqu'à la prochaine ouverture. La taille des tampons se déduit de celle de la surface : une issue qui en dit une autre est refusée.

**Quoi.** Les plus grandes fenêtres visibles, quatre au plus, chacune d'au moins 256 Kio, dans les 192 Mio de la carte moins trois écrans. En 3 840 × 2 160, une seule fenêtre plein écran. Une fenêtre réduite, ou recouverte par une ou plusieurs autres ensemble, rend ses tampons (`OP_UNSHARE`), toujours avant qu'une autre en demande. Le choix est revu à chaque image ; quand il change, cette image-là est au processeur.

**Droit de l'application au moteur** (0.89.0). Les pixels de l'application vont de son tampon à la mémoire prêtée, ou au transfert quand ils se copient, rendus opaques en chemin par bandes de 16 384 pixels ; le tampon arrière n'y sert pas et rien n'est recomposé. La barre de titre, le contour et les coins, à deux unités près, se peignent dans des images à leur taille, environ 1 Mio au plus, le temps d'une tranche ; elles et la bande sont effacées quand elles sont lâchées, de quelque façon que la peinture finisse. Un tampon que l'application n'a pas encore refait à la bonne échelle passe tout entier par là. Une de ces images ou la bande refusée : la zone n'est pas peinte, l'image est au processeur, et la surface est refaite avant que le moteur reprenne (`essais/memoire-bureau/tests/peinture.rs`). Les autres couches (fond, panneau, lanceur, sélecteur), jamais partagées, se peignent toujours dans le tampon arrière, recomposé ensuite.

**Deux tampons.** Le bureau peint l'un, demande l'image, puis passe à l'autre une fois l'image rendue. Seules les zones dites y sont justes, le moteur ne lit qu'elles. On n'y relit jamais rien.

**Un seul instant par image.** Dès qu'une fenêtre est partagée, tous les pixels d'une image du moteur sont pris au tour où l'écran est décrit, avant qu'une application ne redessine : ce qui se peint en place, et **une** copie au plus, le transfert n'en tenant qu'une. Plus d'une copie à faire (deux couches ont changé, ou une seule en deux morceaux), ou plus de 1 Mio : cette image est au processeur, et le moteur se met à jour derrière. Plusieurs petites copies sont un choix, pas un échec : tant qu'il les reçoit toutes, chaque fois en moins de 30 s, rien n'est compté ni dit, si longtemps que cela dure, et il reprend à la première image qui n'en demande qu'une. Au-delà de 1 Mio, ou s'il est trop lent, la borne de 30 s vaut comme avant. Les demandes, elles, partent sur plusieurs tours s'il le faut. Sans fenêtre partagée, la conduite de la 0.84.0 ne change pas : plusieurs petites copies d'une même image peuvent venir de tours différents. Un essai de `tests/shared.rs` compare l'écran entier, à chaque tour, à ceux du même bureau sans moteur : cinq scènes, avec un moteur simulé qui dessine sans ombre.

**Zones dites.** Quatre au plus par image, toutes fenêtres confondues ; au-delà, une seule couvre toutes celles d'une fenêtre : deux petits dégâts éloignés peuvent donc en repeindre un grand morceau. Quand rien d'autre ne change, ce qui est hors de l'écran n'est ni peint ni dit : cela attend l'image suivante, et part avec elle. Le moteur garde 64 zones que nulle image n'a encore prises ; une surface n'en dit jamais plus de 16 (`Held::announce`, seul à en faire), et il y en a quatre. Au-delà, elle se rend, ce qui prend ses zones, et se copie.

**Cinquante millisecondes de peinture par tour**, à une tranche de 1 Mio près : pendant ce temps, ni les entrées ni le verrouillage ne sont lus. L'heure se lit avant chaque tranche : passé ce temps, la suivante n'est pas peinte et l'image est au processeur ; une dernière tranche commencée à temps finit, et l'image reste au moteur. La composition par le processeur, elle, n'a pas de borne, comme sans moteur. Une peinture trop longue ou une zone refusée ne coûte que cette image ; à la seconde sans image du moteur entre les deux, tout se copie jusqu'à la prochaine séance. Une machine trop lente pour peindre une fenêtre plein écran en ce temps ne garde donc pas le partage.

**Une fenêtre protégée n'est jamais partagée.** `Desktop::may_share` est seul à en décider : une fenêtre, déclarée `Exposure::Shareable`, d'un bureau dont rien n'est protégé (`may_leave`). Il est demandé avant de partager et avant chaque peinture. Dans une séance, ce que l'application déclare fait foi : c'est redit à chaque tour, par-dessus ce que quiconque aurait écrit. Fond, panneau, lanceur, sélecteur ne sont jamais partagés, et portent le drapeau `PROTEGEE` tant que le partage est en marche. `crates/jaspe-bureau/tests/partage.rs` parcourt les surfaces protégées, dont une qui le devient en pleine séance.

**Au verrouillage**, et à tout arrêt : les projections sont retirées, l'oubli demandé sans être attendu, puis le processeur présente l'écran. Le reste de `Accel::stop` est inchangé, borne de 5 s comprise.

**Un retrait qui n'est pas confirmé n'est jamais tenu pour fait**, celui d'une projection arrêtée en route compris (`Mapping::Left`). À l'instant même, la sortie se barre (`exit::Gate`, seul à tenir la plateforme) : elle ne laisse plus passer ni peinture, ni pixels, ni scène, ni image, ni demande, sauf l'oubli et la fermeture. Le bureau ne se sert plus du moteur jusqu'à son prochain démarrage, et le dit (`EngineFault::Held`, une fois). La mémoire restée projetée peut l'être encore : Jaspe ne peut que retenter au prochain arrêt. La place ne ressert pas.

**Mémoire reprise pendant qu'on y peint** (moteur mort) : l'écriture fautive rend un refus au lieu de tuer le bureau, la projection est retirée aussitôt, les fenêtres se copient jusqu'à la prochaine séance, et c'est dit (`EngineNews::Unshared`). Si le noyau ne confirme pas le retrait du relais de faute, `jaspe-lent` ne peint plus jamais ; ce relais désigne une pile qui vit autant que le processus et n'a plus rien à rattraper. Cette copie et tout le `unsafe` de cette voie sont dans `jaspe-lent`.

**Mesure** : `cargo run --release -p jaspe-mesure-peinture --bin partage`, avec un moteur simulé ; `RUSTFLAGS="-C no-vectorize-loops -C no-vectorize-slp"` pour approcher Silex, compilé sans calcul vectoriel. Terminal agrandi en 3 840 × 2 160, trois passages, cœurs réservés, 0.88.0 puis 0.89.0 :

| | 0.88.0 | 0.89.0 |
|---|---|---|
| cadence, peinte en place | 15 images/s | 21 |
| bureau par image | 46 ms | 30 à 31 |
| dont réponses du Terminal aux crans | 17 ms | 19 |
| cadence, copiée | 33 à 34 images/s | 35 à 36 |
| un cran seul, jusqu'à l'image du moteur, en place | 28 ms | 13 |

La **cadence** est ce qu'on voit : 62 crans par seconde, toute image compte, du processeur ou du moteur. Le moteur y dessine en 17 ms et la carte montre en 3,5 ms, relevés sous Silex dans cette taille ; ailleurs, au prorata des pixels, une hypothèse. Le banc ne compte ni les appels du noyau, ni le transfert de l'écran à la carte quand le processeur dessine : il montre 33 à 36 images par seconde en copie là où Silex en montrait 17. Il ne permet donc pas de dire si partager gagne : cela se mesure sous Silex, où l'assemblage a relevé, en 0.89.0, de 10-11 à 13 images par seconde pour le Terminal agrandi. Tant qu'une image est en route, chaque cran fait redessiner le Terminal, trois fois par image.

## Reconnaître le système (0.76.0)

**L'indicateur de confiance** est dans le panneau, sous le bouton-logo : le nom de qui reçoit le clavier, sur une ligne. C'est le nom vérifié de l'application (celui du manifeste, abrégé s'il est long), « Bureau » (lanceur ou sélecteur), « — » (personne) ou, **en négatif** (texte clair sur aplat sombre en thème clair, l'inverse en thème sombre), « Système ». Seul le bureau dessine le panneau ; il est devant toutes les fenêtres et hors de leur zone : une application agrandie s'arrête à son bord, une fenêtre poussée contre lui passe dessous, et il n'y a pas d'autre plein écran.

**Un dialogue du système se reconnaît à ceci : l'indicateur est en négatif et dit « Système ».** Une application peut toujours dessiner chez elle une image qui ressemble à la demande de phrase ; l'indicateur dit alors son nom, à l'endroit. Limites, au 2026-12-25 : cela ne protège que qui regarde l'indicateur ; depuis 0.84.0, il n'est une preuve que si le processeur dessine l'écran (« Le moteur de rendu ») ; une application nommée « Système » dans son manifeste afficherait ce mot, mais jamais en négatif (à qui installe de refuser ce nom) ; aucune séquence de touches réservée n'existe. Une application peut donc encore imiter le dessin d'un dialogue jusqu'à la version 0.77.0, qui doit apporter la bande de confiance réservée, fusionnée avec la zone d'état.

**Tant qu'une surface du système est ouverte** (`Seat::guarded`), elle reste devant et garde le clavier, et rien ne s'ouvre par-dessus elle : ni le lanceur (touche Silex, bouton-logo), ni le sélecteur Alt-Tab, et aucune fenêtre ne s'agrandit. Le refus est à un seul endroit, `Seat::set_mode` (qui rend `false`) ; le lanceur ou le sélecteur ouvert se ferme quand elle paraît, sans rien choisir. Les menus d'une application vivent dans sa fenêtre, dessous.

**Une touche tenue ne change pas de destinataire.** Dès que le clavier passe à une autre fenêtre (ou à aucune), la répétition et la touche morte en attente sont oubliées, et une touche encore enfoncée ne dit rien avant d'avoir été relâchée, même si le clavier la répète lui-même (`Devices::hand_over`, appelé par `Session`). Les modificateurs restent tenus.
