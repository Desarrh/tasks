# Tasks pour scripts et assistants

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
