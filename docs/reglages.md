# Réglages : le magasin et le service `reglagesd`

État : 0.63.0. Crate `jaspe-reglages` (`no_std` + `alloc`, sans `unsafe`, sans dépendance), testée sur l'hôte. Le processus `reglagesd` (appels de Basalte, fichier sur Ardoise) est dans l'assemblage (`os`) : il ne fait que relier un transport et un disque à la logique décrite ici.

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

Les clés du bureau sont dans `jaspe_reglages::silex` : `bureau.theme` (`sombre`, `clair`), `bureau.schema` (`galet`, `ardoise`, `geode`, `quartz`, `pyrite`, `onyx` — le schéma de couleurs porte l'accent), `bureau.echelle` (`auto`, `1`, `2`, `3`), `bureau.clavier` (`fr`, `us`), `bureau.horloge` (oui) et `bureau.touche-silex` (oui).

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
