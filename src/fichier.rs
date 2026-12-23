//! Lecture du fichier de tâches. Absent, occupé et abîmé sont trois cas différents : seul le
//! premier donne une liste vide. Tant que le fichier n'a pas été lu, rien n'est écrit.

use crate::model::{DATA_VERSION, Data, Jetee, Settings, Task};
use chrono::NaiveTime;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use socle::tr;
use std::path::{Path, PathBuf};

pub enum Lecture {
    /// pas de fichier
    Neuf,
    /// `perdus` : valeurs que cette version ne comprend pas, laissées de côté
    Lu { data: Box<Data>, perdus: usize },
    /// présent mais illisible pour l'instant (antivirus, copie en cours)
    Occupe(String),
    /// présent mais incompréhensible (coupé, vide)
    Abime(String),
}

pub fn lire(path: &Path) -> Lecture {
    let octets = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound) => return Lecture::Neuf,
        Err(e) => return Lecture::Occupe(e.to_string()),
    };
    match decoder(&octets) {
        Ok((data, perdus)) => Lecture::Lu { data: Box::new(data), perdus },
        Err(e) => Lecture::Abime(e),
    }
}

/// Langue choisie, sans construire les tâches.
pub fn langue(path: &Path) -> String {
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Fichier {
        settings: Reglages,
    }
    #[derive(serde::Deserialize)]
    #[serde(default)]
    struct Reglages {
        langue: String,
        heure_matin: NaiveTime,
        heure_soir: NaiveTime,
        heure_rappel: NaiveTime,
    }
    impl Default for Reglages {
        fn default() -> Self {
            let s = crate::model::Settings::default();
            Reglages { langue: s.langue, heure_matin: s.heure_matin, heure_soir: s.heure_soir, heure_rappel: s.heure_rappel }
        }
    }
    let r = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Fichier>(&b).ok()).unwrap_or_default().settings;
    crate::nlp::regler_heures(r.heure_matin, r.heure_soir, r.heure_rappel);
    r.langue
}

/// Le fichier n'est pas lisible : l'appli ne montre et n'écrit rien tant que ce n'est pas réglé.
pub struct Blocage {
    pub raison: String,
    /// abîmé : il faut choisir une sauvegarde ; sinon il est occupé, et réessayé
    pub abime: bool,
    pub sauvegardes: Vec<Sauvegarde>,
    pub depuis: std::time::Instant,
    /// déjà annoncé par une notification
    pub dit: bool,
}

/// Au démarrage de l'appli. Un fichier occupé est réessayé un instant avant de bloquer.
pub fn ouvrir(path: &Path) -> (Data, usize, Option<Blocage>) {
    let bloque = |raison, abime| {
        let sauvegardes = if abime { sauvegardes(path) } else { Vec::new() };
        (Data::default(), 0, Some(Blocage { raison, abime, sauvegardes, depuis: std::time::Instant::now(), dit: false }))
    };
    for i in 0.. {
        return match lire(path) {
            Lecture::Neuf => (Data::default(), 0, None),
            Lecture::Lu { data, perdus } => (*data, perdus, None),
            Lecture::Occupe(_) if i < 15 => {
                std::thread::sleep(std::time::Duration::from_millis(40));
                continue;
            }
            Lecture::Occupe(e) => bloque(e, false),
            Lecture::Abime(e) => bloque(e, true),
        };
    }
    unreachable!()
}

/// Remplace un fichier abîmé par une sauvegarde, ou par une liste vide (None). Le fichier abîmé
/// est d'abord copié ; sans copie, rien n'est remplacé.
pub fn remplacer(path: &Path, par: Option<&Path>) -> Result<(), String> {
    let octets = match par {
        Some(s) => std::fs::read(s).map_err(|e| e.to_string())?,
        None => serde_json::to_vec(&Data::default()).map_err(|e| e.to_string())?,
    };
    if path.exists() {
        copie(path).ok_or(tr!("copie impossible"))?;
    }
    socle::paths::write_atomic(path, &octets)
}

/// Pour les commandes : un fichier occupé est réessayé 2 s, un fichier abîmé est une erreur.
pub fn charger(path: &Path) -> Result<(Data, usize), String> {
    let fin = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        return match lire(path) {
            Lecture::Neuf => Ok((Data::default(), 0)),
            Lecture::Lu { data, perdus } => Ok((*data, perdus)),
            Lecture::Occupe(_) if std::time::Instant::now() < fin => {
                std::thread::sleep(std::time::Duration::from_millis(40));
                continue;
            }
            Lecture::Occupe(e) | Lecture::Abime(e) => Err(format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy())),
        };
    }
}

/// À appeler une fois, avant la première écriture : le fichier d'une ancienne version, ou qui
/// contient des valeurs laissées de côté, est copié tel quel.
pub fn garder(path: &Path, d: &Data, perdus: usize) {
    let bak = suffixe(path, ".v1.bak"); // d'avant les récurrences
    if d.version < DATA_VERSION && !bak.exists() {
        let _ = std::fs::copy(path, bak);
    }
    if perdus > 0 {
        copie(path);
    }
}

/// Une ligne par fichier, sans mise en page : un tiers plus léger, et autant dans chaque sauvegarde.
pub fn ecrire(path: &Path, d: &Data, jour: chrono::NaiveDate) -> Result<(), String> {
    crate::export::ecrire(path, &serde_json::to_vec(d).map_err(|e| e.to_string())?, jour)
}

fn suffixe(path: &Path, s: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(s);
    p.into()
}

/// Copie du fichier tel quel, avant qu'il soit remplacé. N'écrase jamais une copie précédente.
pub fn copie(path: &Path) -> Option<PathBuf> {
    let jour = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    let cible = (0..100).map(|n| suffixe(path, &if n == 0 { format!(".{jour}.bad") } else { format!(".{jour}-{n}.bad") })).find(|p| !p.exists())?;
    std::fs::copy(path, &cible).ok()?;
    Some(cible)
}

/// (données, nombre de valeurs laissées de côté). Une valeur inconnue ne coûte qu'elle-même : ni sa
/// tâche, ni les autres.
pub fn decoder(octets: &[u8]) -> Result<(Data, usize), String> {
    if octets.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(tr!("contenu inattendu").into()); // serde lirait « [] » comme des données vides
    }
    let e = match serde_json::from_slice::<Data>(octets) {
        Ok(d) => return Ok((d, 0)),
        Err(e) => e.to_string(),
    };
    let Ok(Value::Object(mut o)) = serde_json::from_slice(octets) else { return Err(e) };
    let mut perdus = 0;
    let taches = liste(o.remove("tasks"), &mut perdus, objet::<Task>);
    let corbeille = liste(o.remove("corbeille"), &mut perdus, |v, n| {
        let Value::Object(mut j) = v else { return None };
        let taches = liste(j.remove("taches"), n, objet::<Task>);
        Some(Jetee { taches, ..objet(Value::Object(j), n)? })
    });
    let settings = o.remove("settings").and_then(|v| objet::<Settings>(v, &mut perdus)).unwrap_or_default();
    let mut d: Data = objet(Value::Object(o), &mut perdus).ok_or(e)?;
    (d.tasks, d.corbeille, d.settings) = (taches, corbeille, settings);
    // un numéro illisible : la tâche en reçoit un neuf
    d.next_id = d.next_id.max(d.tasks.iter().map(|t| t.id + 1).max().unwrap_or(2));
    for t in d.tasks.iter_mut().filter(|t| t.id == 0) {
        t.id = d.next_id;
        d.next_id += 1;
    }
    Ok((d, perdus))
}

fn liste<T>(v: Option<Value>, perdus: &mut usize, un: impl Fn(Value, &mut usize) -> Option<T>) -> Vec<T> {
    let Some(v) = v else { return Vec::new() };
    let Value::Array(a) = v else {
        *perdus += 1;
        return Vec::new();
    };
    a.into_iter()
        .filter_map(|x| {
            let r = un(x, perdus);
            *perdus += r.is_none() as usize;
            r
        })
        .collect()
}

/// Un objet dont tous les champs sont facultatifs : ceux qui ne se lisent pas sont retirés.
fn objet<T: DeserializeOwned>(v: Value, perdus: &mut usize) -> Option<T> {
    if let Ok(t) = T::deserialize(&v) {
        return Some(t);
    }
    let Value::Object(o) = v else { return None };
    let avant = o.len();
    let seul = |k: &String, v: &Value| T::deserialize(&Value::Object(Map::from_iter([(k.clone(), v.clone())]))).is_ok();
    let bons: Map<String, Value> = o.into_iter().filter(|(k, v)| seul(k, v)).collect();
    *perdus += avant - bons.len();
    T::deserialize(&Value::Object(bons)).ok()
}

/// Une sauvegarde lisible du dossier `sauvegardes`.
#[derive(Clone, Debug)]
pub struct Sauvegarde {
    pub path: PathBuf,
    pub jour: chrono::NaiveDate,
    /// tâches en cours
    pub taches: usize,
}

/// Sauvegardes lisibles, la plus récente d'abord.
pub fn sauvegardes(path: &Path) -> Vec<Sauvegarde> {
    let Ok(lu) = std::fs::read_dir(crate::export::dossier(path)) else { return Vec::new() };
    let mut v: Vec<Sauvegarde> = lu
        .flatten()
        .filter_map(|e| {
            let jour = crate::export::jour_de(e.file_name().to_str()?)?;
            let d = decoder(&std::fs::read(e.path()).ok()?).ok()?.0;
            Some(Sauvegarde { path: e.path(), jour, taches: d.tasks.iter().filter(|t| !t.is_done()).count() })
        })
        .collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.jour));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cinquante() -> Value {
        let mut d = Data::default();
        for i in 0..50 {
            d.add_task(crate::model::DEFAULT_LIST, &format!("tâche {i}"), crate::app::now());
        }
        serde_json::to_value(&d).unwrap()
    }

    /// Une valeur inconnue dans une seule tâche faisait perdre toute la liste.
    #[test]
    fn valeur_inconnue_une_seule_perdue() {
        let mut v = cinquante();
        v["tasks"][3]["reset"] = "Mois".into();
        v["tasks"][3]["note"] = "gardée".into();
        v["tasks"][7]["repeat"] = serde_json::json!({"kind": {"Lune": 3}});
        v["settings"]["volume"] = "fort".into();
        v["settings"]["sons"] = false.into();
        let (d, perdus) = decoder(v.to_string().as_bytes()).unwrap();
        assert_eq!((d.tasks.len(), perdus), (50, 3));
        assert_eq!((d.tasks[3].title.as_str(), d.tasks[3].note.as_str()), ("tâche 3", "gardée"));
        assert!(d.tasks[7].repeat.is_none() && !d.settings.sons && d.settings.volume == Settings::default().volume);
        // un champ inconnu (version plus récente) ne compte pas comme une perte
        let mut v = cinquante();
        v["tasks"][0]["nouveau"] = 1.into();
        assert_eq!(decoder(v.to_string().as_bytes()).unwrap().1, 0);
        // une tâche qui n'en est pas une
        v["tasks"][1] = "?".into();
        v["corbeille"] = serde_json::json!([{"le": "2026-12-20T10:00:00", "taches": [{"title": "jetée", "count": -1}]}]);
        let (d, perdus) = decoder(v.to_string().as_bytes()).unwrap();
        assert_eq!((d.tasks.len(), perdus, d.corbeille[0].taches[0].title.as_str()), (49, 2, "jetée"));
        assert!(decoder(b"").is_err() && decoder(&cinquante().to_string().as_bytes()[..900]).is_err() && decoder(b"[]").is_err());
    }

    #[test]
    fn anciens_fichiers_sans_perte() {
        let dir = std::env::temp_dir().join(format!("tasks-v1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("taches.json");
        let v1 = r#"{"version":1,"next_id":5,"lists":[{"id":1,"name":"Tâches","icon":"maison"}],"tasks":[{"id":3,"list":1,"title":"pain","target":4,"count":2,"reset":"Jour","important":true,"due":"2026-11-30"}],"free_spent":42}"#;
        std::fs::write(&p, v1).unwrap();
        let (d, perdus) = charger(&p).unwrap();
        garder(&p, &d, perdus);
        let bak = dir.join("taches.json.v1.bak");
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), v1, "copie intacte");
        let t = d.get(3).unwrap();
        assert_eq!((t.title.as_str(), t.target, t.count, t.reset, t.important), ("pain", 4, 2, crate::model::Reset::Jour, true));
        assert!(t.repeat.is_none() && d.free_spent == 42 && d.next_id == 5 && perdus == 0);
        // réécrit en version 2 puis plus de copie : la sauvegarde d'origine reste
        std::fs::write(&p, serde_json::to_vec(&Data::default()).unwrap()).unwrap();
        garder(&p, &charger(&p).unwrap().0, 0);
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), v1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trois_cas_distincts() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("taches-test-lecture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sauvegardes")).unwrap();
        let p = dir.join("taches.json");
        assert!(matches!(lire(&p), Lecture::Neuf) && charger(&p).unwrap().0.tasks.is_empty());
        std::fs::write(&p, cinquante().to_string()).unwrap();
        let verrou = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(matches!(lire(&p), Lecture::Occupe(_)));
        // libéré pendant l'attente : la commande aboutit
        let h = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(verrou);
        });
        assert_eq!(charger(&p).unwrap().0.tasks.len(), 50);
        h.join().unwrap();
        std::fs::write(&p, "{\"version\":2,\"tas").unwrap();
        assert!(matches!(lire(&p), Lecture::Abime(_)) && charger(&p).is_err());
        // copies successives : aucune n'en écrase une autre
        assert!(copie(&p).unwrap() != copie(&p).unwrap());
        // sauvegardes : les illisibles sont ignorées, la plus récente d'abord
        for (n, t) in [("taches-2026-12-20.json", cinquante().to_string()), ("taches-2026-12-22.json", "{".into()), ("taches-2026-12-21.json", cinquante().to_string()), ("autre.json", cinquante().to_string())] {
            std::fs::write(dir.join("sauvegardes").join(n), t).unwrap();
        }
        let s = sauvegardes(&p);
        assert_eq!(s.iter().map(|s| (s.jour.to_string(), s.taches)).collect::<Vec<_>>(), [("2026-12-21".to_string(), 50), ("2026-12-20".to_string(), 50)]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
