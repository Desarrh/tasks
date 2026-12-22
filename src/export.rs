//! Sauvegardes tournantes du fichier de tâches, et export en Markdown, CSV ou texte.

use crate::model::{Data, Task};
use chrono::NaiveDate;
use std::path::{Path, PathBuf};

/// Nombre de sauvegardes gardées (une par jour où les tâches ont changé).
pub const SAUVEGARDES: usize = 14;

/// `sauvegardes\` à côté du fichier de tâches.
pub fn dossier(path: &Path) -> PathBuf {
    path.with_file_name("sauvegardes")
}

/// Écrit le fichier de tâches ; avant la première écriture du jour, l'ancien contenu est copié en
/// `sauvegardes\taches-AAAA-MM-JJ.json`. Une sauvegarde impossible n'empêche jamais d'enregistrer.
pub fn ecrire(path: &Path, json: &[u8], jour: NaiveDate) -> Result<(), String> {
    sauvegarder(path, jour);
    socle::paths::write_atomic(path, json)
}

/// Jour d'une sauvegarde d'après son nom ; None pour un autre fichier.
pub fn jour_de(nom: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(nom.strip_prefix("taches-")?.strip_suffix(".json")?, "%Y-%m-%d").ok()
}

fn sauvegarder(path: &Path, jour: NaiveDate) {
    let dir = dossier(path);
    let cible = dir.join(format!("taches-{}.json", jour.format("%Y-%m-%d")));
    if cible.exists() {
        return;
    }
    let Ok(bytes) = std::fs::read(path) else { return };
    // un fichier abîmé ne chasse pas une bonne sauvegarde
    if serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).is_err() || socle::paths::write_atomic(&cible, &bytes).is_err() {
        return;
    }
    let Ok(lu) = std::fs::read_dir(&dir) else { return };
    let mut noms: Vec<String> = lu.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| jour_de(n).is_some()).collect();
    noms.sort();
    for n in noms.iter().rev().skip(SAUVEGARDES) {
        let _ = std::fs::remove_file(dir.join(n));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Markdown,
    Csv,
    Texte,
}

impl Format {
    pub fn lire(s: &str) -> Option<Format> {
        match s.to_lowercase().as_str() {
            "md" | "markdown" => Some(Format::Markdown),
            "csv" => Some(Format::Csv),
            "txt" | "texte" | "text" => Some(Format::Texte),
            _ => None,
        }
    }
}

/// « AAAA-MM-JJ HH:MM » ou « AAAA-MM-JJ » : se relit partout, quelle que soit la langue.
fn dates(t: &Task) -> (String, String) {
    (t.due.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(), t.remind.map(|r| r.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default())
}

fn champ_csv(s: &str, sep: char) -> String {
    if s.contains([sep, '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// Toutes les tâches, liste par liste, dans l'ordre affiché ; les terminées à la fin de chaque liste.
pub fn exporter(d: &Data, f: Format, jour: NaiveDate) -> String {
    use socle::tr;
    let mut out = String::new();
    // Excel ouvre un CSV avec le séparateur du pays : « ; » en français, « , » en anglais
    let sep = if crate::nlp::english() { ',' } else { ';' };
    if f == Format::Csv {
        let tetes = [tr!("Liste"), tr!("Tâche"), tr!("Terminée"), tr!("Important"), tr!("Échéance"), tr!("Rappel"), tr!("Répéter"), tr!("Étapes"), tr!("Note")];
        out.push('\u{feff}'); // Excel : accents lus en UTF-8
        out += &tetes.map(|t| champ_csv(t, sep)).join(&sep.to_string());
        out += "\r\n";
    }
    for l in &d.lists {
        let mut v: Vec<&Task> = d.tasks.iter().filter(|t| t.list == l.id).collect();
        if v.is_empty() {
            continue;
        }
        v.sort_by_key(|t| (t.is_done(), -t.order));
        let nom = d.list_label(l);
        match f {
            Format::Markdown => out += &format!("## {nom}\n\n"),
            Format::Texte => out += &format!("{}\n", nom.to_uppercase()),
            Format::Csv => {}
        }
        for t in v {
            let (ech, rap) = dates(t);
            let repet = t.repeat.as_ref().map(|r| r.describe(t.due.unwrap_or(jour))).unwrap_or_default();
            if f == Format::Csv {
                let etapes = t.steps.iter().map(|s| format!("[{}] {}", if s.done { 'x' } else { ' ' }, s.title)).collect::<Vec<_>>().join("\n");
                let fini = t.done_at.map(|x| x.format("%Y-%m-%d").to_string()).unwrap_or_default();
                let imp = if t.important { tr!("oui") } else { "" };
                out += &[nom, &t.title, &fini, imp, &ech, &rap, &repet, &etapes, t.note.trim()].map(|c| champ_csv(c, sep)).join(&sep.to_string());
                out += "\r\n";
                continue;
            }
            let md = f == Format::Markdown;
            let (puce, retrait) = if md { ("- ", "  ") } else { ("", "    ") };
            let mut suite = Vec::new();
            if !ech.is_empty() {
                suite.push(tr!("Échéance {d}", d = ech));
            }
            if !rap.is_empty() {
                suite.push(tr!("Rappel {d}", d = rap));
            }
            if !repet.is_empty() {
                suite.push(repet);
            }
            if let Some(d) = t.debut {
                suite.push(tr!("dès {d}", d = d.to_string()));
            }
            if t.target > 0 {
                suite.push(format!("{}/{}", t.count, t.target));
            }
            let titre = if md && t.important { format!("**{}**", t.title) } else if t.important { format!("{} !", t.title) } else { t.title.clone() };
            let suite = if suite.is_empty() { String::new() } else { format!(" ({})", suite.join(", ")) };
            out += &format!("{puce}[{}] {titre}{suite}\n", if t.is_done() { 'x' } else { ' ' });
            for s in &t.steps {
                out += &format!("{retrait}{puce}[{}] {}\n", if s.done { 'x' } else { ' ' }, s.title);
            }
            for ligne in t.note.trim().lines() {
                out += &format!("{retrait}{}{ligne}\n", if md { "> " } else { "" });
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DEFAULT_LIST, Step};

    fn jour(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn sauvegardes_tournantes() {
        let dir = std::env::temp_dir().join(format!("tasks-sauv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("taches.json");
        ecrire(&p, b"{\"n\":0}", jour(1)).unwrap();
        assert!(!dossier(&p).exists(), "rien à sauvegarder avant le premier fichier");
        // deux écritures le même jour : la sauvegarde garde l'état d'avant la première
        ecrire(&p, b"{\"n\":1}", jour(1)).unwrap();
        ecrire(&p, b"{\"n\":2}", jour(1)).unwrap();
        assert_eq!(std::fs::read(dossier(&p).join("taches-2026-12-01.json")).unwrap(), b"{\"n\":0}");
        std::fs::write(dossier(&p).join("a-moi.json"), b"x").unwrap();
        for d in 2..=20 {
            ecrire(&p, format!("{{\"n\":{d}}}").as_bytes(), jour(d)).unwrap();
        }
        let mut noms: Vec<String> = std::fs::read_dir(dossier(&p)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        noms.sort();
        assert_eq!(noms.len(), SAUVEGARDES + 1);
        assert_eq!((noms[0].as_str(), noms[1].as_str()), ("a-moi.json", "taches-2026-12-07.json"), "les plus vieilles partent, les autres fichiers restent");
        // fichier abîmé : pas sauvegardé, aucune bonne sauvegarde perdue
        std::fs::write(&p, b"{ cass").unwrap();
        ecrire(&p, b"{}", jour(21)).unwrap();
        assert!(!dossier(&p).join("taches-2026-12-21.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn les_trois_formats() {
        let mut d = Data::default();
        let n = jour(19).and_hms_opt(10, 0, 0).unwrap();
        let a = d.add_text("beurre; \"doux\" demain 18h #courses !", DEFAULT_LIST, n).unwrap();
        d.get_mut(a).unwrap().steps = vec![Step { title: "a".into(), done: true }];
        d.get_mut(a).unwrap().note = "ligne 1\nligne 2".into();
        let b = d.add_text("pain", DEFAULT_LIST, n).unwrap();
        d.toggle(b, n);
        let md = exporter(&d, Format::Markdown, n.date());
        assert_eq!(md, "## Tâches\n\n- [x] pain\n\n## courses\n\n- [ ] **beurre; \"doux\"** (Échéance 2026-12-20, Rappel 2026-12-20 18:00)\n  - [x] a\n  > ligne 1\n  > ligne 2\n\n");
        let csv = exporter(&d, Format::Csv, n.date());
        assert!(csv.starts_with("\u{feff}Liste;Tâche;Terminée;Important;Échéance;Rappel;Répéter;Étapes;Note\r\nTâches;pain;2026-12-19;;;;;;\r\n"), "{csv}");
        assert!(csv.contains("courses;\"beurre; \"\"doux\"\"\";;oui;2026-12-20;2026-12-20 18:00;;[x] a;\"ligne 1\nligne 2\"\r\n"), "{csv}");
        let txt = exporter(&d, Format::Texte, n.date());
        assert!(txt.contains("COURSES\n[ ] beurre; \"doux\" ! (Échéance 2026-12-20"), "{txt}");
    }
}
