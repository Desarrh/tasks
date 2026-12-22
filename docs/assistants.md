# Tasks pour scripts et assistants / for scripts and AI assistants

[English below](#english)

## Français

`Tasks.exe` se pilote en ligne de commande, sans ouvrir de fenêtre, que l'appli tourne ou non. Si elle tourne, c'est elle qui applique la commande : la fenêtre se met à jour tout de suite.

Lister d'abord, agir ensuite avec l'`id` :

```powershell
[Console]::OutputEncoding = [Text.Encoding]::UTF8   # accents, une fois par session
$r = .\Tasks.exe --lister retard --json | ConvertFrom-Json
.\Tasks.exe --reporter $r.taches[0].id "lundi 9h" --json | Out-String
```

`Tasks.exe --aide` donne toutes les commandes ([la même liste ici](aide-fr.txt)).

**Règles pour un assistant**
1. Toujours passer `--json`. Réponse : `{"v":1,"ok":true,"tache":{…}}`, ou `{"v":1,"ok":false,"erreur":"…"}` avec le code de sortie 2. Une commande refusée n'a rien changé ; un fichier de tâches illisible donne aussi une erreur, jamais une liste vide.
2. Retrouver l'`id` par `--lister --chercher "…" --json` ; ne jamais l'inventer. `--lister` s'arrête à 20 tâches : `total` dit combien il y en a, `--max` en montre plus.
3. Donner les dates en `AAAA-MM-JJ` ou `"AAAA-MM-JJ HH:MM"`. Les mots (« lundi 9h ») sont compris aussi ; `--comprendre "…" --json` montre ce qui serait retenu (dont `debut`), sans rien ajouter.
4. Demander l'accord de l'utilisateur avant `--supprimer`. `--restaurer <id>` répare pendant 30 jours.
5. Sous PowerShell, garder `$r = …` ou `| …` derrière la commande : sans cela, PowerShell n'attend pas la fin.

**Une tâche en JSON** : `id`, `titre`, `liste`, `echeance`, `debut` (masquée jusqu'à ce jour), `rappel`, `repetition` (texte), `important`, `ma_journee`, `compteur` (`"3/8"`), `etapes` (`titre`, `faite`), `note`, `terminee`, `creee`. Une valeur absente vaut `null`.

**Répétitions comprises par `--repeter`** : `"tous les lundis"`, `"tous les jours ouvrés"`, `"le 15 du mois"`, `"chaque année"`, `"tous les 3 jours après avoir coché"` (compté depuis le jour où la tâche est cochée), `"jamais"`.

**Sauvegardes** : avant la première modification de chaque jour, le fichier de tâches est copié dans `%APPDATA%\Tasks\sauvegardes\taches-AAAA-MM-JJ.json` ; les 14 dernières copies sont gardées. Pour revenir en arrière : quitter Tasks, copier l'une d'elles à la place de `%APPDATA%\Tasks\taches.json`.

## English

`Tasks.exe` can be driven from the command line, without opening a window, whether or not the app is running. If it is running, it applies the command itself and its window updates at once.

List first, then act on the `id`:

```powershell
[Console]::OutputEncoding = [Text.Encoding]::UTF8   # accents, once per session
$r = .\Tasks.exe --lister retard --json | ConvertFrom-Json
.\Tasks.exe --reporter $r.taches[0].id "2027-01-18 09:00" --json | Out-String
```

`Tasks.exe --aide` prints every command ([same list here](aide-en.txt)). Command names and JSON keys are French in both languages; the list says what each one does.

**Rules for an assistant**
1. Always pass `--json`. Answer: `{"v":1,"ok":true,"tache":{…}}`, or `{"v":1,"ok":false,"erreur":"…"}` with exit code 2. A refused command changed nothing; an unreadable task file is an error too, never an empty list.
2. Find the `id` with `--lister --chercher "…" --json`; never make one up. `--lister` stops at 20 tasks: `total` tells how many there are, `--max` shows more.
3. Give dates as `YYYY-MM-DD` or `"YYYY-MM-DD HH:MM"`. Plain words work too (English ones when the app is set to English); `--comprendre "…" --json` shows how a text would be read (including `debut`, the start date), without adding anything.
4. Ask the user before `--supprimer` (delete). `--restaurer <id>` brings a task back for 30 days.
5. In PowerShell, keep `$r = …` or `| …` around the command: without it, PowerShell does not wait for the result.

**A task in JSON**: `id`, `titre` (title), `liste` (list), `echeance` (due date), `debut` (hidden until that day), `rappel` (reminder), `repetition` (text), `important`, `ma_journee` (in My Day), `compteur` (counter, `"3/8"`), `etapes` (steps: `titre`, `faite` = done), `note`, `terminee` (completed at), `creee` (created at). A missing value is `null`.

**Repeat rules for `--repeter`** (app set to English): `"every monday"`, `"every weekday"`, `"every 15th"`, `"every year"`, `"every 3 days after completion"` (counted from the day the task is checked), `"never"`.

**Backups**: before the first change of each day, the task file is copied to `%APPDATA%\Tasks\sauvegardes\taches-YYYY-MM-DD.json`; the last 14 copies are kept. To go back: quit Tasks, then copy one of them over `%APPDATA%\Tasks\taches.json`.
