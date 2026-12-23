//! Annuler / refaire à plusieurs niveaux. Après chaque changement, l'état est comparé à une copie :
//! seules les tâches touchées sont gardées (avant, après), quelle que soit l'action d'origine.

use crate::model::{Data, Jetee, List, Task};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

const NIVEAUX: usize = 100;
/// Une frappe continue dans un même texte s'annule d'un coup.
const FRAPPE: Duration = Duration::from_millis(1500);

struct Pas {
    /// (avant, après) ; None = la tâche n'existait pas
    taches: Vec<(Option<Task>, Option<Task>)>,
    listes: (Rc<Vec<List>>, Rc<Vec<List>>),
    corbeille: (Rc<Vec<Jetee>>, Rc<Vec<Jetee>>),
    quand: Instant,
}

pub struct Historique {
    taches: Vec<Task>,
    listes: Rc<Vec<List>>,
    corbeille: Rc<Vec<Jetee>>,
    annuler: Vec<Pas>,
    refaire: Vec<Pas>,
}

/// Ce qui vient d'être annulé ou refait : une tâche concernée encore là, et un titre à montrer.
pub struct Fait {
    pub tache: Option<u64>,
    pub titre: String,
    pub nombre: usize,
}

/// Rien de changé que l'utilisateur ait fait (le temps du pomodoro avance tout seul).
fn pareil(a: &Task, b: &Task) -> bool {
    a == b || (a.spent != b.spent && Task { spent: b.spent, ..a.clone() } == *b)
}

/// Même tâche, à ses textes près (titre, note, étapes renommées).
fn texte_seul(a: &Task, b: &Task) -> bool {
    if a.steps.len() != b.steps.len() {
        return false;
    }
    let mut a = a.clone();
    (a.title, a.note, a.touched) = (b.title.clone(), b.note.clone(), b.touched);
    a.steps.iter_mut().zip(&b.steps).for_each(|(x, y)| x.title.clone_from(&y.title));
    a == *b
}

impl Historique {
    pub fn new(d: &Data) -> Self {
        Historique { taches: d.tasks.clone(), listes: Rc::new(d.lists.clone()), corbeille: Rc::new(d.corbeille.clone()), annuler: Vec::new(), refaire: Vec::new() }
    }

    fn difference(&mut self, d: &Data) -> Pas {
        let mut taches = Vec::new();
        if self.taches.len() == d.tasks.len() && self.taches.iter().zip(&d.tasks).all(|(a, b)| a.id == b.id) {
            // le cas courant, une frappe ou une coche : seule la tâche changée est copiée
            for (a, t) in self.taches.iter_mut().zip(&d.tasks).filter(|(a, t)| a != t) {
                let avant = std::mem::replace(a, t.clone());
                if !pareil(&avant, t) {
                    taches.push((Some(avant), Some(t.clone())));
                }
            }
        } else {
            let mut avant: HashMap<u64, Task> = std::mem::take(&mut self.taches).into_iter().map(|t| (t.id, t)).collect();
            for t in &d.tasks {
                match avant.remove(&t.id) {
                    Some(a) if pareil(&a, t) => {}
                    a => taches.push((a, Some(t.clone()))),
                }
            }
            taches.extend(avant.into_values().map(|a| (Some(a), None)));
            self.taches = d.tasks.clone();
        }
        let garder = |r: &mut Rc<Vec<List>>| if **r != d.lists { std::mem::replace(r, Rc::new(d.lists.clone())) } else { r.clone() };
        let listes = (garder(&mut self.listes), self.listes.clone());
        let corbeille = if *self.corbeille != d.corbeille { std::mem::replace(&mut self.corbeille, Rc::new(d.corbeille.clone())) } else { self.corbeille.clone() };
        Pas { taches, listes, corbeille: (corbeille, self.corbeille.clone()), quand: Instant::now() }
    }

    /// Changement qui n'est pas de l'utilisateur (minuit, rappel, temps du pomodoro) : il n'est pas
    /// annulable, mais ne doit pas non plus être attribué à l'action suivante.
    pub fn absorber(&mut self, d: &Data) {
        self.difference(d);
    }

    /// À appeler après toute action de l'utilisateur.
    pub fn noter(&mut self, d: &Data) {
        let p = self.difference(d);
        if p.taches.is_empty() && Rc::ptr_eq(&p.listes.0, &p.listes.1) && Rc::ptr_eq(&p.corbeille.0, &p.corbeille.1) {
            return;
        }
        self.refaire.clear();
        if let ([(Some(a), Some(b))], Some(dernier)) = (&p.taches[..], self.annuler.last_mut())
            && let [(Some(a0), Some(b0))] = &mut dernier.taches[..]
            && a.id == b0.id
            && dernier.quand.elapsed() < FRAPPE
            && texte_seul(a, b)
            && texte_seul(a0, b0) {
                *b0 = b.clone();
                dernier.quand = p.quand;
                return;
            }
        self.annuler.push(p);
        if self.annuler.len() > NIVEAUX {
            self.annuler.remove(0);
        }
    }

    pub fn peut(&self, refaire: bool) -> bool {
        !if refaire { &self.refaire } else { &self.annuler }.is_empty()
    }

    /// Annule la dernière action, ou refait la dernière annulée.
    pub fn reculer(&mut self, d: &mut Data, refaire: bool) -> Option<Fait> {
        self.absorber(d);
        let p = if refaire { self.refaire.pop() } else { self.annuler.pop() }?;
        let mut fait = Fait { tache: None, titre: String::new(), nombre: p.taches.len() };
        for (avant, apres) in &p.taches {
            let (de, vers) = if refaire { (avant, apres) } else { (apres, avant) };
            if let Some(t) = vers.as_ref().or(de.as_ref())
                && fait.titre.is_empty() {
                    fait.titre.clone_from(&t.title);
                }
            let id = vers.as_ref().or(de.as_ref()).map_or(0, |t| t.id);
            let actuelle = d.tasks.iter().position(|t| t.id == id);
            match (vers, actuelle) {
                (Some(t), Some(i)) => {
                    let mut t = t.clone();
                    // le temps de travail compté entre-temps reste compté
                    t.spent = t.spent.max(d.tasks[i].spent);
                    d.tasks[i] = t;
                }
                (Some(t), None) => d.tasks.push(t.clone()),
                (None, Some(i)) => {
                    d.tasks.remove(i);
                }
                (None, None) => {}
            }
            if vers.is_some() {
                fait.tache.get_or_insert(id);
            }
        }
        if !Rc::ptr_eq(&p.listes.0, &p.listes.1) {
            d.lists.clone_from(if refaire { &p.listes.1 } else { &p.listes.0 });
            if fait.titre.is_empty() {
                let (a, b) = (&p.listes.0, &p.listes.1);
                let change = b.iter().find(|l| !a.contains(l)).or(a.iter().find(|l| !b.contains(l)));
                fait.titre = change.map(|l| d.list_label(l).to_string()).unwrap_or_default();
            }
        }
        if !Rc::ptr_eq(&p.corbeille.0, &p.corbeille.1) {
            d.corbeille.clone_from(if refaire { &p.corbeille.1 } else { &p.corbeille.0 });
        }
        if refaire { self.annuler.push(p) } else { self.refaire.push(p) }
        self.absorber(d);
        Some(fait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DEFAULT_LIST;

    /// Une suite d'actions très différentes, défaite puis refaite pas à pas, état par état.
    #[test]
    fn tout_s_annule_et_se_refait() {
        let n = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let mut d = Data::default();
        let mut h = Historique::new(&d);
        let a = d.next_id;
        type Action = Box<dyn Fn(&mut Data)>;
        let actions: Vec<Action> = vec![
            Box::new(move |d| _ = d.add_text("a tous les jours", DEFAULT_LIST, n)),
            Box::new(move |d| _ = d.add_text("b #x !", DEFAULT_LIST, n)),
            Box::new(move |d| _ = d.toggle(a, n)),
            Box::new(move |d| d.reorder(a, a + 2)),
            Box::new(move |d| _ = d.remove_list(a + 1, n)),
            Box::new(move |d| _ = d.restaurer(a + 1)),
            Box::new(move |d| _ = d.remove_task(a, n)),
            Box::new(move |d| d.lists.iter_mut().for_each(|l| l.name += "!")),
            Box::new(move |d| d.corbeille.clear()),
        ];
        let etat = |d: &Data| {
            let mut t = d.tasks.clone();
            t.sort_by_key(|t| t.id);
            (t, d.lists.clone(), d.corbeille.clone())
        };
        let mut etats = vec![etat(&d)];
        for f in &actions {
            f(&mut d);
            h.noter(&d);
            etats.push(etat(&d));
        }
        for e in etats.iter().rev().skip(1) {
            assert!(h.reculer(&mut d, false).is_some());
            assert_eq!(etat(&d), *e);
        }
        assert!(h.reculer(&mut d, false).is_none() && h.peut(true));
        for e in etats.iter().skip(1) {
            assert!(h.reculer(&mut d, true).is_some());
            assert_eq!(etat(&d), *e);
        }
        // une nouvelle action après une annulation : plus rien à refaire
        h.reculer(&mut d, false);
        d.add_task(DEFAULT_LIST, "c", n);
        h.noter(&d);
        assert!(!h.peut(true));
    }

    #[test]
    fn frappe_regroupee_et_changements_de_fond() {
        let n = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let mut d = Data::default();
        let id = d.add_task(DEFAULT_LIST, "a", n);
        let mut h = Historique::new(&d);
        for t in ["ab", "abc", "abcd"] {
            d.get_mut(id).unwrap().title = t.into();
            h.noter(&d);
        }
        // le temps du pomodoro : pas annulable, et gardé par une annulation
        d.get_mut(id).unwrap().spent = 60;
        h.noter(&d);
        assert_eq!(h.annuler.len(), 1);
        h.reculer(&mut d, false);
        assert_eq!((d.get(id).unwrap().title.as_str(), d.get(id).unwrap().spent), ("a", 60));
        for i in 0..NIVEAUX + 20 {
            d.add_task(DEFAULT_LIST, &i.to_string(), n);
            h.noter(&d);
        }
        assert_eq!(h.annuler.len(), NIVEAUX);
    }
}
