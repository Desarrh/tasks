//! Interface : barre latérale, liste de tâches, panneau de détail, suggestions, réglages.
//! Le dessin (`app/dessin.rs`, style « registre ») collecte des actions, appliquées ensuite
//! (convention des apps).

mod dessin;

use crate::model::*;
use crate::nlp;
use crate::sound::{self, Sound};
use crate::tray;
use crate::widget;
use chrono::{Duration as CDur, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use egui::{Color32, Key, Modifiers};
use socle::icons::Icon;
use socle::theme::{self, Habillage, ModeTheme, Palette as Colors};
use socle::tr;
use socle::ui::Command;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Icônes proposées pour les listes (nom enregistré, icône).
pub const LIST_ICONS: &[(&str, Icon)] = &[
    ("liste", Icon::ListView),
    ("maison", Icon::Home),
    ("etoile", Icon::Star),
    ("dossier", Icon::Folder),
    ("eclair", Icon::Bolt),
    ("jeu", Icon::Gamepad),
    ("code", Icon::Code),
    ("fichier", Icon::File),
    ("epingle", Icon::Pin),
    ("graphe", Icon::Chart),
    ("bouclier", Icon::Shield),
    ("soleil", Icon::Sun),
    ("lune", Icon::Moon),
    ("horloge", Icon::Clock),
    ("musique", Icon::Audio),
    ("video", Icon::Video),
    ("image", Icon::Image),
    ("terminal", Icon::Terminal),
    ("cpu", Icon::Cpu),
    ("archive", Icon::Archive),
];

fn list_icon(name: &str) -> Icon {
    LIST_ICONS.iter().find(|(n, _)| *n == name).map_or(Icon::ListView, |x| x.1)
}

const GOLD: Color32 = Color32::from_rgb(0xF2, 0xB8, 0x4B);

pub fn now() -> NaiveDateTime {
    #[cfg(feature = "capture")]
    return crate::capture::maintenant();
    #[cfg(not(feature = "capture"))]
    chrono::Local::now().naive_local()
}

/// Instant des animations de coche (horloge virtuelle pendant une capture de séquence).
fn instant() -> Instant {
    #[cfg(feature = "capture")]
    return crate::capture::instant();
    #[cfg(not(feature = "capture"))]
    Instant::now()
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum View {
    MyDay,
    Important,
    Planned,
    List(u64),
    Search,
    Pomodoro,
    Corbeille,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Travail,
    Pause,
    Longue,
}

/// Un seul minuteur : onglet Pomodoro, barre de titre et zone de notification.
struct Pomo {
    /// None = session libre (temps compté à part)
    task: Option<u64>,
    phase: Phase,
    /// durée de la phase
    len: Duration,
    /// fin prévue, minuteur en marche
    end: Instant,
    /// temps restant figé pendant une pause
    paused: Option<Duration>,
    /// cycles de travail terminés
    cycles: u32,
}

impl Pomo {
    fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| self.end.saturating_duration_since(Instant::now()))
    }
    fn running(&self) -> bool {
        self.paused.is_none()
    }
}

/// Rappels montrés à la fois dans leur petite fenêtre ; les autres suivent.
const RAPPELS_MONTRES: usize = 5;

/// Sans souris ni clavier pendant ce temps, le travail du pomodoro se met en pause.
const INACTIF: u64 = 5 * 60;

/// Le minuteur est figé à `reste`, son état au début de l'absence.
pub struct Absence {
    depuis: NaiveDateTime,
    reste: Duration,
    /// session verrouillée : seul le déverrouillage compte comme un retour
    verrou: bool,
    /// revenu : durée de l'absence, en attente de « garder ou jeter »
    duree: Option<CDur>,
}

#[derive(Default)]
pub struct Out {
    pub hide: bool,
    pub quit: bool,
    /// ouvrir la fenêtre principale (depuis un rappel)
    pub montrer: bool,
    /// le fichier de tâches est de nouveau lisible : tout relire
    pub relire: bool,
}

/// Une tâche et sa place dans `data.tasks` : la retrouver ne reparcourt pas la liste.
type Ligne = (u64, usize);

/// Ce que montrent la liste et le rail, calculé une fois par changement et non à chaque image.
#[derive(Default)]
struct Affiche {
    cle: Option<(u64, NaiveDate, View, String)>,
    /// une tâche cochée quitte sa place à ce moment
    jusqu: Option<NaiveDateTime>,
    act: Rc<Vec<Ligne>>,
    done: Rc<Vec<Ligne>>,
    masquees: Rc<Vec<Ligne>>,
    comptes: HashMap<View, usize>,
}

/// Lignes du détail, chacune un bit.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Champ {
    Echeance = 1,
    Debut = 2,
    Rappel = 4,
    Repeter = 8,
    MaJournee = 16,
    Compteur = 32,
}

struct DragTask(u64);
struct DragList(u64);

enum Act {
    Select(u64),
    Toggle(u64),
    Back(u64),
    Star(u64),
    MyDay(u64),
    Delete(u64),
    Pomo(u64),
    MoveTo(u64, u64),
    Reorder(u64, u64),
    Step(u64, usize),
    AddSuggestion(u64),
    Sauter(u64),
    Restaurer(u64),
    /// ces tâches en retard passent à aujourd'hui
    Rattraper(Vec<u64>),
    /// Ctrl+clic : ajoute ou retire du choix ; vrai, Maj+clic : tout jusque-là
    Choisir(u64, bool),
    /// le geste vaut pour toutes les tâches choisies, si celle-ci en est
    Tous(Geste, u64),
}

#[derive(Clone, Copy)]
enum Geste {
    Cocher,
    MaJournee,
    Etoile,
    Supprimer,
    Deplacer(u64),
    Dater(Option<NaiveDate>),
    Dupliquer,
}

pub struct App {
    pub pal: Colors,
    /// habillage du socle : thème, fond, verre, accent (réglages « Apparence »)
    pub hab: Habillage,
    /// polices partagées avec le widget (mêmes octets, pas de copie)
    polices: egui::FontDefinitions,
    /// onglet des réglages : 0 général, 1 apparence, 2 widget
    settings_tab: usize,
    /// dernière vue envoyée au widget (il ne se redessine que si elle change)
    widget_envoye: Option<widget::Vue>,
    /// branché par main.rs : où le widget envoie ses évènements
    pub widget_sink: Option<Box<dyn Fn(widget::Event) + Send>>,
    /// raccourci du widget refusé par Windows (déjà pris) : 0 afficher, 1 prendre la main
    touche_prise: [bool; 2],
    widget_config_envoyee: widget::Config,
    pub data: Data,
    /// mise à jour : recherche, bloc des réglages, pastille, bandeau (socle)
    pub maj: socle::ui::maj::MiseAJour,
    /// tenu tant qu'un pomodoro tourne : Copper ne ferme pas l'appli pendant ce temps
    occupe: Option<socle::copper::Occupe>,
    path: PathBuf,
    /// le fichier de tâches n'a pas pu être lu : `data` est vide et rien n'est écrit
    blocage: Option<crate::fichier::Blocage>,
    /// commandes reçues pendant ce temps, appliquées une fois le fichier lu
    pub en_attente: Vec<Vec<String>>,
    pub toasts: socle::ui::Toasts,
    pub out: Out,
    pub title: String,
    dirty: Option<(Instant, Instant)>,
    writer: Option<std::thread::JoinHandle<Result<(), String>>>,
    generation: u64,
    today: NaiveDate,
    view: View,
    prev_view: View,
    sel: Option<u64>,
    new_text: String,
    focus_new: bool,
    query: String,
    focus_search: bool,
    index: socle::fuzzy::Index,
    index_ids: Vec<u64>,
    index_gen: u64,
    palette: socle::ui::Palette,
    help: bool,
    settings_open: bool,
    show_done: bool,
    /// mise en page de la dernière image : rail caché, rail ouvert à la demande, détail en pleine
    /// largeur, et demandé par un clic (les flèches, elles, restent dans la liste)
    sans_rail: bool,
    rail_ouvert: bool,
    volet_plein: bool,
    detail_ouvert: bool,
    /// travail interrompu par une absence (PC verrouillé, en veille ou sans activité)
    pub absence: Option<Absence>,
    /// saisie rapide : texte en cours, fenêtre demandée, raccourci refusé par Windows
    saisie_text: String,
    pub saisie_ouverte: bool,
    pub saisie_prise: bool,
    /// section « Masquées » dépliée
    show_hidden: bool,
    /// essais : menu « répéter » ouvert pour une capture
    essai_menu: bool,
    suggest_open: bool,
    pomo: Option<Pomo>,
    /// tâche choisie dans l'onglet Pomodoro (None = session libre)
    pomo_task: Option<u64>,
    /// Pénombre (`Penombre.exe`) pour le mode Dodo ; absent = rien d'affiché
    pub penombre: Option<PathBuf>,
    /// annuler / refaire ; `hist_gen` : génération déjà notée
    hist: crate::historique::Historique,
    hist_gen: u64,
    rename: Option<(u64, String)>,
    confirm_delete_list: Option<u64>,
    /// panneau de détail : tâche affichée et champs en cours de saisie
    detail_for: Option<u64>,
    step_text: String,
    /// la tâche à qui va l'étape en cours de frappe
    step_for: Option<u64>,
    due_text: String,
    remind_text: String,
    /// champ échéance / rappel modifié à la main : sinon, en sortir ne change rien
    due_edited: bool,
    remind_edited: bool,
    debut_text: String,
    debut_edited: bool,
    pause_text: String,
    /// champ « répéter » et « jusqu'au » du panneau de détail
    repeat_text: String,
    repeat_edited: bool,
    until_text: String,
    all_steps: bool,
    focus_title: bool,
    focus_due: bool,
    /// lignes vides du détail demandées par « + » : (tâche, bits)
    champs: (u64, u8),
    focus_champ: Option<Champ>,
    /// animations (tâche, début) : coche ou palier
    anim: Vec<(u64, Instant)>,
    affiche: Affiche,
    /// ordre affiché (pour ↑↓)
    shown: Vec<u64>,
    /// la sélection vient de bouger au clavier : la liste défile jusqu'à elle
    vers_sel: bool,
    /// plusieurs tâches choisies (`sel` en est) ; vide sinon
    choix: Vec<u64>,
    /// d'où part un choix à la suite (Maj)
    ancre: Option<u64>,
    /// fenêtre « Restaurer une sauvegarde »
    sauvegardes: Option<Vec<crate::fichier::Sauvegarde>>,
}

impl App {
    pub fn new(ctx: &egui::Context, path: PathBuf) -> Self {
        let polices = polices();
        ctx.set_fonts(polices.clone());
        socle::icons::set_bold_available(true);
        let (mut data, perdus, blocage) = crate::fichier::ouvrir(&path);
        #[cfg(not(test))] // une langue pour tout le programme : les tests tournent ensemble
        socle::i18n::set(&data.settings.langue);
        #[cfg(not(test))]
        nlp::regler_heures(data.settings.heure_matin, data.settings.heure_soir, data.settings.heure_rappel);
        crate::fichier::garder(&path, &data, perdus);
        data.version = data.version.max(DATA_VERSION);
        if data.list(DEFAULT_LIST).is_none() {
            data.lists.insert(0, List { id: DEFAULT_LIST, name: "Tâches".into(), icon: "maison".into() });
        }
        let mut hab = Habillage::new(ctx, theme::identite::TACHES, data.settings.apparence.clone(), theme::system_dark(ctx));
        if socle::testmode::enabled() {
            hab.set_dossier_cache("TasksTest"); // règle n° 0 : pas le cache de la vraie appli
            let d = std::env::temp_dir().join("TasksTest");
            hab.set_dossier_socle(d.join("Socle"));
            hab.set_fichier_centre(d.join("niveau-ecran.txt"));
        } else if crate::nom() != crate::NOUVEAU {
            // ancien nom gardé pour cette session (Taches tourne encore ou copie échouée)
            hab.set_dossier_cache(crate::nom());
        }
        // ancien réglage de thème (bouton soleil / lune) : converti une fois
        if let Some(d) = data.settings.sombre.take()
            && data.settings.apparence.theme.is_none()
            && data.settings.apparence.partage_vu == 0 {
                hab.set_mode_theme(ctx, if d { ModeTheme::Sombre } else { ModeTheme::Clair });
                data.settings.apparence = hab.apparence.clone();
            }
        // 0.4.1 : Ctrl+Alt+G est le mode jeu du Centre ; l'ancien défaut passe à Ctrl+Alt+W (une fois)
        if data.settings.widget_touche_main == "Ctrl+Alt+G" {
            data.settings.widget_touche_main = "Ctrl+Alt+W".into();
        }
        let pal = *hab.palette();
        no_blink(ctx);
        let today = now().date();
        data.roll(today);
        let maj = socle::ui::maj::MiseAJour::new(crate::updater(), data.settings.maj.clone());
        let mut toasts = socle::ui::Toasts::default();
        if perdus > 0 {
            toasts.error(tr!("{n} valeur illisible laissée de côté, copie gardée|{n} valeurs illisibles laissées de côté, copie gardée", n = perdus));
        }
        App {
            blocage,
            en_attente: Vec::new(),
            hist: crate::historique::Historique::new(&data),
            hist_gen: 1,
            pal,
            hab,
            maj,
            occupe: None,
            polices,
            settings_tab: 0,
            widget_envoye: None,
            widget_sink: None,
            touche_prise: [false; 2],
            widget_config_envoyee: widget::Config::default(),
            data,
            path,
            toasts,
            out: Out::default(),
            title: "Tasks".into(),
            dirty: None,
            writer: None,
            generation: 1,
            today,
            view: View::MyDay,
            prev_view: View::MyDay,
            sel: None,
            new_text: String::new(),
            focus_new: true,
            query: String::new(),
            focus_search: false,
            index: socle::fuzzy::Index::new(),
            index_ids: Vec::new(),
            index_gen: 0,
            palette: Default::default(),
            help: false,
            settings_open: false,
            show_done: false,
            show_hidden: false,
            sans_rail: false,
            rail_ouvert: false,
            volet_plein: false,
            detail_ouvert: false,
            absence: None,
            saisie_text: String::new(),
            saisie_ouverte: false,
            saisie_prise: false,
            essai_menu: false,
            debut_text: String::new(),
            debut_edited: false,
            pause_text: String::new(),
            suggest_open: false,
            pomo: None,
            pomo_task: None,
            penombre: penombre(),
            rename: None,
            confirm_delete_list: None,
            detail_for: None,
            step_text: String::new(),
            step_for: None,
            due_text: String::new(),
            remind_text: String::new(),
            due_edited: false,
            remind_edited: false,
            repeat_text: String::new(),
            repeat_edited: false,
            until_text: String::new(),
            all_steps: false,
            focus_title: false,
            focus_due: false,
            champs: (0, 0),
            focus_champ: None,
            anim: Vec::new(),
            affiche: Affiche::default(),
            shown: Vec::new(),
            vers_sel: false,
            choix: Vec::new(),
            ancre: None,
            sauvegardes: None,
        }
    }

    // ------------------------------------------------------------------ fond

    fn touch(&mut self) {
        self.generation += 1;
        let n = Instant::now();
        self.dirty = Some((self.dirty.map_or(n, |d| d.0), n));
    }

    /// Ce que l'utilisateur vient de changer devient annulable.
    fn noter(&mut self) {
        if self.hist_gen != self.generation {
            self.hist_gen = self.generation;
            self.hist.noter(&self.data);
        }
    }

    /// Enregistrement différé : 400 ms de calme, au plus 3 s ; écriture atomique sur un thread.
    fn save_tick(&mut self) -> Option<Duration> {
        if self.writer.as_ref().is_some_and(|h| h.is_finished())
            && let Some(Err(e)) = self.writer.take().and_then(|h| h.join().ok()) {
                self.non_enregistre(&e);
            }
        if self.blocage.is_some() {
            return None;
        }
        let (first, last) = self.dirty?;
        let due = (last + Duration::from_millis(400)).min(first + Duration::from_secs(3));
        let n = Instant::now();
        if due > n {
            return Some(due - n);
        }
        if self.writer.is_some() {
            return Some(Duration::from_millis(50));
        }
        self.dirty = None;
        let (d, p, jour) = (self.data.clone(), self.path.clone(), self.today);
        self.writer = Some(std::thread::spawn(move || crate::fichier::ecrire(&p, &d, jour)));
        Some(Duration::from_millis(50))
    }

    /// Mise à jour, à chaque image et aussi fenêtre cachée : recherche quotidienne, réglage
    /// enregistré, entrée du menu de la zone de notification, fermeture après une installation.
    pub fn maj_debut(&mut self, ctx: &egui::Context) {
        if self.blocage.is_some() {
            return; // les réglages ne sont pas connus : ni recherche, ni installation
        }
        if self.maj.debut(ctx) {
            self.data.settings.maj = self.maj.reglages.clone();
            self.touch();
        }
        tray::set_maj(self.maj.disponible().map(|r| r.tag.clone()));
        if self.maj.terminee() {
            self.out.quit = true; // enregistre (pomodoro compté) puis quitte vraiment
        }
    }

    /// Fenêtre cachée : le thème partagé ou importé est adopté tout de suite (le widget affiché le
    /// prend sans attendre la fenêtre principale), et la première image montrée l'a déjà.
    pub fn habillage_cache(&mut self, ctx: &egui::Context) {
        self.hab.debut(ctx);
        if self.hab.modifie() {
            self.data.settings.apparence = self.hab.apparence.clone();
            self.touch();
        }
    }

    /// Copper ne ferme pas l'appli tant qu'un pomodoro tourne.
    fn occupe_copper(&mut self) {
        let occupe = self.pomo.as_ref().is_some_and(|p| p.running());
        if occupe != self.occupe.is_some() {
            self.occupe = occupe.then(socle::copper::Occupe::nouveau);
        }
    }

    /// Sortie de l'app : le travail entamé est compté, puis tout est écrit.
    pub fn flush(&mut self) -> Result<(), String> {
        self.pomo_stop();
        self.poser_etape();
        self.save_now()
    }

    /// Écriture immédiate (fenêtre fermée) ; le pomodoro continue. Un échec est dit, et réessayé.
    pub fn save_now(&mut self) -> Result<(), String> {
        if self.blocage.is_some() {
            return Ok(()); // rien n'a été lu, il n'y a rien à perdre
        }
        if self.writer.take().is_some_and(|h| !matches!(h.join(), Ok(Ok(())))) {
            self.touch();
        }
        if self.dirty.is_none() {
            return Ok(());
        }
        let r = crate::fichier::ecrire(&self.path, &self.data, self.today);
        match &r {
            Ok(()) => self.dirty = None,
            Err(e) => self.non_enregistre(e),
        }
        r
    }

    /// Écriture refusée : dite, puis réessayée dans 30 s et à la fermeture.
    fn non_enregistre(&mut self, e: &str) {
        self.toasts.error(tr!("Non enregistré : {e}", e = e));
        let later = Instant::now() + Duration::from_secs(30);
        self.dirty = Some((later, later));
    }

    /// Le fichier de tâches n'a pas pu être lu.
    pub fn bloque(&self) -> bool {
        self.blocage.is_some()
    }

    /// Bloqué : un fichier occupé est relu chaque seconde. Renvoie ce qu'il faut annoncer (une
    /// fois) : tout de suite s'il est abîmé, après 20 s s'il est occupé.
    pub fn blocage_tick(&mut self) -> Option<&'static str> {
        let b = self.blocage.as_mut()?;
        if !b.abime && !matches!(crate::fichier::lire(&self.path), crate::fichier::Lecture::Occupe(_)) {
            self.out.relire = true;
            return None;
        }
        let dire = !b.dit && (b.abime || b.depuis.elapsed() > Duration::from_secs(20));
        b.dit |= dire;
        dire.then(|| if b.abime { tr!("Fichier de tâches illisible") } else { tr!("Fichier de tâches occupé") })
    }

    /// Choix de l'utilisateur devant un fichier abîmé : une sauvegarde, ou une liste vide.
    fn debloquer(&mut self, par: Option<&std::path::Path>) {
        match crate::fichier::remplacer(&self.path, par) {
            Ok(()) => self.out.relire = true,
            Err(e) => self.toasts.error(tr!("Non enregistré : {e}", e = e)),
        }
    }

    fn ding(&self, s: Sound) {
        if self.data.settings.sons {
            sound::play(s, self.data.settings.volume);
        }
    }

    /// Logique de fond, fenêtre visible ou non. Renvoie (à redessiner, prochain réveil).
    pub fn tick(&mut self) -> (bool, Option<Duration>) {
        if self.blocage.is_some() {
            return (false, Some(Duration::from_secs(1)));
        }
        let now = now();
        self.noter();
        self.occupe_copper();
        let mut changed = false;
        let mut wake: Option<Duration> = None;
        let mut at = |d: Duration| wake = Some(wake.map_or(d, |w: Duration| w.min(d)));
        if now.date() != self.today {
            self.today = now.date();
            self.data.roll(self.today);
            self.touch();
            changed = true;
        }
        // rappels réglés ailleurs : cochés, supprimés, reportés
        let d = &self.data;
        if d.rappels.iter().any(|id| !d.rappel_en_attente(*id)) {
            let reste = d.rappels.iter().copied().filter(|id| d.rappel_en_attente(*id)).collect();
            self.data.rappels = reste;
            self.touch();
        }
        let fired = self.data.due_reminders(now);
        if !fired.is_empty() {
            if self.data.settings.notifications {
                self.data.rappels.extend(fired.iter().map(|f| f.0));
            }
            self.touch();
            changed = true;
        }
        if self.hist_gen != self.generation {
            // minuit, rappel notifié : rien que l'utilisateur ait à annuler
            self.hist_gen = self.generation;
            self.hist.absorber(&self.data);
        }
        if let Some(r) = self.data.next_reminder() {
            at((r - now).to_std().unwrap_or_default() + Duration::from_millis(20));
        }
        let midnight = (self.today + CDur::days(1)).and_hms_opt(0, 0, 1).unwrap_or(now);
        at((midnight - now).to_std().unwrap_or_default());
        // absence : regardée seulement pendant un travail, ou en attendant le retour
        match &self.absence {
            Some(a) if a.duree.is_none() && !a.verrou => {
                if inactif() < 3 {
                    self.de_retour();
                    changed = true;
                }
                at(Duration::from_secs(2));
            }
            None if self.pomo.as_ref().is_some_and(|p| p.running() && p.phase == Phase::Travail) => {
                let s = inactif();
                if s >= INACTIF {
                    self.absent(now - CDur::seconds(s as i64), false);
                    changed = true;
                    at(Duration::from_secs(2));
                }
            }
            _ => {}
        }
        if let Some(p) = self.pomo.as_ref().filter(|p| p.running()) {
            if Instant::now() >= p.end {
                self.pomo_next(false);
                changed = true;
            }
            at(Duration::from_millis(1000 - (now.nanosecond() / 1_000_000).min(999) as u64));
        }
        if let Some(d) = self.save_tick() {
            at(d);
        }
        let app = "Tasks";
        let title = self.pomo_label().map_or(app.to_string(), |l| format!("{l} — {app}"));
        if title != self.title {
            tray::set_tip(&title);
            self.title = title;
            changed = true;
        }
        self.widget_tick();
        (changed, wake)
    }

    /// Bouton d'un rappel : 0 terminer (ou +1), 1 dans 10 min, 2 dans 1 h, 3 demain à la même heure.
    fn rappel_action(&mut self, id: u64, i: usize) {
        let n = now();
        let heure = self.data.get(id).and_then(|t| t.remind).map_or_else(nlp::heure_rappel, |r| r.time());
        let quand = match i {
            0 => {
                self.data.rappels.retain(|x| *x != id);
                return self.apply(Act::Toggle(id));
            }
            1 => n + CDur::minutes(10),
            2 => n + CDur::hours(1),
            _ => (n.date() + CDur::days(1)).and_time(heure),
        };
        let quand = quand.with_second(0).unwrap_or(quand);
        self.data.reporter(id, quand.date(), Some(quand.time()), n);
        self.data.rappels.retain(|x| *x != id);
        self.detail_for = None;
        self.touch();
    }

    /// Croix du panneau des rappels : ceux qu'on voyait ; les suivants prennent leur place.
    pub fn fermer_rappels(&mut self) {
        self.absence = None; // le minuteur reste en pause
        self.data.rappels.drain(..RAPPELS_MONTRES.min(self.data.rappels.len()));
        self.touch();
    }

    /// Une étape tapée sans Entrée est gardée quand on passe à autre chose.
    fn poser_etape(&mut self) {
        let s = std::mem::take(&mut self.step_text);
        if let Some(id) = self.step_for.take().filter(|id| !s.trim().is_empty() && self.data.get(*id).is_some()) {
            self.data.ajouter_etape(id, &s, now());
            self.touch();
        }
    }

    /// Couleurs des petites fenêtres : celles du thème, toujours opaques, avec l'accent affiché.
    pub fn pal_petite(&self) -> Colors {
        let mut p = self.hab.palette_base();
        let a = self.hab.palette();
        (p.accent, p.on_accent, p.sel_bg) = (a.accent, a.on_accent, theme::blend(p.surface, a.accent, 0.3));
        p
    }

    /// Polices des petites fenêtres : celles de l'appli, à la taille choisie dans Apparence.
    pub fn polices_petites(&self) -> (egui::FontDefinitions, f32) {
        let a = &self.hab.apparence;
        let mut d = self.polices.clone();
        let perso = a.police.as_deref().and_then(theme::perso::chemin_police).and_then(|p| std::fs::read(p).ok()).map(egui::FontData::from_owned);
        theme::perso::ajuster_polices(&mut d, perso, a.taille_texte, a.taille_texte);
        (d, self.k())
    }

    // ------------------------------------------------------------------ widget

    fn widget_config(&self) -> widget::Config {
        let s = &self.data.settings;
        widget::Config { touche_montrer: s.widget_touche.clone(), touche_main: s.widget_touche_main.clone(), plein_ecran: s.widget_plein_ecran, pos: s.widget_pos }
    }

    /// Envoie au widget ce qu'il doit montrer, seulement quand ça change (au plus une fois par
    /// seconde quand le minuteur tourne). Le thread du widget ne démarre qu'au premier pomodoro.
    fn widget_tick(&mut self) {
        // superposition constante : pomodoro en cours, sinon la tâche choisie ou la prochaine de Ma journée
        let montrer = self.data.settings.widget && (self.pomo.is_some() || self.tache_widget().is_some());
        if !widget::actif() {
            // règle n° 0 : en essai, seulement si on le demande (et alors hors de l'écran)
            let test = socle::testmode::enabled();
            if !montrer || (test && std::env::var_os("TACHES_WIDGET").is_none()) {
                return;
            }
            let Some(sink) = self.widget_sink.take() else { return };
            widget::start(sink, self.polices.clone(), self.widget_config(), test);
            self.widget_envoye = None;
        }
        let c = self.widget_config();
        if self.widget_envoye.is_none() || c != self.widget_config_envoyee {
            widget::config(c.clone());
            self.widget_config_envoyee = c;
        }
        let v = self.vue_pomo(montrer, true);
        if self.widget_envoye.as_ref() != Some(&v) {
            widget::maj(v.clone());
            self.widget_envoye = Some(v);
        }
    }

    /// Le bloc « Maintenant » : widget flottant et onglet Pomodoro.
    /// Hors pomodoro : la tâche attachée au minuteur, sinon la prochaine de Ma journée.
    fn tache_widget(&self) -> Option<u64> {
        if let Some(id) = self.pomo_task.filter(|id| self.data.get(*id).is_some_and(|t| !t.is_done())) {
            return Some(id);
        }
        self.data.tasks.iter().filter(|t| t.in_my_day(self.today) && !t.is_done()).min_by_key(|t| (self.rang(t), -t.order)).map(|t| t.id)
    }

    /// `prochaine` : hors pomodoro, montrer la prochaine tâche de Ma journée (widget).
    fn vue_pomo(&self, montrer: bool, prochaine: bool) -> widget::Vue {
        let s = &self.data.settings;
        let every = s.pomo_cycles.max(1);
        let (phase, left, len, cycles, running, active, task) = match &self.pomo {
            Some(x) => (x.phase, x.left(), x.len, x.cycles, x.running(), true, x.task),
            None => (Phase::Travail, self.phase_len(Phase::Travail), self.phase_len(Phase::Travail), 0, false, false, if prochaine { self.tache_widget() } else { self.pomo_task }),
        };
        let rank = if phase == Phase::Travail { cycles % every + 1 } else { (cycles.max(1) - 1) % every + 1 };
        let secs = left.as_secs() + u64::from(running && left.subsec_millis() > 0);
        let t = task.and_then(|i| self.data.get(i));
        let mut droite = String::new();
        if let Some(t) = t {
            droite = self.data.list_name(t.list).to_string();
            if let Some(r) = t.remind.filter(|r| r.date() == self.today && !t.reminded) {
                droite = format!("{droite} · {}", r.format("%H:%M"));
            }
        }
        let etape = t.and_then(|t| {
            let i = t.next_step()?;
            Some((format!("{}/{}", i + 1, t.steps.len()), t.steps[i].title.clone()))
        });
        let suite = if active && !running { format!(" · {}", tr!("en pause")) } else { String::new() };
        let fin = match t {
            Some(t) if t.next_step().is_some() => tr!("Étape faite"),
            Some(t) if !t.is_done() => tr!("Terminer"),
            _ => "",
        };
        let jeu = match (active, running) {
            (false, _) => tr!("Démarrer"),
            (true, true) => tr!("Pause"),
            (true, false) => tr!("Reprendre"),
        };
        // la palette du thème actuel (pas celle de la dernière image : fenêtre cachée, elle est périmée)
        let mut pal = self.hab.palette_base();
        pal.accent = self.hab.palette().accent;
        // widget : le minuteur seulement s'il tourne, ou si cette tâche a été choisie pour lui
        let pomo = active || !prochaine || (task.is_some() && task == self.pomo_task);
        widget::Vue {
            montrer,
            pomo,
            large: widget::LARGEUR * self.hab.apparence.taille_texte,
            pal,
            fond: s.widget_fond.clamp(0.0, 1.0),
            etiquette: match (t.is_some(), active) {
                (true, true) => tr!("MAINTENANT"),
                _ => tr!("POMODORO"),
            }
            .to_string(),
            droite,
            titre: t.map_or(tr!("Session libre").to_string(), |t| t.title.clone()),
            etape,
            temps: format!("{:02}:{:02}", secs / 60, secs % 60),
            phase: format!("{} {rank}/{every}{suite}", Self::phase_name(phase)),
            progres: 1.0 - left.as_secs_f32() / len.as_secs_f32().max(1.0),
            boutons: [jeu.to_string(), if active { tr!("Passer").to_string() } else { String::new() }, fin.to_string()],
            echelle: self.hab.apparence.taille_texte,
            rayon: f32::from(self.hab.arrondi()),
            police: self.hab.apparence.police.clone(),
        }
    }

    /// Boutons du bloc « Maintenant » (widget ou onglet).
    fn bouton_pomo(&mut self, i: usize) {
        match i {
            0 => self.pomo_play_pause(),
            1 => self.pomo_next(true),
            _ => {
                let task = self.pomo.as_ref().map_or(self.pomo_task, |p| p.task);
                if let Some(id) = task {
                    self.avancer(id);
                }
            }
        }
    }

    /// Étape suivante faite, sinon tâche terminée.
    fn avancer(&mut self, id: u64) {
        match self.data.get(id).and_then(|t| t.next_step()) {
            Some(k) => self.apply(Act::Step(id, k)),
            None => self.apply(Act::Toggle(id)),
        }
    }

    pub fn on_widget(&mut self, e: widget::Event) {
        match e {
            widget::Event::Basculer => {
                self.data.settings.widget = !self.data.settings.widget;
                self.touch();
            }
            widget::Event::Bouton(i) => {
                // hors pomodoro, « Terminer » vaut pour la tâche montrée, sans lui attacher de minuteur
                match self.tache_widget().filter(|_| self.pomo.is_none() && i == 2) {
                    Some(id) => self.avancer(id),
                    None => self.bouton_pomo(i),
                }
            }
            widget::Event::Deplace(x, y) => {
                self.data.settings.widget_pos = Some((x, y));
                self.touch();
            }
            widget::Event::ToucheIndisponible(i) => {
                self.touche_prise[i.min(1)] = true;
                let k = if i == 0 { &self.data.settings.widget_touche } else { &self.data.settings.widget_touche_main };
                self.toasts.error(tr!("{k} déjà pris", k = socle::i18n::keys(k)));
            }
        }
    }

    // ------------------------------------------------------------------ pomodoro

    fn minutes(&self, p: Phase) -> u64 {
        let s = &self.data.settings;
        (match p {
            Phase::Travail => s.pomo_travail,
            Phase::Pause => s.pomo_pause,
            Phase::Longue => s.pomo_longue,
        })
        .clamp(1, 240) as u64
    }

    fn phase_len(&self, p: Phase) -> Duration {
        Duration::from_secs(self.minutes(p) * 60)
    }

    fn pomo_start(&mut self, task: Option<u64>) {
        self.pomo_stop();
        let len = self.phase_len(Phase::Travail);
        self.pomo = Some(Pomo { task, phase: Phase::Travail, len, end: Instant::now() + len, paused: None, cycles: 0 });
    }

    /// Temps de travail compté sur la tâche, ou à part pour une session libre.
    fn credit(&mut self, task: Option<u64>, secs: u64) {
        if secs == 0 {
            return;
        }
        match task.and_then(|id| self.data.get_mut(id)) {
            Some(t) => t.spent += secs,
            None => self.data.free_spent += secs,
        }
        self.touch();
    }

    fn worked(p: &Pomo) -> u64 {
        if p.phase == Phase::Travail { p.len.saturating_sub(p.left()).as_secs() } else { 0 }
    }

    /// Arrêt (réinitialiser) : le temps de travail entamé est compté.
    fn pomo_stop(&mut self) {
        self.absence = None;
        if let Some(p) = self.pomo.take() {
            self.credit(p.task, Self::worked(&p));
        }
    }

    /// Phase suivante : fin normale, ou « Passer » (`skip`, sans son).
    fn pomo_next(&mut self, skip: bool) {
        let Some(mut p) = self.pomo.take() else { return };
        self.absence = None;
        self.credit(p.task, Self::worked(&p));
        if p.phase == Phase::Travail {
            p.cycles += 1;
            p.phase = if p.cycles % self.data.settings.pomo_cycles.max(1) == 0 { Phase::Longue } else { Phase::Pause };
        } else {
            p.phase = Phase::Travail;
        }
        p.len = self.phase_len(p.phase);
        if p.paused.is_some() {
            p.paused = Some(p.len);
        }
        p.end = Instant::now() + p.len;
        self.pomo = Some(p);
        if !skip {
            self.ding(Sound::Pomodoro);
        }
    }

    /// Le PC vient d'être verrouillé ou mis en veille, ou n'a plus servi depuis `depuis` : le
    /// travail se fige comme il était à ce moment. Une pause continue : elle est faite pour ça.
    pub fn absent(&mut self, depuis: NaiveDateTime, verrou: bool) {
        if let Some(a) = self.absence.as_mut() {
            a.verrou |= verrou && a.duree.is_none();
            return;
        }
        let Some(p) = self.pomo.as_mut().filter(|p| p.running() && p.phase == Phase::Travail) else { return };
        // parti pendant la pause d'avant : seul le travail commencé depuis peut être compté
        let debut = now() - CDur::from_std(p.len.saturating_sub(p.left())).unwrap_or_default();
        let depuis = depuis.max(debut);
        let reste = (p.left() + (now() - depuis).to_std().unwrap_or_default()).min(p.len);
        p.paused = Some(reste);
        self.absence = Some(Absence { depuis, reste, verrou, duree: None });
    }

    /// Retour : moins d'une minute, le travail reprend sans rien demander.
    pub fn de_retour(&mut self) {
        let Some(a) = self.absence.as_mut().filter(|a| a.duree.is_none()) else { return };
        let duree = now() - a.depuis;
        a.duree = Some(duree);
        if duree.num_seconds() < 60 {
            self.trancher(true);
        }
    }

    /// Minutes d'absence à garder ou à jeter (None : rien à demander).
    pub fn absence_min(&self) -> Option<i64> {
        self.absence.as_ref()?.duree.map(|d| d.num_minutes().max(1))
    }

    /// `garder` : l'absence compte comme du travail. Sinon, on reprend où on en était.
    fn trancher(&mut self, garder: bool) {
        let Some(a) = self.absence.take() else { return };
        let Some(p) = self.pomo.as_mut() else { return };
        let duree = a.duree.filter(|_| garder).and_then(|d| d.to_std().ok()).unwrap_or_default();
        p.paused = None;
        p.end = Instant::now() + a.reste.saturating_sub(duree);
    }

    /// Démarrer / Pause / Reprendre.
    fn pomo_play_pause(&mut self) {
        self.absence = None; // reprise à la main : l'absence ne compte pas
        match self.pomo.as_mut() {
            None => {
                let t = self.pomo_task.filter(|id| self.data.get(*id).is_some());
                self.pomo_start(t);
            }
            Some(p) => match p.paused.take() {
                Some(left) => p.end = Instant::now() + left,
                None => p.paused = Some(p.end.saturating_duration_since(Instant::now())),
            },
        }
    }

    fn phase_name(p: Phase) -> &'static str {
        match p {
            Phase::Travail => tr!("Travail"),
            Phase::Pause => tr!("Petite pause"),
            Phase::Longue => tr!("Longue pause"),
        }
    }

    fn pomo_label(&self) -> Option<String> {
        let p = self.pomo.as_ref()?;
        let left = p.left().as_secs();
        let phase = Self::phase_name(p.phase).to_lowercase();
        let time = format!("{:02}:{:02} {phase}", left / 60, left % 60);
        Some(if p.running() { time } else { tr!("{t} (en pause)", t = time) })
    }

    /// Mode Dodo : arrête le pomodoro et passe Pénombre en Nuit (sans attendre, sans rien si absent).
    pub fn dodo(&mut self) {
        let Some(exe) = self.penombre.clone() else { return };
        self.pomo_stop();
        use std::os::windows::process::CommandExt;
        let lance = std::process::Command::new(exe)
            .args(["--niveau", "nuit"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn();
        if lance.is_ok() {
            self.toasts.info(tr!("Bonne nuit"));
        }
    }

    /// Ctrl+P et menu de l'icône : démarre (tâche sélectionnée, sinon session libre) ou arrête.
    pub fn pomodoro_toggle(&mut self) {
        if self.pomo.is_some() {
            self.pomo_stop();
            self.pomo_task = None; // le widget revient à la prochaine tâche
            self.toasts.info(tr!("Pomodoro arrêté"));
            return;
        }
        let id = if self.view == View::Pomodoro { self.pomo_task } else { self.sel };
        self.pomo_task = id;
        self.pomo_start(id);
        let sur = id.and_then(|i| self.data.get(i)).map_or(tr!("session libre").to_string(), |t| tr!("« {t} »", t = t.title));
        self.toasts.info(tr!("Pomodoro : {m} min", m = self.minutes(Phase::Travail), sur = sur));
    }

    // ------------------------------------------------------------------ entrées externes

    /// Essais en mode test seulement (`TACHES_ESSAI`) : état de départ pour les captures.
    pub fn essai(&mut self) {
        if !socle::testmode::enabled() {
            return;
        }
        // `TACHES_REGLAGES=1` (Apparence) ou `2` (Widget) : réglages ouverts sur cet onglet
        if let Some(t) = std::env::var("TACHES_REGLAGES").ok().and_then(|t| t.parse().ok()) {
            self.settings_open = true;
            self.settings_tab = t;
        }
        // `TACHES_MAJ=dispo|cours|echec` : pastille, bloc et bandeau de mise à jour (captures)
        if let Ok(m) = std::env::var("TACHES_MAJ") {
            use socle::update::{Erreur, Etape, Etat, Release};
            let r = Release { version: "9.9.9".into(), tag: "v9.9.9".into(), url: String::new(), page: "https://github.com/Desarrh/tasks/releases".into(), notes: String::new(), sha256: String::new() };
            let etat = match m.as_str() {
                "cours" => Etat::EnCours { etape: Etape::Telechargement, part: 0.4 },
                "echec" => Etat::Echec(Erreur::Connexion),
                _ => Etat::Repos,
            };
            self.maj.montrer(Some(r), etat, true);
        }
        match std::env::var("TACHES_ESSAI").as_deref() {
            Ok("detail") => {
                self.sel = self.data.tasks.iter().find(|t| t.sequential).map(|t| t.id);
                self.new_text = tr!("beurre demain 18h #courses !").into();
            }
            Ok("suggestions") => self.suggest_open = true,
            Ok("choisie") => {
                self.view = View::Planned;
                self.sel = self.data.tasks.iter().find(|t| t.sequential).map(|t| t.id);
                self.detail_ouvert = true;
            }
            Ok("absence") => {
                self.pomo_start(None);
                self.absent(now() - CDur::minutes(12), false);
                self.de_retour();
            }
            Ok("masquees") => {
                self.view = View::List(DEFAULT_LIST);
                self.show_hidden = true;
                self.sel = self.data.tasks.iter().find(|t| t.debut.is_some()).map(|t| t.id);
                self.new_text = std::env::var("TACHES_SAISIE").unwrap_or_default();
            }
            Ok("corbeille") => self.view = View::Corbeille,
            Ok("repeter") => {
                self.view = View::Planned;
                self.sel = self.data.tasks.iter().find(|t| t.repeat.is_some()).map(|t| t.id);
                self.essai_menu = true;
            }
            Ok("saisie") => {
                self.saisie_ouverte = true;
                self.saisie_text = std::env::var("TACHES_SAISIE").unwrap_or_default();
            }
            Ok("planifie") => self.view = View::Planned,
            // registre (maquette A) : Planifié, une tâche à étapes choisie, une saisie en cours
            Ok("registre") | Ok("widget") => {
                self.view = View::Planned;
                self.sel = self.data.tasks.iter().find(|t| t.sequential && !t.is_done()).map(|t| t.id);
                if std::env::var("TACHES_ESSAI").as_deref() == Ok("registre") {
                    self.new_text = std::env::var("TACHES_SAISIE").unwrap_or_default();
                }
                self.pomo_task = self.sel;
                self.pomo_start(self.pomo_task);
                if let Some(x) = self.pomo.as_mut() {
                    x.cycles = 1;
                    x.end = Instant::now() + Duration::from_secs(18 * 60 + 42);
                    if std::env::var("TACHES_ESSAI").as_deref() == Ok("registre") {
                        x.paused = Some(Duration::from_secs(18 * 60 + 42));
                    }
                }
                if let Ok(v) = std::env::var("TACHES_WIDGET_OPACITE") {
                    self.data.settings.widget_fond = v.parse().unwrap_or(0.7);
                }
                if std::env::var_os("TACHES_PALETTE").is_some() {
                    self.palette.open();
                }
            }
            Ok("pomodoro") => {
                self.view = View::Pomodoro;
                self.pomo_task = self.data.tasks.iter().find(|t| t.sequential).map(|t| t.id);
                self.pomo_start(self.pomo_task);
                if let Some(x) = self.pomo.as_mut() {
                    x.cycles = 1;
                    x.paused = Some(x.len * 3 / 5);
                }
            }
            _ => {}
        }
    }

    /// Essais : rend le widget sans fenêtre et le pose sur une image (ou le fond de la palette).
    pub fn capture_widget(&mut self, out: &std::path::Path, fond: Option<&std::path::Path>) {
        let ppp = 1.25; // comme les maquettes
        let v = self.vue_pomo(true, true);
        let mut r = widget::Rendu::new(self.polices.clone());
        let (w, h, px, _) = r.rendre(&v, ppp, None, false);
        let m = (24.0 * ppp) as usize;
        let (cw, ch) = (w + 2 * m, h + 2 * m);
        let mut img: Vec<u8> = match fond.and_then(|f| socle::images::thumbnail(f, 1600, &socle::Cancel::new()).ok()) {
            Some(i) => {
                // morceau à droite de l'image (ciel, rivage) : de la matière derrière le widget
                let (iw, ih) = i.dimensions();
                let (x0, y0) = ((iw as usize).saturating_sub(cw + iw as usize / 8), (ih as usize / 2).saturating_sub(ch / 2));
                let raw = i.as_raw();
                let mut v = vec![0u8; cw * ch * 4];
                for y in 0..ch {
                    for x in 0..cw {
                        let (sx, sy) = ((x0 + x).min(iw as usize - 1), (y0 + y).min(ih as usize - 1));
                        let k = (sy * iw as usize + sx) * 4;
                        v[(y * cw + x) * 4..][..4].copy_from_slice(&raw[k..k + 4]);
                    }
                }
                v
            }
            None => {
                let c = self.hab.palette_base().bg;
                [c.r(), c.g(), c.b(), 255].repeat(cw * ch)
            }
        };
        // BGRA prémultiplié par-dessus
        for y in 0..h {
            for x in 0..w {
                let [b, g, rr, a] = px[y * w + x];
                let k = ((y + m) * cw + x + m) * 4;
                let ia = 255 - a as u32;
                for (i, s) in [rr, g, b].into_iter().enumerate() {
                    img[k + i] = (s as u32 + img[k + i] as u32 * ia / 255).min(255) as u8;
                }
            }
        }
        let _ = image::save_buffer(out, &img, cw as u32, ch as u32, image::ColorType::Rgba8);
    }

    /// Taille et place de la fenêtre, retenues quand elle se ferme.
    pub fn set_fenetre(&mut self, f: Fenetre) {
        if self.data.settings.fenetre != Some(f) {
            self.data.settings.fenetre = Some(f);
            self.touch();
        }
    }

    pub fn focus_new(&mut self) {
        self.focus_new = true;
    }

    /// Première ouverture du jour : suggestions de Ma journée.
    pub fn on_show(&mut self) {
        let n = now();
        if self.blocage.is_none() && self.data.settings.suggestions_matin && self.data.suggested_on != Some(n.date()) {
            self.data.suggested_on = Some(n.date());
            self.touch();
            if !self.data.suggestions(n).is_empty() {
                self.view = View::MyDay;
                self.suggest_open = true;
                self.focus_new = false; // les touches 1 à 9 ajoutent les suggestions
            }
        }
    }

    /// `--ajouter "beurre demain #courses"` et les autres commandes (transmis par une 2e instance).
    pub fn on_args(&mut self, args: &[String]) {
        if let Some(b) = self.blocage.as_ref().filter(|_| crate::cli::modifie(args)) {
            if args.iter().any(|a| a == "--reponse") {
                crate::cli::repondre(args, &Err(format!("taches.json : {}", b.raison)));
            } else {
                self.en_attente.push(args.to_vec()); // personne n'attend la réponse : appliquée plus tard
            }
            return;
        }
        // commande qui attend une réponse : appliquée, enregistrée, puis réponse
        if args.iter().any(|a| a == "--reponse") && crate::cli::modifie(args) {
            let avant = self.data.clone();
            let mut r = crate::cli::executer(&mut self.data, args, now());
            if r.is_ok() {
                self.detail_for = None; // champs du panneau à relire
                self.touch();
                if let Err(e) = self.save_now() {
                    self.data = avant; // une commande en erreur n'a rien changé
                    r = Err(e);
                }
            }
            return crate::cli::repondre(args, &r);
        }
        if let Some(i) = args.iter().position(|a| a == "--ajouter")
            && let Some(text) = args.get(i + 1)
                && let Some(id) = self.add_parsed(text, View::List(DEFAULT_LIST)) {
                    self.toasts.ok(tr!("Ajoutée : {t}", t = self.data.get(id).map_or("", |t| t.title.as_str())));
                }
        // `--cocher <id>` (Lanceur) : coche ou +1, avec le ding normal
        if let Some(id) = args.iter().position(|a| a == "--cocher").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<u64>().ok())
            && self.data.get(id).is_some_and(|t| !t.is_done()) {
                self.apply(Act::Toggle(id));
            }
    }

    // ------------------------------------------------------------------ actions

    fn add_parsed(&mut self, text: &str, view: View) -> Option<u64> {
        let n = now();
        let default = match view {
            View::List(id) => id,
            _ => DEFAULT_LIST,
        };
        let id = self.data.add_text(text, default, n)?;
        let today = self.today;
        if let Some(t) = self.data.get_mut(id) {
            t.important |= view == View::Important;
            if view == View::MyDay {
                t.my_day = Some(today);
            }
            if view == View::Planned && t.due.is_none() {
                t.due = Some(today);
            }
        }
        self.touch();
        Some(id)
    }

    /// Les tâches visées par un geste sur `id` : tout le choix s'il en fait partie, dans l'ordre affiché.
    fn groupe(&self, id: u64) -> Vec<u64> {
        if self.choix.contains(&id) { self.shown.iter().copied().filter(|i| self.choix.contains(i)).collect() } else { vec![id] }
    }

    fn choisir(&mut self, id: u64, suite: bool) {
        if suite {
            let place = |x: u64| self.shown.iter().position(|i| *i == x);
            let depart = self.ancre.or(self.sel).and_then(place);
            if let (Some(a), Some(b)) = (depart, place(id)) {
                self.ancre = Some(self.shown[a]);
                self.choix = self.shown[a.min(b)..=a.max(b)].to_vec();
            }
            self.sel = Some(id);
        } else {
            if self.choix.is_empty() {
                self.choix.extend(self.sel);
            }
            if let Some(i) = self.choix.iter().position(|x| *x == id) {
                self.choix.remove(i);
                self.sel = self.choix.last().copied();
            } else {
                self.choix.push(id);
                self.sel = Some(id);
            }
            self.ancre = self.sel;
        }
        if self.choix.len() < 2 {
            self.choix.clear();
        }
    }

    /// Un geste sur toutes les tâches choisies : elles finissent dans le même état que celle visée.
    fn tous(&mut self, g: Geste, id: u64) {
        let today = self.today;
        let ids = self.groupe(id);
        let k = ids.len();
        let etat = |t: &Task| match g {
            Geste::Cocher => t.is_done(),
            Geste::MaJournee => t.in_my_day(today),
            Geste::Etoile => t.important,
            _ => false,
        };
        let vise = self.data.get(id).is_some_and(etat);
        let mut copies = Vec::new();
        for i in ids {
            if self.data.get(i).is_none_or(|t| etat(t) != vise) {
                continue;
            }
            match g {
                Geste::Cocher => self.apply(Act::Toggle(i)),
                Geste::MaJournee => self.apply(Act::MyDay(i)),
                Geste::Etoile => self.apply(Act::Star(i)),
                Geste::Supprimer => self.apply(Act::Delete(i)),
                Geste::Deplacer(l) => self.apply(Act::MoveTo(i, l)),
                Geste::Dater(Some(d)) => _ = self.data.reporter(i, d, None, now()),
                Geste::Dater(None) => {
                    if let Some(t) = self.data.get_mut(i) {
                        t.dater(None);
                        t.touched = now();
                    }
                }
                Geste::Dupliquer => copies.extend(self.data.dupliquer(i, now())),
            }
        }
        if k > 1 {
            match g {
                Geste::Supprimer => self.toasts.info(tr!("{n} tâches supprimées", n = k)),
                Geste::Deplacer(l) => self.toasts.info(tr!("{n} tâches déplacées vers {l}", n = k, l = self.data.list_name(l))),
                _ => {}
            }
        }
        if let Some(c) = copies.last() {
            self.sel = Some(*c);
            self.choix = if copies.len() > 1 { copies } else { Vec::new() };
        }
        self.detail_for = None;
        self.touch();
    }

    /// Remet les tâches et les listes d'une sauvegarde, pas les réglages. Ctrl+Z revient en arrière ;
    /// après une fermeture, l'état d'avant est dans `sauvegardes\\avant-restauration.json`.
    fn restaurer_sauvegarde(&mut self, s: &crate::fichier::Sauvegarde) {
        let lu = std::fs::read(&s.path).map_err(|e| e.to_string()).and_then(|o| crate::fichier::decoder(&o));
        let r = lu.map_err(|e| format!("{} : {e}", tr!("Sauvegarde illisible"))).and_then(|(d, _)| {
            let avant = crate::export::dossier(&self.path).join("avant-restauration.json");
            let ecrit = serde_json::to_vec(&self.data).map_err(|e| e.to_string()).and_then(|j| socle::paths::write_atomic(&avant, &j).map_err(|e| e.to_string()));
            ecrit.map(|()| d).map_err(|e| tr!("Non enregistré : {e}", e = e))
        });
        match r {
            Ok(d) => {
                let moi = &mut self.data;
                (moi.tasks, moi.lists, moi.corbeille) = (d.tasks, d.lists, d.corbeille);
                moi.next_id = moi.next_id.max(d.next_id);
                moi.rappels.clear();
                moi.roll(self.today);
                if moi.list(DEFAULT_LIST).is_none() {
                    moi.lists.insert(0, List { id: DEFAULT_LIST, name: "Tâches".into(), icon: "maison".into() });
                }
                self.set_view(View::List(DEFAULT_LIST));
                self.touch();
                self.toasts.ok(format!("{}  Ctrl+Z", tr!("Sauvegarde reprise")));
            }
            Err(e) => self.toasts.error(e),
        }
    }

    fn apply(&mut self, a: Act) {
        let n = now();
        match a {
            Act::Select(id) => {
                (self.sel, self.ancre, self.detail_ouvert) = (Some(id), Some(id), true);
                self.choix.clear();
            }
            Act::Choisir(id, suite) => self.choisir(id, suite),
            Act::Tous(g, id) => self.tous(g, id),
            Act::Rattraper(ids) => {
                let today = self.today;
                for id in &ids {
                    self.data.rattraper(*id, today, n);
                }
                self.detail_for = None;
                self.touch();
            }
            Act::Toggle(id) => {
                if let Some(s) = self.data.toggle(id, n) {
                    self.ding(s);
                    self.anim.push((id, instant()));
                }
                self.touch();
            }
            Act::Back(id) => {
                self.data.count_back(id, n);
                self.touch();
            }
            Act::Star(id) => {
                if let Some(t) = self.data.get_mut(id) {
                    t.important = !t.important;
                    t.touched = n;
                }
                self.touch();
            }
            Act::MyDay(id) => {
                let today = self.today;
                if let Some(t) = self.data.get_mut(id) {
                    t.my_day = if t.in_my_day(today) { None } else { Some(today) };
                    t.touched = n;
                }
                self.touch();
            }
            Act::AddSuggestion(id) => {
                let today = self.today;
                if let Some(t) = self.data.get_mut(id) {
                    t.my_day = Some(today);
                    t.touched = n;
                }
                self.touch();
            }
            Act::Delete(id) => {
                if let Some(titre) = self.data.get(id).map(|t| t.title.clone()) {
                    self.data.remove_task(id, n);
                    self.toasts.info(tr!("Supprimée : {t}", t = titre));
                    if self.sel == Some(id) {
                        self.sel = None;
                    }
                    if let Some(p) = self.pomo.as_mut().filter(|p| p.task == Some(id)) {
                        p.task = None;
                    }
                    self.touch();
                }
            }
            Act::Sauter(id) => {
                match self.data.sauter(id, n) {
                    Some(d) => self.toasts.info(tr!("Prochaine fois : {d}", d = nlp::describe(d, None, self.today))),
                    None => self.toasts.info(tr!("Dernière fois")),
                }
                self.detail_for = None;
                self.touch();
            }
            Act::Restaurer(id) => {
                if self.data.restaurer(id) {
                    let titre = self.data.get(id).map(|t| t.title.clone()).or(self.data.list(id).map(|l| l.name.clone())).unwrap_or_default();
                    self.toasts.ok(tr!("Restaurée : {t}", t = titre));
                    self.touch();
                }
            }
            Act::Pomo(id) => {
                if self.pomo.as_ref().is_some_and(|p| p.task == Some(id)) {
                    self.pomo_stop();
                    self.pomo_task = None;
                } else {
                    self.pomo_task = Some(id);
                    self.pomo_start(Some(id));
                }
            }
            Act::MoveTo(id, list) => {
                self.data.move_to(id, list);
                self.toasts.info(tr!("Déplacée vers {l}", l = self.data.list_name(list)));
                self.touch();
            }
            Act::Reorder(id, before) => {
                if id != before {
                    self.data.reorder(id, before);
                    self.touch();
                }
            }
            Act::Step(id, i) => {
                if let Some(s) = self.data.toggle_step(id, i, n) {
                    self.ding(s);
                    self.anim.push((id, instant()));
                }
                self.touch();
            }
        }
    }

    /// Ctrl+Z, Ctrl+Maj+Z : annule la dernière action, quelle qu'elle soit, ou la refait.
    fn undo(&mut self, refaire: bool) {
        self.noter();
        let Some(f) = self.hist.reculer(&mut self.data, refaire) else {
            self.toasts.info(if refaire { tr!("Rien à refaire") } else { tr!("Rien à annuler") });
            return;
        };
        self.touch();
        self.hist_gen = self.generation; // l'annulation n'est pas une action de plus
        self.detail_for = None;
        self.toasts.info(match (f.nombre, refaire) {
            (0 | 1, false) => tr!("Annulé : {t}", t = f.titre),
            (0 | 1, true) => tr!("Refait : {t}", t = f.titre),
            (n, false) => tr!("Annulé : {n} tâche|Annulé : {n} tâches", n = n),
            (n, true) => tr!("Refait : {n} tâche|Refait : {n} tâches", n = n),
        });
        if self.sel.is_some() || f.nombre == 1 {
            self.sel = f.tache;
        }
        if let View::List(l) = self.view
            && self.data.list(l).is_none() {
                self.set_view(View::List(DEFAULT_LIST));
            }
    }

    fn drop_on(&mut self, target: View, id: u64) {
        let today = self.today;
        let n = now();
        match target {
            View::MyDay => self.toasts.info(tr!("Ajoutée à Ma journée")),
            View::Important | View::Planned => {}
            View::List(l) => return self.apply(Act::Tous(Geste::Deplacer(l), id)),
            View::Pomodoro => {
                // déposer une tâche sur Pomodoro : le minuteur travaille pour elle
                self.pomo_task = Some(id);
                if let Some(p) = self.pomo.as_mut() {
                    p.task = Some(id);
                }
                return;
            }
            View::Search | View::Corbeille => return,
        }
        for i in self.groupe(id) {
            let Some(t) = self.data.get_mut(i) else { continue };
            match target {
                View::MyDay => t.my_day = Some(today),
                View::Important => t.important = true,
                _ => _ = t.due.get_or_insert(today),
            }
            t.touched = n;
        }
        self.touch();
    }

    fn set_view(&mut self, v: View) {
        if self.view != View::Search {
            self.prev_view = self.view;
        }
        self.view = v;
        self.rail_ouvert = false;
        self.sel = None;
        self.choix.clear();
        if v != View::MyDay {
            self.suggest_open = false;
        }
    }

    fn new_list(&mut self) {
        let id = self.data.add_list(tr!("Nouvelle liste"));
        self.touch();
        self.set_view(View::List(id));
        self.rename = Some((id, tr!("Nouvelle liste").into()));
    }

    /// Bouton soleil / lune : l'inverse du thème affiché (enregistré via `hab.modifie()`).
    fn flip_theme(&mut self, ctx: &egui::Context) {
        let m = if self.hab.sombre() { ModeTheme::Clair } else { ModeTheme::Sombre };
        self.hab.set_mode_theme(ctx, m);
    }

    // ------------------------------------------------------------------ vues

    /// La tâche est de cette vue, masquée ou non.
    fn de_la_vue(&self, t: &Task, v: View) -> bool {
        match v {
            View::MyDay => t.in_my_day(self.today),
            View::Important => t.important,
            View::Planned => t.due.is_some() || t.remind.is_some(),
            View::List(id) => t.list == id,
            View::Search | View::Pomodoro | View::Corbeille => false,
        }
    }

    /// Et elle s'y montre : sa date de début est passée. Mise exprès dans Ma journée, elle y est.
    fn matches(&self, t: &Task, v: View) -> bool {
        self.de_la_vue(t, v) && (v == View::MyDay || !t.masquee(self.today))
    }

    /// Met à jour `affiche` si quelque chose a changé : tâches, jour, vue, recherche, ou une tâche
    /// cochée qui descend dans les terminées.
    fn ranger(&mut self, now: NaiveDateTime) {
        let a = &self.affiche;
        if a.jusqu.is_none_or(|j| now < j) && a.cle.as_ref().is_some_and(|(g, j, v, q)| *g == self.generation && *j == self.today && *v == self.view && *q == self.query) {
            return;
        }
        let (act, done) = self.visible(now);
        let mut comptes = HashMap::new();
        for t in self.data.tasks.iter().filter(|t| !t.is_done()) {
            for v in [View::MyDay, View::Important, View::Planned, View::List(t.list)] {
                if self.matches(t, v) {
                    *comptes.entry(v).or_default() += 1;
                }
            }
        }
        let jusqu = self.data.tasks.iter().filter(|t| !t.settled(now)).filter_map(|t| t.done_at).min().map(|d| d + CDur::seconds(UNDO_SECS));
        let cle = Some((self.generation, self.today, self.view, self.query.clone()));
        self.affiche = Affiche { cle, jusqu, act: act.into(), done: done.into(), masquees: self.masquees().into(), comptes };
    }

    fn tache(&self, l: Ligne) -> Option<&Task> {
        self.data.tasks.get(l.1).filter(|t| t.id == l.0).or_else(|| self.data.get(l.0))
    }

    /// Tâches de la vue dont la date de début n'est pas arrivée, la plus proche d'abord.
    fn masquees(&self) -> Vec<Ligne> {
        let v = self.view;
        if v == View::MyDay {
            return Vec::new();
        }
        let mut m: Vec<(usize, &Task)> = self.data.tasks.iter().enumerate().filter(|(_, t)| t.masquee(self.today) && self.de_la_vue(t, v)).collect();
        m.sort_by_key(|(_, t)| (t.debut, -t.order));
        m.iter().map(|(i, t)| (t.id, *i)).collect()
    }

    fn count(&self, v: View) -> usize {
        self.affiche.comptes.get(&v).copied().unwrap_or_default()
    }

    /// (en cours, terminées) pour la vue courante.
    fn visible(&mut self, now: NaiveDateTime) -> (Vec<Ligne>, Vec<Ligne>) {
        if self.view == View::Search {
            if self.index_gen != self.generation {
                self.index.clear();
                self.index_ids.clear();
                for t in &self.data.tasks {
                    let steps: Vec<&str> = t.steps.iter().map(|s| s.title.as_str()).collect();
                    self.index.push(&format!("{} {} {}", t.title, t.note, steps.join(" ")), if t.is_done() { 0 } else { 20 });
                    self.index_ids.push(t.id);
                }
                self.index_gen = self.generation;
            }
            let hits: Vec<Ligne> = if self.query.trim().is_empty() { Vec::new() } else { self.index.search(&self.query, 200).into_iter().filter_map(|h| Some((*self.index_ids.get(h.index)?, h.index))).collect() };
            return hits.into_iter().partition(|l| self.tache(*l).is_some_and(|t| !t.settled(now)));
        }
        let v = self.view;
        let (mut done, mut act): (Vec<(usize, &Task)>, Vec<_>) = self.data.tasks.iter().enumerate().filter(|(_, t)| self.matches(t, v)).partition(|(_, t)| t.settled(now));
        if v == View::Planned {
            act.sort_by_key(|(_, t)| (t.due.or(t.remind.map(|r| r.date())), t.remind, -t.order));
        } else if matches!(v, View::MyDay | View::Important) {
            // échéancier : groupé par échéance, ordre manuel dans chaque groupe
            act.sort_by_key(|(_, t)| (self.rang(t), -t.order));
        } else {
            act.sort_by_key(|(_, t)| -t.order);
        }
        done.sort_by_key(|(_, t)| std::cmp::Reverse(t.done_at));
        let lignes = |v: Vec<(usize, &Task)>| v.iter().map(|(i, t)| (t.id, *i)).collect();
        (lignes(act), lignes(done))
    }

    fn en_retard(&self, t: &Task) -> bool {
        !t.is_done() && t.due.or(t.remind.map(|r| r.date())).is_some_and(|d| d < self.today)
    }

    /// Groupe d'échéance, dans l'ordre d'affichage (`dessin::nom_groupe`).
    fn rang(&self, t: &Task) -> u8 {
        let Some(d) = t.due.or(t.remind.map(|r| r.date())) else { return 5 };
        match (d - self.today).num_days() {
            ..=-1 => 0,
            0 => 1,
            1 => 2,
            2..=6 => 3,
            _ => 4,
        }
    }

    fn view_title(&self) -> String {
        match self.view {
            View::MyDay => tr!("Ma journée").into(),
            View::Important => tr!("Important").into(),
            View::Planned => tr!("Planifié").into(),
            View::List(id) => self.data.list_name(id).to_string(),
            View::Search => tr!("Recherche").into(),
            View::Pomodoro => tr!("Pomodoro").into(),
            View::Corbeille => tr!("Corbeille").into(),
        }
    }

    // ------------------------------------------------------------------ commandes

    fn commands(&self) -> Vec<Command> {
        let sel = self.sel.is_some();
        let mut c = vec![
            Command::new("new", tr!("Nouvelle tâche")).group(tr!("Tâches")).keys("Ctrl+N").icon(Icon::Plus),
            Command::new("saisie", tr!("Saisie rapide")).group(tr!("Tâches")).keys(&self.data.settings.saisie_touche).icon(Icon::Plus),
            Command::new("toggle", tr!("Cocher")).group(tr!("Tâches")).keys("Espace").icon(Icon::Check).enabled(sel),
            Command::new("back", tr!("Compteur : -1")).group(tr!("Tâches")).keys("Maj+Espace").enabled(sel),
            Command::new("myday", tr!("Ajouter à Ma journée")).group(tr!("Tâches")).keys("Ctrl+D").icon(Icon::Sun).enabled(sel),
            Command::new("star", tr!("Important")).group(tr!("Tâches")).keys("Ctrl+I").icon(Icon::Star).enabled(sel),
            Command::new("due", tr!("Échéance…")).group(tr!("Tâches")).keys("Ctrl+T").icon(Icon::Clock).enabled(sel),
            Command::new("rattraper", tr!("Tout le retard à aujourd'hui")).group(tr!("Tâches")).icon(Icon::ArrowRight).enabled(self.data.tasks.iter().any(|t| self.en_retard(t))),
            Command::new("edit", tr!("Modifier")).group(tr!("Tâches")).keys("Entrée").icon(Icon::Edit).enabled(sel),
            Command::new("delete", tr!("Supprimer")).group(tr!("Tâches")).keys("Suppr").icon(Icon::Trash).enabled(sel),
            Command::new("dupliquer", tr!("Dupliquer")).group(tr!("Tâches")).keys("Ctrl+Maj+D").icon(Icon::Copy).enabled(sel),
            Command::new("tout", tr!("Choisir plusieurs tâches")).group(tr!("Tâches")).keys("Ctrl+A").enabled(!self.shown.is_empty()),
            Command::new("sauter", tr!("Sauter cette fois")).group(tr!("Tâches")).enabled(self.sel.and_then(|i| self.data.get(i)).is_some_and(|t| t.repeat.is_some() && !t.is_done())),
            Command::new("undo", tr!("Annuler l'action")).group(tr!("Tâches")).keys("Ctrl+Z").icon(Icon::Undo).enabled(self.hist.peut(false) || self.hist_gen != self.generation),
            Command::new("redo", tr!("Refaire")).group(tr!("Tâches")).keys("Ctrl+Maj+Z").enabled(self.hist.peut(true)),
            Command::new("up", tr!("Monter")).group(tr!("Tâches")).keys("Alt+↑").icon(Icon::ArrowUp).enabled(sel && matches!(self.view, View::List(_))),
            Command::new("down", tr!("Descendre")).group(tr!("Tâches")).keys("Alt+↓").icon(Icon::ArrowDown).enabled(sel && matches!(self.view, View::List(_))),
            Command::new("nav", tr!("Naviguer")).group(tr!("Tâches")).keys("↑ ↓"),
            Command::new("pomodoro", if self.pomo.is_some() { tr!("Arrêter le pomodoro") } else { tr!("Démarrer un pomodoro") }).group(tr!("Pomodoro")).keys("Ctrl+P").icon(Icon::Clock),
            Command::new("v:pomo", tr!("Onglet Pomodoro")).group(tr!("Pomodoro")).keys("Ctrl+0").icon(Icon::Clock),
            Command::new("pomo-play", tr!("Pomodoro : démarrer / pause")).group(tr!("Pomodoro")).keys("Espace (onglet)"),
            Command::new("pomo-skip", tr!("Pomodoro : passer la phase")).group(tr!("Pomodoro")).enabled(self.pomo.is_some()),
            Command::new("pomo-reset", tr!("Pomodoro : réinitialiser")).group(tr!("Pomodoro")).enabled(self.pomo.is_some()),
            Command::new("dodo", tr!("Dodo")).group(tr!("Journée")).icon(Icon::Moon).enabled(self.penombre.is_some()),
            Command::new("v:myday", tr!("Ma journée")).group(tr!("Affichage")).keys("Ctrl+1").icon(Icon::Sun),
            Command::new("v:important", tr!("Important")).group(tr!("Affichage")).keys("Ctrl+2").icon(Icon::Star),
            Command::new("v:planned", tr!("Planifié")).group(tr!("Affichage")).keys("Ctrl+3").icon(Icon::Grid),
            Command::new("v:tasks", tr!("Tâches")).group(tr!("Affichage")).keys("Ctrl+4").icon(Icon::Home),
            Command::new("lists", tr!("Listes perso")).group(tr!("Affichage")).keys("Ctrl+5…9"),
            Command::new("search", tr!("Rechercher")).group(tr!("Affichage")).keys("Ctrl+F").icon(Icon::Search),
            Command::new("suggest", tr!("Suggestions")).group(tr!("Affichage")).keys("Ctrl+J").icon(Icon::Bolt),
            Command::new("suggest-add", tr!("Ajouter la suggestion n°")).group(tr!("Affichage")).keys("1…9"),
            Command::new("done", if self.show_done { tr!("Masquer les terminées") } else { tr!("Afficher les terminées") }).group(tr!("Affichage")).keys("Ctrl+H").icon(Icon::Eye),
            Command::new("newlist", tr!("Nouvelle liste")).group(tr!("Listes")).keys("Ctrl+Maj+N").icon(Icon::Plus),
            Command::new("rename", tr!("Renommer la liste")).group(tr!("Listes")).keys("F2").icon(Icon::Edit).enabled(matches!(self.view, View::List(id) if id != DEFAULT_LIST)),
            Command::new("dellist", tr!("Supprimer la liste")).group(tr!("Listes")).icon(Icon::Trash).enabled(matches!(self.view, View::List(id) if id != DEFAULT_LIST)),
            Command::new("v:corbeille", tr!("Corbeille")).group(tr!("Listes")).icon(Icon::Trash),
            Command::new("exp:md", tr!("Exporter en {f}", f = "Markdown")).group(tr!("Données")).icon(Icon::Save),
            Command::new("exp:csv", tr!("Exporter en {f}", f = "CSV")).group(tr!("Données")).icon(Icon::Save),
            Command::new("exp:txt", tr!("Exporter en {f}", f = tr!("texte"))).group(tr!("Données")).icon(Icon::Save),
            Command::new("restaurer", tr!("Restaurer une sauvegarde…")).group(tr!("Données")).icon(Icon::Undo),
            Command::new("sauvegardes", tr!("Ouvrir les sauvegardes")).group(tr!("Données")).icon(Icon::Folder),
            Command::new("settings", tr!("Réglages")).group(tr!("Réglages")).keys("Ctrl+,").icon(Icon::Settings),
            Command::new("theme", tr!("Thème clair / sombre")).group(tr!("Réglages")).icon(if self.pal.dark { Icon::Sun } else { Icon::Moon }),
            Command::new("widget", if self.data.settings.widget { tr!("Widget : masquer") } else { tr!("Widget : afficher") }).group(tr!("Pomodoro")).keys(&self.data.settings.widget_touche).icon(Icon::Clock),
            Command::new("widget-main", tr!("Widget : déplacer, cliquer")).group(tr!("Pomodoro")).keys(&self.data.settings.widget_touche_main).enabled(self.data.settings.widget && (self.pomo.is_some() || self.tache_widget().is_some())),
            Command::new("widget-coin", tr!("Widget : remettre au coin")).group(tr!("Pomodoro")),
            Command::new("widget-reglages", tr!("Widget…")).group(tr!("Réglages")).icon(Icon::Settings),
            Command::new("mute", if self.data.settings.sons { tr!("Couper les sons") } else { tr!("Activer les sons") }).group(tr!("Réglages")).icon(Icon::Mute),
            Command::new("palette", tr!("Commandes")).group(tr!("Réglages")).keys("Ctrl+K").icon(Icon::Command),
            Command::new("help", tr!("Aide")).group(tr!("Réglages")).keys("F1").icon(Icon::Help),
            Command::new("hide", tr!("Fermer la fenêtre")).group(tr!("Réglages")).keys("Échap Échap"),
            Command::new("quit", tr!("Quitter Tasks")).group(tr!("Réglages")).keys("Ctrl+Q").icon(Icon::Power),
        ];
        for l in &self.data.lists {
            c.push(Command::new(format!("list:{}", l.id), tr!("Aller à {l}", l = self.data.list_label(l))).group(tr!("Listes")).icon(list_icon(&l.icon)));
            if sel {
                c.push(Command::new(format!("move:{}", l.id), tr!("Déplacer vers {l}", l = self.data.list_label(l))).group(tr!("Tâches")).icon(Icon::ArrowRight));
            }
        }
        c.extend(socle::i18n::commands());
        c.extend(self.hab.commandes());
        c
    }

    fn run(&mut self, ctx: &egui::Context, id: &str) {
        let sel = self.sel;
        match id {
            "new" => self.focus_new = true,
            "saisie" => self.saisie_ouverte = true,
            "toggle" if self.view == View::Pomodoro => self.pomo_play_pause(),
            "toggle" => sel.into_iter().for_each(|i| self.tous(Geste::Cocher, i)),
            "back" => sel.into_iter().for_each(|i| self.apply(Act::Back(i))),
            "myday" => sel.into_iter().for_each(|i| self.tous(Geste::MaJournee, i)),
            "star" => sel.into_iter().for_each(|i| self.tous(Geste::Etoile, i)),
            "delete" => sel.into_iter().for_each(|i| self.tous(Geste::Supprimer, i)),
            "dupliquer" => sel.into_iter().for_each(|i| self.tous(Geste::Dupliquer, i)),
            "tout" => {
                self.choix = if self.shown.len() > 1 { self.shown.clone() } else { Vec::new() };
                self.sel = self.sel.or(self.shown.first().copied());
            }
            "restaurer" => {
                let v = crate::fichier::sauvegardes(&self.path);
                if v.is_empty() {
                    self.toasts.info(tr!("Aucune sauvegarde"));
                } else {
                    self.sauvegardes = Some(v);
                }
            }
            "due" => (self.focus_due, self.detail_ouvert) = (true, true),
            "edit" => (self.focus_title, self.detail_ouvert) = (true, true),
            "rattraper" => {
                let retard = self.data.tasks.iter().filter(|t| self.en_retard(t)).map(|t| t.id).collect();
                self.apply(Act::Rattraper(retard));
            }
            "undo" => self.undo(false),
            "redo" => self.undo(true),
            "sauter" => sel.into_iter().for_each(|i| self.apply(Act::Sauter(i))),
            "v:corbeille" => self.set_view(View::Corbeille),
            "exp:md" | "exp:csv" | "exp:txt" => self.exporter(&id[4..]),
            "sauvegardes" => {
                let d = crate::export::dossier(&self.path);
                if d.is_dir() {
                    montrer_dossier(&d, false);
                } else {
                    self.toasts.info(tr!("Aucune sauvegarde"));
                }
            }
            "up" | "down" => self.nudge(id == "up"),
            "pomodoro" => self.pomodoro_toggle(),
            "dodo" => self.dodo(),
            "v:pomo" => self.set_view(View::Pomodoro),
            "pomo-play" => self.pomo_play_pause(),
            "pomo-skip" => self.pomo_next(true),
            "pomo-reset" => self.pomo_stop(),
            "v:myday" => self.set_view(View::MyDay),
            "v:important" => self.set_view(View::Important),
            "v:planned" => self.set_view(View::Planned),
            "v:tasks" => self.set_view(View::List(DEFAULT_LIST)),
            "search" => {
                self.set_view(View::Search);
                self.focus_search = true;
            }
            "suggest" => {
                if self.view != View::MyDay {
                    self.set_view(View::MyDay);
                    self.suggest_open = true;
                } else {
                    self.suggest_open = !self.suggest_open;
                }
            }
            "done" => self.show_done = !self.show_done,
            "newlist" => self.new_list(),
            "rename" => {
                if let View::List(l) = self.view
                    && l != DEFAULT_LIST
                {
                    self.rename = Some((l, self.data.list_name(l).to_string()));
                }
            }
            "dellist" => {
                if let View::List(l) = self.view {
                    self.confirm_delete_list = Some(l);
                }
            }
            "settings" => {
                self.settings_open = true;
                self.settings_tab = 0;
            }
            "widget-reglages" => {
                self.settings_open = true;
                self.settings_tab = 2;
            }
            "theme" => self.flip_theme(ctx),
            "widget" => {
                self.data.settings.widget = !self.data.settings.widget;
                self.touch();
            }
            "widget-main" => widget::main(),
            "widget-coin" => {
                self.data.settings.widget_pos = None;
                widget::au_coin();
                self.touch();
            }
            "mute" => {
                self.data.settings.sons = !self.data.settings.sons;
                self.touch();
            }
            "palette" => self.palette.open(),
            "help" => self.help = true,
            "hide" => self.out.hide = true,
            "quit" => self.out.quit = true,
            _ => {
                match self.hab.executer(ctx, id) {
                    Some(socle::theme::Retour::OuvrirApparence) => {
                        self.settings_open = true;
                        self.settings_tab = 1;
                        return;
                    }
                    Some(socle::theme::Retour::Fait) => return,
                    None => {}
                }
                if let Some(code) = socle::i18n::run_command(id) {
                    self.data.settings.langue = code.into();
                    self.detail_for = None; // champs date à réécrire dans la nouvelle langue
                    self.touch();
                } else if let Some(l) = id.strip_prefix("list:").and_then(|x| x.parse().ok()) {
                    self.set_view(View::List(l));
                } else if let (Some(l), Some(t)) = (id.strip_prefix("move:").and_then(|x| x.parse().ok()), sel) {
                    self.tous(Geste::Deplacer(l), t);
                }
            }
        }
    }

    /// Écrit l'export dans le dossier Documents et le montre dans l'explorateur.
    fn exporter(&mut self, ext: &str) {
        let Some(f) = crate::export::Format::lire(ext) else { return };
        let dir = if socle::testmode::enabled() { None } else { documents() }.unwrap_or_else(|| self.path.with_file_name("export"));
        let p = dir.join(format!("Tasks {}.{ext}", now().format("%Y-%m-%d %Hh%M")));
        match socle::paths::write_atomic(&p, crate::export::exporter(&self.data, f, self.today).as_bytes()) {
            Ok(()) => {
                self.toasts.ok(tr!("Exporté : {p}", p = p.display()));
                montrer_dossier(&p, true);
            }
            Err(e) => self.toasts.error(tr!("Export impossible : {e}", e = e)),
        }
    }

    /// Alt+↑ / Alt+↓ : déplace la tâche sélectionnée dans sa liste.
    fn nudge(&mut self, up: bool) {
        // dans les vues mélangées, passer devant une voisine changerait la tâche de liste
        if !matches!(self.view, View::List(_)) {
            return;
        }
        let Some(id) = self.sel else { return };
        self.vers_sel = true;
        let Some(i) = self.shown.iter().position(|&x| x == id) else { return };
        if up && i > 0 {
            let before = self.shown[i - 1];
            self.apply(Act::Reorder(id, before));
        } else if !up && i + 2 < self.shown.len() {
            let before = self.shown[i + 2];
            self.apply(Act::Reorder(id, before));
        } else if !up && i + 1 < self.shown.len() {
            // dernière place : passer sous la suivante
            let next = self.shown[i + 1];
            self.apply(Act::Reorder(next, id));
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        // champ d'ajout vide : il n'a rien à annuler lui-même, Ctrl+Z est pour l'appli
        let annulable = !typing || (self.new_text.is_empty() && ctx.memory(|m| m.has_focus(egui::Id::unique("ajout"))));
        let mut run: Option<&str> = None;
        ctx.input_mut(|i| {
            if annulable && (i.consume_key(ctrl_shift, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y)) {
                run = Some("redo");
            } else if annulable && i.consume_key(Modifiers::COMMAND, Key::Z) {
                run = Some("undo");
            } else if i.consume_key(ctrl_shift, Key::N) {
                run = Some("newlist");
            } else if i.consume_key(Modifiers::COMMAND, Key::N) {
                run = Some("new");
            } else if i.consume_key(Modifiers::COMMAND, Key::F) {
                run = Some("search");
            } else if i.consume_key(Modifiers::COMMAND, Key::Comma) {
                run = Some("settings");
            } else if i.consume_key(Modifiers::COMMAND, Key::P) {
                run = Some("pomodoro");
            } else if i.consume_key(Modifiers::COMMAND, Key::J) {
                run = Some("suggest");
            } else if i.consume_key(Modifiers::COMMAND, Key::H) {
                run = Some("done");
            } else if i.consume_key(Modifiers::COMMAND, Key::Q) {
                run = Some("quit");
            } else if i.consume_key(ctrl_shift, Key::D) {
                run = Some("dupliquer");
            } else if i.consume_key(Modifiers::COMMAND, Key::D) {
                run = Some("myday");
            } else if i.consume_key(Modifiers::COMMAND, Key::I) {
                run = Some("star");
            } else if i.consume_key(Modifiers::COMMAND, Key::T) {
                run = Some("due");
            }
        });
        if let Some(r) = run {
            return self.run(ctx, r);
        }
        if let Some(d) = socle::keys::consume_ctrl_digit(ctx) {
            match d {
                0 => self.set_view(View::Pomodoro),
                1 => self.set_view(View::MyDay),
                2 => self.set_view(View::Important),
                3 => self.set_view(View::Planned),
                4 => self.set_view(View::List(DEFAULT_LIST)),
                n @ 5..=9 => {
                    let user: Vec<u64> = self.data.lists.iter().map(|l| l.id).filter(|&l| l != DEFAULT_LIST).collect();
                    if let Some(&l) = user.get(n as usize - 5) {
                        self.set_view(View::List(l));
                    }
                }
                _ => {}
            }
            return;
        }
        if typing {
            return;
        }
        // chiffres : ajouter une suggestion
        if self.suggest_open && self.view == View::MyDay {
            let sug = self.data.suggestions(now());
            for (k, d) in socle::keys::pressed(ctx) {
                if !k_mods_plain(d) {
                    continue;
                }
                if let Some(n) = socle::keys::digit(k).filter(|n| *n >= 1)
                    && let Some(&(id, _)) = sug.get(n as usize - 1) {
                        ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
                        self.apply(Act::AddSuggestion(id));
                        return;
                    }
            }
        }
        let mut r: Option<&str> = None;
        let mut mv: i32 = 0;
        let mut suite = false;
        ctx.input_mut(|i| {
            suite = i.modifiers.shift;
            if i.consume_key(Modifiers::COMMAND, Key::A) {
                r = Some("tout");
            } else if i.consume_key(Modifiers::ALT, Key::ArrowUp) {
                r = Some("up");
            } else if i.consume_key(Modifiers::ALT, Key::ArrowDown) {
                r = Some("down");
            } else if i.consume_key(Modifiers::SHIFT, Key::Space) {
                r = Some("back");
            } else if i.consume_key(Modifiers::NONE, Key::Space) {
                r = Some("toggle");
            } else if i.consume_key(Modifiers::NONE, Key::Delete) {
                r = Some("delete");
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                r = Some("edit");
            } else if i.consume_key(Modifiers::NONE, Key::F2) {
                r = Some("rename");
            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                mv = -1;
            } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                mv = 1;
            } else if i.consume_key(Modifiers::NONE, Key::Escape) {
                r = Some("esc");
            }
        });
        if mv != 0 {
            let i = self.sel.and_then(|s| self.shown.iter().position(|&x| x == s));
            let n = self.shown.len() as i32;
            if n > 0 {
                let j = match i {
                    Some(i) => (i as i32 + mv).clamp(0, n - 1),
                    None if mv > 0 => 0,
                    None => n - 1,
                };
                let id = self.shown[j as usize];
                if suite {
                    self.choisir(id, true);
                } else {
                    (self.sel, self.ancre) = (Some(id), Some(id));
                    self.choix.clear();
                }
                self.vers_sel = true;
            }
        }
        match r {
            Some("esc") => {
                if self.rail_ouvert {
                    self.rail_ouvert = false;
                } else if !self.choix.is_empty() {
                    self.choix.clear();
                } else if self.sel.is_some() {
                    self.sel = None;
                } else if self.suggest_open {
                    self.suggest_open = false;
                } else {
                    self.out.hide = true;
                }
            }
            Some(r) => self.run(ctx, r),
            None => {}
        }
    }
}

/// Polices : Segoe UI, gras (titres de colonnes, groupes) et Segoe UI Black (titres
/// « affiche » de l'identité Tâches). Construites une fois, partagées avec le widget.
fn polices() -> egui::FontDefinitions {
    let mut d = theme::font_definitions(theme::FontOptions { bold: true, emoji: false, symbols: true });
    // celles du socle sont lues en entier : remplacées par le fichier projeté, partagé avec Windows
    for (nom, fichier) in [("segoe", "segoeui"), ("consolas", "consola"), ("segsym", "seguisym"), ("segoe-bold", "segoeuib")] {
        if let (Some(f), Some(octets)) = (d.font_data.get_mut(nom), projeter(&format!(r"C:\Windows\Fonts\{fichier}.ttf"))) {
            *f = egui::FontData::from_static(octets).into();
        }
    }
    if let Some(octets) = projeter(r"C:\Windows\Fonts\seguibl.ttf") {
        d.font_data.insert("segoe-black".into(), egui::FontData::from_static(octets).into());
        let mut fam = vec!["segoe-black".to_string()];
        fam.extend(d.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
        d.families.insert(theme::display(), fam);
    } else {
        let repli = d.families.get(&theme::bold()).cloned().unwrap_or_default();
        d.families.insert(theme::display(), repli);
    }
    d
}

/// Un fichier projeté en mémoire jusqu'à la fin du programme : ses pages sont celles du cache de
/// Windows, elles ne comptent pas dans la mémoire de l'appli.
fn projeter(chemin: &str) -> Option<&'static [u8]> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY};
    let f = std::fs::File::open(chemin).ok()?;
    let n = usize::try_from(f.metadata().ok()?.len()).ok().filter(|n| *n > 0)?;
    // la vue garde le fichier ouvert : Windows refuse alors de le raccourcir ou de l'effacer
    unsafe {
        let m = CreateFileMappingW(f.as_raw_handle(), std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
        if m.is_null() {
            return None;
        }
        let v = MapViewOfFile(m, FILE_MAP_READ, 0, 0, n);
        CloseHandle(m);
        (!v.Value.is_null()).then(|| std::slice::from_raw_parts(v.Value.cast::<u8>(), n))
    }
}

/// Secondes depuis la dernière action à la souris ou au clavier (0 pendant un essai).
fn inactif() -> u64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    if socle::paths::en_essai() {
        return 0;
    }
    let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if unsafe { GetLastInputInfo(&mut i) } == 0 { 0 } else { u64::from(unsafe { GetTickCount() }.wrapping_sub(i.dwTime) / 1000) }
}

/// Curseur fixe : sans clignotement, aucun réveil au repos (CPU ~0 %).
fn no_blink(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| s.visuals.text_cursor.blink = false);
}

/// « mercredi 25 novembre » / "Wednesday, November 25"
fn long_date(d: NaiveDate) -> String {
    use chrono::Datelike;
    if nlp::english() {
        return d.format("%A, %B %-d").to_string();
    }
    const J: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    const M: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    format!("{} {} {}", J[d.weekday().num_days_from_monday() as usize], d.day(), M[d.month0() as usize])
}

#[cfg(test)]
pub fn nine() -> NaiveTime {
    NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default()
}

fn k_mods_plain(m: Modifiers) -> bool {
    !m.ctrl && !m.alt && !m.command
}

/// Dossier Documents de l'utilisateur, même déplacé.
fn documents() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
    unsafe {
        let mut p = std::ptr::null_mut();
        let ok = SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut p) == 0 && !p.is_null();
        let d = ok.then(|| {
            let n = (0..).take_while(|i| *p.add(*i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)))
        });
        windows_sys::Win32::System::Com::CoTaskMemFree(p.cast());
        d
    }
}

/// Ouvre un dossier, ou montre un fichier dans le sien. Rien en mode test.
fn montrer_dossier(p: &std::path::Path, fichier: bool) {
    use std::os::windows::process::CommandExt;
    if !socle::testmode::enabled() {
        let _ = std::process::Command::new("explorer.exe").creation_flags(0x0800_0000).raw_arg(format!("{}\"{}\"", if fichier { "/select," } else { "" }, p.display())).spawn();
    }
}

pub fn fmt_spent(secs: u64) -> String {
    let m = secs / 60;
    if m >= 60 { tr!("{h} h {m}", h = m / 60, m = format!("{:02}", m % 60)) } else { tr!("{n} min", n = m) }
}

/// Relais Pénombre à côté des autres apps (`socle::voisines`, transmis à Control), ou `TACHES_PENOMBRE`.
fn penombre() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("TACHES_PENOMBRE") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    if socle::testmode::enabled() {
        return None; // règle n° 0 : jamais le vrai Pénombre en essai
    }
    socle::voisines::trouver(&["penombre"], &["Penombre.exe"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Id, Rect, pos2, vec2};

    fn app(name: &str) -> App {
        let dir = std::env::temp_dir().join(format!("taches-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        App::new(&egui::Context::default(), dir.join("taches.json"))
    }

    #[test]
    fn dodo_appelle_penombre() {
        // faux Pénombre : un .cmd qui note ses arguments (jamais le vrai, règle n° 0)
        let dir = std::env::temp_dir().join(format!("taches-test-faux-penombre-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let trace = dir.join("args.txt");
        let _ = std::fs::remove_file(&trace);
        let faux = dir.join("Penombre.cmd");
        std::fs::write(&faux, format!("@echo %* > \"{}\"\r\n", trace.display())).unwrap();
        let mut a = app("dodo");
        a.penombre = None;
        a.dodo(); // absent : rien
        a.penombre = Some(faux);
        a.pomodoro_toggle();
        a.dodo();
        assert!(a.pomo.is_none());
        let t0 = std::time::Instant::now();
        while !trace.exists() && t0.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(std::fs::read_to_string(&trace).unwrap().trim(), "--niveau nuit");
    }

    #[test]
    fn ajout_naturel_et_enregistrement() {
        let mut a = app("ajout");
        let id = a.add_parsed("beurre demain 18h #courses !", View::MyDay).unwrap();
        let t = a.data.get(id).unwrap().clone();
        assert_eq!(t.title, "beurre");
        assert!(t.important && t.due.is_some() && t.remind.is_some());
        assert_eq!(a.data.list_name(t.list), "courses");
        assert!(t.in_my_day(a.today), "ajoutée depuis Ma journée");
        let id2 = a.add_parsed("pompes x8", View::Important).unwrap();
        assert_eq!(a.data.get(id2).unwrap().target, 8);
        assert!(a.data.get(id2).unwrap().important);
        assert!(a.add_parsed("   ", View::MyDay).is_none());
        a.pomo_start(Some(id));
        a.save_now().unwrap();
        assert!(a.pomo.is_some(), "fermer la fenêtre n'arrête pas le pomodoro");
        a.pomo = None;
        let back: Data = socle::settings::load_from(&a.path);
        assert_eq!(back.tasks.len(), 2);
        assert_eq!(back, a.data);
    }

    /// Une image, sans fenêtre.
    fn image(a: &mut App, ctx: &egui::Context, l: f32, h: f32) -> Vec<(String, Rect, Rect)> {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(l, h))), ..Default::default() };
        let out = ctx.run_ui(input, |ui| a.frame(ui));
        let t = textes(&out);
        vide(out);
        t
    }

    /// Cinquante tâches enregistrées, une sauvegarde de la veille, puis `abimer` le fichier.
    fn cinquante(nom: &str) -> PathBuf {
        let mut a = app(nom);
        for i in 0..50 {
            a.add_parsed(&format!("tâche {i}"), View::MyDay);
        }
        a.save_now().unwrap();
        let hier = crate::export::dossier(&a.path).join(format!("taches-{}.json", a.today - CDur::days(1)));
        std::fs::create_dir_all(hier.parent().unwrap()).unwrap();
        std::fs::copy(&a.path, hier).unwrap();
        a.path.clone()
    }

    fn sur_disque(p: &std::path::Path) -> usize {
        crate::fichier::charger(p).map_or(0, |d| d.0.tasks.len())
    }

    /// Le fichier illisible était remplacé, sans un mot, par une liste vide (D3).
    #[test]
    fn fichier_illisible_jamais_remplace() {
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        let p = cinquante("abime");
        let entier = std::fs::read(&p).unwrap();
        std::fs::write(&p, &entier[..entier.len() / 2]).unwrap();
        let mut a = App::new(&ctx, p.clone());
        assert!(a.bloque());
        assert!(a.blocage_tick().is_some() && a.blocage_tick().is_none(), "annoncé une fois");
        // rien de ce qui arrive pendant ce temps n'écrit
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        a.on_args(&s(&["--ajouter", "reçue pendant ce temps"]));
        a.on_show();
        a.touch();
        a.tick();
        a.flush().unwrap();
        assert_eq!(std::fs::read(&p).unwrap().len(), entier.len() / 2, "intact");
        assert_eq!(a.en_attente.len(), 1);
        // rien ne se chevauche ni ne sort de la fenêtre
        for l in [340.0, 1000.0] {
            image(&mut a, &ctx, l, 700.0);
            let t = image(&mut a, &ctx, l, 700.0);
            assert!(t.iter().any(|x| x.0.contains("50")) && t.iter().all(|x| x.2.left() >= 0.0 && x.2.right() <= l), "{t:?}");
        }
        // reprise de la sauvegarde ; le fichier abîmé reste à côté
        let s = a.blocage.as_ref().unwrap().sauvegardes[0].path.clone();
        a.debloquer(Some(&s));
        assert!(a.out.relire);
        let b = App::new(&ctx, p.clone());
        assert!(!b.bloque() && b.data.tasks.len() == 50);
        let copies = std::fs::read_dir(p.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".bad")).count();
        assert_eq!(copies, 1);
        // une seule valeur inconnue : les cinquante tâches sont là
        let texte = String::from_utf8(entier).unwrap().replacen("\"Jamais\"", "\"Mois\"", 1);
        std::fs::write(&p, texte).unwrap();
        let mut c = App::new(&ctx, p.clone());
        assert!(!c.bloque() && c.data.tasks.len() == 50 && c.toasts.current().is_some());
        c.add_parsed("une de plus", View::MyDay);
        c.save_now().unwrap();
        assert_eq!(sur_disque(&p), 51);
    }

    /// Occupé au démarrage (antivirus, copie) : l'appli attend, puis reprend tout.
    #[test]
    fn fichier_occupe_puis_libre() {
        use std::os::windows::fs::OpenOptionsExt;
        let ctx = egui::Context::default();
        let p = cinquante("occupe");
        let verrou = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        let mut a = App::new(&ctx, p.clone());
        assert!(a.bloque() && a.blocage_tick().is_none() && !a.out.relire);
        drop(verrou);
        a.blocage_tick();
        assert!(a.out.relire && !App::new(&ctx, p.clone()).bloque());
        assert_eq!(sur_disque(&p), 50);
    }

    /// Écriture refusée : le script recevait `ok:true`, et l'appli croyait avoir enregistré (D7).
    #[test]
    fn ecriture_refusee_est_dite() {
        use std::os::windows::fs::OpenOptionsExt;
        let ctx = egui::Context::default();
        let p = cinquante("refus");
        let mut a = App::new(&ctx, p.clone());
        let args: Vec<String> = ["--ajouter", "par un script", "--json", "--reponse", "4294967290"].iter().map(|s| s.to_string()).collect();
        let reponse = std::env::temp_dir().join("Tasks-reponse-4294967290.json");
        let envoyer = |a: &mut App| {
            a.on_args(&args);
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&reponse).unwrap()).unwrap();
            let _ = std::fs::remove_file(&reponse);
            v["ok"] == true
        };
        let verrou = std::fs::OpenOptions::new().read(true).share_mode(1).open(&p).unwrap(); // lisible, pas remplaçable
        assert!(!envoyer(&mut a), "le script doit savoir que rien n'est enregistré");
        assert_eq!(a.data.tasks.len(), 50, "et rien n'a changé");
        a.add_parsed("à la main", View::MyDay);
        assert!(a.save_now().is_err() && a.dirty.is_some() && a.toasts.current().is_some());
        drop(verrou);
        assert!(envoyer(&mut a) && a.dirty.is_none());
        assert_eq!(sur_disque(&p), 52);
    }

    #[test]
    fn pomodoro_compte_le_temps() {
        let mut a = app("pomo");
        let id = a.add_parsed("écrire", View::MyDay).unwrap();
        a.pomo_start(Some(id));
        a.pomo.as_mut().unwrap().end = Instant::now();
        a.pomo_next(false);
        assert_eq!(a.data.get(id).unwrap().spent, 25 * 60);
        assert_eq!(a.pomo.as_ref().unwrap().phase, Phase::Pause);
        a.pomo_next(true);
        assert_eq!(a.pomo.as_ref().unwrap().phase, Phase::Travail);
        assert_eq!(a.data.get(id).unwrap().spent, 25 * 60, "passer une pause ne compte rien");
        a.data.settings.pomo_cycles = 2;
        a.pomo.as_mut().unwrap().end = Instant::now();
        a.pomo_next(false);
        assert_eq!(a.pomo.as_ref().unwrap().phase, Phase::Longue, "longue pause au 2e cycle");
        a.pomodoro_toggle();
        assert!(a.pomo.is_none());
        assert!(a.pomo_label().is_none());
        // session libre, pause puis reprise : le temps restant ne bouge pas en pause
        a.pomo_task = None;
        a.pomo_play_pause();
        assert!(a.pomo.as_ref().unwrap().running() && a.pomo.as_ref().unwrap().task.is_none());
        a.pomo_play_pause();
        let left = a.pomo.as_ref().unwrap().left();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(a.pomo.as_ref().unwrap().left(), left);
        assert!(a.pomo_label().unwrap().contains("en pause"));
        a.pomo.as_mut().unwrap().paused = Some(Duration::from_secs(20 * 60));
        a.pomo_stop();
        assert_eq!(a.data.free_spent, 5 * 60, "5 min de travail en session libre");
        assert_eq!(a.data.get(id).unwrap().spent, 50 * 60);
    }

    #[test]
    fn supprimer_et_annuler() {
        let mut a = app("annuler");
        let id = a.add_parsed("x", View::MyDay).unwrap();
        a.noter();
        a.apply(Act::Delete(id));
        assert!(a.data.get(id).is_none() && a.data.corbeille.len() == 1);
        a.undo(false);
        assert!(a.data.get(id).is_some() && a.data.corbeille.is_empty());
        a.apply(Act::Toggle(id));
        a.noter();
        a.apply(Act::Star(id));
        a.undo(false);
        assert!(a.data.get(id).unwrap().is_done() && !a.data.get(id).unwrap().important);
        a.undo(false);
        assert!(!a.data.get(id).unwrap().is_done());
        // un rappel notifié ou minuit n'efface pas ce qu'on peut refaire, et ne s'annule pas
        a.data.get_mut(id).unwrap().remind = Some(now() - CDur::hours(1));
        a.touch();
        a.noter();
        a.tick();
        assert!(a.data.get(id).unwrap().reminded);
        a.undo(false);
        assert!(a.data.get(id).unwrap().remind.is_none());
        // la suppression depuis la corbeille vidée ne gêne pas les étapes d'avant
        a.undo(false);
        assert!(a.data.tasks.is_empty());
        a.undo(false); // rien de plus
        a.undo(true);
        assert!(a.data.get(id).is_some());
    }

    #[test]
    fn sortir_d_un_champ_date_sans_taper_ne_change_rien() {
        let mut a = app("dates");
        let id = a.add_parsed("x", View::MyDay).unwrap();
        let late = a.today - CDur::days(10);
        let t = a.data.get_mut(id).unwrap();
        (t.due, t.remind, t.reminded) = (Some(late), Some(late.and_time(nine())), true);
        a.sel = Some(id);
        let ctx = egui::Context::default();
        let frame = |a: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 900.0))), events, ..Default::default() };
            vide(ctx.run_ui(input, |ui| a.frame(ui)));
        };
        let enter = || vec![egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
        for field in ["d-echeance", "d-rappel"] {
            frame(&mut a, vec![]);
            ctx.memory_mut(|m| m.request_focus(Id::unique(field)));
            frame(&mut a, vec![]);
            frame(&mut a, vec![]);
            assert!(ctx.memory(|m| m.has_focus(Id::unique(field))));
            frame(&mut a, enter());
            assert!(!ctx.memory(|m| m.has_focus(Id::unique(field))));
        }
        let t = a.data.get(id).unwrap();
        assert_eq!((t.due, t.remind, t.reminded), (Some(late), Some(late.and_time(nine())), true));
    }

    #[test]
    fn alt_fleche_ne_change_pas_de_liste() {
        let mut a = app("ordre");
        let x = a.add_parsed("x #un", View::MyDay).unwrap();
        let y = a.add_parsed("y #deux", View::MyDay).unwrap();
        let list = a.data.get(x).unwrap().list;
        (a.shown, a.sel) = (vec![y, x], Some(x));
        a.nudge(true);
        assert_eq!(a.data.get(x).unwrap().list, list);
    }

    #[test]
    fn saisie_et_menu_repeter_sans_fenetre() {
        let mut a = app("repeter");
        let id = a.add_parsed("réunion tous les lundis et jeudis jusqu'au 31/12/2027", View::MyDay).unwrap();
        assert_eq!(a.data.get(id).unwrap().repeat.as_ref().map(|r| r.describe(a.today)), Some("chaque lundi et jeudi, jusqu'au 31 décembre 2027".to_string()));
        (a.sel, a.new_text) = (Some(id), "standup tous les jours ouvrés à 9h".into());
        let ctx = egui::Context::default();
        let ix = a.data.tasks.iter().position(|t| t.id == id).unwrap();
        let ouvrir = |a: &mut App| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 900.0))), ..Default::default() };
            vide(ctx.run_ui(input, |ui| {
                a.frame(ui);
                egui::CentralPanel::default().show(ui, |ui| a.repeat_menu(ui, ix, a.today, now()));
            }));
        };
        ouvrir(&mut a);
        for rule in ["tous les mois", "le dernier jour du mois", "le premier lundi du mois", "chaque année"] {
            let r = nlp::parse(rule, now()).repeat;
            a.data.set_repeat(id, r, a.today);
            ouvrir(&mut a);
        }
    }

    #[test]
    fn anglais_complet() {
        let en = include_str!("../lang/en.txt");
        socle::i18n::check(en).unwrap();
        let manque = socle::i18n::missing(std::path::Path::new("src"), en);
        assert!(manque.is_empty(), "textes sans anglais : {manque:#?}");
        // textes passés à `tr!` par une variable : invisibles pour `missing`
        for k in LIST_ICONS.iter().map(|i| i.0).chain(["Espace (onglet)", "Échap Échap"]) {
            assert!(en.lines().any(|l| l.split_once(" = ").is_some_and(|x| x.0 == k)), "{k}");
        }
    }

    /// Les images des tests ne sont pas affichées : les textures reçues sont jetées proprement.
    fn vide(mut o: egui::FullOutput) {
        o.textures_delta.clear();
    }

    #[test]
    fn rappels_actionnables_et_rattrapage() {
        let mut a = app("rappels");
        let n = now();
        let ids: Vec<u64> = ["un", "deux", "trois", "quatre"].iter().map(|t| a.add_parsed(t, View::List(DEFAULT_LIST)).unwrap()).collect();
        for (i, id) in ids.iter().enumerate() {
            // échus pendant la veille ou l'appli fermée, de 1 h à 4 h plus tôt
            let t = a.data.get_mut(*id).unwrap();
            (t.remind, t.due) = (Some(n - CDur::hours(1 + i as i64)), Some(n.date()));
        }
        a.tick();
        assert_eq!(a.data.rappels, ids, "tous rattrapés d'un coup");
        a.tick();
        assert_eq!(a.data.rappels, ids, "une seule fois chacun");
        for (i, id) in ids.iter().enumerate() {
            a.rappel_action(*id, i);
        }
        assert!(a.data.rappels.is_empty() && a.data.get(ids[0]).unwrap().is_done());
        let dans = |id: u64| (a.data.get(id).unwrap().remind.unwrap() - n).num_minutes();
        assert!((9..=10).contains(&dans(ids[1])) && (59..=60).contains(&dans(ids[2])));
        let q = a.data.get(ids[3]).unwrap();
        assert_eq!((q.due, q.remind.map(|r| r.date()), q.reminded), (Some(n.date() + CDur::days(1)), Some(n.date() + CDur::days(1)), false));
        // supprimée pendant que son rappel attend : il part avec elle
        a.data.get_mut(ids[1]).unwrap().remind = Some(n - CDur::minutes(1));
        a.tick();
        assert_eq!(a.data.rappels, [ids[1]]);
        a.apply(Act::Delete(ids[1]));
        a.tick();
        assert!(a.data.rappels.is_empty());
    }

    /// Les deux petites fenêtres, dessinées sans fenêtre : Entrée ajoute et ferme, Échap ferme.
    #[test]
    fn petites_fenetres_sans_fenetre() {
        let mut a = app("petites");
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        let image = |a: &mut App, events: Vec<egui::Event>, rappels: bool| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(620.0, 90.0))), events, focused: true, ..Default::default() };
            let mut h = 0.0;
            vide(ctx.run_ui(input, |ui| h = if rappels { a.rappels_ui(ui) } else { a.saisie_ui(ui) }));
            h
        };
        let touche = |key| vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
        a.new_text = "brouillon".into();
        a.saisie_ouverte = true;
        let h = image(&mut a, vec![], false);
        image(&mut a, vec![], false);
        assert_eq!(image(&mut a, vec![egui::Event::Text("lait demain #courses".into())], false), h, "hauteur fixe");
        image(&mut a, touche(Key::Enter), false);
        assert!(!a.saisie_ouverte && a.data.tasks[0].title == "lait" && a.data.tasks[0].due.is_some());
        assert_eq!((a.new_text.as_str(), a.saisie_text.as_str()), ("brouillon", ""), "le champ principal n'a pas bougé");
        a.saisie_ouverte = true;
        image(&mut a, touche(Key::Escape), false);
        assert!(!a.saisie_ouverte);
        // sept rappels : cinq montrés, la hauteur ne grandit plus
        let mut hauteurs = vec![];
        for i in 0..7 {
            let id = a.add_parsed(&format!("r{i}"), View::MyDay).unwrap();
            a.data.get_mut(id).unwrap().remind = Some(now() - CDur::hours(30 * i));
            a.tick();
            hauteurs.push(image(&mut a, vec![], true));
        }
        assert!(hauteurs[1] > hauteurs[0] && hauteurs[6] == hauteurs[5], "{hauteurs:?}");
    }

    /// Captures sans aucune fenêtre (même invisible) : `TACHES_CAPTURES=<dossier>`, données de
    /// `TACHES_DONNEES=<taches.json>`. `cargo test -- --ignored captures_en_memoire`
    #[test]
    #[ignore]
    fn captures_en_memoire() {
        let (Ok(dossier), Ok(donnees)) = (std::env::var("TACHES_CAPTURES"), std::env::var("TACHES_DONNEES")) else { return };
        use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
        type Prepare = fn(&mut App);
        let choisir = |a: &mut App| {
            a.sel = a.data.tasks.iter().find(|t| t.sequential).map(|t| t.id);
            a.detail_ouvert = true;
        };
        let cas: [(&str, usize, View, Prepare); 12] = [
            ("350", 350, View::Planned, |_| {}),
            ("600", 600, View::Planned, |_| {}),
            ("1000", 1000, View::Planned, |_| {}),
            ("350-ma-journee", 350, View::MyDay, |_| {}),
            ("350-detail", 350, View::Planned, choisir),
            ("1000-detail", 1000, View::Planned, choisir),
            ("350-listes", 350, View::Planned, |a| a.rail_ouvert = true),
            ("350-corbeille", 350, View::Corbeille, |_| {}),
            ("350-pomodoro", 350, View::Pomodoro, |a| a.pomo_start(a.data.tasks.iter().find(|t| t.sequential).map(|t| t.id))),
            ("350-reglages", 350, View::Planned, |a| a.settings_open = true),
            ("350-apparence", 350, View::Planned, |a| (a.settings_open, a.settings_tab) = (true, 1)),
            ("reglages", 1000, View::Planned, |a| a.settings_open = true),
        ];
        for (nom, l, vue, prepare) in cas {
            let mut a = app(&format!("capture-{nom}"));
            a.data = serde_json::from_slice(&std::fs::read(&donnees).unwrap()).unwrap();
            let ctx = egui::Context::default();
            ctx.set_fonts(polices());
            a.view = vue;
            prepare(&mut a);
            let (w, h) = (l, 800);
            let mut rendu = EguiSoftwareRender::new(ColorFieldOrder::Bgra);
            let mut px = vec![0u32; w * h];
            for i in 0..4 {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, h as f32))), time: Some(i as f64), focused: true, ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| a.frame(ui));
                let prims = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
                a.hab.composer(&ctx, &mut px, w, h);
                rendu.render(&mut BufferMutRef::new(bytemuck::cast_slice_mut(&mut px), w, h), &prims, &out.textures_delta, out.pixels_per_point);
                vide(out);
            }
            let rgb: Vec<u8> = px.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()).collect();
            image::save_buffer(format!("{dossier}/taches-{nom}.png"), &rgb, w as u32, h as u32, image::ColorType::Rgb8).unwrap();
        }
    }

    /// Textes visibles d'une image : (texte, rectangle coupé par sa zone, rectangle entier).
    fn textes(out: &egui::FullOutput) -> Vec<(String, Rect, Rect)> {
        fn un(s: &egui::Shape, clip: Rect, v: &mut Vec<(String, Rect, Rect)>) {
            match s {
                egui::Shape::Vec(l) => l.iter().for_each(|s| un(s, clip, v)),
                egui::Shape::Text(t) if !t.galley.job.text.trim().is_empty() => {
                    let r = t.galley.rect.translate(t.pos.to_vec2());
                    let c = r.intersect(clip);
                    if c.width() > 1.0 && c.height() > 1.0 {
                        v.push((t.galley.job.text.clone(), c, r));
                    }
                }
                _ => {}
            }
        }
        let mut v = vec![];
        out.shapes.iter().for_each(|s| un(&s.shape, s.clip_rect, &mut v));
        v
    }

    /// Aucun texte n'en recouvre un autre ni ne sort de la fenêtre, de 340 à 1300 points.
    #[test]
    fn rien_ne_se_chevauche() {
        if std::env::var("TASKS_LANGUE_ESSAI").as_deref() == Ok("en") {
            socle::i18n::init(&[("en", include_str!("../lang/en.txt"))], "en");
        }
        let mut a = app("etroit");
        for (i, s) in ["Renvoyer le formulaire de la CAF hier 18h #administratif !", "Préparer la présentation client pour la réunion du comité demain 14h #travail", "Pompes x8 #sport", "arroser tous les 3 jours après avoir coché #maison", "lire https://exemple.fr/une/adresse/bien/longue/a/souhait 12 mars 2028 9h", "Cadeau 3 mars à partir du 1 mars", "Vieux 1/11/2026", "Sans date"].iter().enumerate() {
            let id = a.add_parsed(s, View::MyDay).unwrap();
            let t = a.data.get_mut(id).unwrap();
            t.steps = vec![Step { title: "une étape".into(), done: false }; i % 3];
            t.note = "voir https://exemple.fr".into();
            if i == 0 {
                t.due = Some(a.today - CDur::days(2));
            }
        }
        for l in ["Vacances", "Corvées"] {
            let l = a.data.add_list(l);
            a.data.remove_list(l, now());
        }
        let fini = a.data.tasks[7].id;
        a.data.toggle(fini, now()); // « Annuler 5 »
        let choisie = a.data.tasks[1].id;
        a.pomo_start(Some(choisie));
        (a.show_hidden, a.focus_new) = (true, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        let vues = [View::MyDay, View::Planned, View::Important, View::List(DEFAULT_LIST), View::Search, View::Pomodoro, View::Corbeille];
        let mut t = 0.0;
        let mut fautes = std::collections::BTreeSet::new();
        for l in (340..=1300).step_by(60).chain([350, 559, 561, 600, 649, 651, 861, 863, 1000]) {
            for v in vues {
                for mode in ["liste", "detail", "rail", "suggestions"] {
                    (a.view, a.sel, a.detail_ouvert, a.rail_ouvert, a.query) = (v, (mode == "detail").then_some(choisie), mode == "detail", mode == "rail", "e".into());
                    a.suggest_open = mode == "suggestions";
                    let mut dernier = vec![];
                    for _ in 0..2 {
                        t += 0.1;
                        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(l as f32, 800.0))), time: Some(t), ..Default::default() };
                        let out = ctx.run_ui(input, |ui| a.frame(ui));
                        dernier = textes(&out);
                        vide(out);
                    }
                    for (i, (s, r, entier)) in dernier.iter().enumerate() {
                        if entier.right() > l as f32 + 1.0 || entier.left() < -1.0 {
                            fautes.insert(format!("{l} {v:?} {mode} : « {s} » sort de la fenêtre"));
                        }
                        for (s2, r2, _) in &dernier[i + 1..] {
                            let c = r.intersect(*r2);
                            if c.width() > 2.0 && c.height() > 4.0 {
                                fautes.insert(format!("{l} {v:?} {mode} : « {s} » et « {s2} »"));
                            }
                        }
                    }
                }
            }
        }
        assert!(fautes.is_empty(), "{} fautes : {:#?}", fautes.len(), fautes.iter().take(40).collect::<Vec<_>>());
    }

    /// Le même essai en anglais, dans un autre processus : la langue vaut pour tout le programme.
    #[test]
    fn rien_ne_se_chevauche_en_anglais() {
        use std::os::windows::process::CommandExt;
        let s = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "app::tests::rien_ne_se_chevauche"]).env("TASKS_LANGUE_ESSAI", "en").creation_flags(0x0800_0000).output().unwrap();
        assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stdout));
    }

    fn touche(key: Key) -> Vec<egui::Event> {
        vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]
    }

    /// Une image avec des évènements ; l'horloge avance pour que le défilement se pose.
    fn jouer(a: &mut App, ctx: &egui::Context, l: f32, events: Vec<egui::Event>) -> Vec<(String, Rect, Rect)> {
        let t = ctx.input(|i| i.time) + 0.1;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(l, 700.0))), time: Some(t), events, focused: true, ..Default::default() };
        let out = ctx.run_ui(input, |ui| a.frame(ui));
        let v = textes(&out);
        vide(out);
        v
    }

    /// D17 : après quarante ↓ la tâche choisie était hors de l'écran.
    #[test]
    fn la_liste_suit_la_selection() {
        let mut a = app("suivre");
        for i in 0..60 {
            a.add_parsed(&format!("tâche numéro {i}"), View::List(DEFAULT_LIST));
        }
        (a.view, a.focus_new) = (View::List(DEFAULT_LIST), false);
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        jouer(&mut a, &ctx, 1000.0, vec![]);
        for k in [Key::ArrowDown, Key::ArrowUp] {
            for _ in 0..45 {
                jouer(&mut a, &ctx, 1000.0, touche(k));
            }
            let titre = a.data.get(a.sel.unwrap()).unwrap().title.clone();
            let vus = jouer(&mut a, &ctx, 1000.0, vec![]);
            // une fois dans la liste, une fois dans le détail
            assert!(vus.iter().any(|(s, coupe, entier)| *s == titre && coupe.height() > entier.height() * 0.9 && entier.left() < 600.0), "« {titre} » hors de l'écran : {vus:?}");
        }
    }

    /// D18 : le matin, « 1 » s'écrivait dans le champ au lieu d'ajouter la suggestion.
    #[test]
    fn une_touche_ajoute_la_suggestion() {
        let mut a = app("matin");
        let id = a.add_parsed("en retard", View::List(DEFAULT_LIST)).unwrap();
        a.data.get_mut(id).unwrap().due = Some(a.today - CDur::days(1));
        a.on_show();
        assert!(a.suggest_open);
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        jouer(&mut a, &ctx, 1000.0, vec![]);
        let mut e = touche(Key::Num1);
        e.push(egui::Event::Text("1".into()));
        jouer(&mut a, &ctx, 1000.0, e);
        assert!(a.new_text.is_empty() && a.data.get(id).unwrap().in_my_day(a.today));
    }

    /// D19 : une tâche partie dans une autre liste disparaissait sans un mot.
    #[test]
    fn ajout_ailleurs_est_dit() {
        let mut a = app("ailleurs");
        a.view = View::List(DEFAULT_LIST);
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        let ajouter = |a: &mut App, s: &str| {
            a.focus_new = true;
            jouer(a, &ctx, 1000.0, vec![]);
            jouer(a, &ctx, 1000.0, vec![egui::Event::Text(s.into())]);
            jouer(a, &ctx, 1000.0, touche(Key::Enter));
        };
        ajouter(&mut a, "ici");
        assert!(a.data.tasks.len() == 1 && a.toasts.current().is_none(), "elle se voit : rien à dire");
        ajouter(&mut a, "lait #courses");
        assert!(a.data.tasks.len() == 2 && a.toasts.current().is_some());
    }

    /// D12 : la croix effaçait aussi les rappels qu'on ne voyait pas ; D16 : la pause comptait
    /// comme du travail ; D22 : le widget sans pomodoro ; D26 : l'étape tapée sans Entrée.
    #[test]
    fn rien_ne_se_perd_en_silence() {
        let mut a = app("silence");
        let ids: Vec<u64> = (0..7).map(|i| a.add_parsed(&format!("r{i}"), View::MyDay).unwrap()).collect();
        a.data.rappels = ids.clone();
        a.fermer_rappels();
        assert_eq!(a.data.rappels, ids[5..]);
        a.fermer_rappels();
        assert!(a.data.rappels.is_empty());

        let grise = |a: &App| !a.commands().iter().find(|c| c.id == "widget-main").unwrap().enabled;
        assert!(!grise(&a), "le widget montre la prochaine tâche");
        a.data.settings.widget = false;
        assert!(grise(&a));

        // parti depuis 6 min, dont 5 de pause : une seule de travail
        a.pomo_start(None);
        a.pomo.as_mut().unwrap().end -= Duration::from_secs(60);
        a.absent(now() - CDur::minutes(6), false);
        a.de_retour();
        assert_eq!(a.absence_min(), Some(1));
        a.trancher(true);
        a.pomo_stop();
        assert!((55..70).contains(&a.data.free_spent), "{}", a.data.free_spent);

        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        (a.view, a.sel, a.focus_new) = (View::MyDay, Some(ids[0]), false);
        jouer(&mut a, &ctx, 1000.0, vec![]);
        ctx.memory_mut(|m| m.request_focus(Id::unique("d-nouvelle-etape")));
        jouer(&mut a, &ctx, 1000.0, vec![]);
        jouer(&mut a, &ctx, 1000.0, vec![egui::Event::Text("mesurer".into())]);
        a.sel = Some(ids[1]);
        jouer(&mut a, &ctx, 1000.0, vec![]);
        let etapes = |a: &App, i: usize| a.data.get(ids[i]).unwrap().steps.iter().map(|s| s.title.clone()).collect::<Vec<_>>();
        assert_eq!((etapes(&a, 0), etapes(&a, 1).len(), a.step_text.as_str()), (vec!["mesurer".to_string()], 0, ""));
    }

    /// V1 : le détail ne montre que ce qui est rempli, et ne propose jamais le Pomodoro.
    #[test]
    fn detail_sans_lignes_vides() {
        let mut a = app("detail");
        let id = a.add_parsed("simple", View::List(DEFAULT_LIST)).unwrap();
        (a.view, a.sel, a.focus_new) = (View::List(DEFAULT_LIST), Some(id), false);
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        let lignes = |a: &mut App| {
            jouer(a, &ctx, 1000.0, vec![]);
            let v = jouer(a, &ctx, 1000.0, vec![]);
            let noms = [tr!("Échéance"), tr!("Début"), tr!("Rappel"), tr!("Répéter"), tr!("Ma journée"), tr!("Compteur"), tr!("Pomodoro")];
            // à droite de la liste seulement
            noms.into_iter().filter(|n| v.iter().any(|(s, r, _)| s == n && r.left() > 660.0)).map(str::to_string).collect::<Vec<_>>()
        };
        assert!(lignes(&mut a).is_empty(), "rien de rempli, rien de montré");
        a.data.get_mut(id).unwrap().dater(Some(a.today));
        a.data.get_mut(id).unwrap().spent = 60;
        a.detail_for = None;
        assert_eq!(lignes(&mut a), ["Échéance", "Pomodoro"]);
        // Ctrl+T sur une tâche sans échéance : la ligne apparaît, prête à écrire
        a.data.get_mut(id).unwrap().dater(None);
        a.run(&ctx, "due");
        assert!(lignes(&mut a).contains(&"Échéance".to_string()));
        assert!(ctx.memory(|m| m.has_focus(Id::unique("d-echeance"))));
    }

    /// Q4 : trois lignes collées faisaient un seul titre.
    #[test]
    fn coller_plusieurs_lignes() {
        let mut a = app("coller");
        a.view = View::List(DEFAULT_LIST);
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        jouer(&mut a, &ctx, 1000.0, vec![]);
        jouer(&mut a, &ctx, 1000.0, vec![egui::Event::Paste("- pain\r\n\r\n• lait demain\n* [ ] œufs\ndemain".into())]);
        jouer(&mut a, &ctx, 1000.0, vec![]);
        let titres: Vec<&str> = a.shown.iter().map(|i| a.data.get(*i).unwrap().title.as_str()).collect();
        assert_eq!(titres, ["pain", "lait", "œufs", "demain"]);
        assert!(a.new_text.is_empty() && a.data.tasks.iter().any(|t| t.title == "lait" && t.due.is_some()));
        a.undo(false);
        assert!(a.data.tasks.is_empty(), "un seul Ctrl+Z");
        // une seule ligne : collée dans le champ, comme avant
        jouer(&mut a, &ctx, 1000.0, vec![egui::Event::Paste("beurre\n".into())]);
        assert!(a.new_text.starts_with("beurre") && a.data.tasks.is_empty());
    }

    /// Q5 : « #mai » propose « Maison et jardin », Tab l'accepte.
    #[test]
    fn completer_une_liste() {
        let mut a = app("completer");
        let l = a.data.add_list("Maison et jardin");
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        jouer(&mut a, &ctx, 1000.0, vec![]);
        jouer(&mut a, &ctx, 1000.0, vec![egui::Event::Text("tondre #MAI".into())]);
        let vus = jouer(&mut a, &ctx, 1000.0, vec![]);
        assert!(vus.iter().any(|v| v.0 == "son-et-jardin"), "la suite se voit");
        jouer(&mut a, &ctx, 1000.0, touche(Key::Tab));
        assert_eq!(a.new_text, "tondre #MAIson-et-jardin ");
        jouer(&mut a, &ctx, 1000.0, vec![egui::Event::Text("demain".into())]);
        jouer(&mut a, &ctx, 1000.0, touche(Key::Enter));
        let t = a.data.tasks.first().unwrap();
        assert_eq!((t.title.as_str(), t.list, a.data.lists.len()), ("tondre", l, 2));
        assert_eq!([a.fin_de_liste("x #"), a.fin_de_liste("x #zzz"), a.fin_de_liste("#mai x")], [None, None, None]);
    }

    /// Q7 : Alt+↑ déplace l'étape où l'on écrit, et le curseur la suit.
    #[test]
    fn deplacer_une_etape() {
        let mut a = app("etapes");
        let id = a.add_parsed("t", View::List(DEFAULT_LIST)).unwrap();
        a.data.get_mut(id).unwrap().steps = ["a", "b", "c"].map(|s| Step { title: s.into(), done: false }).to_vec();
        (a.view, a.sel, a.focus_new) = (View::List(DEFAULT_LIST), Some(id), false);
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        jouer(&mut a, &ctx, 1000.0, vec![]);
        let champ = |i: usize| Id::unique(("d-etape-txt", id, i));
        ctx.memory_mut(|m| m.request_focus(champ(2)));
        jouer(&mut a, &ctx, 1000.0, vec![]);
        let alt = |k| vec![egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::ALT }];
        let ordre = |a: &App| a.data.get(id).unwrap().steps.iter().map(|s| s.title.clone()).collect::<String>();
        for (k, attendu, place) in [(Key::ArrowUp, "acb", 1), (Key::ArrowUp, "cab", 0), (Key::ArrowUp, "cab", 0), (Key::ArrowDown, "acb", 1)] {
            jouer(&mut a, &ctx, 1000.0, alt(k));
            jouer(&mut a, &ctx, 1000.0, vec![]);
            assert_eq!(ordre(&a), attendu);
            assert!(ctx.memory(|m| m.has_focus(champ(place))), "{attendu}");
        }
    }

    /// Q3, Q8 : un geste vaut pour toutes les tâches choisies, et s'annule d'un coup.
    #[test]
    fn plusieurs_taches_a_la_fois() {
        let mut a = app("choix");
        a.view = View::List(DEFAULT_LIST);
        let l = a.data.add_list("Ailleurs");
        let mut ids: Vec<u64> = (0..5).map(|i| a.add_parsed(&format!("t{i}"), a.view).unwrap()).collect();
        ids.reverse(); // ordre affiché
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        a.focus_new = false;
        jouer(&mut a, &ctx, 1000.0, vec![]);
        a.apply(Act::Select(ids[0]));
        a.apply(Act::Choisir(ids[2], false));
        assert_eq!(a.choix, [ids[0], ids[2]]);
        a.apply(Act::Choisir(ids[2], false));
        assert!(a.choix.is_empty() && a.sel == Some(ids[0]), "une seule : plus de choix");
        a.apply(Act::Choisir(ids[2], true));
        assert_eq!(a.choix, ids[..3]);
        // l'une est déjà importante : toutes le deviennent
        a.apply(Act::Star(ids[1]));
        a.noter();
        a.apply(Act::Tous(Geste::Etoile, ids[0]));
        assert!(ids[..3].iter().all(|i| a.data.get(*i).unwrap().important));
        a.undo(false);
        assert_eq!(a.data.tasks.iter().filter(|t| t.important).count(), 1);
        let demain = a.today + CDur::days(1);
        a.apply(Act::Tous(Geste::Dater(Some(demain)), ids[0]));
        a.apply(Act::Tous(Geste::Deplacer(l), ids[0]));
        assert_eq!(a.data.tasks.iter().filter(|t| t.list == l && t.due == Some(demain)).count(), 3);
        a.apply(Act::Tous(Geste::Dater(None), ids[4]));
        assert_eq!(a.data.tasks.iter().filter(|t| t.due.is_some()).count(), 3, "hors du choix : elle seule");
        a.set_view(View::List(l));
        jouer(&mut a, &ctx, 1000.0, vec![]);
        // Ctrl+A, puis Suppr, puis un seul Ctrl+Z
        let ctrl = |k| vec![egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND | Modifiers::CTRL }];
        jouer(&mut a, &ctx, 1000.0, ctrl(Key::A));
        assert_eq!(a.choix.len(), 3);
        jouer(&mut a, &ctx, 1000.0, touche(Key::Delete));
        assert_eq!((a.data.tasks.len(), a.data.corbeille.len()), (2, 3));
        jouer(&mut a, &ctx, 1000.0, ctrl(Key::Z));
        assert_eq!((a.data.tasks.len(), a.data.corbeille.len()), (5, 0));
        a.apply(Act::Tous(Geste::Dupliquer, ids[0]));
        assert_eq!(a.data.tasks.len(), 6);
        assert_eq!(a.sel, a.data.tasks.last().map(|t| t.id));
    }

    /// Q2 : une sauvegarde reprise garde les réglages, s'annule, et l'état d'avant reste sur le disque.
    #[test]
    fn reprendre_une_sauvegarde() {
        let mut a = app("reprendre");
        a.add_parsed("ancienne", View::List(DEFAULT_LIST));
        let d = crate::export::dossier(&a.path);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("taches-2026-12-01.json"), serde_json::to_vec(&a.data).unwrap()).unwrap();
        a.add_parsed("récente", View::List(DEFAULT_LIST));
        a.data.settings.pomo_travail = 42;
        a.noter();
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        a.run(&ctx, "restaurer");
        let vus = jouer(&mut a, &ctx, 1000.0, vec![]);
        assert!(a.sauvegardes.as_ref().is_some_and(|v| v.len() == 1 && v[0].taches == 1) && !vus.is_empty());
        let s = a.sauvegardes.take().unwrap().remove(0);
        a.restaurer_sauvegarde(&s);
        assert_eq!((a.data.tasks.len(), a.data.settings.pomo_travail), (1, 42));
        let avant: Data = serde_json::from_slice(&std::fs::read(d.join("avant-restauration.json")).unwrap()).unwrap();
        assert_eq!(avant.tasks.len(), 2);
        assert_eq!(crate::fichier::sauvegardes(&a.path).len(), 1, "elle ne se mêle pas aux copies du jour");
        a.undo(false);
        assert_eq!(a.data.tasks.len(), 2);
        // abîmée depuis : dit, et rien ne change
        std::fs::write(&s.path, b"{\"tasks\":[").unwrap();
        a.restaurer_sauvegarde(&s);
        assert_eq!(a.data.tasks.len(), 2);
    }

    /// L'ordre affiché est gardé d'une image à l'autre : il doit suivre chaque changement, et la
    /// tâche cochée qui descend toute seule après cinq secondes.
    #[test]
    fn ordre_garde_mais_a_jour() {
        let mut a = app("ordre");
        a.view = View::List(DEFAULT_LIST);
        let ids: Vec<u64> = (0..4).map(|i| a.add_parsed(&format!("t{i}"), a.view).unwrap()).collect();
        let n = now();
        let vus = |a: &App| (a.affiche.act.iter().map(|l| l.0).collect::<Vec<_>>(), a.affiche.done.len(), a.count(View::List(DEFAULT_LIST)), a.count(View::Important));
        a.ranger(n);
        assert_eq!(vus(&a), (vec![ids[3], ids[2], ids[1], ids[0]], 0, 4, 0));
        a.apply(Act::Star(ids[1]));
        a.apply(Act::Toggle(ids[2]));
        a.ranger(now());
        assert_eq!(vus(&a), (vec![ids[3], ids[2], ids[1], ids[0]], 0, 3, 1), "cochée, encore à sa place");
        a.ranger(now() + CDur::seconds(UNDO_SECS + 1));
        assert_eq!(vus(&a), (vec![ids[3], ids[1], ids[0]], 1, 3, 1), "sans autre changement");
        a.apply(Act::Delete(ids[3]));
        a.ranger(now());
        assert!(a.affiche.act.iter().all(|l| a.data.tasks[l.1].id == l.0) && !a.shown.contains(&ids[3]));
        a.view = View::Important;
        a.ranger(now());
        assert_eq!(vus(&a).0, [ids[1]]);
        (a.view, a.query) = (View::Search, "t0".into());
        a.ranger(now());
        assert_eq!(vus(&a).0, [ids[0]]);
    }

    /// Fenêtre cachée puis remontrée : le rendu vidé redessine exactement la même image.
    #[test]
    fn rendu_vide_puis_redonne() {
        use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
        let mut a = app("rendu");
        a.add_parsed("une tâche demain 18h #courses !", View::MyDay);
        (a.view, a.focus_new) = (View::Planned, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(polices());
        let mut rendu = EguiSoftwareRender::new(ColorFieldOrder::Bgra);
        let mut image = |rendu: &mut EguiSoftwareRender, redonner: bool| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 500.0))), time: Some(1.0), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| a.frame(ui));
            if redonner {
                out.textures_delta.push(egui::TextureId::default(), crate::atlas(&ctx));
            }
            let prims = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
            let mut px = vec![0u32; 700 * 500];
            rendu.render(&mut BufferMutRef::new(bytemuck::cast_slice_mut(&mut px), 700, 500), &prims, &out.textures_delta, out.pixels_per_point);
            vide(out);
            px
        };
        for _ in 0..3 {
            image(&mut rendu, false);
        }
        let avant = image(&mut rendu, false);
        assert_eq!(ctx.tex_manager().read().num_allocated(), 1);
        let mut neuf = EguiSoftwareRender::new(ColorFieldOrder::Bgra);
        let apres = image(&mut neuf, true);
        assert!(avant.iter().any(|p| *p != avant[0]) && avant == apres);
    }

    #[test]
    fn absence_garder_ou_jeter() {
        let mut a = app("absence");
        let min = |m: u64| Duration::from_secs(m * 60);
        let pres = |a: &App, m: u64| a.pomo.as_ref().unwrap().left().abs_diff(min(m)) < Duration::from_secs(3);
        // parti depuis 12 min (constaté après coup) : le minuteur revient à son état du départ
        a.pomo_start(None);
        a.pomo.as_mut().unwrap().end -= min(12);
        a.absent(now() - CDur::minutes(12), false);
        assert!(!a.pomo.as_ref().unwrap().running() && pres(&a, 25) && a.absence_min().is_none());
        a.tick(); // de nouveau actif
        assert_eq!(a.absence_min(), Some(12));
        a.trancher(false);
        assert!(a.pomo.as_ref().unwrap().running() && pres(&a, 25), "jeté");
        a.pomo.as_mut().unwrap().end -= min(12);
        a.absent(now() - CDur::minutes(12), true);
        a.tick();
        assert!(a.absence_min().is_none(), "verrouillé : une souris qui bouge ne compte pas");
        a.de_retour();
        a.trancher(true);
        assert!(a.pomo.as_ref().unwrap().running() && pres(&a, 13), "gardé");
        // gardé au-delà de la fin : la phase se termine et compte en entier
        a.absence = None;
        a.data.free_spent = 0;
        a.pomo.as_mut().unwrap().end = Instant::now() + min(5);
        a.absent(now() - CDur::minutes(0), true);
        a.absence.as_mut().unwrap().depuis = now() - CDur::minutes(30);
        a.de_retour();
        a.trancher(true);
        a.tick();
        assert_eq!((a.pomo.as_ref().unwrap().phase, a.data.free_spent), (Phase::Pause, 25 * 60));
        // en pause : rien à demander ; moins d'une minute : reprise directe
        a.absent(now() - CDur::minutes(5), true);
        assert!(a.absence.is_none());
        a.pomo_next(true);
        a.absent(now(), true);
        a.de_retour();
        assert!(a.absence.is_none() && a.pomo.as_ref().unwrap().running());
    }

    #[test]
    fn widget_sans_pomodoro_et_retard() {
        let mut a = app("widget");
        let id = a.add_parsed("écrire", View::MyDay).unwrap();
        let autre = a.add_parsed("lire", View::List(DEFAULT_LIST)).unwrap();
        let v = a.vue_pomo(true, true);
        assert!(!v.pomo && v.titre == "écrire" && v.boutons[2] == "Terminer");
        a.pomo_task = Some(autre); // choisie pour le minuteur : il apparaît
        assert!(a.vue_pomo(true, true).pomo);
        a.sel = Some(autre);
        a.pomodoro_toggle();
        assert!(a.vue_pomo(true, true).pomo);
        a.pomodoro_toggle();
        assert!(!a.vue_pomo(true, true).pomo, "arrêté : retour à la tâche suivante");
        a.on_widget(widget::Event::Bouton(2));
        assert!(a.data.get(id).unwrap().is_done() && a.pomo_task.is_none() && a.pomo.is_none());
        // retard : d'un geste à aujourd'hui, annulable d'un seul Ctrl+Z
        a.noter();
        let vieux = a.today - CDur::days(3);
        for i in [id, autre] {
            let t = a.data.get_mut(i).unwrap();
            (t.due, t.remind, t.done_at) = (Some(vieux), Some(vieux.and_hms_opt(23, 59, 59).unwrap()), None);
        }
        a.touch();
        a.noter();
        a.run(&egui::Context::default(), "rattraper");
        for i in [id, autre] {
            let t = a.data.get(i).unwrap();
            assert_eq!((t.due, t.remind.map(|r| r.date()), t.reminded), (Some(a.today), Some(a.today), false));
        }
        a.undo(false);
        assert!([id, autre].iter().all(|i| a.data.get(*i).unwrap().due == Some(vieux)));
    }

    /// Une image complète de l'interface, sans fenêtre : pas de panique, rendu rapide.
    #[test]
    fn rendu_sans_fenetre() {
        let mut a = app("rendu");
        for i in 0..300 {
            a.add_parsed(&format!("tâche {i} demain #liste{}", i % 5), View::MyDay);
        }
        let id = a.data.tasks[3].id;
        let (x, l) = (a.data.tasks[5].id, a.data.tasks[6].list);
        a.data.remove_task(x, now());
        a.data.remove_list(l, now());
        a.data.tasks[4].debut = Some(a.today + CDur::days(9));
        a.show_hidden = true;
        a.data.get_mut(id).unwrap().steps = vec![Step { title: "a".into(), done: true }, Step { title: "b".into(), done: false }];
        a.data.get_mut(id).unwrap().sequential = true;
        a.sel = Some(id);
        let ctx = egui::Context::default();
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0))), ..Default::default() };
        a.pomo_start(Some(id));
        for v in [View::MyDay, View::Planned, View::Important, View::List(DEFAULT_LIST), View::Search, View::Pomodoro, View::Corbeille] {
            a.view = v;
            a.query = "tâche 1".into();
            vide(ctx.run_ui(input(), |ui| a.frame(ui)));
        }
        a.view = View::MyDay;
        a.suggest_open = true;
        let t0 = Instant::now();
        vide(ctx.run_ui(input(), |ui| a.frame(ui)));
        let ms = t0.elapsed().as_millis();
        a.settings_open = true;
        vide(ctx.run_ui(input(), |ui| a.frame(ui)));
        eprintln!("image avec 300 tâches : {ms} ms");
        assert!(ms < 200);
    }
}
