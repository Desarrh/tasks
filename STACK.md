# Tasks — stack technique

Refaire Microsoft To Do en Rust, plus rapide, local, avec des QoL. Dépôt public : https://github.com/Desarrh/tasks (nom d'origine : Tâches).

## 1. But et direction

- **Problème** : To Do est lent à ouvrir, lié à un compte Microsoft, et n'a ni habitudes, ni paliers, ni pomodoro.
- **Objectifs** : fenêtre utilisable en moins de 300 ms, frappe et recherche en moins d'une image, CPU ~0 % au repos ; tout au clavier ; données locales seulement.
- **Non-objectifs** : compte, synchro, import To Do, partage de listes, pièces jointes.

## 2. Stack

| Domaine | Choix |
|---|---|
| Langage | Rust, édition 2024 |
| Interface | egui 0.37 + winit 0.30, rendu CPU (`softbuffer` + `hdrshot-egui-backend`), comme Mémoire et l'Explorateur |
| Socle | `socle` v0.8.1 (feature `habillage` : thème Sombre / Clair / Comme Windows, fond d'image, verre réglable jusqu'à 0 %, flou du verre réglable jusqu'à net, jamais de contour ni de halo autour du texte, identité `TACHES` ; fenêtres posées par-dessus — Ctrl+K, aide, réglages — toujours opaques : `Palette::popup`) : `i18n` (français / anglais), `ui` (thème, icônes, palette Ctrl+K, aide F1, toasts, champ de recherche, modale), `fuzzy`, `keys`, `settings` (lecture tolérante), `paths::write_atomic`, `crash`, `instance`, `testmode` |
| Dates | `chrono` (heure locale, sérialisation ISO) |
| Sons | synthèse maison en WAV mémoire, `PlaySoundW` (`SND_MEMORY` + `SND_ASYNC`) |
| Windows | `windows-sys` 0.61 : zone de notification (`Shell_NotifyIconW`, notifications `NIF_INFO`), registre `Run`, `PlaySoundW` |

## 3. Architecture

| Fichier | Rôle |
|---|---|
| `src/main.rs` | boucle winit, rendu CPU, instance unique, zone de notification, réveils programmés (`about_to_wait` → `App::tick`) |
| `src/app.rs` | interface : barre latérale, liste, détail, suggestions, réglages, palette, clavier ; pomodoro ; enregistrement différé |
| `src/model.rs` | données et règles sans interface : listes, tâches, compteurs, remise à zéro, Ma journée, suggestions, rappels, ordre |
| `src/recur.rs` | tâches récurrentes : la règle (`Recur`, `Kind`), l'occurrence suivante (`next_after`, `first_from`), le texte (`describe`) ; dates seules, sans interface |
| `src/nlp.rs` | saisie naturelle en français, et en anglais quand l'interface est en anglais (`parse` pour un titre, strict ; `parse_champ` et `parse_when` pour un champ, souples), sans regex |
| `lang/en.txt` | table anglaise (clé = texte français) |
| `src/fichier.rs` | lecture du fichier de tâches : absent, occupé, abîmé ; copies de secours et retour à une sauvegarde |
| `src/export.rs` | sauvegardes tournantes (`ecrire`, 14 jours) et export Markdown / CSV / texte |
| `src/cli.rs` | ligne de commande sans fenêtre (§7) |
| `src/historique.rs` | annuler / refaire à plusieurs niveaux, par comparaison d'états |
| `src/liens.rs` | adresses web dans les titres et les notes (http, https, www seulement) |
| `src/petite.rs` | petites fenêtres : saisie rapide, rappels |
| `src/sound.rs` | sons synthétisés (ding, palier montant, final, pomodoro) ; `MUTE` en mode test |
| `src/app/dessin.rs` | dessin « registre » : rail, échéancier groupé par échéance, détail, Pomodoro, suggestions, réglages (Général / Apparence / Widget) |
| `src/widget.rs` | widget flottant du pomodoro (fenêtre Win32 à part, thread à part) |
| `src/tray.rs` | icône, menu, info-bulle (mini-minuteur), notification discrète, démarrage avec Windows |

**Flux** : le dessin collecte des `Act`, appliquées après l'image. `tick()` tourne même fenêtre cachée : rappels, phases du pomodoro, passage à minuit (Ma journée et compteurs), enregistrement. La boucle dort jusqu'au prochain évènement utile (rappel, minuit, seconde du pomodoro, écriture), sans sondage.

**Données** : un seul fichier `%APPDATA%\Tasks\taches.json` (`TACHES_DIR` pour les essais), écrit sans mise en page après 400 ms de calme (3 s au plus), préparé et écrit sur un thread, en écriture atomique ; écriture immédiate à la fermeture et à l'arrêt de Windows (socle 0.8.0 : `copper::ecouter` demande la même fermeture, Windows attend 4,5 s au plus). Une écriture refusée est dite, puis réessayée toutes les 30 s.

**Lecture (v0.13.0, `src/fichier.rs`)** : trois cas distincts. Absent : première utilisation. Occupé (verrouillé, dossier absent) : l'appli attend et réessaie, sans rien écrire. Abîmé : rien n'est écrit tant que l'utilisateur n'a pas choisi (une sauvegarde, ou une liste vide) ; le fichier d'origine est d'abord copié en `.AAAA-MM-JJ-HHMMSS.bad`. Une valeur inconnue (fichier d'une version plus récente) ne coûte qu'elle-même. En ligne de commande : erreur et code 2, jamais une liste vide.

**Sauvegardes (v0.11.0)** : `export::ecrire` copie l'ancien contenu en `sauvegardes\taches-AAAA-MM-JJ.json` avant la première écriture du jour (fenêtre et ligne de commande), garde les 14 plus récentes, ignore un fichier abîmé.

**Restaurer (v0.14.0)** : Ctrl+K « Restaurer une sauvegarde… » reprend tâches, listes et corbeille, pas les réglages ; Ctrl+Z revient en arrière, et l'état d'avant reste dans `sauvegardes\avant-restauration.json`.

**Corbeille (v0.11.0)** : `Data.corbeille` (`Jetee` : une tâche, ou une liste et ses tâches), vidée après 30 jours par `roll`.

**Annulation** : `Historique` garde une copie des tâches ; après chaque action (`App::noter`, en fin d'image et au début de `tick`), les tâches qui diffèrent deviennent un pas (100 au plus, une frappe continue = un pas). Toute nouvelle action est donc annulable sans code de plus. Minuit et les rappels notifiés sont absorbés, pas annulables ; le temps de pomodoro survit à une annulation. Rien n'est gardé après la fermeture.

**Saisie (v0.13.0)** : un mot ordinaire (« matin », « annuel », « 24/7 ») n'est une consigne que si ses voisins le confirment ; une deuxième date reste dans le titre ; les mots de liaison partent avec la date. `src/phrases.txt` : 200 phrases de tous les jours, toutes vérifiées par `phrases_de_tous_les_jours` (0.12.0 : 60 justes sur les 152 premières).

**Liste (v0.14.0)** : `App::affiche` garde l'ordre affiché et les comptes du rail, recalculés par `ranger` seulement quand `generation`, le jour, la vue ou la recherche changent (ou quand une tâche cochée descend). Toute modification de `data` doit donc passer par `touch()`. Seules les lignes visibles sont dessinées ; les autres ne prennent que leur place.

**Mémoire (v0.14.0)** : fenêtre cachée, `Runner::liberer` rend la surface et les images du rendu ; les polices de Windows sont projetées (`projeter`), donc partagées et non comptées dans l'appli.

**Plusieurs tâches** : `App::choix` (vide s'il n'y en a qu'une), `Act::Tous(Geste, id)` applique un geste à tout le choix si `id` en fait partie ; un seul Ctrl+Z l'annule.

**Heures** : « matin », « soir », rappel sans heure : `Settings.heure_*`, donnés à `nlp` par `regler_heures` (au démarrage, aux réglages, et par `fichier::langue` en ligne de commande).

**Report** : `Task.avant_report` garde l'échéance et le rappel d'origine d'une série, qui repart de là. Un rappel garde son écart en jours avec l'échéance (« la veille à 20 h »).

**Date de début** : `Task.debut`, « à partir du 3 janvier » / `starting Jan 3`. `Task::masquee` l'écarte des vues, comptes, suggestions et de `--lister` (sauf Ma journée si on l'y a mise, recherche, section « Masquées »). Dans une série, l'écart avec l'échéance est gardé.

**Petites fenêtres** (`petite.rs`) : créées à la demande (contexte egui et rendu CPU à elles), détruites à la fermeture, donc rien au repos. `Runner::petites` les ouvre et les ferme selon `saisie_ouverte` et `Data.rappels`. Saisie rapide : raccourci `saisie_touche` (Ctrl+Alt+N) pris par la fenêtre de l'icône, au tiers haut de l'écran de la souris, se ferme à Entrée, Échap ou perte du focus. Rappels : en haut à droite de l'écran principal, `WS_EX_NOACTIVATE`, attendent la fin d'un plein écran (revu toutes les 20 s seulement s'il y en a), s'effacent si une appli passe en plein écran pendant qu'ils sont ouverts (revu toutes les 2 s), gardés dans `Data.rappels` jusqu'à une réponse, même après un redémarrage. La croix ne ferme que ceux qui sont montrés (5 au plus).

**Largeur (v0.12.0)**, en points à la taille du texte : sous 560 le rail ne vient qu'à la demande (bouton devant le titre, pleine largeur) ; si la liste aurait moins de 320 à côté du détail, le détail la remplace (clic ; les flèches restent dans la liste). Colonnes : Liste à partir de 680, Rappel 560, Échéance 440 ; en dessous, date, rappel et liste passent sous le titre. Le test `rien_ne_se_chevauche` dessine toutes les vues de 340 à 1300 et refuse tout texte superposé ou hors de la fenêtre.

**Absence (v0.12.0)** : pendant un travail, session verrouillée (`WM_WTSSESSION_CHANGE`), veille, ou 5 min sans souris ni clavier (`GetLastInputInfo`, lu à la seconde du minuteur) : minuteur figé à son état du départ. Au retour, « Absent N min » dans le panneau des rappels : Garder (compté) ou Jeter. Moins d'une minute : reprise sans question. × ou Reprendre : jeté.

## 4. Direction artistique (v0.4.0, maquette A « registre »)

Reprise trait pour trait de `socle/examples/maquettes_taches.rs` (`taches_registre`, rendue au zoom 1,25 : 1 pt = 1,25 px sur les PNG) : rail 212 pt (recherche 30 pt arrondie 6, vues espacées de 32, listes de 30, bloc pomodoro en bas sans anneau), échéancier (titre Segoe UI Black 30, saisie arrondie 6, colonnes Tâche / Liste à −262 / Échéance à −150 / Rappel à −34 du bord, lignes de 29 pt, groupes En retard / Aujourd'hui / Demain / Cette semaine / Plus tard / Sans date), détail 330 pt (propriétés en tableau clé / valeur, lignes de 42 ; depuis la 0.13.0 seulement celles qui sont remplies, une ligne « + » pour les autres, le Pomodoro jamais proposé), barre d'état 26 pt. Un accent (celui de l'identité, `#FF8A65` / `#B4471F`) + neutres, gras pour les en-têtes. Sans cartes ; séparateurs fins. Textes courts : icônes + infobulles dans la barre d'état et le détail (menus ▾ pour les choix rapides), pas de lignes d'aide.

Fond uni par défaut (comme la maquette) ; une image se choisit dans Réglages → Apparence (ou Ctrl+K) : toute la fenêtre devient une seule surface de verre, opacité réglable jusqu'à 0 %. Coche dorée (`#F2B84B`) pour l'éclat seulement. Curseur de saisie fixe : aucun réveil au repos.

**Widget du pomodoro** (le bloc « Maintenant » de la maquette B) : 440 pt de large, arrondi 14, fond à l'opacité choisie (70 % par défaut, jusqu'à 0 %). Fenêtre `WS_EX_LAYERED | TRANSPARENT | NOACTIVATE | TOOLWINDOW | TOPMOST` peinte par `UpdateLayeredWindow` (alpha par pixel, rendu egui CPU dans un 2e contexte qui partage les polices) sur son propre thread. Superposition constante : la prochaine tâche de Ma journée et « Terminer » (380 × 76) ; le bloc à minuteur seulement pendant un pomodoro ou pour la tâche choisie pour lui (v0.12.0). Quand il change de taille, il reste collé au bord d'écran le plus proche. Aucun halo autour du texte depuis la 0.12.0 : à 0 % de fond, la lisibilité dépend de ce qu'il y a derrière. Caché seulement par le raccourci, en plein écran, ou s'il n'y a aucune tâche. Coin bas droit de l'écran principal par défaut. Hors pomodoro, aucun réveil : 0 ms de CPU sur 30 s (10 M cycles), RAM privée 22 Mo.
- Afficher / masquer : Ctrl+Alt+T (réglable) ; masqué tout seul quand une appli est en plein écran (`SHQueryUserNotificationState`, ou fenêtre de premier plan qui couvre son écran sans être agrandie ; revu à chaque changement de premier plan, à chaque mise à jour, et toutes les 2 s tant que le widget est actif, pour une vidéo en F11).
- Déplacer, cliquer ses boutons : Ctrl+Alt+W (réglable, ou Ctrl+K « Widget : déplacer, cliquer ») : la souris ne le traverse plus (liseré d'accent), on le glisse n'importe où hors des boutons, on clique Pause / Passer / Étape faite ; il redevient traversant 1,5 s après que la souris est sortie (8 s si elle n'y vient pas). Jamais de focus. Position gardée.

## 5. Conventions

- Commentaires en français ; chaque texte visible passe par `tr!` (anglais dans `lang/en.txt`, vérifié par le test `anglais_complet`) ; erreurs d'écriture remontées en toast rouge.
- Ma journée = `my_day == aujourd'hui` : elle se vide d'elle-même à minuit.
- Compteur : `target > 0` ; `period` = début du jour ou de la semaine (lundi) ; au changement de période, `count = 0` et la tâche redevient à faire.
- Une tâche terminée reste à sa place 5 s (`UNDO_SECS`) avec « Annuler ».
- **Règle n° 0** : en mode test (`SOCLE_TEST=1` / `--test-hors-ecran`), fenêtre invisible, `sound::MUTE`, pas d'icône de notification donc aucune notification, pas d'écriture dans le registre. `TACHES_CAPTURE=x.png` capture la fenêtre invisible (PrintWindow) puis quitte ; `TACHES_ESSAI=detail|suggestions|planifie` prépare un état.
- `TACHES_ESSAI=masquees|corbeille|repeter|saisie|rappels` ; `TACHES_CAPTURE_PETITE=x.png` capture la petite fenêtre (saisie ou rappels) au lieu de la principale ; `TACHES_INSTANCE=TasksEssai…` : instance unique d'essai, pour la ligne de commande.
- `TACHES_ESSAI=registre|widget` (état des captures, `TACHES_PALETTE=1` ouvre en plus la palette Ctrl+K), `TACHES_ECHELLE=1.25` (1280 × 800 pt au zoom des maquettes), `TACHES_WIDGET_CAPTURE=x.png` (+ `TACHES_WIDGET_FOND`, `TACHES_WIDGET_OPACITE`) rend le widget sans fenêtre sur une image ; `TACHES_WIDGET=1` crée le vrai widget hors de l'écran (sans raccourcis globaux). Données de capture : `test-data/registre/gen.py`.
- Captures sans aucune fenêtre (à préférer : même invisible, une fenêtre peut gêner un jeu en plein écran) : `TACHES_CAPTURES=<dossier> TACHES_DONNEES=<taches.json> cargo test -- --ignored captures_en_memoire`.
- Git : auteur `Desarrh`.

## 6. Fonctionnalités

Testé par `cargo test` (105 tests : saisie naturelle FR/EN, récurrences (tableau de dates et de phrases), sons, règles du modèle, pomodoro, annulation, rendu complet sans fenêtre de 300 tâches dans toutes les vues). Vérifié par capture invisible : Ma journée, détail avec étapes une à une et aperçu de saisie, suggestions, Planifié.

Mesures (i9-9900K, release) :
- exe 6,6 Mo ;
- lancement jusqu'à 8 images dessinées et capturées : 360 ms ;
- RAM privée au repos 18,5 Mo (working set 33 Mo) ;
- CPU au repos : 0 ms sur 10 s ;
- saisie naturelle : 2,7 µs par appel ; génération d'un son : 0,1 à 1,1 ms.

**v0.4.0 (même méthode, test-data/taches.json, 3 essais, médiane)** : démarrage 105 ms (167 ms en 0.3.1) ; CPU au repos 0 ms sur 20 s (0) ; RAM privée 18,9 Mo (17,7 Mo) ; exe 9,99 Mo (7,13 Mo : décodage d'images du fond). Widget affiché (vraie fenêtre hors écran) : minuteur en pause 8 M cycles sur 20 s, RAM 23,8 Mo ; minuteur en marche 470 M cycles sur 20 s (≈ 16 ms de CPU, une image par seconde, fenêtre de test principale comprise), RAM 25,8 Mo.

**v0.5.0 (socle v0.3.0)** : police, taille du texte, densité, coins, profil Nuit, thèmes (onglet Apparence sur deux colonnes, Ctrl+K). Liste, rail, colonnes et volets suivent taille du texte (≥ 1) et densité ; rayons × coins / 14 (`cr`). Le widget suit la taille du texte (positions × échelle, polices remises à l'échelle dans son contexte seulement quand elle change) et les coins. Raccourcis du widget saisis avec l'éditeur du socle (conflits signalés). Sans personnalisation, capture identique pixel pour pixel à la 0.4.4. Mesures (6 essais alternés, machine chargée) : démarrage 300 ms contre 320 ms (0.4.4) ; CPU au repos 0 ms / 20 s ; RAM 19,9 Mo (inchangée) ; exe 10,4 Mo (+0,26 Mo).

**Pomodoro (v0.2.0)** : onglet dédié (Ctrl+0) avec le temps restant en grand dans un anneau qui se remplit (accent pour le travail, vert doux pour les pauses), phase et rang (« Travail 2/4 »), Démarrer / Pause / Reprendre (Espace), Passer, Réinitialiser. Un seul minuteur pour l'onglet, la barre de titre, la barre latérale et l'info-bulle de l'icône. Sans tâche, c'est une session libre (`free_spent`, compté à part) ; le sélecteur, ou un glisser d'une tâche sur « Pomodoro », l'attache à une tâche (`spent`). Le travail entamé est compté quand on passe ou réinitialise. L'anneau se redessine à 30 i/s seulement quand le minuteur tourne et que l'onglet est affiché ; en pause, aucun réveil.

**Anglais (v0.3.0)** : toute l'interface, le menu de l'icône et les notifications. Langue suivie de Windows, réglable (réglages ou Ctrl+K). La liste par défaut s'affiche « Tasks » sans être renommée dans les données. En anglais, la saisie comprend aussi `tomorrow`, `next week`, `Dec 3`, `6pm`, `8 times`… et lit les dates chiffrées mois/jour.

**Tâches récurrentes (v0.9.0)** : `Task.repeat` (règle) et `Task.spawned` (l'occurrence suivante). Règles : tous les N jours, jours de la semaine toutes les N semaines (jours ouvrés = lundi à vendredi), le N du mois (31 = dernier jour des mois courts, -1 = dernier jour), n-ième jour de semaine du mois (« premier lundi », « dernier vendredi »), chaque année (29 février → 28 les années ordinaires), fin facultative `until`. Une règle est fixée sur la date de la première occurrence (« chaque semaine » = « chaque mercredi ») pour ne pas dériver.
- Cocher une occurrence crée la suivante : première date de la règle après l'échéance **et** après aujourd'hui, donc une seule tâche en retard après des vacances. Étapes décochées, compteur et temps à zéro, rappel à la même heure. Décocher (annuler, Ctrl+Z) retire la suivante si elle est intacte (ni modifiée ni terminée) ; sinon l'ancienne sort de la série. Les occurrences terminées d'une série sont effacées après 30 jours.
- L'occurrence du jour entre dans Ma journée une fois par jour (`repeat_day`) : la retirer à la main tient.
- Les compteurs (`target`, `reset`) restent indépendants ; une tâche à compteur récurrente crée la suivante quand le compteur est plein.
- « 3 jours après avoir coché » (`Recur.apres`, v0.11.0) : l'intervalle part du jour de la coche ; jamais fixé sur une date. `sauter` avance à la prochaine occurrence sans trace, `pause` à la première à partir d'une date (ligne de commande).
- Saisie : `nlp.rs`, en français toujours et en anglais quand l'interface est en anglais. Réglage à la souris : ligne « Répéter » du panneau (saisie, préréglages, réglage fin).
- Données : `version` 2. Un fichier de version 1 est copié tel quel en `taches.json.v1.bak` avant la première réécriture (fenêtre ou ligne de commande) ; les champs ajoutés ont des valeurs par défaut, rien n'est perdu.
- `--comprendre` et `--lister` : clé ajoutée `"repetition"` (texte lisible dans la langue de l'appli, ou `null`) ; le reste du contrat v1 est inchangé.

## 7. Intégrations

- **Commandes sans fenêtre** (`src/cli.rs`, marqueur `TachesCli` = `ajouter comprendre lister cocher`), pour le Lanceur ; aucune n'ouvre ni ne ramène de fenêtre :
  - `--comprendre "<texte>" --json` → `{"v":1,"titre","liste","echeance","important","compteur"}`, parseur seul (~15 ms processus compris) ;
  - `--lister [ma-journee|tout] --json [--chercher "<texte>"] [--max 20]` → `{"v":1,"taches":[{"id","titre","liste","echeance","important","compteur":"3/8"|null}]}`, tâches non terminées, Ma journée puis importantes d'abord, lecture seule du fichier ;
  - `--ajouter "<texte>"` et `--cocher <id>` (coche ou +1, avec le ding) : transmis à l'instance qui tourne, sinon écrits directement ; code 0, sinon 2 (titre vide, id inconnu ou déjà terminée).
  - `echeance` : `"AAAA-MM-JJ HH:MM"` s'il y a une heure (rappel le jour de l'échéance), `"AAAA-MM-JJ"` pour une date seule, sinon `null`. `--lister` lit le fichier : une modification faite dans la fenêtre y arrive en 0,4 à 3 s.
- **Commandes pour scripts et assistants (v0.11.0)**, mode d'emploi dans `docs/assistants.md`, liste dans `docs/aide-fr.txt` (`--aide`) : lecture (`--montrer`, `--listes`, `--corbeille`, `--exporter`, filtres de `--lister`) directement dans le fichier ; modifications par `cli::executer`, le même code en direct et dans l'instance qui tourne, sans effet en cas d'erreur. Avec `--json` (et toujours pour les nouvelles commandes), l'appel transmet `--reponse <pid>` : l'instance applique, enregistre, puis écrit `%TEMP%\Tasks-reponse-<pid>.json` que l'appelant lit et efface (10 s au plus). Le contrat v1 ne fait que gagner des clés (`rappel`, `ma_journee`, `total`).
- **Mode Dodo** (v0.2.2) : palette Ctrl+K « Dodo : fin de journée » et menu de l'icône. Arrête le pomodoro et lance `Penombre.exe --niveau nuit` sans attendre. Pénombre cherché par `socle::voisines` (ou `TACHES_PENOMBRE`) ; absent : la commande est grisée et l'entrée du menu n'apparaît pas. En mode test, jamais le vrai Pénombre.
- `--demarrage` : démarrage caché dans la zone de notification (valeur `Run` écrite par l'exe).

## 8. Limites connues

- Non vérifié à la main (pas d'entrées simulées en test) : glisser-déposer, sons réels, notification Windows, menu de l'icône, démarrage avec Windows.
- Heures locales naïves : un changement d'heure peut décaler un rappel d'une heure.
- Tri manuel, ou par date dans Planifié.
- Le mode « Ne pas déranger » de Windows n'est pas lisible par une appli : le panneau des rappels ne le suit pas (il suit le plein écran).

- Récurrence : annuler une coche garde l'occurrence suivante si elle a été modifiée ou terminée (l'ancienne sort alors de la série) ; heures locales sans fuseau, un changement d'heure ne déplace aucune date.

**Mise à jour intégrée (v0.10.0, socle v0.7.0)** : `socle::ui::maj::MiseAJour` (`App.maj`) : recherche quotidienne par `curl.exe`, bloc en haut des onglets Général et Apparence, pastille dans la barre d'état (visible quelle que soit la vue), bandeau d'avancement au-dessus de la barre d'état, entrée « Mettre à jour (vX.Y.Z) » dans le menu de l'icône (`tray::set_maj`). Fenêtre cachée : `Runner::maj_en_cache` appelle `maj_debut` au plus une fois par heure (réveil programmé) et à chaque réponse. `main` : `rollback_on_panic`, `cleanup_old`, `startup` (avant la boucle d'évènements), `confirm_started` après la première image, ou 4 s après le démarrage si la fenêtre est restée cachée (`--demarrage`), puis `accorder_copies(Tasks.exe, Taches.exe)`. `copper::ecouter` → `UserEvent::Quitter` → `quit` (pomodoro compté, tâches écrites) ; `Occupe` tenu pendant qu'un pomodoro tourne. Fond « Windows » : `hab.suivre` redessine le fond avant le déplacement (moteur de rendu partagé `Rc<RefCell<…>>`). Essai d'une vraie mise à jour : `cargo test -- --ignored essai_maj_reelle --nocapture` (après publication ; `TACHES_SHA` = empreinte de l'exe publié).

**Rappels et veille (v0.11.0)** : les attentes de Windows ne comptent pas le temps de veille. La fenêtre de l'icône reçoit `WM_POWERBROADCAST` (reprise) et `WM_TIMECHANGE`, et réveille la boucle : un rappel échu pendant la veille arrive au retour. Un rappel échu avant que l'icône existe attend qu'elle soit là.

**Thème partagé (v0.10.3, socle v0.7.2)** : `hab.debut` adopte le thème partagé ou importé ; fenêtre cachée, `Runner::maj_en_cache` l'appelle (`App::habillage_cache`) à chaque réveil, après une image à vide qui donne ses polices à egui (ses textures sont gardées pour la première vraie image). Le widget prend palette, accent, police, coins et taille du texte de `hab` (jamais de la dernière image). Le vieux réglage `sombre` n'est plus converti par-dessus un thème reçu (`partage_vu`).

**Exe à livrer** : compiler avec `RUSTFLAGS='--remap-path-prefix=C:\Users\<nom>\.cargo=cargo --remap-path-prefix=C:\Users\<nom>=~ --remap-path-prefix=J:\Personnel\Dev\Copper=copper'`, sinon Rust y laisse le nom d'utilisateur Windows (688 fois jusqu'à la 0.13.0) ; vérifier avec `grep -a -o -i 'Users.<nom>' Tasks.exe | wc -l`.

**Publication** : joindre `SHA256SUMS` (écrit par `..\outils\sommes.ps1 Tasks.exe Taches.exe <zip>`) à la même commande `gh release create` que l'exe, sa copie `Taches.exe` et le zip ; les noms ne changent pas (les anciennes versions passent par l'API et `digest`). Essai de la vraie mise à jour : `cargo test -- --ignored essai_maj_reelle` avec `HTTPS_PROXY` et `python ..\outils\github-sans-api.py <port>`.

## 9. Pistes QoL (à valider)

2. Statistiques d'habitudes (séries, calendrier) pour les compteurs, et pour Bilan.
