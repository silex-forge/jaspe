# Réglages : le magasin et le service `reglagesd`

État : 0.80.2. Crate `jaspe-reglages` (`no_std` + `alloc`, sans `unsafe`, sans dépendance), testée sur l'hôte. Un processus `reglagesd` ne ferait que relier un transport et un disque à la logique décrite ici. Dans Silex aujourd'hui, l'assemblage (`os`) tient le magasin dans le processus du bureau, son fichier sur le volume d'Ardoise, par `Local` : un service de Basalte a huit capacités au plus, et le bureau les a toutes. Le protocole (§ 5) attend le jour où un `reglagesd` à part pourra être appelé.

Le modèle est celui de GSettings et de dconf, en plus simple : les réglages sont des **clés typées décrites par un schéma**, gardées par un **service** séparé de l'interface. L'application Réglages n'est qu'un client parmi d'autres ; le bureau en est un autre, abonné à ses propres clés, et c'est lui qui applique un changement.

## 1. Schéma

Un `Schema` appartient à un propriétaire (`owner` : une application, ou `bureau`) et porte ses clés (`KeyDef`) :

| Champ | Rôle |
|---|---|
| `id` | Nom complet, segments séparés par des points (`bureau.theme`) ; minuscules ASCII, chiffres, `-`, 48 octets au plus ; le premier segment est le propriétaire. |
| `kind` | `Bool`, `Int { min, max }` (bornes comprises), `Choice(&[Choice])` (identifiants stables et libellés), `Text { max }` (une ligne, sans caractère de contrôle, 200 octets au plus). |
| `initial` | Valeur de départ, vérifiée par la clé elle-même à la création du magasin. |
| `label` | Libellé traduisible : clé du catalogue de messages et texte français source. |
| `keywords` | Mots qui font trouver la clé par la recherche, en plus du libellé et des libellés des choix. |

`Store::new` refuse un schéma fautif : deux clés du même nom, nom mal formé, clé hors de l'espace de son propriétaire, valeur de départ refusée.

Les clés du bureau sont dans `jaspe_reglages::silex` : `bureau.theme` (`sombre`, `clair`), `bureau.schema` (`galet`, `ardoise`, `geode`, `quartz`, `pyrite`, `onyx` — le schéma de couleurs porte l'accent), `bureau.echelle` (`auto`, `1`, `2`, `3`), `bureau.clavier` (`fr`, `us`), `bureau.horloge` (oui), `bureau.touche-silex` (oui) et, depuis 0.84.0, `bureau.rendu-accelere` (non ; oui : la carte graphique dessine le bureau, si la machine a un moteur de rendu).

Celles de la souris (0.78.0), dont les valeurs de départ sont le comportement d'avant :

| Clé | Valeurs | Départ |
|---|---|---|
| `bureau.souris-vitesse` | 50 à 300 (en %) ; hors de là, refusée | 100 |
| `bureau.souris-acceleration` | oui, non | non |
| `bureau.souris-defilement` | `classique`, `naturel` | `classique` |
| `bureau.souris-lignes` | 1 à 10 lignes par cran | 3 |
| `bureau.souris-gaucher` | oui, non | non |
| `bureau.souris-double-clic` | `libre` (aucun délai), `long` (800 ms), `moyen` (500 ms), `court` (300 ms) | `libre` |

Celles du Terminal (0.79.0), dont les valeurs de départ sont le comportement d'avant :

| Clé | Valeurs | Départ |
|---|---|---|
| `bureau.terminal-taille` | 10 à 24 (unités de l'interface) ; hors de là, refusée | 13 |
| `bureau.terminal-couleurs` | `bureau` (le thème du bureau), `sombre`, `clair` | `bureau` |
| `bureau.terminal-curseur` | `pave`, `barre`, `trait` | `pave` |
| `bureau.terminal-clignotement` | oui, non | non |
| `bureau.terminal-historique` | `0`, `500`, `1000`, `2000` lignes | `2000` |
| `bureau.terminal-suit-sortie` | oui, non : ce que le programme écrit ramène la vue en bas | non |
| `bureau.terminal-suit-frappe` | oui, non : ce qui est tapé ramène la vue en bas | oui |

Le niveau de maîtrise (0.80.0) : `bureau.niveau`, `novice`, `intermediaire` ou `expert`, `novice` au départ. Il décide de ce que Réglages montre et du ton des aides. Un réglage n'est caché que si le magasin dit qu'il a sa valeur de départ : modifié, ou illisible (0.80.2), il paraît à tous les niveaux.

Une valeur du disque est vérifiée deux fois : par le magasin (la ligne fautive est perdue seule), puis par le terminal (`terminal::Options`), qui garde le réglage d'avant devant une valeur inconnue ou hors bornes.

## 2. Droits

- Une application lit et écrit les clés de son schéma, et rien d'autre.
- Un **accord** (`Store::grant(app, préfixe, Read | Write)`) lui ouvre les clés d'un préfixe ; il se retire (`revoke`). Le préfixe suit les segments : `bureau` couvre `bureau.theme`, pas `bureaux.theme` ; le préfixe vide couvre tout.
- Une clé inconnue est dite inconnue à tous ; une clé qu'on ne peut pas lire est un refus (`Denied`) ; une valeur refusée (`Invalid` : type, bornes, choix inconnu, texte trop long ou avec un contrôle) laisse la valeur d'avant.
- L'identité de l'appelant est celle que le transport donne au service (dans Silex, l'étiquette de la poignée, que l'application ne peut ni lire ni changer), jamais un champ du message.
- Bornes : 256 accords, 32 abonnements.

## 3. Abonnements

`subscribe(app, préfixe)` rend un numéro ; `changes` relève chaque clé changée **une fois**, avec sa valeur du moment, si l'abonné peut encore la lire. Écrire la valeur déjà là ne prévient personne. La file d'un abonnement est donc bornée par le nombre de clés. Un abonnement n'est relevé et fermé que par son application ; un numéro repris ne reçoit rien de l'abonnement d'avant.

## 4. Fichier

Une ligne d'en-tête `# reglages 1`, puis une ligne `clé=valeur` par clé qui n'est pas à sa valeur de départ (`true`/`false`, entier décimal, identifiant du choix, texte brut). Lecture bornée (64 Kio) : une ligne fautive (clé inconnue, valeur refusée, ligne sans `=`) est perdue seule ; un fichier d'un autre format, trop grand ou qui n'est pas de l'UTF-8 est ignoré en entier. Ce qui est relu se réécrit à l'octet près (essai sur des fichiers hostiles).

## 5. Protocole de `reglagesd`

Une demande et sa réponse tiennent chacune en 256 octets, le tampon de messages d'un appel de Basalte. Chaînes : un octet de longueur puis l'UTF-8. Valeur : un octet de type (0 oui-non, 1 entier, 2 choix, 3 texte) puis un octet, huit octets petit-boutistes ou une chaîne.

| Demande | Octets | Réponse (`0` = bien) |
|---|---|---|
| `Get` | `1`, clé | `0`, valeur |
| `Set` | `2`, clé, valeur | `0` |
| `Reset` | `3`, clé | `0` |
| `Subscribe` | `4`, préfixe | `0`, numéro (4 octets) |
| `Unsubscribe` | `5`, numéro | `0` |
| `Changes` | `6`, numéro | `0`, encore ? (0 ou 1), couples clé-valeur |
| `Status` | `7` | `0`, `0` disque, `1` mémoire, `2` disque défaillant |

Un refus est `[code, détail]` : 1 clé inconnue, 2 refusé, 3 valeur refusée (détail : 0 type, 1 bornes, 2 choix, 3 longueur, 4 contrôle), 4 plus de place, 5 abonnement inconnu, 6 nom mal formé, 7 demande illisible. Une demande illisible ou trop longue n'arrête jamais le service (essai sur des octets hostiles).

`Client` (trait `Settings`) relève `Changes` jusqu'à ce que « encore » soit 0, en 64 tours au plus. `Local` est un lien vers un `Service` du même processus.

## 6. Persistance

`Service::new(store, disque)` relit d'abord le fichier :

- sans disque (pas de volume persistant) : `Keeping::Memory` — les réglages sont perdus à l'arrêt, et l'interface le dit ;
- disque lisible (fichier présent ou non) : `Keeping::Disk` ; chaque changement réécrit le fichier entier ;
- disque illisible au démarrage, ou écriture refusée ensuite : `Keeping::DiskFailed` — en mémoire seulement jusqu'au prochain démarrage, et un fichier illisible n'est jamais écrasé.

Un fichier partiel (écriture coupée) est relu ligne par ligne, ou ignoré en entier s'il a perdu son en-tête : jamais de valeur hors de son schéma.

## 7. Le bureau suit ses clés (0.64.0)

`jaspe-desktop` a un réglage à appliquer, `Preference` : `Theme`, `Scheme` (l'accent), `Scale(Option<Scale>)`, `Layout`, `Clock(bool)` (l'heure dans le panneau) `LauncherKey(bool)` (la touche Silex seule ouvre le lanceur ; le bouton-logo l'ouvre toujours, et Silex+lettre garde ses raccourcis) et, depuis 0.78.0, `PointerSpeed(u16)`, `PointerAcceleration(bool)`, `NaturalScroll(bool)`, `ScrollLines(u8)` et `LeftHanded(bool)`. Le délai du double-clic ne passe pas par là : `jaspe-bureau` le suit et le donne à chaque fenêtre (`Ui::set_click_time`). Le `Shell` les dit par `Shell::preferences(&mut Vec<Preference>)` (rien par défaut) ; la session les lit à sa création, avant les applications du démarrage, puis à chaque `Session::poll`, seize au plus par tour, et les applique aussitôt. Un thème ou un schéma changé à échelle égale fait redessiner chaque fenêtre (`ClientEvent::Resized` à sa taille) : tout le bureau change, sans redémarrage.

Dans `jaspe-bureau`, le shell est abonné au préfixe `bureau` du magasin. Au premier tour il relit toutes les clés du bureau ; ensuite il ne reçoit que ce qui change, qui que ce soit qui l'écrive. Si le service ne répond plus, il se réabonne et relit tout quand le service revient. Le magasin vient de la plateforme (`Services::settings`). Sans lui, le bureau en tient un en mémoire dans son processus, qui part de ce que la plateforme a choisi (`Setup`) et que Réglages dit perdu à l'arrêt.

## 8. L'application « Réglages » (0.64.0)

Rang `jaspe_bureau::SETTINGS`, à instance unique, icône `setting-two`. Une fenêtre : à gauche la barre latérale (248 px), avec le champ de recherche puis la liste des catégories ; à droite le titre, une ligne d'état et le panneau, qui défile s'il est plus haut que la fenêtre.

- **Niveau de maîtrise** (0.80.0), dans « Général ». Novice : l'essentiel, chaque réglage expliqué en une ou deux phrases. Intermédiaire : tous les réglages courants, une ligne d'aide. Expert : tout, avec la clé, ses bornes, sa valeur de départ et son coût. Une page qui cache des réglages dit combien, au bas ; la recherche dit à quel niveau se trouve ce qu'elle ne peut pas montrer. Un réglage modifié paraît toujours, avec une explication à chaque niveau ; un réglage illisible aussi, et le dit. La page et la recherche ouvertes suivent le magasin, même changé d'ailleurs (0.80.2). Remis à la main à sa valeur de départ, un réglage que le niveau cache le dit aussitôt et reste jusqu'à ce que la page se refasse. « Rétablir » n'écrit que les clés montrées au moment du clic. Un seul endroit en décide, la table de `crates/jaspe-bureau/src/guide.rs` (`explain`) : un réglage neuf y ajoute son article, un essai le vérifie.
- **Seize catégories**, dans cet ordre : Général, Réseau, Affichage, Apparence, Bureau et lanceur, Clavier et souris, Terminal, Applications, Confidentialité, Utilisateurs, Sécurité, Langue et région, Date et heure, Stockage, Mises à jour, À propos (0.64.0 n'avait qu'Apparence, Bureau et lanceur et À propos).
- **Réglages qui agissent** : Affichage porte l'échelle de l'interface (Selon l'écran, 100 %, 200 %, 300 %) et Clavier et souris la disposition du clavier (Français AZERTY, anglais américain QWERTY), appliquées tout de suite comme le thème.
- **Une échelle se confirme** (0.78.0) : « Garder cette échelle ? » pendant 10 s ; sans réponse, sur Échap ou à la fermeture de la fenêtre, l'échelle d'avant revient. Elle n'est enregistrée qu'une fois gardée (0.78.1) : une coupure pendant l'essai redémarre à l'ancienne. Si l'ancienne ne se lit pas, la neuve est refusée (0.78.2). Une échelle qui ne laisserait pas un bureau de 640 × 400 unités est refusée, et la fenêtre dit la plus grande possible. Une valeur explicite qui donne la même image que « Selon l'écran » (100 % sur un écran ordinaire) se confirme aussi (0.81.0), puisqu'elle vaudra sur un autre écran ; choisir la valeur déjà enregistrée ne demande rien. Une échelle que la mémoire ne permet pas avec les fenêtres ouvertes n'est ni essayée ni enregistrable : la liste revient à celle d'avant et la page le dit (0.81.2, `Shell::scale_refused`). « Garder » n'agit qu'une fois l'échelle montrée.
- **Souris** (0.78.0), dans Clavier et souris : vitesse et lignes par cran (curseurs, appliqués pendant le glissement), accélération, sens du défilement, main gauche, délai du double-clic avec une liste d'essai, et « Rétablir la souris », que la recherche trouve aussi (« rétablir ») : on y arrive au clavier seul. L'accélération porte un geste vif jusqu'au double, un geste lent est inchangé. Une tablette, qui donne une position, n'est touchée ni par la vitesse ni par l'accélération.
- **Terminal** (0.79.0), après Clavier et souris : un aperçu qui change avec les réglages, puis taille du texte, couleurs, forme et clignotement du curseur, historique, retour en bas à la sortie et à la frappe, « Rétablir le Terminal ». Les fenêtres ouvertes suivent aussitôt.
- **Réseau** (§ 9) : l'état, les réseaux Wi-Fi visibles, se connecter, la phrase secrète dans un champ masqué, se déconnecter, oublier, quand la plateforme branche `Services::network` ; sans lui, le panneau dit qu'il manque.
- **Panneaux qui disent ce qui manque**, sans contrôle qui ne ferait rien : Affichage (résolution choisie au démarrage dans Galet, paysage seulement), Applications (les cinq applications du bureau ; installer et retirer viendra avec Géode), Confidentialité (ce que chaque application atteint ; réseau, caméra et micro inaccessibles ; révocation impossible tant que les applications partagent le processus du bureau), Utilisateurs (une session sans compte), Langue et région (français seul, formats à la française), Date et heure (horloge de la machine sans fuseau ni réseau), Stockage (ce que la plateforme dit du volume, bouton « Ouvrir Fichiers », où sont gardés les réglages ; place libre non dite), Mises à jour (pas de mise à jour automatique, Géode absent).
- **Apparence** : thème (Sombre, Clair), schéma de couleurs (Galet, Ardoise, Géode, Quartz, Pyrite, Onyx : l'accent des boutons choisis, du focus et des icônes). Le fond d'écran est absent : le bureau n'a pas d'image de fond, et le panneau le dit. « Dessin par la carte graphique » (0.84.0) est à tous les niveaux si la machine a un moteur de rendu ; sinon il est caché au novice, recherche comprise, et grisé avec la raison aux autres. La page dit aussi quand le moteur a fait défaut. Il est éteint au départ, et lu une seule fois, au démarrage du bureau : s'il n'a pas pu l'être, il est éteint et la page le dit. L'interrupteur montre ce que le bureau fait : condamné jusqu'au prochain démarrage, il est sur Non, grisé, avec la raison. **Dettes**, inchangées depuis 0.83.0 : une ligne abîmée du fichier est ignorée sans que la page le dise (la ligne valide d'avant vaut, sinon la valeur de départ) ; deux lignes contradictoires pour la même clé, la dernière lisible l'emporte ; un fichier refusé en entier au démarrage est remplacé à la prochaine écriture. Transparence et flou sont montrés grisés à l'expert : aucune surface n'est translucide (`docs/design/effets.md`).
- **Bureau et lanceur** : heure dans le panneau, touche Silex qui ouvre le lanceur.
- **À propos** : Jaspe à sa version, puis les lignes que la plateforme donne (`Services::about`, couples libellé et valeur, par exemple chaque brique de Silex à sa version) ; un bouton ouvre « Matériel ».
- **Recherche** : le champ cherche dans les libellés, les mots-clés et les choix, sans majuscules ni accents (`Store::search`, plus les réglages sans clé comme le fond d'écran) ; la liste montre alors les réglages trouvés, et Entrée ou un clic mène au panneau, focus sur le réglage. Ctrl+F revient au champ, Échap l'efface.
- **Ce que la ligne d'état dit** : rien quand les réglages sont gardés sur disque ; « gardés en mémoire seulement : aucun volume persistant, ils seront perdus à l'arrêt » ; « le volume a refusé de les garder » ; le refus d'une écriture.
- **Clavier** : Tab et Maj+Tab parcourent barre latérale et panneau ; flèches dans la liste ; Entrée sur une catégorie mène à son premier réglage ; Espace bascule un interrupteur ; les flèches changent le choix d'une liste. Le focus est l'anneau de la charte.
- **Identité** : Réglages vit dans le processus du bureau et parle au magasin sous l'identité du bureau (`bureau`), qui a le droit d'écrire ses propres clés. Une application d'un autre processus aura sa propre identité, donnée par sa poignée.

## 9. Le réseau (`jaspe-reseau`, 0.65.0)

Crate `no_std` + `alloc`, sans `unsafe` ni dépendance. L'interface voit le réseau par le trait `Network` :

- `status()` : `Status { phase, wifi, ssid, address, prompt, failure }` ; `Phase` : `Disconnected`, `Connecting`, `AwaitingPassphrase`, `Connected` ; `Prompt` : `Missing` ou `Rejected` (la phrase donnée a été refusée) ; `Failure` : `Association`, `Authentication`, `Addressing` ; `Address` s'écrit `192.168.1.42/24` ;
- `networks(out)` : `Visible { ssid, signal_dbm, security, known }`, du plus fort au plus faible, 64 au plus ; `Security` : ouvert, WEP, WPA2, WPA3, entreprise (seuls ouvert et WPA2 se rejoignent, comme Tourmaline) ; `Strength` traduit le signal (fort au-dessus de −55 dBm, moyen jusqu'à −70, faible en dessous) ;
- `scan()`, `connect(ssid)`, `passphrase(ssid, phrase, retenir)`, `disconnect()`, `forget(ssid)` ; refus `Error::{Unavailable, Refused, BadPassphrase, Unknown, Malformed}`. Une phrase a de 8 à 63 caractères ASCII imprimables, ou 64 chiffres hexadécimaux.

**Protocole** (`wire`) entre le service `reseau` et le bureau : une demande, une réponse, 256 octets au plus chacune ; codes 1 à 7 (`Status`, `Networks { from }` par pages, `Scan`, `Connect`, `Passphrase`, `Disconnect`, `Forget`) ; réponse `OK` (0) suivie du corps, ou un octet de refus. Le détail est en tête de `crates/jaspe-reseau/src/wire.rs`. Côté service, `serve(réseau, demande, réponse)` fait tout le décodage ; côté bureau, `Client::new(lien)` parle sur un `Link` (un appel d'octets).

**La phrase secrète** ne fait que passer : elle est tapée dans un `SecretField` (un point par caractère, hors de la table des textes de l'interface, donc ni dans l'arbre sémantique, ni dans le presse-papiers, ni dans un journal), rendue par `SecretField::take` qui vide le champ, envoyée, puis mise à zéro dans les tampons du champ, de Réglages et du client. Les formes de débogage de `SecretField` et de `Request::Passphrase` ne la montrent pas, ni sa longueur.

**Le panneau** : la ligne d'état (« Connecté à « Maison » — adresse 192.168.1.42/24. », « Phrase secrète refusée par « Maison » : saisissez-la de nouveau. »…), les réseaux visibles (signal, sécurité, « retenu », « connecté », « pas encore pris en charge »), les boutons Se connecter, Se déconnecter, Oublier, Actualiser. Quand une phrase est attendue, le champ masqué, la case « Retenir ce réseau » (cochée) et Valider apparaissent, et le focus va au champ ; Entrée valide. L'état est relu à chaque tour du bureau (`App::tick`, appelé par `Client::poll`) : le panneau suit la connexion sans qu'on touche à rien.

**Faux réseau** (`fake::SimNetwork`) : « Maison » (WPA2, −48 dBm, phrase `pierre-de-silex`), « Café du coin » (ouvert), « Voisins » (WPA3, refusé). Une connexion passe par `Connecting` le temps d'une lecture de l'état. Une phrase fausse laisse `AwaitingPassphrase` avec `Prompt::Rejected`.

**Dans Silex** : pas encore branché. Le service `reseau` de l'assemblage doit servir ce protocole sur Tourmaline, et le bureau a déjà les huit capacités qu'un service de Basalte peut avoir.
