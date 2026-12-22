//! Commandes sans fenêtre pour le Lanceur (marqueur `TachesCli` de la ressource de version).
//! - `--comprendre "<texte>" --json` : parseur seul, sans charger les données ;
//! - `--lister [ma-journee|tout] --json [--chercher "<texte>"] [--max 20]` : lecture seule ;
//! - `--ajouter "<texte>"`, `--cocher <id>` : transmis à l'instance qui tourne, sinon écrits
//!   directement dans le fichier. Aucune fenêtre n'est ouverte ni ramenée ;
//! - le reste (scripts et assistants, mode d'emploi dans `docs/assistants.md`) passe par
//!   [`executer`], le même code dans l'instance qui tourne et en direct. L'instance répond dans
//!   `%TEMP%\Tasks-reponse-<pid>.json`, une fois le fichier de tâches enregistré.

use crate::export::{self, Format};
use crate::fichier::{self, charger};
use crate::model::{DATA_VERSION, DEFAULT_LIST, Data, Task};
use crate::{app, nlp, sound};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::{Value, json};
use socle::tr;
use std::path::{Path, PathBuf};

/// Commandes qui modifient la tâche dont le numéro suit.
const COMMANDES: [&str; 10] = ["--modifier", "--dater", "--reporter", "--supprimer", "--restaurer", "--decocher", "--cocher-etape", "--sauter", "--pause", "--cocher"];

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// « AAAA-MM-JJ HH:MM » quand il y a une heure (rappel le même jour), sinon « AAAA-MM-JJ ».
fn when(due: Option<NaiveDate>, remind: Option<NaiveDateTime>) -> Value {
    match (due, remind) {
        (d, Some(r)) if d.is_none_or(|d| d == r.date()) => json!(r.format("%Y-%m-%d %H:%M").to_string()),
        (Some(d), _) => json!(d.format("%Y-%m-%d").to_string()),
        _ => Value::Null,
    }
}

pub fn comprendre(text: &str, now: NaiveDateTime) -> String {
    let p = nlp::parse(text, now);
    let repetition = p.repeat.as_ref().map(|r| r.describe(p.due.unwrap_or(now.date())));
    json!({"v": 1, "titre": p.title, "liste": p.list, "echeance": when(p.due, p.remind), "debut": p.debut.map(|d| d.to_string()), "important": p.important, "compteur": p.target, "repetition": repetition}).to_string()
}

/// Ce que `--lister` montre.
#[derive(Default)]
pub struct Filtre<'a> {
    /// « ma-journee », « retard » ou « tout »
    pub vue: &'a str,
    pub texte: Option<&'a str>,
    pub liste: Option<u64>,
    /// les terminées au lieu des tâches en cours
    pub terminees: bool,
    /// seulement celles dont la date de début n'est pas arrivée (jamais montrées sinon)
    pub masquees: bool,
}

pub fn lister(d: &Data, f: &Filtre, max: usize, today: NaiveDate) -> String {
    let vue = |t: &Task| match f.vue {
        "ma-journee" => t.in_my_day(today),
        "retard" => t.due.is_some_and(|d| d < today),
        _ => true,
    };
    let mut open: Vec<&Task> = d.tasks.iter().filter(|t| t.is_done() == f.terminees && t.masquee(today) == f.masquees && vue(t) && f.liste.is_none_or(|l| t.list == l)).collect();
    let total = open.len();
    open.sort_by_key(|t| (!t.in_my_day(today), !t.important, -t.order));
    let picked: Vec<&Task> = match f.texte.map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => {
            let mut idx = socle::fuzzy::Index::new();
            for t in &open {
                idx.push(&format!("{} {}", t.title, t.note), if t.in_my_day(today) { 20 } else { 0 });
            }
            idx.search(q, max).into_iter().filter_map(|h| open.get(h.index).copied()).collect()
        }
        None => open.into_iter().take(max).collect(),
    };
    let taches: Vec<Value> = picked
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "titre": t.title,
                "liste": d.list_name(t.list),
                "echeance": when(t.due, t.remind),
                "important": t.important,
                "compteur": (t.target > 0).then(|| format!("{}/{}", t.count, t.target)),
                "repetition": t.repeat.as_ref().map(|r| r.describe(t.due.unwrap_or(today))),
                "rappel": t.remind.map(minute),
                "ma_journee": t.in_my_day(today),
            })
        })
        .collect();
    json!({"v": 1, "taches": taches, "total": total}).to_string()
}

fn minute(d: NaiveDateTime) -> String {
    d.format("%Y-%m-%d %H:%M").to_string()
}

/// Tout ce qu'on sait d'une tâche (`--montrer`, et la réponse des modifications).
fn fiche(d: &Data, t: &Task, today: NaiveDate) -> Value {
    json!({
        "id": t.id,
        "titre": t.title,
        "liste": d.list_name(t.list),
        "echeance": t.due.map(|d| d.to_string()),
        "debut": t.debut.map(|d| d.to_string()),
        "rappel": t.remind.map(minute),
        "repetition": t.repeat.as_ref().map(|r| r.describe(t.due.unwrap_or(today))),
        "important": t.important,
        "ma_journee": t.in_my_day(today),
        "compteur": (t.target > 0).then(|| format!("{}/{}", t.count, t.target)),
        "etapes": t.steps.iter().map(|s| json!({"titre": s.title, "faite": s.done})).collect::<Vec<_>>(),
        "note": t.note,
        "terminee": t.done_at.map(minute),
        "creee": minute(t.created),
    })
}

/// « 2027-01-15 », « 2027-01-15 09:30 », ou la saisie naturelle (« lundi 9h », « 10 min »).
fn date(s: &str, now: NaiveDateTime) -> Result<(NaiveDate, Option<NaiveTime>), String> {
    let s = s.trim();
    let (j, h) = s.split_once([' ', 'T']).unwrap_or((s, ""));
    if let Ok(d) = NaiveDate::parse_from_str(j, "%Y-%m-%d") {
        if h.is_empty() {
            return Ok((d, None));
        }
        return NaiveTime::parse_from_str(h, "%H:%M").or_else(|_| NaiveTime::parse_from_str(h, "%H:%M:%S")).map(|h| (d, Some(h))).map_err(|_| tr!("date non comprise : {s}", s = s));
    }
    nlp::parse_when(s, now).or_else(|| nlp::parse_when(&format!("dans {s}"), now)).ok_or_else(|| tr!("date non comprise : {s}", s = s))
}

fn rien(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "" | "-" | "aucun" | "aucune" | "jamais" | "none" | "never")
}

fn oui_non(s: &str) -> Result<bool, String> {
    match s.trim().to_lowercase().as_str() {
        "oui" | "yes" | "true" | "1" => Ok(true),
        "non" | "no" | "false" | "0" => Ok(false),
        _ => Err(tr!("oui ou non attendu : {s}", s = s)),
    }
}

/// Une commande de modification est-elle présente ?
pub fn modifie(args: &[String]) -> bool {
    args.iter().any(|a| COMMANDES.contains(&a.as_str()) || a == "--ajouter")
}

/// Applique une commande de modification. Rend la tâche obtenue ; une erreur ne change rien.
pub fn executer(d: &mut Data, args: &[String], now: NaiveDateTime) -> Result<Value, String> {
    let avant = d.clone();
    let r = appliquer(d, args, now);
    if r.is_err() {
        *d = avant;
    }
    r
}

fn appliquer(d: &mut Data, args: &[String], now: NaiveDateTime) -> Result<Value, String> {
    let today = now.date();
    if let Some(texte) = arg(args, "--ajouter") {
        let id = d.add_text(texte, DEFAULT_LIST, now).ok_or_else(|| tr!("titre vide").to_string())?;
        modifier(d, id, args, now)?;
        return Ok(d.get(id).map_or(Value::Null, |t| fiche(d, t, today)));
    }
    let i = args.iter().position(|a| COMMANDES.contains(&a.as_str())).ok_or_else(|| tr!("commande inconnue").to_string())?;
    let commande = args[i].as_str();
    let brut = args.get(i + 1).map_or("", String::as_str);
    let id: u64 = brut.parse().map_err(|_| tr!("numéro de tâche attendu : {s}", s = brut))?;
    // ce qui suit le numéro : « --reporter 12 demain »
    let suite = args.get(i + 2).filter(|a| !a.starts_with("--")).map(String::as_str);
    let attendue = || tr!("date attendue").to_string();
    let quand = || date(suite.ok_or_else(attendue)?, now);
    if commande == "--restaurer" {
        if !d.restaurer(id) {
            return Err(tr!("pas dans la corbeille : {id}", id = id));
        }
        return Ok(match (d.get(id), d.list(id)) {
            (Some(t), _) => fiche(d, t, today),
            (_, Some(l)) => json!({"id": l.id, "liste": l.name}),
            _ => Value::Null,
        });
    }
    let t = d.get(id).ok_or_else(|| tr!("tâche introuvable : {id}", id = id))?;
    let faite = t.is_done();
    let finie = || tr!("tâche déjà terminée : {id}", id = id);
    match commande {
        "--modifier" => modifier(d, id, args, now)?,
        "--dater" => echeance(d, id, suite.ok_or_else(attendue)?, now)?,
        "--reporter" => {
            let (j, h) = quand()?;
            d.reporter(id, j, h, now);
        }
        "--supprimer" => {
            let f = fiche(d, t, today);
            d.remove_task(id, now);
            return Ok(f);
        }
        "--cocher" if faite => return Err(finie()),
        "--decocher" if !faite => return Err(tr!("tâche pas encore terminée : {id}", id = id)),
        "--cocher" | "--decocher" => {
            d.toggle(id, now);
        }
        "--cocher-etape" => {
            let n = suite.and_then(|s| s.parse::<usize>().ok()).filter(|n| (1..=t.steps.len()).contains(n)).ok_or_else(|| tr!("étape introuvable").to_string())?;
            if t.steps[n - 1].done {
                return Err(tr!("étape déjà faite").into());
            }
            d.toggle_step(id, n - 1, now);
        }
        // --sauter, --pause
        _ => {
            if faite {
                return Err(finie());
            }
            if t.repeat.is_none() {
                return Err(tr!("tâche sans répétition : {id}", id = id));
            }
            let r = if commande == "--sauter" { d.sauter(id, now) } else { d.pause(id, quand()?.0, now) };
            r.ok_or_else(|| tr!("plus d'occurrence avant la fin de la série").to_string())?;
        }
    }
    Ok(d.get(id).map_or(Value::Null, |t| fiche(d, t, today)))
}

fn echeance(d: &mut Data, id: u64, v: &str, now: NaiveDateTime) -> Result<(), String> {
    let quand = if rien(v) { None } else { Some(date(v, now)?) };
    let Some(t) = d.get_mut(id) else { return Ok(()) };
    t.dater(quand.map(|q| q.0));
    if let Some((j, Some(h))) = quand {
        t.rappeler(Some(j.and_time(h)));
    }
    t.touched = now;
    Ok(())
}

/// Les champs donnés en options (`--titre`, `--note`, `--echeance`…) ; les autres ne bougent pas.
fn modifier(d: &mut Data, id: u64, args: &[String], now: NaiveDateTime) -> Result<(), String> {
    const CHAMPS: [&str; 11] = ["--debut", "--titre", "--note", "--liste", "--echeance", "--rappel", "--repeter", "--important", "--ma-journee", "--compteur", "--etape"];
    let today = now.date();
    let mut it = args.iter().map(String::as_str);
    while let Some(champ) = it.next() {
        if champ == "--ajouter" {
            it.next(); // son texte peut ressembler à une option
            continue;
        }
        if !CHAMPS.contains(&champ) {
            continue;
        }
        let v = it.next().filter(|v| *v != "--json").ok_or_else(|| tr!("valeur attendue après {o}", o = champ))?;
        if v.trim().is_empty() && matches!(champ, "--titre" | "--liste" | "--etape") {
            return Err(tr!("valeur attendue après {o}", o = champ));
        }
        match champ {
            "--echeance" => echeance(d, id, v, now)?,
            "--liste" => {
                let l = d.list_by_name(v);
                if d.get(id).is_some_and(|t| t.list != l) {
                    d.move_to(id, l);
                }
            }
            "--repeter" if rien(v) => d.set_repeat(id, None, today),
            "--repeter" => {
                let r = nlp::parse_champ(v, now).repeat.ok_or_else(|| tr!("répétition non comprise : {s}", s = v))?;
                d.set_repeat(id, Some(r), today);
            }
            "--etape" => d.ajouter_etape(id, v, now),
            _ => {
                let Some(t) = d.get_mut(id) else { return Ok(()) };
                match champ {
                    "--titre" => t.title = v.trim().to_string(),
                    "--note" => t.note = v.to_string(),
                    "--debut" => t.debut = if rien(v) { None } else { Some(date(v, now)?.0) },
                    "--rappel" => {
                        let r = if rien(v) { None } else { Some(date(v, now)?) };
                        t.rappeler(r.map(|(j, h)| j.and_time(h.unwrap_or(app::nine()))));
                    }
                    "--important" => t.important = oui_non(v)?,
                    "--ma-journee" => t.my_day = oui_non(v)?.then_some(today),
                    _ => {
                        // --compteur
                        let n: u32 = if rien(v) { 0 } else { v.trim().parse().ok().filter(|n| *n <= 999).ok_or_else(|| tr!("nombre attendu : {s}", s = v))? };
                        (t.target, t.count) = (n, t.count.min(n));
                    }
                }
            }
        }
    }
    if let Some(t) = d.get_mut(id) {
        t.touched = now;
    }
    Ok(())
}

/// Réponse d'une commande, la même en direct et depuis l'instance qui tourne.
fn reponse(r: &Result<Value, String>) -> Value {
    match r {
        Ok(t) => json!({"v": 1, "ok": true, "tache": t}),
        Err(e) => json!({"v": 1, "ok": false, "erreur": e}),
    }
}

/// Où l'instance qui tourne répond au processus `pid`.
fn fichier_reponse(pid: u32) -> PathBuf {
    std::env::temp_dir().join(format!("Tasks-reponse-{pid}.json"))
}

/// Instance qui tourne : répond si la ligne de commande attend (`--reponse <pid>`).
pub fn repondre(args: &[String], r: &Result<Value, String>) {
    if let Some(pid) = arg(args, "--reponse").and_then(|p| p.parse().ok()) {
        let _ = socle::paths::write_atomic(&fichier_reponse(pid), reponse(r).to_string().as_bytes());
    }
}

/// Écrit le résultat : JSON avec `--json`, sinon une ligne lisible. Code de sortie.
fn afficher(args: &[String], v: &Value) -> i32 {
    let ok = v["ok"] == true;
    if args.iter().any(|a| a == "--json") {
        println!("{v}");
    } else if !ok {
        eprintln!("{}", v["erreur"].as_str().unwrap_or_default());
    } else if !args.iter().any(|a| a == "--ajouter" || a == "--cocher") {
        let t = &v["tache"];
        println!("{} {} {}", t["id"], t["titre"].as_str().or(t["liste"].as_str()).unwrap_or_default(), t["echeance"].as_str().unwrap_or_default());
    }
    if ok { 0 } else { 2 }
}

fn corbeille(d: &Data) -> Value {
    let une = |j: &crate::model::Jetee| match &j.liste {
        Some(l) => json!({"id": l.id, "liste": l.name, "taches": j.taches.len(), "supprimee": minute(j.le)}),
        None => json!({"id": j.taches.first().map(|t| t.id), "titre": j.taches.first().map(|t| t.title.as_str()), "supprimee": minute(j.le)}),
    };
    json!({"v": 1, "corbeille": d.corbeille.iter().rev().map(une).collect::<Vec<_>>()})
}

fn listes(d: &Data) -> Value {
    let une = |l: &crate::model::List| json!({"id": l.id, "nom": d.list_label(l), "taches": d.tasks.iter().filter(|t| t.list == l.id && !t.is_done()).count()});
    json!({"v": 1, "listes": d.lists.iter().map(une).collect::<Vec<_>>()})
}

/// Lancée depuis une console, l'appli (sans console à elle) écrit dans celle-ci.
fn console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

const AIDE_FR: &str = include_str!("../docs/aide-fr.txt");
const AIDE_EN: &str = include_str!("../docs/aide-en.txt");

/// Commandes de lecture. None si ce n'en est pas une.
fn lecture(args: &[String], path: &Path, now: NaiveDateTime) -> Option<i32> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let sortie = |v: Value| {
        println!("{v}");
        Some(0)
    };
    let refus = |e: String| Some(afficher(args, &reponse(&Err(e))));
    if has("--aide") || has("--help") {
        print!("{}", if nlp::english() { AIDE_EN } else { AIDE_FR });
        return Some(0);
    }
    if !["--listes", "--corbeille", "--montrer", "--exporter"].iter().any(|c| has(c)) {
        return None;
    }
    // un fichier illisible n'est pas une liste vide
    let d = match charger(path) {
        Ok((d, _)) => d,
        Err(e) => return refus(e),
    };
    if has("--listes") {
        return sortie(listes(&d));
    }
    if has("--corbeille") {
        return sortie(corbeille(&d));
    }
    if has("--montrer") {
        let id = arg(args, "--montrer").unwrap_or("");
        return match id.parse().ok().and_then(|i| d.get(i)) {
            Some(t) => sortie(json!({"v": 1, "ok": true, "tache": fiche(&d, t, now.date())})),
            None => refus(tr!("tâche introuvable : {id}", id = id)),
        };
    }
    if has("--exporter") {
        let f = arg(args, "--exporter").unwrap_or("");
        let Some(format) = Format::lire(f) else { return refus(tr!("format inconnu (md, csv ou txt) : {s}", s = f)) };
        let texte = export::exporter(&d, format, now.date());
        let Some(p) = arg(args, "--vers") else {
            print!("{texte}");
            return Some(0);
        };
        return match socle::paths::write_atomic(Path::new(p), texte.as_bytes()) {
            Ok(()) => Some(0),
            Err(e) => refus(e),
        };
    }
    None
}

/// Commande dont on attend le résultat : en direct, ou par l'instance qui tourne.
fn demander(args: &[String], path: &Path) -> i32 {
    let Some(nom) = crate::instance_nom() else { return direct(args, path) };
    let f = fichier_reponse(std::process::id());
    let _ = std::fs::remove_file(&f); // reste d'un ancien processus du même numéro
    let mut a = args.to_vec();
    a.extend(["--reponse".to_string(), std::process::id().to_string()]);
    match socle::instance::start(&nom, &a) {
        socle::instance::Start::Forwarded => {
            let fin = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < fin {
                if let Some(v) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                    let _ = std::fs::remove_file(&f);
                    return afficher(args, &v);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            afficher(args, &reponse(&Err(tr!("Tasks ne répond pas").into())))
        }
        // pas d'instance : on garde le verrou le temps d'écrire, sans ouvrir de fenêtre
        socle::instance::Start::Primary(_i) => direct(args, path),
        socle::instance::Start::Alone => direct(args, path),
    }
}

/// Commande appliquée directement au fichier (aucune instance ne tourne). Code de sortie.
fn direct(args: &[String], path: &Path) -> i32 {
    let now = app::now();
    let mut d = match charger(path) {
        Ok((mut d, perdus)) => {
            fichier::garder(path, &d, perdus);
            d.version = d.version.max(DATA_VERSION);
            d
        }
        Err(e) => {
            return afficher(args, &reponse(&Err(e)));
        }
    };
    d.roll(now.date());
    let mut son = None;
    let r = match arg(args, "--cocher").and_then(|v| v.parse::<u64>().ok()).filter(|id| d.get(*id).is_some_and(|t| !t.is_done())) {
        Some(id) => {
            son = d.toggle(id, now);
            Ok(d.get(id).map_or(Value::Null, |t| fiche(&d, t, now.date())))
        }
        None => executer(&mut d, args, now),
    };
    let ecrire = |d: &Data| serde_json::to_vec_pretty(d).map_err(|e| e.to_string()).and_then(|j| export::ecrire(path, &j, now.date()));
    let r = r.and_then(|v| ecrire(&d).map(|()| v));
    let code = afficher(args, &reponse(&r));
    if let Some(s) = son.filter(|_| r.is_ok() && d.settings.sons && !sound::MUTE.load(std::sync::atomic::Ordering::Relaxed)) {
        sound::play(s, d.settings.volume);
        // laisser le son finir avant la sortie du processus
        std::thread::sleep(std::time::Duration::from_millis(750));
    }
    code
}

/// Some(code) si les arguments sont une commande sans fenêtre.
pub fn run(args: &[String], path: &Path) -> Option<i32> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let now = app::now();
    console();
    if has("--comprendre") {
        println!("{}", comprendre(arg(args, "--comprendre").unwrap_or(""), now));
        return Some(0);
    }
    if has("--lister") {
        let which = arg(args, "--lister").filter(|w| !w.starts_with("--")).unwrap_or("tout");
        let max = arg(args, "--max").and_then(|v| v.parse().ok()).unwrap_or(20usize);
        let d = match charger(path) {
            Ok((d, _)) => d,
            Err(e) => return Some(afficher(args, &reponse(&Err(e)))),
        };
        let nom = arg(args, "--liste");
        let liste = nom.and_then(|l| d.find_list(l));
        if let (Some(l), None) = (nom, liste) {
            return Some(afficher(args, &reponse(&Err(tr!("liste introuvable : {l}", l = l)))));
        }
        let f = Filtre { vue: which, texte: arg(args, "--chercher"), liste, terminees: has("--terminees"), masquees: has("--masquees") };
        println!("{}", lister(&d, &f, max, now.date()));
        return Some(0);
    }
    // le texte d'une tâche (« --ajouter "--aide" ») ne doit pas passer pour une lecture
    if !modifie(args) {
        return lecture(args, path, now);
    }
    // sans --json, `--ajouter` et `--cocher` n'attendent pas la réponse (Lanceur)
    if has("--json") || !(has("--ajouter") || has("--cocher")) {
        return Some(demander(args, path));
    }
    // vérifications avant transmission (l'instance ne renvoie pas de résultat)
    if let Some(text) = arg(args, "--ajouter") {
        if nlp::parse(text, now).title.trim().is_empty() {
            return Some(2);
        }
    } else {
        let Some(id) = arg(args, "--cocher").and_then(|v| v.parse::<u64>().ok()) else { return Some(2) };
        if !charger(path).is_ok_and(|(d, _)| d.get(id).is_some_and(|t| !t.is_done())) {
            return Some(2);
        }
    }
    let Some(nom) = crate::instance_nom() else { return Some(direct(args, path)) };
    Some(match socle::instance::start(&nom, args) {
        socle::instance::Start::Forwarded => 0,
        // pas d'instance : on garde le verrou le temps d'écrire, sans ouvrir de fenêtre
        socle::instance::Start::Primary(_i) => direct(args, path),
        socle::instance::Start::Alone => direct(args, path),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 25).unwrap().and_hms_opt(h, 0, 0).unwrap()
    }

    #[test]
    fn contrat_json() {
        let v: Value = serde_json::from_str(&comprendre("beurre demain 18h #courses !", at(10))).unwrap();
        assert_eq!(v["v"], 1);
        assert_eq!(v["titre"], "beurre");
        assert_eq!(v["liste"], "courses");
        assert_eq!(v["echeance"], "2026-11-26 18:00");
        assert_eq!(v["important"], true);
        assert_eq!(v["compteur"], Value::Null);
        assert_eq!(v["repetition"], Value::Null);
        let v: Value = serde_json::from_str(&comprendre("pain tous les lundis", at(10))).unwrap();
        assert_eq!((v["titre"].clone(), v["repetition"].clone(), v["echeance"].clone()), (json!("pain"), json!("chaque lundi"), json!("2026-11-30")));
        let v: Value = serde_json::from_str(&comprendre("pompes x8", at(10))).unwrap();
        assert_eq!((v["echeance"].clone(), v["compteur"].clone(), v["liste"].clone()), (Value::Null, json!(8), Value::Null));
        let v: Value = serde_json::from_str(&comprendre("rapport lundi", at(10))).unwrap();
        assert_eq!(v["echeance"], "2026-11-30");

        let mut d = Data::default();
        let a = d.add_text("pain #courses", DEFAULT_LIST, at(9)).unwrap();
        let b = d.add_text("pompes x8", DEFAULT_LIST, at(9)).unwrap();
        let c = d.add_text("fini", DEFAULT_LIST, at(9)).unwrap();
        d.get_mut(b).unwrap().my_day = Some(at(9).date());
        d.toggle(b, at(9));
        d.toggle(c, at(9));
        let v: Value = serde_json::from_str(&lister(&d, &Filtre::default(), 20, at(9).date())).unwrap();
        let ids: Vec<u64> = v["taches"].as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, vec![b, a], "Ma journée d'abord, terminées exclues");
        assert_eq!(v["taches"][0]["compteur"], "1/8");
        assert_eq!(v["taches"][1]["liste"], "courses");
        let v: Value = serde_json::from_str(&lister(&d, &Filtre { vue: "ma-journee", ..Default::default() }, 20, at(9).date())).unwrap();
        assert_eq!(v["taches"].as_array().unwrap().len(), 1);
        let v: Value = serde_json::from_str(&lister(&d, &Filtre { texte: Some("pain"), ..Default::default() }, 20, at(9).date())).unwrap();
        assert_eq!(v["taches"][0]["id"], a);
    }

    #[test]
    fn commandes_completes() {
        let mut d = Data::default();
        let n = at(10); // mercredi 25 novembre 2026
        let mut x = |s: &[&str]| {
            let args: Vec<String> = s.iter().map(|x| x.to_string()).collect();
            let avant = d.clone();
            let r = executer(&mut d, &args, n);
            assert!(r.is_ok() || d == avant, "une erreur ne change rien : {s:?}");
            r
        };
        let t = x(&["--ajouter", "pain demain", "--note", "complet", "--liste", "Courses", "--etape", "a", "--etape", "b", "--json"]).unwrap();
        assert_eq!((&t["titre"], &t["liste"], &t["note"], &t["echeance"]), (&json!("pain"), &json!("Courses"), &json!("complet"), &json!("2026-11-26")));
        assert_eq!(t["etapes"].as_array().unwrap().len(), 2);
        let id = t["id"].to_string();
        let t = x(&["--modifier", &id, "--titre", "Pain de mie", "--rappel", "2026-11-26 17:30", "--important", "oui", "--ma-journee", "oui", "--compteur", "3", "--repeter", "tous les 3 jours après avoir coché"]).unwrap();
        assert_eq!((&t["titre"], &t["rappel"], &t["important"], &t["ma_journee"], &t["compteur"]), (&json!("Pain de mie"), &json!("2026-11-26 17:30"), &json!(true), &json!(true), &json!("0/3")));
        assert_eq!(t["repetition"], "3 jours après avoir coché");
        assert_eq!(x(&["--modifier", &id, "--compteur", "0", "--important", "non"]).unwrap()["compteur"], Value::Null);
        assert_eq!(x(&["--dater", &id, "lundi"]).unwrap()["echeance"], "2026-11-30");
        assert_eq!(x(&["--modifier", &id, "--debut", "2026-11-29"]).unwrap()["debut"], "2026-11-29");
        assert_eq!(x(&["--modifier", &id, "--debut", "aucune"]).unwrap()["debut"], Value::Null);
        assert_eq!(x(&["--dater", &id, "aucune"]).unwrap()["echeance"], Value::Null);
        let t = x(&["--dater", &id, "2026-12-24 08:00"]).unwrap();
        assert_eq!((&t["echeance"], &t["rappel"]), (&json!("2026-12-24"), &json!("2026-12-24 08:00")));
        let t = x(&["--reporter", &id, "10 min"]).unwrap();
        assert_eq!((&t["echeance"], &t["rappel"]), (&json!("2026-12-24"), &json!("2026-11-25 10:10")));
        let t = x(&["--reporter", &id, "2027-01-02"]).unwrap();
        assert_eq!((&t["echeance"], &t["rappel"]), (&json!("2027-01-02"), &json!("2027-01-02 10:10")));
        assert_eq!(x(&["--sauter", &id]).unwrap()["echeance"], "2027-01-05");
        assert_eq!(x(&["--pause", &id, "2027-02-01"]).unwrap()["echeance"], "2027-02-01");
        assert_eq!(x(&["--cocher-etape", &id, "2"]).unwrap()["etapes"][1]["faite"], true);
        assert!(x(&["--decocher", &id]).is_err() && x(&["--cocher-etape", &id, "2"]).is_err());
        assert!(x(&["--cocher", &id, "--json"]).unwrap()["terminee"].is_string());
        assert!(x(&["--cocher", &id, "--json"]).is_err() && x(&["--sauter", &id]).is_err());
        assert_eq!(x(&["--decocher", &id]).unwrap()["terminee"], Value::Null);
        assert_eq!(x(&["--supprimer", &id]).unwrap()["titre"], "Pain de mie");
        assert!(x(&["--modifier", &id, "--titre", "y"]).is_err());
        assert_eq!(x(&["--restaurer", &id]).unwrap()["titre"], "Pain de mie");
        for faux in [
            &["--modifier", &id, "--titre", "perdu", "--echeance", "bof"][..],
            &["--modifier", &id, "--important", "peut-être"],
            &["--modifier", &id, "--titre"],
            &["--modifier", &id, "--titre", "--json"],
            &["--modifier", "abc"],
            &["--reporter", &id],
            &["--reporter", &id, "--json"],
            &["--cocher-etape", &id, "9"],
            &["--ajouter", "  "],
            &["--restaurer", "999"],
            &["--supprimer", "999"],
        ] {
            assert!(x(faux).is_err(), "{faux:?}");
        }
        // le texte ajouté n'est jamais lu comme une option
        assert_eq!(x(&["--ajouter", "--note"]).unwrap()["titre"], "--note");
        assert_eq!(d.get(id.parse().unwrap()).unwrap().title, "Pain de mie");
    }

    #[test]
    fn filtres_et_total() {
        let mut d = Data::default();
        for s in ["a #x", "b #x", "c #y", "d 24/11/2026", "e à partir du 3/12/2026"] {
            d.add_text(s, DEFAULT_LIST, at(9)).unwrap();
        }
        let x = d.find_list("x");
        let l = |f: Filtre, max| serde_json::from_str::<Value>(&lister(&d, &f, max, at(9).date())).unwrap();
        let v = l(Filtre { liste: x, ..Default::default() }, 1);
        assert_eq!((v["taches"].as_array().unwrap().len(), &v["total"]), (1, &json!(2)));
        assert_eq!(l(Filtre { vue: "retard", ..Default::default() }, 9)["taches"][0]["titre"], "d");
        assert_eq!(l(Filtre { terminees: true, ..Default::default() }, 9)["total"], 0);
        assert_eq!((&l(Filtre::default(), 9)["total"], &l(Filtre { masquees: true, ..Default::default() }, 9)["taches"][0]["titre"]), (&json!(4), &json!("e")));
    }

    #[test]
    fn ajouter_et_cocher_sans_instance() {
        let dir = std::env::temp_dir().join(format!("taches-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("taches.json");
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(direct(&s(&["--ajouter", "lait #courses"]), &path), 0);
        assert_eq!(direct(&s(&["--ajouter", "   "]), &path), 2);
        let d = charger(&path).unwrap().0;
        let id = d.tasks[0].id;
        assert_eq!(direct(&s(&["--cocher", &id.to_string()]), &path), 0);
        assert!(charger(&path).unwrap().0.get(id).unwrap().is_done());
        assert_eq!(direct(&s(&["--cocher", &id.to_string()]), &path), 2, "déjà cochée");
        assert_eq!(direct(&s(&["--cocher", "999"]), &path), 2);
        assert_eq!(run(&s(&["--cocher", "abc"]), &path), Some(2));
        assert_eq!(run(&s(&["--rien"]), &path), None);
        // fichier abîmé : rien n'est écrasé
        std::fs::write(&path, "{ cassé").unwrap();
        assert_eq!(direct(&s(&["--ajouter", "lait"]), &path), 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ cassé");
        // et il n'est pas montré comme une liste vide
        for c in [&["--lister", "--json"][..], &["--listes"], &["--corbeille"], &["--montrer", "3"], &["--exporter", "md"]] {
            assert_eq!(run(&s(c), &path), Some(2), "{c:?}");
        }
    }
}
