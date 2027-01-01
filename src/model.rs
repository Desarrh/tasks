//! Données et règles : listes, tâches, compteurs, Ma journée, suggestions. Sans interface.

use crate::recur::Recur;
use crate::sound::Sound;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};
use socle::tr;

/// Liste par défaut « Tâches » : jamais supprimée.
pub const DEFAULT_LIST: u64 = 1;
/// Version du fichier de données : 2 = tâches récurrentes.
pub const DATA_VERSION: u32 = 2;
/// Une occurrence terminée d'une série est effacée au bout de ce nombre de jours.
const HISTORY_DAYS: i64 = 30;
/// La corbeille garde les tâches et listes supprimées pendant ce nombre de jours.
pub const CORBEILLE_JOURS: i64 = 30;
/// Une tâche terminée reste à sa place (et annulable) pendant ce délai.
pub const UNDO_SECS: i64 = 5;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Reset {
    #[default]
    Jamais,
    Jour,
    Semaine,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Step {
    pub title: String,
    pub done: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Task {
    pub id: u64,
    pub list: u64,
    pub title: String,
    pub note: String,
    pub important: bool,
    pub due: Option<NaiveDate>,
    /// masquée jusqu'à ce jour (elle y apparaît)
    pub debut: Option<NaiveDate>,
    pub remind: Option<NaiveDateTime>,
    /// rappel déjà notifié
    pub reminded: bool,
    /// dans Ma journée ce jour-là (vidée d'elle-même le lendemain)
    pub my_day: Option<NaiveDate>,
    pub steps: Vec<Step>,
    /// étapes débloquées une à une
    pub sequential: bool,
    /// tâche à compteur : 0 = non
    pub target: u32,
    pub count: u32,
    pub reset: Reset,
    /// début de la période en cours du compteur
    pub period: Option<NaiveDate>,
    pub done_at: Option<NaiveDateTime>,
    pub created: NaiveDateTime,
    pub touched: NaiveDateTime,
    /// secondes de pomodoro (travail)
    pub spent: u64,
    /// ordre manuel dans la liste (plus grand = plus haut)
    pub order: i64,
    /// tâche récurrente : terminer cette occurrence crée la suivante
    pub repeat: Option<Recur>,
    /// occurrence suivante créée à la fin de celle-ci (pour la retirer si on annule)
    pub spawned: Option<u64>,
    /// dernier jour où l'occurrence est entrée d'elle-même dans Ma journée
    pub repeat_day: Option<NaiveDate>,
    /// occurrence reportée : son échéance et son rappel d'origine, d'où la série repart
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avant_report: Option<(NaiveDate, Option<NaiveDateTime>)>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct List {
    pub id: u64,
    pub name: String,
    /// nom d'icône (voir `app::LIST_ICONS`)
    pub icon: String,
}

/// Une suppression : une tâche seule, ou une liste et ses tâches.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Jetee {
    pub le: NaiveDateTime,
    pub liste: Option<List>,
    pub taches: Vec<Task>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// None = suivre Windows
    pub sombre: Option<bool>,
    pub sons: bool,
    /// 0..=1
    pub volume: f32,
    pub pomo_travail: u32,
    pub pomo_pause: u32,
    pub pomo_longue: u32,
    pub pomo_cycles: u32,
    pub notifications: bool,
    pub demarrage_windows: bool,
    pub suggestions_matin: bool,
    /// "fr", "en", ou "" pour suivre Windows
    pub langue: String,
    /// thème, fond, verre, accent (socle) ; l'ancien `sombre` y est converti au démarrage
    pub apparence: socle::theme::Apparence,
    /// widget flottant du pomodoro (visible pendant un pomodoro)
    pub widget: bool,
    /// opacité de son fond, 0..=1
    pub widget_fond: f32,
    pub widget_touche: String,
    pub widget_touche_main: String,
    /// raccourci de la saisie rapide, depuis n'importe quelle appli
    pub saisie_touche: String,
    /// masqué quand une appli est en plein écran
    pub widget_plein_ecran: bool,
    /// coin haut gauche en pixels ; None = coin bas droit de l'écran principal
    pub widget_pos: Option<(i32, i32)>,
    /// recherche de mises à jour (socle)
    pub maj: socle::ui::maj::Reglages,
    /// taille et place de la fenêtre principale à la dernière fermeture
    pub fenetre: Option<Fenetre>,
    /// ce que veulent dire « matin », « soir », et un rappel sans heure
    pub heure_matin: NaiveTime,
    pub heure_soir: NaiveTime,
    pub heure_rappel: NaiveTime,
}

/// Rectangle hors agrandissement (repère de `GetWindowPlacement`), et agrandie ou non.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Fenetre {
    pub rect: [i32; 4],
    pub agrandie: bool,
}

pub const fn heure(h: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, 0, 0).unwrap()
}

/// Apparence de départ : le registre sur fond uni (maquette A), accent de l'appli.
pub fn apparence_defaut() -> socle::theme::Apparence {
    socle::theme::Apparence { fond: Some(socle::theme::fond::Fond::default()), accent: socle::theme::ModeAccent::Appli, ..Default::default() }
}

/// Nom de liste en un seul mot, écrit après « # » : lettres et chiffres, le reste devient un tiret.
pub fn mot_dise(nom: &str) -> String {
    socle::fuzzy::fold(nom).split(|c: char| !c.is_alphanumeric()).filter(|m| !m.is_empty()).collect::<Vec<_>>().join("-")
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            sombre: None,
            sons: true, volume: 0.6, pomo_travail: 25, pomo_pause: 5, pomo_longue: 15, pomo_cycles: 4, notifications: true, demarrage_windows: false, suggestions_matin: true,
            langue: String::new(),
            apparence: apparence_defaut(),
            widget: true,
            widget_fond: 0.7,
            widget_touche: "Ctrl+Alt+T".into(),
            widget_touche_main: "Ctrl+Alt+W".into(),
            saisie_touche: "Ctrl+Alt+N".into(),
            widget_plein_ecran: true,
            widget_pos: None,
            maj: Default::default(),
            fenetre: None,
            heure_matin: heure(9),
            heure_soir: heure(19),
            heure_rappel: heure(9),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Data {
    pub version: u32,
    pub next_id: u64,
    /// ordre d'affichage dans la barre latérale
    pub lists: Vec<List>,
    pub tasks: Vec<Task>,
    pub settings: Settings,
    /// dernier jour où les suggestions du matin ont été proposées
    pub suggested_on: Option<NaiveDate>,
    /// secondes de pomodoro en session libre (sans tâche)
    pub free_spent: u64,
    /// tâches et listes supprimées, la plus récente à la fin
    pub corbeille: Vec<Jetee>,
    /// rappels notifiés qui attendent une réponse (gardés si l'appli est fermée)
    pub rappels: Vec<u64>,
}

impl Default for Data {
    fn default() -> Self {
        Data { version: DATA_VERSION, next_id: 2, lists: vec![List { id: DEFAULT_LIST, name: "Tâches".into(), icon: "maison".into() }], tasks: Vec::new(), settings: Settings::default(), suggested_on: None, free_spent: 0, corbeille: Vec::new(), rappels: Vec::new() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    EnRetard,
    Aujourdhui,
    Recente,
    Oubliee,
}

impl Why {
    pub fn label(self) -> &'static str {
        match self {
            Why::EnRetard => tr!("En retard"),
            Why::Aujourdhui => tr!("À échéance aujourd'hui"),
            Why::Recente => tr!("Ajoutées récemment"),
            Why::Oubliee => tr!("Oubliées depuis longtemps"),
        }
    }
}

pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

impl Task {
    pub fn is_done(&self) -> bool {
        self.done_at.is_some()
    }
    /// Terminée depuis plus de 5 s : elle descend dans « Terminées ».
    pub fn settled(&self, now: NaiveDateTime) -> bool {
        self.done_at.is_some_and(|d| (now - d).num_seconds() >= UNDO_SECS)
    }
    pub fn in_my_day(&self, today: NaiveDate) -> bool {
        self.my_day == Some(today)
    }
    /// Sa date de début n'est pas encore là : montrée seulement à part, et dans la recherche.
    pub fn masquee(&self, today: NaiveDate) -> bool {
        !self.is_done() && self.debut.is_some_and(|d| d > today)
    }
    pub fn steps_done(&self) -> usize {
        self.steps.iter().filter(|s| s.done).count()
    }
    /// Échéance choisie à la main : une série repart de là.
    pub fn dater(&mut self, due: Option<NaiveDate>) {
        (self.due, self.avant_report) = (due, None);
    }
    /// Rappel choisi à la main.
    pub fn rappeler(&mut self, r: Option<NaiveDateTime>) {
        (self.remind, self.reminded, self.avant_report) = (r, false, None);
    }
    /// Avant un report : une série garde son échéance et son rappel d'origine.
    fn retenir(&mut self) {
        if self.repeat.is_some() && self.avant_report.is_none() {
            self.avant_report = self.due.map(|d| (d, self.remind));
        }
    }
    /// Échéance d'où compter l'occurrence suivante.
    fn ancre(&self, today: NaiveDate) -> NaiveDate {
        self.avant_report.map(|a| a.0).or(self.due).unwrap_or(today)
    }
    /// Occurrence neuve au jour `due` : rappel à la même heure et au même écart (« la veille à
    /// 20 h »), étapes décochées, compteur à zéro.
    fn repartir(&mut self, due: NaiveDate) {
        self.done_at = None;
        if let Some((d, r)) = self.avant_report.take() {
            (self.due, self.remind) = (Some(d), r);
        }
        // « masquée jusqu'à 3 jours avant » : le même écart pour chaque occurrence
        self.debut = self.debut.zip(self.due).map(|(b, d)| due - (d - b));
        let ancienne = self.due.replace(due);
        self.remind = self.remind.map(|r| (due + (r.date() - ancienne.unwrap_or(r.date()))).and_time(r.time()));
        (self.reminded, self.my_day, self.repeat_day, self.spawned, self.period, self.count) = (false, None, None, None, None, 0);
        self.steps.iter_mut().for_each(|s| s.done = false);
    }
    /// Index de la prochaine étape à faire (mode une à une).
    pub fn next_step(&self) -> Option<usize> {
        self.steps.iter().position(|s| !s.done)
    }
}

impl Data {
    pub fn get(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }
    pub fn list(&self, id: u64) -> Option<&List> {
        self.lists.iter().find(|l| l.id == id)
    }
    pub fn list_name(&self, id: u64) -> &str {
        self.list(id).map_or(tr!("Tâches"), |l| self.list_label(l))
    }
    /// Nom affiché : la liste par défaut suit la langue (elle ne peut pas être renommée).
    pub fn list_label<'a>(&self, l: &'a List) -> &'a str {
        if l.id == DEFAULT_LIST && l.name == "Tâches" { tr!("Tâches") } else { &l.name }
    }
    /// Liste par nom, enregistré ou affiché, sans accents ni casse.
    /// Liste de ce nom, aux accents et majuscules près ; `#maison-et-jardin` trouve « Maison et jardin ».
    pub fn find_list(&self, name: &str) -> Option<u64> {
        let trouver = |forme: fn(&str) -> String| {
            let f = forme(name);
            self.lists.iter().find(|l| forme(&l.name) == f || forme(self.list_label(l)) == f).map(|l| l.id)
        };
        trouver(socle::fuzzy::fold).or_else(|| trouver(mot_dise))
    }
    fn fresh_id(&mut self) -> u64 {
        let id = self.next_id.max(2);
        self.next_id = id + 1;
        id
    }

    pub fn add_list(&mut self, name: &str) -> u64 {
        let id = self.fresh_id();
        self.lists.push(List { id, name: name.trim().to_string(), icon: "liste".into() });
        id
    }

    /// Liste par nom (insensible aux accents et à la casse), créée au besoin.
    pub fn list_by_name(&mut self, name: &str) -> u64 {
        self.find_list(name).unwrap_or_else(|| self.add_list(name))
    }

    /// Met une liste et ses tâches à la corbeille (jamais la liste par défaut).
    pub fn remove_list(&mut self, id: u64, now: NaiveDateTime) -> bool {
        if id == DEFAULT_LIST {
            return false;
        }
        let Some(i) = self.lists.iter().position(|l| l.id == id) else { return false };
        let liste = self.lists.remove(i);
        let (taches, reste) = std::mem::take(&mut self.tasks).into_iter().partition(|t| t.list == id);
        self.tasks = reste;
        self.corbeille.push(Jetee { le: now, liste: Some(liste), taches });
        true
    }

    /// Met une tâche à la corbeille.
    pub fn remove_task(&mut self, id: u64, now: NaiveDateTime) -> bool {
        let Some(i) = self.tasks.iter().position(|t| t.id == id) else { return false };
        let t = self.tasks.remove(i);
        self.corbeille.push(Jetee { le: now, liste: None, taches: vec![t] });
        true
    }

    /// Sort de la corbeille la tâche ou la liste `id` (la liste revient avec ses tâches ; une
    /// tâche dont la liste n'existe plus va dans la liste par défaut).
    pub fn restaurer(&mut self, id: u64) -> bool {
        let est = |j: &Jetee| match &j.liste {
            Some(l) => l.id == id,
            None => j.taches.iter().any(|t| t.id == id),
        };
        let Some(i) = self.corbeille.iter().rposition(est) else { return false };
        let j = self.corbeille.remove(i);
        self.lists.extend(j.liste);
        for mut t in j.taches {
            if self.list(t.list).is_none() {
                t.list = DEFAULT_LIST;
            }
            self.tasks.push(t);
        }
        true
    }

    pub fn add_task(&mut self, list: u64, title: &str, now: NaiveDateTime) -> u64 {
        let id = self.fresh_id();
        let order = self.tasks.iter().filter(|t| t.list == list).map(|t| t.order).max().unwrap_or(0) + 1;
        self.tasks.push(Task { id, list, title: title.trim().to_string(), created: now, touched: now, order, ..Default::default() });
        id
    }

    /// Ajout depuis une saisie naturelle (fenêtre et ligne de commande). None si titre vide.
    pub fn add_text(&mut self, text: &str, default_list: u64, now: NaiveDateTime) -> Option<u64> {
        let p = crate::nlp::parse(text, now);
        if p.title.trim().is_empty() {
            return None;
        }
        let list = match &p.list {
            Some(name) => self.list_by_name(name),
            None if self.list(default_list).is_some() => default_list,
            None => DEFAULT_LIST,
        };
        let id = self.add_task(list, &p.title, now);
        let t = self.get_mut(id)?;
        t.due = p.due;
        t.debut = p.debut;
        t.remind = p.remind;
        t.important = p.important;
        // « ce matin » dit l'après-midi : noté, mais il n'y a plus rien à faire sonner
        t.reminded = p.remind.is_some_and(|r| r <= now);
        if let Some(k) = p.target {
            (t.target, t.reset) = (k, p.reset);
        }
        t.repeat = p.repeat;
        if t.repeat.is_some() && t.due == Some(now.date()) {
            (t.my_day, t.repeat_day) = (t.due, t.due);
        }
        Some(id)
    }

    /// Coche ou décoche (ou fait avancer un compteur). Renvoie le son à jouer.
    pub fn toggle(&mut self, id: u64, now: NaiveDateTime) -> Option<Sound> {
        let t = self.get_mut(id)?;
        t.touched = now;
        let sound = if t.is_done() {
            t.done_at = None;
            if t.target > 0 && t.count >= t.target {
                t.count = t.target - 1;
            }
            None
        } else if t.target > 0 {
            t.count += 1;
            if t.count >= t.target {
                t.count = t.target;
                t.done_at = Some(now);
                Some(Sound::Final)
            } else {
                Some(Sound::Step(t.count, t.target))
            }
        } else {
            t.done_at = Some(now);
            Some(Sound::Done)
        };
        self.sync_series(id, now);
        sound
    }

    /// Recule d'un cran un compteur (annuler un appui en trop).
    pub fn count_back(&mut self, id: u64, now: NaiveDateTime) {
        if let Some(t) = self.get_mut(id)
            && t.target > 0 && t.count > 0 {
                t.count -= 1;
                t.done_at = None;
                t.touched = now;
                self.sync_series(id, now);
            }
    }

    /// Coche ou décoche une étape. En mode une à une, la dernière étape termine la tâche.
    pub fn toggle_step(&mut self, id: u64, i: usize, now: NaiveDateTime) -> Option<Sound> {
        let t = self.get_mut(id)?;
        let n = t.steps.len() as u32;
        let s = t.steps.get_mut(i)?;
        s.done = !s.done;
        let done = s.done;
        t.touched = now;
        if !done {
            if t.sequential {
                t.done_at = None;
                self.sync_series(id, now);
            }
            return None;
        }
        let k = t.steps_done() as u32;
        if k == n && t.sequential {
            t.done_at = Some(now);
            self.sync_series(id, now);
            return Some(Sound::Final);
        }
        Some(Sound::Step(k, n))
    }

    /// Règle une tâche récurrente (ou la retire). Sans échéance, la première occurrence en devient
    /// une ; la règle est fixée sur cette date (« chaque semaine » = « chaque mercredi »).
    pub fn set_repeat(&mut self, id: u64, rule: Option<Recur>, today: NaiveDate) {
        let Some(t) = self.get_mut(id) else { return };
        let Some(r) = rule else {
            t.repeat = None;
            return;
        };
        let due = t.due.or_else(|| r.first_from(today)).unwrap_or(today);
        t.dater(Some(due));
        t.repeat = Some(r.pinned(due));
        if due == today {
            (t.my_day, t.repeat_day) = (Some(today), Some(today));
        }
    }

    /// Tâche récurrente terminée : l'occurrence suivante est créée ; rouverte : elle est retirée.
    fn sync_series(&mut self, id: u64, now: NaiveDateTime) {
        let Some(t) = self.get(id) else { return };
        if t.is_done() {
            self.spawn_next(id, now);
        } else if let Some(next) = t.spawned {
            // la suivante est retirée si personne n'y a touché ; modifiée ou terminée, elle est gardée
            // et cette tâche sort de la série
            let open = self.get(next).is_some_and(|n| !n.is_done() && n.touched == n.created);
            if open {
                self.tasks.retain(|x| x.id != next);
            }
            if let Some(t) = self.get_mut(id) {
                t.spawned = None;
                if !open {
                    t.repeat = None;
                }
            }
        }
    }

    /// Crée l'occurrence qui suit `id` : après son échéance et après aujourd'hui, donc une seule
    /// tâche en retard même après des vacances. Étapes décochées, compteur et temps à zéro.
    fn spawn_next(&mut self, id: u64, now: NaiveDateTime) {
        let today = now.date();
        let Some(t) = self.get(id).filter(|t| t.spawned.is_none()) else { return };
        let Some(rule) = t.repeat.clone() else { return };
        let Some(next) = rule.suivante(t.ancre(today), today) else { return };
        let mut n = t.clone();
        let new_id = self.fresh_id();
        n.id = new_id;
        n.repartir(next);
        (n.spent, n.created, n.touched) = (0, now, now);
        self.tasks.push(n);
        if let Some(t) = self.get_mut(id) {
            t.spawned = Some(new_id);
        }
    }

    /// Série : passe l'occurrence en cours sans la cocher (une occurrence en retard avance à la
    /// prochaine, aujourd'hui compris). None s'il n'y a pas de série, ou plus d'occurrence après.
    pub fn sauter(&mut self, id: u64, now: NaiveDateTime) -> Option<NaiveDate> {
        let today = now.date();
        let t = self.get_mut(id).filter(|t| !t.is_done())?;
        let due = t.due.unwrap_or(today);
        let r = t.repeat.as_ref()?;
        let next = if r.apres { r.suivante(due, due.max(today)) } else { r.next_after(t.ancre(today), due.max(today.pred_opt()?)) }?;
        t.repartir(next);
        t.touched = now;
        self.roll(today);
        Some(next)
    }

    /// Série en pause : la prochaine occurrence est la première à partir de `jusqu`.
    pub fn pause(&mut self, id: u64, jusqu: NaiveDate, now: NaiveDateTime) -> Option<NaiveDate> {
        let t = self.get_mut(id).filter(|t| !t.is_done())?;
        let due = t.due.unwrap_or(now.date());
        let r = t.repeat.as_ref()?;
        if due >= jusqu {
            return Some(due);
        }
        let next = if r.apres { Some(jusqu).filter(|j| r.until.is_none_or(|u| *j <= u)) } else { r.next_after(t.ancre(due), jusqu.pred_opt()?) }?;
        t.repartir(next);
        t.touched = now;
        self.roll(now.date());
        Some(next)
    }

    /// Tâche en retard remise à aujourd'hui ; un rappel garde son heure et sonnera s'il est à venir.
    pub fn rattraper(&mut self, id: u64, today: NaiveDate, now: NaiveDateTime) {
        let Some(t) = self.get_mut(id) else { return };
        t.retenir();
        if t.due.is_some() || t.remind.is_none() {
            t.due = Some(today);
        }
        if let Some(r) = t.remind.map(|r| today.and_time(r.time())) {
            (t.remind, t.reminded) = (Some(r), r <= now);
        }
        t.touched = now;
    }

    /// Reporte au jour `d`. Avec une heure, c'est surtout le rappel qui bouge : l'échéance ne suit
    /// que si elle serait dépassée. Sans heure, l'échéance change et le rappel garde son heure.
    pub fn reporter(&mut self, id: u64, d: NaiveDate, h: Option<NaiveTime>, now: NaiveDateTime) -> bool {
        let Some(t) = self.get_mut(id) else { return false };
        t.retenir();
        if h.is_none() || t.due.is_some_and(|x| x < d) {
            t.due = Some(d);
        }
        if let Some(h) = h.or(t.remind.map(|r| r.time())) {
            (t.remind, t.reminded) = (Some(d.and_time(h)), false);
        }
        t.touched = now;
        true
    }

    /// Ajoute une étape ; une tâche « une à une » terminée se rouvre, comme quand on la décoche.
    pub fn ajouter_etape(&mut self, id: u64, titre: &str, now: NaiveDateTime) {
        let Some(t) = self.get_mut(id) else { return };
        t.steps.push(Step { title: titre.trim().to_string(), done: false });
        t.touched = now;
        if t.sequential && t.is_done() {
            t.done_at = None;
            self.sync_series(id, now);
        }
    }

    /// Changement de jour ou de semaine : les compteurs à remise à zéro repartent, avec leur rappel.
    pub fn roll(&mut self, today: NaiveDate) {
        for t in &mut self.tasks {
            // occurrence terminée d'une série : la suivante existe déjà, celle-ci reste faite
            if t.repeat.is_some() && t.is_done() {
                continue;
            }
            let start = match t.reset {
                Reset::Jamais => continue,
                Reset::Jour => today,
                Reset::Semaine => week_start(today),
            };
            if t.period != Some(start) {
                if t.period.is_some() {
                    t.count = 0;
                    t.done_at = None;
                    // au même moment de la nouvelle période ; une série, elle, a sa prochaine date
                    let pas = if t.reset == Reset::Jour { 1 } else { 7 };
                    let recule = |d: NaiveDate| Duration::days(((start - d).num_days() + pas - 1).max(0) / pas * pas);
                    if t.repeat.is_none() {
                        t.due = t.due.map(|d| d + recule(d));
                        if let Some(r) = t.remind.filter(|r| r.date() < start) {
                            (t.remind, t.reminded) = (Some(r + recule(r.date())), false);
                        }
                    }
                }
                t.period = Some(start);
            }
        }
        // tâches récurrentes : l'occurrence du jour entre d'elle-même dans Ma journée (une fois)
        for t in self.tasks.iter_mut().filter(|t| t.repeat.is_some() && !t.is_done() && t.due == Some(today)) {
            if t.repeat_day != Some(today) {
                (t.my_day, t.repeat_day) = (Some(today), Some(today));
            }
        }
        // occurrences terminées depuis longtemps : plus d'historique à garder
        self.tasks.retain(|t| t.spawned.is_none() || t.done_at.is_none_or(|d| (today - d.date()).num_days() <= HISTORY_DAYS));
        self.corbeille.retain(|j| (today - j.le.date()).num_days() <= CORBEILLE_JOURS);
    }

    /// Rappels arrivés à échéance et pas encore notifiés (marqués notifiés).
    pub fn due_reminders(&mut self, now: NaiveDateTime) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        for t in &mut self.tasks {
            if !t.reminded && !t.is_done() && t.remind.is_some_and(|r| r <= now) {
                t.reminded = true;
                out.push((t.id, t.title.clone()));
            }
        }
        out
    }

    /// Rappel notifié, ni traité ni reporté.
    pub fn rappel_en_attente(&self, id: u64) -> bool {
        self.get(id).is_some_and(|t| t.reminded && t.remind.is_some() && !t.is_done())
    }

    /// Prochain rappel à venir (pour réveiller la boucle juste à temps).
    pub fn next_reminder(&self) -> Option<NaiveDateTime> {
        self.tasks.iter().filter(|t| !t.reminded && !t.is_done()).filter_map(|t| t.remind).min()
    }

    /// Suggestions pour Ma journée, comme le panneau de To Do.
    pub fn suggestions(&self, now: NaiveDateTime) -> Vec<(u64, Why)> {
        let today = now.date();
        let mut out: Vec<(u64, Why, i64)> = Vec::new();
        for t in self.tasks.iter().filter(|t| !t.is_done() && !t.in_my_day(today) && !t.masquee(today)) {
            let why = match t.due {
                Some(d) if d < today => Some(Why::EnRetard),
                Some(d) if d == today => Some(Why::Aujourdhui),
                _ if t.remind.is_some_and(|r| r.date() == today) => Some(Why::Aujourdhui),
                // ajoutée, ou apparue à sa date de début, depuis moins de deux jours
                _ if now - t.created < Duration::days(2) || t.debut.is_some_and(|b| (today - b).num_days() < 2) => Some(Why::Recente),
                _ if now - t.touched > Duration::days(14) => Some(Why::Oubliee),
                _ => None,
            };
            if let Some(w) = why {
                let key = match w {
                    Why::EnRetard => t.due.map_or(0, |d| d.num_days_from_ce() as i64),
                    Why::Oubliee => t.touched.and_utc().timestamp(),
                    _ => -t.created.and_utc().timestamp(),
                };
                out.push((t.id, w, key));
            }
        }
        out.sort_by_key(|&(_, w, k)| (w as u8, k));
        out.truncate(20);
        out.into_iter().map(|(id, w, _)| (id, w)).collect()
    }

    /// Déplace `id` juste avant `before` dans sa liste (ordre manuel).
    pub fn reorder(&mut self, id: u64, before: u64) {
        let Some(list) = self.get(before).map(|t| t.list) else { return };
        if let Some(t) = self.get_mut(id) {
            t.list = list;
        }
        let mut ids: Vec<(i64, u64)> = self.tasks.iter().filter(|t| t.list == list && t.id != id).map(|t| (t.order, t.id)).collect();
        ids.sort_by(|a, b| b.cmp(a));
        let mut seq: Vec<u64> = ids.into_iter().map(|x| x.1).collect();
        let at = seq.iter().position(|&x| x == before).unwrap_or(0);
        seq.insert(at, id);
        let n = seq.len() as i64;
        for (i, tid) in seq.into_iter().enumerate() {
            if let Some(t) = self.get_mut(tid) {
                t.order = n - i as i64;
            }
        }
    }

    /// Copie d'une tâche, juste au-dessus d'elle : à faire, étapes décochées, hors de la série.
    pub fn dupliquer(&mut self, id: u64, now: NaiveDateTime) -> Option<u64> {
        let mut t = self.get(id)?.clone();
        (t.id, t.created, t.touched) = (self.fresh_id(), now, now);
        (t.done_at, t.count, t.spent, t.spawned, t.avant_report) = (None, 0, 0, None, None);
        t.steps.iter_mut().for_each(|s| s.done = false);
        t.reminded |= t.remind.is_some_and(|r| r <= now);
        let neuve = t.id;
        self.tasks.push(t);
        self.reorder(neuve, id);
        Some(neuve)
    }

    /// Change une tâche de liste ; elle arrive en haut.
    pub fn move_to(&mut self, id: u64, list: u64) {
        let order = self.tasks.iter().filter(|t| t.list == list).map(|t| t.order).max().unwrap_or(0) + 1;
        if let Some(t) = self.get_mut(id) {
            (t.list, t.order) = (list, order);
        }
    }

    /// Déplace la liste `id` juste avant `before` dans la barre latérale.
    pub fn move_list(&mut self, id: u64, before: u64) {
        let Some(from) = self.lists.iter().position(|l| l.id == id) else { return };
        let l = self.lists.remove(from);
        let at = self.lists.iter().position(|l| l.id == before).unwrap_or(self.lists.len());
        self.lists.insert(at, l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(d: u32, h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, d).unwrap().and_hms_opt(h, 0, 0).unwrap()
    }

    #[test]
    fn cocher_et_annuler() {
        let mut d = Data::default();
        let id = d.add_task(DEFAULT_LIST, "  pain ", at(25, 10));
        assert_eq!(d.get(id).unwrap().title, "pain");
        assert_eq!(d.toggle(id, at(25, 10)), Some(Sound::Done));
        assert!(!d.get(id).unwrap().settled(at(25, 10)));
        assert!(d.get(id).unwrap().settled(at(25, 11)));
        assert_eq!(d.toggle(id, at(25, 10)), None);
        assert!(!d.get(id).unwrap().is_done());
    }

    #[test]
    fn compteur_et_remise_a_zero() {
        let mut d = Data::default();
        let id = d.add_task(DEFAULT_LIST, "pompes", at(25, 10));
        d.get_mut(id).unwrap().target = 3;
        d.get_mut(id).unwrap().reset = Reset::Jour;
        d.roll(at(25, 10).date());
        assert_eq!(d.toggle(id, at(25, 10)), Some(Sound::Step(1, 3)));
        assert_eq!(d.toggle(id, at(25, 10)), Some(Sound::Step(2, 3)));
        assert_eq!(d.toggle(id, at(25, 10)), Some(Sound::Final));
        assert!(d.get(id).unwrap().is_done());
        // décocher revient à 2/3
        d.toggle(id, at(25, 10));
        assert_eq!(d.get(id).unwrap().count, 2);
        d.toggle(id, at(25, 10));
        d.roll(at(25, 23).date());
        assert!(d.get(id).unwrap().is_done(), "même jour : rien ne bouge");
        d.roll(at(26, 7).date());
        let t = d.get(id).unwrap();
        assert_eq!((t.count, t.is_done()), (0, false), "nouveau jour : compteur à zéro");
        // semaine : du mercredi au dimanche rien, lundi remise
        let w = d.add_task(DEFAULT_LIST, "lessive", at(25, 10));
        d.get_mut(w).unwrap().target = 2;
        d.get_mut(w).unwrap().reset = Reset::Semaine;
        d.roll(at(25, 10).date());
        d.toggle(w, at(25, 10));
        d.roll(at(29, 10).date());
        assert_eq!(d.get(w).unwrap().count, 1);
        d.roll(at(30, 10).date());
        assert_eq!(d.get(w).unwrap().count, 0);
    }

    #[test]
    fn etapes_une_a_une() {
        let mut d = Data::default();
        let id = d.add_task(DEFAULT_LIST, "déménager", at(25, 10));
        {
            let t = d.get_mut(id).unwrap();
            t.sequential = true;
            t.steps = ["cartons", "camion", "clés"].iter().map(|s| Step { title: s.to_string(), done: false }).collect();
        }
        assert_eq!(d.get(id).unwrap().next_step(), Some(0));
        assert_eq!(d.toggle_step(id, 0, at(25, 10)), Some(Sound::Step(1, 3)));
        assert_eq!(d.get(id).unwrap().next_step(), Some(1));
        d.toggle_step(id, 1, at(25, 10));
        assert_eq!(d.toggle_step(id, 2, at(25, 10)), Some(Sound::Final));
        assert!(d.get(id).unwrap().is_done());
        d.toggle_step(id, 2, at(25, 10));
        assert!(!d.get(id).unwrap().is_done());
    }

    #[test]
    fn ma_journee_et_suggestions() {
        let mut d = Data::default();
        let now = at(25, 8);
        let late = d.add_task(DEFAULT_LIST, "en retard", at(1, 8));
        d.get_mut(late).unwrap().due = Some(at(20, 0).date());
        let today = d.add_task(DEFAULT_LIST, "aujourd'hui", at(1, 8));
        d.get_mut(today).unwrap().due = Some(now.date());
        let recent = d.add_task(DEFAULT_LIST, "récente", at(24, 20));
        let old = d.add_task(DEFAULT_LIST, "oubliée", at(1, 8));
        let quiet = d.add_task(DEFAULT_LIST, "rien", at(20, 8));
        let mine = d.add_task(DEFAULT_LIST, "déjà", at(24, 20));
        d.get_mut(mine).unwrap().my_day = Some(now.date());
        let s = d.suggestions(now);
        let ids: Vec<u64> = s.iter().map(|x| x.0).collect();
        assert_eq!(ids, vec![late, today, recent, old]);
        assert!(!ids.contains(&quiet) && !ids.contains(&mine));
        // Ma journée se vide le lendemain
        assert!(d.get(mine).unwrap().in_my_day(now.date()));
        assert!(!d.get(mine).unwrap().in_my_day(at(26, 8).date()));
    }

    #[test]
    fn serie_terminer_et_annuler() {
        use crate::recur::{Kind, Recur};
        let mut d = Data::default();
        let id = d.add_task(DEFAULT_LIST, "arroser", at(25, 8));
        {
            let t = d.get_mut(id).unwrap();
            t.repeat = Some(Recur::new(Kind::Week(0b1), 1)); // tous les lundis
            t.due = Some(at(23, 0).date()); // lundi 23
            t.remind = Some(at(23, 9));
            t.important = true;
            t.steps = vec![Step { title: "a".into(), done: false }, Step { title: "b".into(), done: false }];
            t.steps[0].done = true;
            t.spent = 600;
        }
        // finie le mercredi 25, en retard : la suivante est le lundi 30, une seule
        assert_eq!(d.toggle(id, at(25, 10)), Some(Sound::Done));
        assert_eq!(d.tasks.len(), 2);
        let next = d.get(d.get(id).unwrap().spawned.unwrap()).unwrap().clone();
        assert_eq!(next.due, Some(at(30, 0).date()));
        assert_eq!(next.remind, Some(at(30, 9)), "même heure de rappel");
        assert!(next.important && !next.is_done() && !next.reminded);
        assert!(next.steps.iter().all(|s| !s.done), "étapes décochées");
        assert_eq!((next.spent, next.count), (0, 0));
        assert!(next.repeat.is_some() && next.spawned.is_none());
        // annuler : la suivante disparaît, l'état d'avant revient
        assert_eq!(d.toggle(id, at(25, 11)), None);
        assert_eq!(d.tasks.len(), 1);
        let t = d.get(id).unwrap();
        assert!(!t.is_done() && t.spawned.is_none() && t.repeat.is_some() && t.due == Some(at(23, 0).date()));
        // recocher recrée la suivante, un seul fois même si on coche deux fois de suite
        d.toggle(id, at(25, 12));
        d.toggle(id, at(25, 12));
        d.toggle(id, at(25, 12));
        assert_eq!(d.tasks.len(), 2);
        // la suivante a été modifiée : annuler la coche la garde, l'ancienne sort de la série
        let n = d.get(id).unwrap().spawned.unwrap();
        d.get_mut(n).unwrap().touched = at(26, 9);
        d.toggle(id, at(26, 10));
        assert_eq!(d.tasks.len(), 2);
        let t = d.get(id).unwrap();
        assert!(d.get(n).is_some() && t.repeat.is_none() && t.spawned.is_none() && !t.is_done());
        // la suivante déjà terminée : pareil
        let g = d.add_task(DEFAULT_LIST, "gym", at(25, 8));
        let t = d.get_mut(g).unwrap();
        (t.repeat, t.due) = (Some(Recur::new(Kind::Week(0b1), 1)), Some(at(23, 0).date()));
        d.toggle(g, at(25, 10));
        let n = d.get(g).unwrap().spawned.unwrap();
        d.toggle(n, at(30, 10));
        let avant = d.tasks.len();
        d.toggle(g, at(30, 11));
        assert_eq!(d.tasks.len(), avant);
        assert!(d.get(g).unwrap().repeat.is_none() && d.get(n).unwrap().is_done());
        // fin de série : plus de suivante après la date limite
        let f = d.add_task(DEFAULT_LIST, "cours", at(25, 8));
        let mut r = Recur::new(Kind::Day, 1);
        r.until = Some(at(26, 0).date());
        let t = d.get_mut(f).unwrap();
        (t.repeat, t.due) = (Some(r), Some(at(26, 0).date()));
        let avant = d.tasks.len();
        d.toggle(f, at(26, 10));
        assert_eq!(d.tasks.len(), avant);
    }

    #[test]
    fn sauter_et_mettre_en_pause() {
        let mut d = Data::default();
        let jour = |j: u32| at(j, 0).date(); // novembre 2026, le 25 est un mercredi
        let id = d.add_text("standup tous les jours ouvrés à 9h", DEFAULT_LIST, at(25, 8)).unwrap();
        assert_eq!(d.sauter(id, at(25, 8)), Some(jour(26)));
        let t = d.get(id).unwrap();
        assert_eq!((t.due, t.remind, t.in_my_day(jour(25))), (Some(jour(26)), Some(at(26, 9)), false));
        assert_eq!(d.tasks.len(), 1, "sauter ne laisse pas de trace");
        // en retard depuis jeudi : sauter le samedi 28 mène au lundi 30 ; le lundi, à lundi
        d.get_mut(id).unwrap().due = Some(jour(26));
        assert_eq!(d.sauter(id, at(30, 8)), Some(jour(30)));
        assert!(d.get(id).unwrap().in_my_day(jour(30)), "l'occurrence du jour entre dans Ma journée");
        // pause : première occurrence à partir de la date, samedi 12 décembre -> lundi 14
        let sam = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        assert_eq!(d.pause(id, sam, at(30, 8)), NaiveDate::from_ymd_opt(2026, 12, 14));
        assert_eq!(d.pause(id, sam, at(30, 8)), NaiveDate::from_ymd_opt(2026, 12, 14), "déjà après : rien ne bouge");
        // après avoir coché : 10 jours après la coche, même en retard
        let a = d.add_text("filtre tous les 10 jours après avoir coché", DEFAULT_LIST, at(1, 8)).unwrap();
        d.toggle(a, at(15, 8));
        let n = d.get(a).unwrap().spawned.unwrap();
        assert_eq!(d.get(n).unwrap().due, Some(jour(25)));
        assert_eq!(d.sauter(n, at(16, 8)), NaiveDate::from_ymd_opt(2026, 12, 5));
        assert_eq!(d.pause(n, sam, at(16, 8)), Some(sam));
        // fin de série, ou pas de série : rien
        let f = d.add_text("cours tous les jours jusqu'au 26/11/2026", DEFAULT_LIST, at(25, 8)).unwrap();
        assert_eq!((d.sauter(f, at(25, 8)), d.sauter(f, at(25, 8))), (Some(jour(26)), None));
        let x = d.add_task(DEFAULT_LIST, "x", at(25, 8));
        assert_eq!((d.sauter(x, at(25, 8)), d.pause(x, sam, at(25, 8))), (None, None));
    }

    #[test]
    fn masquee_jusqu_au_debut() {
        let mut d = Data::default();
        let id = d.add_text("pneus à partir du 28/11/2026", DEFAULT_LIST, at(25, 8)).unwrap();
        let t = d.get(id).unwrap();
        assert_eq!((t.title.as_str(), t.debut, t.due), ("pneus", Some(at(28, 0).date()), None));
        assert!(t.masquee(at(27, 0).date()) && !t.masquee(at(28, 0).date()));
        assert!(d.suggestions(at(25, 9)).is_empty() && !d.suggestions(at(28, 9)).is_empty());
        // série : chaque occurrence apparaît 2 jours avant son échéance
        let s = d.add_text("loyer tous les lundis", DEFAULT_LIST, at(25, 8)).unwrap();
        d.get_mut(s).unwrap().debut = Some(at(28, 0).date()); // échéance le 30
        d.toggle(s, at(30, 8));
        let n = d.get(d.get(s).unwrap().spawned.unwrap()).unwrap();
        assert_eq!((n.due, n.debut), (NaiveDate::from_ymd_opt(2026, 12, 7), NaiveDate::from_ymd_opt(2026, 12, 5)));
    }

    #[test]
    fn reporter_echeance_et_rappel() {
        let mut d = Data::default();
        let id = d.add_text("appeler 27/11/2026 18h", DEFAULT_LIST, at(25, 8)).unwrap();
        d.get_mut(id).unwrap().reminded = true;
        // une heure plus tard : l'échéance, plus loin, ne recule pas
        d.reporter(id, at(25, 0).date(), Some(at(25, 9).time()), at(25, 8));
        let t = d.get(id).unwrap();
        assert_eq!((t.due, t.remind, t.reminded), (Some(at(27, 0).date()), Some(at(25, 9)), false));
        // une date seule : échéance et rappel, à la même heure
        d.reporter(id, at(30, 0).date(), None, at(25, 8));
        let t = d.get(id).unwrap();
        assert_eq!((t.due, t.remind), (Some(at(30, 0).date()), Some(at(30, 9))));
    }

    #[test]
    fn regler_une_serie() {
        use crate::recur::{Kind, Recur};
        let mut d = Data::default();
        let today = at(25, 8).date(); // mercredi
        let id = d.add_task(DEFAULT_LIST, "x", at(25, 8));
        d.set_repeat(id, Some(Recur::new(Kind::Week(0), 1)), today);
        let t = d.get(id).unwrap();
        assert_eq!((t.due, t.repeat.as_ref().map(|r| r.kind)), (Some(today), Some(Kind::Week(0b100))));
        assert!(t.in_my_day(today), "l'occurrence du jour est dans Ma journée");
        d.set_repeat(id, None, today);
        assert!(d.get(id).unwrap().repeat.is_none());
        // avec une échéance : la règle part d'elle
        d.get_mut(id).unwrap().due = Some(NaiveDate::from_ymd_opt(2026, 12, 20).unwrap()); // dimanche
        d.set_repeat(id, Some(Recur::new(Kind::Month(0), 1)), today);
        assert_eq!(d.get(id).unwrap().repeat.as_ref().map(|r| r.kind), Some(Kind::Month(20)));
    }

    #[test]
    fn serie_compteur_et_ma_journee() {
        use crate::recur::{Kind, Recur};
        let mut d = Data::default();
        let id = d.add_task(DEFAULT_LIST, "pompes", at(25, 8));
        let t = d.get_mut(id).unwrap();
        (t.target, t.repeat, t.due) = (2, Some(Recur::new(Kind::Day, 1)), Some(at(25, 0).date()));
        d.roll(at(25, 8).date());
        assert!(d.get(id).unwrap().in_my_day(at(25, 8).date()), "l'occurrence du jour entre dans Ma journée");
        d.toggle(id, at(25, 9));
        assert_eq!(d.tasks.len(), 1, "pas de suivante avant la fin du compteur");
        d.toggle(id, at(25, 9));
        assert_eq!(d.tasks.len(), 2);
        let next = d.get(id).unwrap().spawned.unwrap();
        assert_eq!(d.get(next).unwrap().count, 0);
        d.roll(at(26, 7).date());
        assert!(d.get(next).unwrap().in_my_day(at(26, 7).date()));
        // sortie de Ma journée à la main : elle n'y revient pas le même jour
        d.get_mut(next).unwrap().my_day = None;
        d.roll(at(26, 7).date());
        assert!(!d.get(next).unwrap().in_my_day(at(26, 7).date()));
        // historique : l'occurrence terminée disparaît après 30 jours
        d.roll(NaiveDate::from_ymd_opt(2027, 1, 5).unwrap());
        assert!(d.get(id).is_none() && d.get(next).is_some());
    }

    fn serie(regle: &str, due: NaiveDate, rappel: Option<NaiveDateTime>, now: NaiveDateTime) -> (Data, u64) {
        let mut d = Data::default();
        let id = d.add_text(&format!("x {regle}"), DEFAULT_LIST, now).unwrap();
        let t = d.get_mut(id).unwrap();
        t.dater(Some(due));
        t.rappeler(rappel);
        (d, id)
    }
    fn ouverte(d: &Data) -> &Task {
        let v: Vec<&Task> = d.tasks.iter().filter(|t| !t.is_done()).collect();
        assert_eq!(v.len(), 1, "une seule occurrence ouverte");
        v[0]
    }

    /// D8 : la série gardait l'heure et le jour du report.
    #[test]
    fn reporter_ne_decale_pas_la_serie() {
        let j = |d: u32| at(d, 0).date();
        let (mut d, id) = serie("tous les jours", j(25), Some(at(25, 9)), at(25, 8));
        d.reporter(id, j(25), Some(at(25, 23).time()), at(25, 22));
        d.reporter(id, j(26), Some(at(26, 1).time()), at(25, 23)); // deux fois : l'origine reste la première
        d.toggle(id, at(26, 2));
        assert_eq!((ouverte(&d).due, ouverte(&d).remind), (Some(j(27)), Some(at(27, 9))));
        // « tous les 3 jours » reportée d'un jour : le rythme ne bouge pas
        let (mut d, id) = serie("tous les 3 jours", j(24), None, at(24, 8));
        d.reporter(id, j(25), None, at(24, 9));
        d.toggle(id, at(25, 9));
        assert_eq!((ouverte(&d).due, ouverte(&d).avant_report), (Some(j(27)), None));
        // sautée après un report : après la date reportée
        let (mut d, id) = serie("tous les jours", j(24), Some(at(24, 9)), at(24, 8));
        d.reporter(id, j(26), Some(at(26, 15).time()), at(24, 9));
        d.sauter(id, at(24, 10));
        assert_eq!(d.get(id).map(|t| (t.due, t.remind)), Some((Some(j(27)), Some(at(27, 9)))));
        // date choisie à la main : la série repart bien de là
        let (mut d, id) = serie("tous les 3 jours", j(24), None, at(24, 8));
        d.reporter(id, j(25), None, at(24, 9));
        d.get_mut(id).unwrap().dater(Some(j(25)));
        d.toggle(id, at(25, 9));
        assert_eq!(ouverte(&d).due, Some(j(28)));
        // une tâche simple ne retient rien
        let id = d.add_task(DEFAULT_LIST, "y", at(24, 8));
        d.reporter(id, j(25), None, at(24, 9));
        assert!(d.get(id).unwrap().avant_report.is_none());
    }

    /// D9 : « la veille à 20 h » sonnait le jour même dès la deuxième fois.
    #[test]
    fn rappel_la_veille_garde_son_ecart() {
        let j = |d: u32| at(d, 0).date();
        let (mut d, id) = serie("tous les jours", j(25), Some(at(24, 20)), at(24, 8));
        d.toggle(id, at(25, 9));
        assert_eq!((ouverte(&d).due, ouverte(&d).remind), (Some(j(26)), Some(at(25, 20))));
    }

    /// D10 : une copie de plus chaque jour ; D11 : l'habitude ne sonnait que le premier jour.
    #[test]
    fn remise_a_zero_chaque_jour() {
        let j = |d: u32| at(d, 0).date();
        let (mut d, id) = serie("tous les jours", j(20), None, at(20, 8));
        let t = d.get_mut(id).unwrap();
        (t.target, t.reset) = (2, Reset::Jour);
        for jour in 20..26 {
            d.roll(j(jour));
            let id = ouverte(&d).id;
            d.toggle(id, at(jour, 9));
            d.toggle(id, at(jour, 10));
        }
        d.roll(j(26));
        assert_eq!((ouverte(&d).due, ouverte(&d).count), (Some(j(26)), 0));
        // habitude sans répétition : elle sonne chaque jour, une fois
        let mut d = Data::default();
        let id = d.add_text("boire x8 par jour", DEFAULT_LIST, at(20, 7)).unwrap();
        d.get_mut(id).unwrap().rappeler(Some(at(20, 8)));
        d.roll(j(20));
        for jour in 20..23 {
            d.roll(j(jour));
            assert!(d.due_reminders(at(jour, 7)).is_empty(), "{jour}");
            assert_eq!(d.due_reminders(at(jour, 9)).len(), 1, "{jour}");
            assert!(d.due_reminders(at(jour, 10)).is_empty(), "{jour}");
        }
        // chaque semaine : le même jour de la semaine
        let mut d = Data::default();
        let id = d.add_text("courir 3 fois par semaine", DEFAULT_LIST, at(18, 7)).unwrap();
        assert_eq!(d.get(id).map(|t| (t.target, t.reset)), Some((3, Reset::Semaine)));
        d.get_mut(id).unwrap().rappeler(Some(at(18, 18))); // un mercredi
        d.roll(j(18));
        assert_eq!(d.due_reminders(at(18, 19)).len(), 1);
        d.roll(j(23)); // lundi suivant
        assert_eq!(d.get(id).unwrap().remind, Some(at(25, 18)));
    }

    /// D27 : rouvrir une série en lui ajoutant une étape laissait deux exemplaires.
    #[test]
    fn etape_ajoutee_a_une_serie_terminee() {
        let j = |d: u32| at(d, 0).date();
        let (mut d, id) = serie("tous les jours", j(25), None, at(25, 8));
        d.get_mut(id).unwrap().sequential = true;
        d.ajouter_etape(id, "a", at(25, 8));
        d.toggle_step(id, 0, at(25, 9));
        assert!(d.get(id).unwrap().is_done() && d.tasks.len() == 2);
        d.ajouter_etape(id, " b ", at(25, 10));
        assert_eq!((ouverte(&d).id, ouverte(&d).steps.len(), d.tasks.len()), (id, 2, 1));
    }

    #[test]
    fn dupliquer_une_serie_entamee() {
        let j = |d: u32| at(d, 0).date();
        let (mut d, id) = serie("tous les jours", j(25), Some(at(25, 9)), at(25, 8));
        d.ajouter_etape(id, "a", at(25, 8));
        d.toggle_step(id, 0, at(25, 8));
        d.toggle(id, at(25, 10));
        let c = d.dupliquer(id, at(25, 11)).unwrap();
        let t = d.get(c).unwrap().clone();
        assert!(!t.is_done() && !t.steps[0].done && t.spawned.is_none() && t.reminded, "copie à faire, sans rappel passé");
        assert_eq!((t.due, t.title.as_str()), (Some(j(25)), "x"));
        // décocher l'original retire sa suite, pas la copie
        d.toggle(id, at(25, 12));
        assert!(d.get(c).is_some() && d.tasks.len() == 2);
    }

    #[test]
    fn liste_a_plusieurs_mots() {
        let mut d = Data::default();
        let l = d.add_list("Maison & jardin d'été");
        assert_eq!(mot_dise("Maison & jardin d'été"), "maison-jardin-d-ete");
        for s in ["Maison & jardin d'été", "maison-jardin-d-ete", "Maison-jardin-d-été", "MAISON_JARDIN_D_ETE"] {
            assert_eq!(d.find_list(s), Some(l), "{s}");
        }
        assert_eq!(d.find_list("maison"), None);
        // le nom exact passe avant la forme avec tirets
        let e = d.add_list("maison-jardin-d-ete");
        assert_eq!(d.find_list("maison-jardin-d-ete"), Some(e));
    }

    #[test]
    fn rappels() {
        let mut d = Data::default();
        let id = d.add_task(DEFAULT_LIST, "appeler", at(25, 8));
        d.get_mut(id).unwrap().remind = Some(at(25, 18));
        assert_eq!(d.next_reminder(), Some(at(25, 18)));
        assert!(d.due_reminders(at(25, 17)).is_empty());
        assert_eq!(d.due_reminders(at(25, 18)).len(), 1);
        assert!(d.due_reminders(at(25, 19)).is_empty(), "une seule fois");
        assert_eq!(d.next_reminder(), None);
    }

    #[test]
    fn ordre_et_listes() {
        let mut d = Data::default();
        let a = d.add_task(DEFAULT_LIST, "a", at(25, 8));
        let b = d.add_task(DEFAULT_LIST, "b", at(25, 8));
        let c = d.add_task(DEFAULT_LIST, "c", at(25, 8));
        d.reorder(a, c); // a passe en tête
        let mut v: Vec<&Task> = d.tasks.iter().collect();
        v.sort_by_key(|t| -t.order);
        assert_eq!(v.iter().map(|t| t.id).collect::<Vec<_>>(), vec![a, c, b]);
        let courses = d.list_by_name("Courses");
        assert_eq!(d.list_by_name("courses"), courses);
        // une tâche déplacée arrive en haut, même après un autre déplacement
        d.move_to(a, courses);
        d.move_to(b, courses);
        assert!(d.get(b).unwrap().order > d.get(a).unwrap().order);
        d.move_to(a, DEFAULT_LIST);
        d.move_to(b, DEFAULT_LIST);
        d.move_list(courses, DEFAULT_LIST);
        assert_eq!(d.lists[0].id, courses);
        assert!(!d.remove_list(DEFAULT_LIST, at(25, 8)));
        d.add_task(courses, "beurre", at(25, 8));
        assert!(d.remove_list(courses, at(25, 8)));
        assert_eq!(d.tasks.len(), 3);
        // corbeille : la liste revient avec sa tâche ; une tâche seule aussi ; 30 jours de garde
        assert!(d.restaurer(courses) && d.tasks.len() == 4 && d.corbeille.is_empty());
        let beurre = d.tasks[3].id;
        assert!(d.remove_task(beurre, at(25, 8)) && d.remove_list(courses, at(25, 9)));
        assert!(d.restaurer(beurre) && !d.restaurer(beurre));
        assert_eq!(d.get(beurre).unwrap().list, DEFAULT_LIST, "sa liste n'existe plus");
        d.roll(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap());
        assert_eq!(d.corbeille.len(), 1);
        d.roll(NaiveDate::from_ymd_opt(2026, 12, 26).unwrap());
        assert!(d.corbeille.is_empty());
        assert!(d.remove_task(beurre, at(25, 8)));
        // relecture tolérante : champs manquants = défaut
        let j: Data = serde_json::from_str(r#"{"tasks":[{"id":9,"title":"x"}]}"#).unwrap();
        assert_eq!(j.tasks[0].list, 0);
        assert!(j.settings.sons);
    }
}
