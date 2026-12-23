//! Saisie naturelle en français : "beurre demain 18h #courses !" -> titre, échéance, rappel, liste.
//! Interface en anglais : "milk tomorrow 6pm" est compris en plus (le français reste valable).
//! Pas de regex : on découpe en mots, on essaie de reconnaître des groupes de mots à chaque position.
//! Un mot courant (« matin », « annuel », « X5 », « 1/2 ») n'est une consigne que si ses voisins le
//! confirment ; sinon il reste dans le titre. Les champs du détail, eux, sont lus sans ces doutes.
use crate::model::Reset;
use crate::recur::{Kind as RKind, OUVRES, Recur};
use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Date,
    Time,
    List,
    Important,
    Count,
    Repeat,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub title: String,                 // saisie sans les jetons reconnus
    pub due: Option<NaiveDate>,
    pub debut: Option<NaiveDate>,      // « à partir du 3 janvier » : masquée jusque-là
    pub remind: Option<NaiveDateTime>, // seulement si une heure a été donnée
    pub list: Option<String>,
    pub important: bool,
    pub target: Option<u32>,           // tâche à compteur : x8, 8x, 8 fois
    pub reset: Reset,                  // « 3 fois par semaine »
    pub repeat: Option<Recur>,         // « tous les lundis », « every weekday »…
    pub spans: Vec<(Range<usize>, Kind)>, // plages d'octets reconnues, triées
}

// Un mot : texte original, offset d'octet, forme normalisée (minuscules, sans accents ni ponctuation).
struct Tok<'a> {
    o: &'a str,
    s: usize,
    n: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Moment {
    Matin,
    Midi,
    ApresMidi,
    Soir,
}

/// Matin, soir, rappel sans heure : réglables, en minutes depuis minuit.
static HEURES: [AtomicU32; 3] = [AtomicU32::new(9 * 60), AtomicU32::new(19 * 60), AtomicU32::new(9 * 60)];

pub fn regler_heures(matin: NaiveTime, soir: NaiveTime, rappel: NaiveTime) {
    for (a, h) in HEURES.iter().zip([matin, soir, rappel]) {
        a.store(h.num_seconds_from_midnight() / 60, Ordering::Relaxed);
    }
}

fn reglee(i: usize) -> NaiveTime {
    NaiveTime::from_num_seconds_from_midnight_opt(HEURES[i].load(Ordering::Relaxed) * 60, 0).unwrap_or_default()
}

pub fn heure_soir() -> NaiveTime {
    reglee(1)
}

/// Heure d'un rappel donné sans heure.
pub fn heure_rappel() -> NaiveTime {
    reglee(2)
}

impl Moment {
    fn heure(self) -> NaiveTime {
        match self {
            Moment::Matin => reglee(0),
            Moment::Midi => crate::model::heure(12),
            Moment::ApresMidi => crate::model::heure(14),
            Moment::Soir => heure_soir(),
        }
    }
}

/// Une heure seule, dans un réglage : « 9 », « 9h30 », « 18:00 », "6pm".
pub fn lire_heure(s: &str, now: NaiveDateTime) -> Option<NaiveTime> {
    match s.trim().parse::<u32>() {
        Ok(h) => NaiveTime::from_hms_opt(h, 0, 0),
        Err(_) => parse_when(s, now)?.1,
    }
}

// Une heure écrite en chiffres.
#[derive(Clone, Copy)]
struct Heure {
    h: NaiveTime,
    /// « 8h du soir »
    moment: Option<Moment>,
    /// décalage en minutes : « 18h UTC »
    zone: Option<i32>,
    /// "at 8" : matin ou soir, selon le reste
    douze: bool,
}

// Ce qu'un groupe de mots reconnu apporte.
enum Hit {
    Date(NaiveDate),
    /// « du 3 au 7 janvier » : le premier jour, et les mots restent dans le titre
    Plage(NaiveDate),
    Time(Heure),
    Moment(Moment),
    /// « ce soir »
    Ce(Moment),
    Rel(NaiveDateTime), // « dans 2 heures »
    List(String),
    Important,
    Count(u32, Reset),
    Repeat(Recur, Option<Moment>),
    Until(NaiveDate),
    Debut(NaiveDate),
}

fn norm(w: &str) -> String {
    let s: String = w
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' | 'ä' => 'a',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            '’' => '\'',
            c => c,
        })
        .collect();
    s.trim_start_matches(['(', '[', '«', '"']).trim_end_matches(PONCT).to_string()
}

const PONCT: [char; 11] = ['.', ',', ';', ':', '!', '?', ')', ']', '»', '"', '…'];

// Nombre décimal pur de au plus `max` chiffres.
fn num(s: &str, max: usize) -> Option<u32> {
    if s.is_empty() || s.len() > max || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

// « 3 », « trois », "three".
fn nombre(w: &str, en: bool) -> Option<u32> {
    const FR: [&str; 12] = ["un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze", "douze"];
    const EN: [&str; 12] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    let mot = |t: &[&str]| t.iter().position(|x| *x == w).map(|k| k as u32 + 1);
    num(w, 4).or_else(|| mot(&FR)).or_else(|| mot(&EN).filter(|_| en)).or(match (w, en) {
        ("une", _) | ("a" | "an", true) => Some(1),
        ("quinze", _) | ("fifteen", true) => Some(15),
        ("vingt", _) | ("twenty", true) => Some(20),
        ("trente", _) | ("thirty", true) => Some(30),
        _ => None,
    })
}

// Compteur valide : 2..=999.
fn cnt(s: &str) -> Option<u32> {
    num(s, 3).filter(|n| (2..=999).contains(n))
}

// "18h", "18h30", "18:30".
fn hm(s: &str) -> Option<NaiveTime> {
    let (h, m) = s.split_once(':').or_else(|| s.split_once('h'))?;
    let m = if m.is_empty() {
        if s.contains(':') {
            return None;
        }
        0
    } else if m.len() == 2 {
        num(m, 2)?
    } else {
        return None;
    };
    NaiveTime::from_hms_opt(num(h, 2)?, m, 0)
}

fn month(w: &str) -> Option<u32> {
    Some(match w {
        "janvier" | "janv" => 1,
        "fevrier" | "fevr" | "fev" => 2,
        "mars" => 3,
        "avril" | "avr" => 4,
        "mai" => 5,
        "juin" => 6,
        "juillet" | "juil" => 7,
        "aout" => 8,
        "septembre" | "sept" => 9,
        "octobre" | "oct" => 10,
        "novembre" | "nov" => 11,
        "decembre" | "dec" => 12,
        _ => return None,
    })
}

fn month_en(w: &str) -> Option<u32> {
    const M: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let w = if w == "sept" { "sep" } else { w };
    M.iter().position(|m| *m == w || (w.len() == 3 && m.starts_with(w))).map(|i| i as u32 + 1)
}

// Sans année : première occurrence >= aujourd'hui (année suivante si passée ; 29 fév -> bissextile).
fn resolve(d: u32, m: u32, y: Option<i32>, today: NaiveDate) -> Option<NaiveDate> {
    match y {
        Some(y) => NaiveDate::from_ymd_opt(y, m, d),
        None => (today.year()..today.year() + 9).find_map(|y| NaiveDate::from_ymd_opt(y, m, d).filter(|x| *x >= today)),
    }
}

// Jour `d` du mois, ce mois-ci puis les suivants : la première date à venir qui convient.
fn day_where(d: u32, today: NaiveDate, mois: u32, ok: impl Fn(NaiveDate) -> bool) -> Option<NaiveDate> {
    let first = today.with_day(1)?;
    (0..mois).find_map(|k| first.checked_add_months(Months::new(k))?.with_day(d).filter(|x| *x >= today && ok(*x)))
}

// « le 12 » : ce mois si pas passé, sinon le prochain mois qui possède ce jour.
fn day_only(d: u32, today: NaiveDate) -> Option<NaiveDate> {
    day_where(d, today, 14, |_| true)
}

// « 12 », « 1er ».
fn day_fr(w: &str) -> Option<u32> {
    if w == "1er" { Some(1) } else { num(w, 2) }
}

// "3", "3rd" ; le booléen dit si le suffixe ordinal était là.
fn day_en(w: &str) -> Option<(u32, bool)> {
    let bare = ["st", "nd", "rd", "th"].iter().find_map(|s| w.strip_suffix(s));
    num(bare.unwrap_or(w), 2).map(|d| (d, bare.is_some()))
}

pub fn english() -> bool {
    socle::i18n::current() == "en"
}

// Moment de la journée, au singulier ou au pluriel.
fn moment(w: &str, en: bool) -> Option<Moment> {
    Some(match (w.strip_suffix('s').unwrap_or(w), en) {
        ("matin", _) | ("morning", true) => Moment::Matin,
        ("midi", _) | ("noon", true) => Moment::Midi,
        ("apres-midi" | "aprem", _) | ("afternoon", true) => Moment::ApresMidi,
        ("soir", _) | ("evening" | "night", true) => Moment::Soir,
        _ => return None,
    })
}

// « UTC », « PST » : décalage en minutes. En majuscules seulement.
fn zone(o: &str) -> Option<i32> {
    Some(match o.trim_end_matches(PONCT) {
        "UTC" | "GMT" => 0,
        "BST" | "CET" => 60,
        "CEST" | "EET" => 120,
        "EST" | "CDT" => -300,
        "EDT" => -240,
        "CST" | "MDT" => -360,
        "MST" | "PDT" => -420,
        "PST" => -480,
        "JST" => 540,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------- récurrences

const JOURS_FR: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const JOURS_EN: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

// "mon", "tues", "thurs".
fn jour_abrege_en(w: &str) -> Option<u8> {
    Some(match w {
        "mon" => 0,
        "tue" | "tues" => 1,
        "wed" => 2,
        "thu" | "thur" | "thurs" => 3,
        "fri" => 4,
        "sat" => 5,
        "sun" => 6,
        _ => return None,
    })
}

// Jour de la semaine (0 = lundi), au singulier ou au pluriel ; abrégé en anglais.
fn weekday_name(w: &str, en: bool) -> Option<u8> {
    if en && let Some(b) = jour_abrege_en(w) {
        return Some(b);
    }
    let w = w.strip_suffix('s').unwrap_or(w);
    let names = if en { JOURS_EN } else { JOURS_FR };
    names.iter().position(|d| *d == w).map(|k| k as u8)
}

// « lundi », « lundis et jeudi », « lundi, mercredi et vendredi » : (mots, jours en bits).
fn weekday_list(t: &[Tok], j: usize, en: bool) -> Option<(usize, u8)> {
    let (mut k, mut mask) = (0, 0u8);
    while let Some(b) = t.get(j + k).and_then(|x| weekday_name(&x.n, en)) {
        mask |= 1 << b;
        k += 1;
        let joint = t.get(j + k).is_some_and(|x| x.n == if en { "and" } else { "et" });
        if joint && t.get(j + k + 1).is_some_and(|x| weekday_name(&x.n, en).is_some()) {
            k += 1;
        }
    }
    (k > 0).then_some((k, mask))
}

// « du lundi au vendredi », "Monday to Friday", "mon-fri" : (mots, jours en bits).
fn weekday_range(t: &[Tok], i: usize, en: bool) -> Option<(usize, u8)> {
    let w = |k: usize| t.get(k).map_or("", |x| x.n.as_str());
    let jours = |a: u8, b: u8| (0..7).filter(|k| (k + 7 - a) % 7 <= (b + 7 - a) % 7).fold(0u8, |m, k| m | 1 << k);
    if en
        && let Some((a, b)) = w(i).split_once('-')
        && let (Some(a), Some(b)) = (weekday_name(a, true), weekday_name(b, true)) {
            return Some((1, jours(a, b)));
        }
    let k = matches!((w(i), en), ("du" | "de", false) | ("from", true)) as usize;
    let (a, b) = (weekday_name(w(i + k), en)?, weekday_name(w(i + k + 2), en)?);
    let lien = if en { matches!(w(i + k + 1), "to" | "through" | "thru" | "-") } else { matches!(w(i + k + 1), "au" | "a") };
    lien.then_some((k + 3, jours(a, b)))
}

// « 15 », « 1er » ; en anglais « 15th », « 1st » (suffixe obligatoire).
fn month_day(w: &str, en: bool) -> Option<u32> {
    let d = if en { day_en(w).filter(|x| x.1).map(|x| x.0) } else { num(w.strip_suffix("er").unwrap_or(w), 2) };
    d.filter(|d| (1..=31).contains(d))
}

fn rank(w: &str, en: bool) -> Option<i8> {
    let w = w.strip_suffix('s').unwrap_or(w);
    let names = if en { ["first", "second", "third", "fourth", "last"] } else { ["premier", "deuxieme", "troisieme", "quatrieme", "dernier"] };
    names.iter().position(|n| *n == w).map(|k| if k == 4 { -1 } else { k as i8 + 1 })
}

fn unit(w: &str, en: bool) -> Option<char> {
    Some(match (w, en) {
        ("jour" | "jours", false) | ("day" | "days", true) => 'd',
        ("semaine" | "semaines", false) | ("week" | "weeks", true) => 'w',
        ("mois", false) | ("month" | "months", true) => 'm',
        ("trimestre" | "trimestres", false) | ("quarter" | "quarters", true) => 't',
        ("semestre" | "semestres", false) => 's',
        ("an" | "ans" | "annee" | "annees", false) | ("year" | "years", true) => 'y',
        _ => return None,
    })
}

// « du mois », « de chaque mois », « of the month » : nombre de mots.
fn month_tail(t: &[Tok], k: usize, en: bool) -> Option<usize> {
    let w: Vec<&str> = t.iter().skip(k).take(4).map(|x| x.n.as_str()).collect();
    let ok = |p: &[&str]| w.len() >= p.len() && w[..p.len()] == *p;
    if en {
        return ["the", "every", "each"].iter().find(|a| ok(&["of", a, "month"])).map(|_| 3);
    }
    if ok(&["du", "mois"]) {
        Some(2)
    } else if ok(&["de", "chaque", "mois"]) {
        Some(3)
    } else if ok(&["de", "tous", "les", "mois"]) {
        Some(4)
    } else {
        None
    }
}

// « le 15 du mois », « le dernier jour du mois », « le premier lundi du mois » (à partir de j,
// après « le » / « the »). `strict` : la fin « du mois » est obligatoire.
fn month_rule(t: &[Tok], j: usize, en: bool, strict: bool) -> Option<(usize, RKind)> {
    let w = t.get(j)?.n.as_str();
    let tail = |k: usize| month_tail(t, j + k, en);
    if let Some(d) = month_day(w, en) {
        let n = tail(1).or(if strict || !en { None } else { Some(0) })?;
        return Some((1 + n, RKind::Month(d as i8)));
    }
    let r = rank(w, en)?;
    let nx = t.get(j + 1)?.n.as_str();
    if r == -1 && matches!(nx, "jour" | "jours" | "day") {
        return Some((2 + tail(2)?, RKind::Month(-1)));
    }
    let wd = weekday_name(nx, en)?;
    let n = match tail(2) {
        Some(n) => n,
        None if strict => return None,
        None => 0,
    };
    Some((2 + n, RKind::MonthNth(r, wd)))
}

// Ce qui suit « tous les » / « every » : (mots, règle, moment de la journée).
fn every_rule(t: &[Tok], j: usize, en: bool) -> Option<(usize, Recur, Option<Moment>)> {
    let w = t.get(j)?.n.as_str();
    let at = |k: usize| t.get(j + k).map(|x| x.n.as_str());
    if let Some((n, kind)) = month_rule(t, j, en, !en && num(w, 2).is_some()) {
        return Some((n, Recur::new(kind, 1), None));
    }
    if let Some((n, mask)) = weekday_list(t, j, en) {
        return Some((n, Recur::new(RKind::Week(mask), 1), None));
    }
    // « chaque matin », "every evening"
    if let Some(m) = moment(w, en) {
        return Some((1, Recur::new(RKind::Day, 1), Some(m)));
    }
    if matches!(w, "week-end" | "week-ends" | "weekend" | "weekends") {
        return Some((1, Recur::new(RKind::Week(1 << 5), 1), None));
    }
    if en && matches!(w, "weekday" | "weekdays" | "workday" | "workdays") {
        return Some((1, Recur::new(RKind::Week(OUVRES), 1), None));
    }
    // « 2 semaines », « deux semaines », « semaine », « other week », « other Tuesday »
    let (every, k) = match (en && w == "other", nombre(w, en).filter(|n| (1..1000).contains(n))) {
        (true, _) => (2, 1),
        (_, Some(n)) => (n, 1),
        _ => (1, 0),
    };
    if en && w == "other"
        && let Some((n, mask)) = weekday_list(t, j + 1, en) {
            return Some((1 + n, Recur::new(RKind::Week(mask), 2), None));
        }
    let u = unit(at(k)?, en)?;
    let mut used = k + 1;
    let on = if en { "on" } else { "le" };
    let mut fois = 1;
    let kind = match u {
        'd' if !en && every == 1 && matches!(at(used), Some("ouvre" | "ouvres" | "ouvrable" | "ouvrables")) => {
            used += 1;
            RKind::Week(OUVRES)
        }
        'd' => RKind::Day,
        'w' => match (at(used) == Some(on)).then(|| weekday_list(t, j + used + 1, en)).flatten() {
            Some((n, mask)) => {
                used += 1 + n;
                RKind::Week(mask)
            }
            None => RKind::Week(0),
        },
        'm' | 't' | 's' => {
            fois = match u {
                't' => 3,
                's' => 6,
                _ => 1,
            };
            // « tous les mois le 15 », « every month on the 15th »
            let from = j + used + 1 + (en && at(used + 1) == Some("the")) as usize;
            let mois_nomme = t.get(from + 1).is_some_and(|x| month(&x.n).is_some());
            match (at(used) == Some(on) && !mois_nomme).then(|| t.get(from).and_then(|x| month_day(&x.n, en))).flatten() {
                Some(d) => {
                    used = from - j + 1;
                    RKind::Month(d as i8)
                }
                None => RKind::Month(0),
            }
        }
        _ => RKind::Year(0, 0),
    };
    Some((used, Recur::new(kind, every * fois), None))
}

// « un mardi sur deux », « une semaine sur trois », « 1 jour sur 2 ».
fn alterne(t: &[Tok], i: usize) -> Option<(usize, Recur)> {
    let w = |k: usize| t.get(i + k).map_or("", |x| x.n.as_str());
    if !matches!(w(0), "un" | "une" | "1") || w(2) != "sur" {
        return None;
    }
    let n = nombre(w(3), false).filter(|n| (2..=52).contains(n))?;
    let kind = match (weekday_name(w(1), false), unit(w(1), false)) {
        (Some(b), _) => RKind::Week(1 << b),
        (_, Some('d')) => RKind::Day,
        (_, Some('w')) => RKind::Week(0),
        (_, Some('m')) => RKind::Month(0),
        (_, Some('y')) => RKind::Year(0, 0),
        _ => return None,
    };
    Some((4, Recur::new(kind, n)))
}

// « après avoir coché », « after completion » : nombre de mots.
fn apres_tail(t: &[Tok], k: usize, en: bool) -> Option<usize> {
    let at = |n: usize| t.get(k + n).map_or("", |x| x.n.as_str());
    if at(0) != if en { "after" } else { "apres" } {
        return None;
    }
    if en {
        return match (at(1), at(2), at(3)) {
            ("completing" | "finishing" | "checking" | "doing", "it", _) => Some(3),
            ("completion" | "completing" | "finishing" | "checking" | "done" | "completed", ..) => Some(2),
            ("it's", "done" | "completed" | "finished", _) => Some(3),
            ("i", "check" | "complete" | "finish" | "do", "it") => Some(4),
            _ => None,
        };
    }
    let fait = |w: &str| matches!(w, "coche" | "cochee" | "fait" | "faite" | "fini" | "finie" | "termine" | "terminee");
    match (at(1), at(2)) {
        ("avoir" | "l'avoir", w) if fait(w) => Some(3),
        ("la" | "chaque", "coche") => Some(3),
        _ => None,
    }
}

// ---------------------------------------------------------------------------- lecture

struct Lecteur<'a> {
    t: Vec<Tok<'a>>,
    now: NaiveDateTime,
    en: bool,
    /// champ de date ou de répétition : tout y est consigne, rien n'est un titre
    champ: bool,
    /// la saisie contient une récurrence (« jusqu'au » n'a de sens qu'avec elle)
    rep: bool,
}

impl Lecteur<'_> {
    fn w(&self, i: usize) -> &str {
        self.t.get(i).map_or("", |x| x.n.as_str())
    }
    fn avant(&self, i: usize) -> &str {
        i.checked_sub(1).map_or("", |k| self.w(k))
    }
    fn today(&self) -> NaiveDate {
        self.now.date()
    }
    fn plus(&self, n: u64) -> Option<NaiveDate> {
        self.today().checked_add_days(Days::new(n))
    }

    // Ce qui précède `j` peut s'arrêter là : fin, étiquette, ponctuation, mot de liaison, heure… et
    // pas un nom (« le 12 pouces », « 1/2 livre », "evening dress").
    fn suite(&self, j: usize) -> bool {
        let Some(t) = self.t.get(j) else { return true };
        let lien = matches!(
            t.n.as_str(),
            "a" | "au" | "aux" | "avec" | "chez" | "pour" | "par" | "sur" | "dans" | "en" | "et" | "ou" | "sans" | "avant" | "apres" | "vers" | "des" | "entre" | "jusqu'au" | "jusqu'a" | "d'ici" | "demain" | "aujourd'hui" | "ce" | "cet" | "tous" | "toutes" | "chaque"
        );
        let link = self.en && matches!(t.n.as_str(), "at" | "on" | "by" | "with" | "for" | "in" | "and" | "or" | "before" | "after" | "until" | "from" | "to" | "starting" | "tomorrow" | "today" | "tonight" | "every" | "each" | "this" | "next");
        lien || link || t.o.starts_with('#') || !t.o.contains(|c: char| c.is_alphanumeric()) || moment(&t.n, self.en).is_some() || self.heure(j).is_some() || self.nom_du_jour(j).is_some() || compteur(t.o).is_some()
    }

    // ------------------------------------------------------------------ heures

    // Une heure en chiffres à la position i : (mots, heure, écrite « 18 heures »).
    fn heure(&self, i: usize) -> Option<(usize, Heure, bool)> {
        let w = self.w(i);
        let (mut n, h, espace) = if let Some((n, h)) = self.en.then(|| self.time_en(i)).flatten() {
            return Some(self.fin_heure(i, n, h, None, false));
        } else if let Some(h) = hm(w) {
            (1, h, false)
        } else if let Some((a, b)) = w.split_once(['-', '–']) {
            // « 14h-15h30 », « 14-16h »
            hm(b)?;
            (1, hm(a).or_else(|| NaiveTime::from_hms_opt(num(a, 2)?, 0, 0))?, false)
        } else if matches!(self.w(i + 1), "h" | "heure" | "heures") {
            let m = Some(self.w(i + 2)).filter(|m| m.len() == 2).and_then(|m| num(m, 2));
            (2 + m.is_some() as usize, NaiveTime::from_hms_opt(num(w, 2)?, m.unwrap_or(0), 0)?, true)
        } else {
            return None;
        };
        if matches!(self.w(i + n), "-" | "–") && hm(self.w(i + n + 1)).is_some() {
            n += 2;
        }
        let m = match (self.w(i + n), self.w(i + n + 1)) {
            ("du", "matin") => Some(Moment::Matin),
            ("du", "soir") => Some(Moment::Soir),
            ("de", "l'apres-midi") => Some(Moment::ApresMidi),
            _ => None,
        };
        n += 2 * m.is_some() as usize;
        Some(self.fin_heure(i, n, h, m, espace))
    }

    fn fin_heure(&self, i: usize, n: usize, h: NaiveTime, moment: Option<Moment>, espace: bool) -> (usize, Heure, bool) {
        let zone = self.t.get(i + n).and_then(|t| zone(t.o));
        (n + zone.is_some() as usize, Heure { h, moment, zone, douze: false }, espace)
    }

    // "6pm", "6:30pm", "3-4pm", ou "6" / "6:30" suivi de "pm" ou "p.m." : (nombre de mots, heure).
    fn time_en(&self, i: usize) -> Option<(usize, NaiveTime)> {
        let w = self.w(i);
        let half = |s: &str| match s {
            "am" | "a.m" => Some(0),
            "pm" | "p.m" => Some(12),
            _ => None,
        };
        let colle = [2, 3].iter().find_map(|k| {
            let k = w.len().checked_sub(*k)?;
            Some((w.get(..k)?, half(w.get(k..)?)?))
        });
        let (clock, pm, used) = match colle {
            Some((c, pm)) => (c, pm, 1),
            None => (w, half(self.w(i + 1))?, 2),
        };
        let clock = clock.split_once('-').map_or(clock, |c| c.0);
        let clock = clock.strip_suffix("am").or(clock.strip_suffix("pm")).unwrap_or(clock);
        let (h, m) = match clock.split_once(':') {
            Some((h, m)) if m.len() == 2 => (num(h, 2)?, num(m, 2)?),
            Some(_) => return None,
            None => (num(clock, 2)?, 0),
        };
        if !(1..=12).contains(&h) {
            return None;
        }
        NaiveTime::from_hms_opt(h % 12 + pm, m, 0).map(|x| (used, x))
    }

    // Une heure comme consigne, avec son mot de liaison. `prec` : ce qui a été reconnu juste avant.
    fn step_heure(&self, i: usize, prec: Option<Kind>) -> Option<(usize, Hit)> {
        let w = self.w(i);
        // « de 14h à 16h », « entre 14h et 16h », "from 2pm to 4pm" : le début
        if matches!(w, "de" | "entre") || (self.en && matches!(w, "from" | "between"))
        {
            let (n, h, _) = self.heure(i + 1)?;
            let lien = matches!(self.w(i + 1 + n), "a" | "et") || (self.en && matches!(self.w(i + 1 + n), "to" | "and"));
            let (m, ..) = self.heure(i + 2 + n).filter(|_| lien)?;
            return Some((2 + n + m, Hit::Time(h)));
        }
        let lien = matches!(w, "a" | "vers" | "des" | "avant" | "pour" | "d'ici") || (self.en && matches!(w, "at" | "by" | "before" | "around"));
        let k = lien as usize;
        // « à midi »
        if lien && matches!((self.w(i + 1), self.en), ("midi", _) | ("noon", true)) {
            return Some((2, Hit::Moment(Moment::Midi)));
        }
        if let Some((n, h, espace)) = self.heure(i + k) {
            let duree = h.h.hour() < 6 && h.moment.is_none() && h.zone.is_none() && self.w(i + k).contains('h');
            // « 2h de salle », « vidéo de 1h45 », « toutes les 8h », « sport 1h » : des durées
            let apres = self.w(i + k + n);
            let nom = matches!(apres, "de" | "of") || (apres.starts_with("d'") && apres != "d'ici");
            let fixe = matches!(prec, Some(Kind::Date | Kind::Time | Kind::Repeat));
            let complement = matches!(self.avant(i), "de" | "du" | "pendant" | "durant" | "en" | "les" | "chaque" | "of" | "for" | "during");
            let ok = !nom && if lien { !(w == "pour" && duree) } else { !complement && (fixe || !(espace || duree)) };
            return (ok || self.champ).then_some((k + n, Hit::Time(h)));
        }
        // "at 8" : une heure, si rien ne suit qui en ferait un nombre
        if self.en && w == "at"
            && let Some(h) = num(self.w(i + 1), 2).filter(|h| (1..=12).contains(h) && self.suite(i + 2)) {
                return Some((2, Hit::Time(Heure { h: NaiveTime::from_hms_opt(h % 12, 0, 0)?, moment: None, zone: None, douze: true })));
            }
        None
    }

    // « ce soir », « demain matin », « le 24 au soir », "tomorrow in the morning".
    fn step_moment(&self, i: usize, prec: Option<Kind>) -> Option<(usize, Hit)> {
        let (w, nx) = (self.w(i), self.w(i + 1));
        if self.en && w == "tonight" {
            return Some((1, Hit::Ce(Moment::Soir)));
        }
        if matches!(w, "ce" | "cet" | "cette") || (self.en && w == "this") {
            let decrit = !self.champ && matches!(self.avant(i), "de" | "of");
            return moment(nx, self.en).filter(|_| !decrit).map(|m| (2, Hit::Ce(m)));
        }
        let suit = matches!(prec, Some(Kind::Date | Kind::Time | Kind::Repeat)) || self.champ;
        if suit {
            if w == "au" && matches!(nx, "matin" | "soir") {
                return moment(nx, false).map(|m| (2, Hit::Moment(m)));
            }
            if (w, nx) == ("apres", "midi") {
                return Some((2, Hit::Moment(Moment::ApresMidi)));
            }
            if self.en && (w, nx) == ("in", "the") {
                return moment(self.w(i + 2), true).map(|m| (3, Hit::Moment(m)));
            }
            if self.en && (w, nx) == ("at", "night") {
                return Some((2, Hit::Moment(Moment::Soir)));
            }
            return moment(w, self.en).map(|m| (1, Hit::Moment(m)));
        }
        // « réunion midi », « midi demain », mais ni « Midi Libre » ni « le repas du midi »
        let article = matches!(self.avant(i), "" | "du" | "de" | "le" | "la" | "les" | "un" | "et" | "apres" | "jusqu'a" | "the" | "until" | "and" | "after" | "of");
        (moment(w, self.en) == Some(Moment::Midi) && !article && self.suite(i + 1)).then_some((1, Hit::Moment(Moment::Midi)))
    }

    // « dans 3 jours », « dans une demi-heure », « dans 1h30 », "in half an hour".
    fn step_relatif(&self, i: usize) -> Option<(usize, Hit)> {
        let w = |k: usize| self.w(i + k);
        if !(matches!(w(0), "dans" | "sous" | "d'ici") || (self.en && matches!(w(0), "in" | "within"))) {
            return None;
        }
        let minutes = |n: usize, m: i64| {
            let r = self.now.checked_add_signed(chrono::Duration::minutes(m))?;
            Some((n, Hit::Rel(r.date().and_time(NaiveTime::from_hms_opt(r.hour(), r.minute(), 0)?))))
        };
        match (w(1), w(2), w(3)) {
            ("une", "demi-heure", _) => return minutes(3, 30),
            ("une", "demi", "heure") => return minutes(4, 30),
            ("un", "quart", "d'heure") => return minutes(4, 15),
            ("half", "an", "hour") if self.en => return minutes(4, 30),
            _ => {}
        }
        // « 1h30 », « 45min », « 5j » : chiffres et unité collés
        let a = w(1);
        let p = a.find(|c: char| !c.is_ascii_digit()).unwrap_or(a.len());
        if p > 0 && !(w(0) == "d'ici" && num(&a[..p], 2).is_some_and(|h| h >= 6))
            && let Some(m) = a[p..].strip_prefix('h').filter(|m| m.len() == 2).and_then(|m| num(m, 2)) {
                return minutes(2, num(&a[..p], 3)? as i64 * 60 + m as i64);
            }
        // « d'ici 18h » est une heure, « d'ici 2h » une durée
        let heure_fixe = w(0) == "d'ici" && a[p..].starts_with('h') && num(&a[..p], 2).is_some_and(|h| h >= 6);
        if heure_fixe {
            return None;
        }
        let (n, unite, used) = if p > 0 && p < a.len() { (num(&a[..p], 4)?, &a[p..], 2) } else { (nombre(a, self.en)?, w(2), 3) };
        let jours = |k: u64| self.plus(n as u64 * k).map(|d| (used, Hit::Date(d)));
        let mois = |k: u32| self.today().checked_add_months(Months::new(n * k)).map(|d| (used, Hit::Date(d)));
        match unite {
            "jour" | "jours" | "j" | "day" | "days" => jours(1),
            "semaine" | "semaines" | "sem" | "week" | "weeks" => jours(7),
            "mois" | "month" | "months" => mois(1),
            "an" | "ans" | "annee" | "annees" | "year" | "years" => mois(12),
            "heure" | "heures" | "h" | "hour" | "hours" | "hr" | "hrs" => {
                let demie = (w(used), w(used + 1)) == ("et", "demie");
                minutes(used + 2 * demie as usize, n as i64 * 60 + 30 * demie as i64)
            }
            "minute" | "minutes" | "min" | "mins" => minutes(used, n as i64),
            _ => None,
        }
    }

    // ------------------------------------------------------------------ dates

    // Jour de la semaine à la position i (0 = lundi), nom entier ou abrégé sans ambiguïté.
    fn nom_du_jour(&self, i: usize) -> Option<u8> {
        let t = self.t.get(i)?;
        let w = t.n.as_str();
        let plein = |j: [&str; 7]| j.iter().position(|x| *x == w).map(|k| k as u8);
        if let Some(k) = plein(JOURS_FR).or_else(|| plein(JOURS_EN).filter(|_| self.en)) {
            return Some(k);
        }
        // un nombre, une heure ou un mois suit : « mer. 10h », « lun 4 janv. », "Mon 6pm"
        let chiffre = self.w(i + 1).starts_with(|c: char| c.is_ascii_digit()) || (matches!(self.w(i + 1), "a" | "at") && self.w(i + 2).starts_with(|c: char| c.is_ascii_digit()));
        let mois_suit = day_fr(self.w(i + 1)).is_some() && month(self.w(i + 2)).is_some();
        let point = t.o.ends_with('.');
        const ABR: [&str; 7] = ["lun", "mar", "mer", "jeu", "ven", "sam", "dim"];
        if let Some(k) = ABR.iter().position(|x| *x == w)
            && (mois_suit || (point && (chiffre || matches!(w, "lun" | "ven" | "dim")))) {
                return Some(k as u8);
            }
        let en = jour_abrege_en(w).filter(|_| self.en)?;
        let lie = matches!(self.avant(i), "on" | "next" | "this" | "by" | "before");
        let nu = !matches!(w, "sun" | "sat" | "wed") && t.o.starts_with(char::is_uppercase) && self.t.len() == i + 1;
        (lie || nu || chiffre || month_en(self.w(i + 1)).is_some()).then_some(en)
    }

    // Dates numériques ("12/03", "12/03/2027", "2027-03-12") ou "12 mars [2027]" ; `solo` autorise le
    // jour seul (après « le »). En anglais, les dates chiffrées se lisent mois/jour.
    fn numerique(&self, i: usize, solo: bool) -> Option<(usize, NaiveDate)> {
        let (w, today) = (self.w(i), self.today());
        let annee = |k: usize| Some(self.w(k)).filter(|y| y.len() == 4).and_then(|y| num(y, 4)).filter(|y| (2000..3000).contains(y)).map(|y| y as i32);
        if let Some(s) = ['/', '-', '.'].into_iter().find(|s| w.contains(*s)) {
            let p: Vec<&str> = w.split(s).collect();
            // « 2027-03-12 »
            if let ([a, m, d], '-') = (&p[..], s)
                && a.len() == 4 {
                    return NaiveDate::from_ymd_opt(num(a, 4)? as i32, num(m, 2)?, num(d, 2)?).map(|d| (1, d));
                }
            let y = match p[..] {
                [_, _, y] if y.len() == 4 => Some(num(y, 4)? as i32),
                [_, _, y] if y.len() == 2 && s == '/' => Some(2000 + num(y, 2)? as i32),
                [_, _] if s == '/' => None,
                _ => return None, // « 1.2 » est une version, « 12-03 » un numéro
            };
            let lie = solo || self.champ;
            if y.is_none() && !lie {
                // « 24/7 », « 1/2 livre », « étape 2/3 »
                let part = matches!(self.avant(i), "etape" | "partie" | "page" | "episode" | "tome" | "chapitre" | "note" | "score" | "lot" | "step" | "part" | "chapter");
                let fraction = matches!(w, "1/2" | "1/3" | "2/3" | "1/4" | "3/4" | "1/5" | "1/8" | "1/10") && !self.suite(i + 1);
                if part || fraction || matches!(w, "24/7" | "7/7") {
                    return None;
                }
            }
            let (d, m) = if self.en { (p[1], p[0]) } else { (p[0], p[1]) };
            return resolve(num(d, 2)?, num(m, 2)?, y, today).map(|d| (1, d));
        }
        // "3rd of December"
        let de = (self.en && self.w(i + 1) == "of") as usize;
        if self.en
            && let Some((d, _)) = day_en(w)
            && let Some(m) = month_en(self.w(i + 1 + de)) {
                let y = annee(i + 2 + de);
                // "ask if 5 may join"
                let n = 2 + de + y.is_some() as usize;
                let verbe = matches!(self.t[i + 1 + de].o, "may" | "march") && !self.suite(i + n);
                return resolve(d, m, y, today).filter(|_| !verbe).map(|x| (n, x));
            }
        if self.en
            && let Some(m) = month_en(w)
            && let Some((d, _)) = day_en(self.w(i + 1)) {
                let y = annee(i + 2);
                let n = 2 + y.is_some() as usize;
                let verbe = matches!(self.t[i].o, "may" | "march") && !self.suite(i + n);
                return resolve(d, m, y, today).filter(|_| !verbe).map(|x| (n, x));
            }
        let d = day_fr(w)?;
        if let Some(m) = month(self.w(i + 1)) {
            let y = annee(i + 2);
            return resolve(d, m, y, today).map(|x| (2 + y.is_some() as usize, x));
        }
        if solo && (self.champ || i <= 1 || self.suite(i + 1)) { day_only(d, today).map(|x| (1, x)) } else { None }
    }

    // « lundi », « lundi prochain », « vendredi en huit », « lundi 4 janvier », « le jeudi 24 ».
    fn semaine(&self, i: usize, article: bool) -> Option<(usize, NaiveDate)> {
        let b = self.nom_du_jour(i)? as u64;
        let nx = self.w(i + 1);
        // « lundi dernier », "the Sunday Times" : pas une date à venir
        if matches!(nx, "dernier" | "passe") || self.avant(i) == "last" || (self.en && !article && self.avant(i) == "the" && !self.suite(i + 1)) {
            return None;
        }
        // une date complète l'emporte sur le nom du jour
        let the = (self.en && nx == "the") as usize;
        if let Some((n, d)) = self.numerique(i + 1, false) {
            return Some((1 + n, d));
        }
        let cur = self.today().weekday().num_days_from_monday() as u64;
        let jour = day_fr(self.w(i + 1 + the)).or_else(|| day_en(self.w(i + 1 + the)).filter(|_| self.en).map(|x| x.0));
        if let Some(d) = jour.filter(|_| article || self.suite(i + 2 + the))
            && let Some(d) = day_where(d, self.today(), 4, |x| x.weekday().num_days_from_monday() as u64 == b) {
                return Some((2 + the, d));
            }
        let delta = (b + 6 - cur) % 7 + 1; // strictement après aujourd'hui
        let (n, plus) = match (nx, self.w(i + 2)) {
            ("prochain", _) => (2, 0),
            ("en", "huit") => (3, 7),
            ("en", "quinze") => (3, 14),
            _ => (1, 0),
        };
        self.plus(delta + plus).map(|d| (n, d))
    }

    fn week_end(&self) -> Option<NaiveDate> {
        // samedi, ou aujourd'hui si on y est déjà
        let cur = self.today().weekday().num_days_from_monday() as u64;
        self.plus(5u64.saturating_sub(cur))
    }

    // Une date, sans mot de liaison devant.
    fn jour(&self, i: usize) -> Option<(usize, NaiveDate)> {
        let today = self.today();
        let cur = today.weekday().num_days_from_monday() as u64;
        let premier = |mois: u32| today.with_day(1)?.checked_add_months(Months::new(mois));
        let ce = self.w(i) == "ce" && self.nom_du_jour(i + 1).is_some(); // « ce dimanche »
        let k = (ce || matches!(self.w(i), "le" | "la")) as usize;
        let j = i + k;
        let (w, nx) = (self.w(j), self.w(j + 1));
        let ok = |n: usize, d: Option<NaiveDate>| d.map(|d| (k + n, d));
        if let Some((n, d)) = self.semaine(j, k == 1) {
            return ok(n, Some(d));
        }
        match (w, nx) {
            ("aujourd'hui" | "aujourdhui" | "auj", _) if k == 0 => return ok(1, Some(today)),
            ("demain", _) if k == 0 => return ok(1, self.plus(1)),
            ("hier", _) if self.champ => return ok(1, today.pred_opt()),
            ("apres-demain", _) if k == 0 => return ok(1, self.plus(2)),
            ("apres", "demain") if k == 0 => return ok(2, self.plus(2)),
            ("semaine", "prochaine") => return ok(2, self.plus(7 - cur)),
            ("mois", "prochain") => return ok(2, premier(1)),
            ("annee" | "l'annee", "prochaine") | ("an" | "l'an", "prochain") => return ok(2, NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)),
            ("week-end" | "weekend", "prochain") => return ok(2, self.week_end()),
            ("ce", "week-end" | "weekend") if k == 0 => return ok(2, self.week_end()),
            ("ce", "week") if k == 0 && self.w(j + 2) == "end" => return ok(3, self.week_end()),
            ("fin", "du" | "de") if self.w(j + 2) == "mois" => return ok(3, premier(1)?.pred_opt()),
            // « fin janvier » : son dernier jour
            ("fin", m) if month(m).is_some() => {
                let fin = |y: i32| NaiveDate::from_ymd_opt(y, month(m)?, 1)?.checked_add_months(Months::new(1))?.pred_opt();
                return ok(2, fin(today.year()).filter(|d| *d >= today).or_else(|| fin(today.year() + 1)));
            }
            _ => {}
        }
        if self.en && k == 0 {
            let the = (w == "the") as usize;
            let (a, b, c, d) = (self.w(j + the), self.w(j + the + 1), self.w(j + the + 2), self.w(j + the + 3));
            match (a, b, c) {
                ("today", ..) if the == 0 => return ok(1, Some(today)),
                ("tomorrow", ..) if the == 0 => return ok(1, self.plus(1)),
                ("yesterday", ..) if self.champ => return ok(1, today.pred_opt()),
                ("day", "after", "tomorrow") => return ok(the + 3, self.plus(2)),
                ("end", "of", "month") => return ok(the + 3, premier(1)?.pred_opt()),
                ("end", "of", "the") if d == "month" => return ok(the + 4, premier(1)?.pred_opt()),
                _ if the == 1 => {}
                ("next", "week", _) => return ok(2, self.plus(7 - cur)),
                ("next", "month", _) => return ok(2, premier(1)),
                ("next", "year", _) => return ok(2, NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)),
                ("this" | "next", "weekend", _) => return ok(2, self.week_end()),
                ("next" | "this", ..) => return self.semaine(j + 1, false).map(|(n, d)| (n + 1, d)),
                _ => {}
            }
            // "the 15th", pas "the 3rd floor"
            if the == 1
                && let Some((d, true)) = day_en(a)
                && (self.champ || month_en(b).is_some() || b == "of" || self.suite(j + 2)) {
                    return self.numerique(j + 1, false).map(|(n, d)| (n + 1, d)).or_else(|| day_only(d, today).map(|d| (2, d)));
                }
        }
        self.numerique(j, k == 1).and_then(|(n, d)| ok(n, Some(d)))
    }

    fn step_date(&self, i: usize) -> Option<(usize, NaiveDate)> {
        let w = self.w(i);
        // « du 3 au 7 janvier », « la réunion de lundi » : la date décrit le mot d'avant
        if !self.champ && matches!(self.avant(i), "de" | "du" | "of") {
            return None;
        }
        // en anglais, « a » est un article : seul « à » relie
        let a = w == "a" && (!self.en || self.t[i].o.starts_with(['à', 'À']));
        let lien = a || matches!(w, "avant" | "pour" | "d'ici" | "des" | "vers" | "au" | "jusqu'au" | "jusqu'a") || (w == "en" && self.w(i + 1) == "fin") || (self.en && matches!(w, "on" | "by" | "before" | "due" | "for" | "until" | "at"));
        if lien {
            let k = 1 + (w == "d'ici" && matches!(self.w(i + 1), "a" | "au")) as usize;
            return self.jour(i + k).map(|(n, d)| (n + k, d));
        }
        self.jour(i)
    }

    // « du 3 au 7 janvier », "from Jan 3 to Jan 7" : (mots, premier jour).
    fn plage(&self, i: usize) -> Option<(usize, NaiveDate)> {
        let fr = self.w(i) == "du";
        if !fr && !(self.en && self.w(i) == "from") {
            return None;
        }
        let une = |j: usize| self.semaine(j, true).or_else(|| self.numerique(j, false)).or_else(|| if fr { day_only(day_fr(self.w(j))?, self.today()).map(|d| (1, d)) } else { None });
        let (n, a) = une(i + 1)?;
        let (m, b) = une(i + 2 + n).filter(|_| matches!(self.w(i + 1 + n), "au" | "to"))?;
        if m == 1 && day_fr(self.w(i + 2 + n)).is_some() {
            return None; // « les exercices du 1 au 10 »
        }
        // « du 3 au 7 janvier » : le 3 est du même mois
        let a = if n == 1 && day_fr(self.w(i + 1)).is_some() { b.with_day(day_fr(self.w(i + 1))?).filter(|a| *a <= b).unwrap_or(a) } else { a };
        Some((2 + n + m, a))
    }

    // ------------------------------------------------------------------ récurrences

    // Début d'une récurrence : la règle, puis « après avoir coché » (« tous les 3 jours après avoir
    // coché », ou seulement « 3 jours après avoir coché »).
    fn step_repeat(&self, i: usize, en: bool) -> Option<(usize, Recur, Option<Moment>)> {
        let t = &self.t[..];
        let duree = |r: &Recur| matches!(r.kind, RKind::Day | RKind::Week(0) | RKind::Month(0) | RKind::Year(0, 0));
        if let Some((n, mut r, m)) = self.step_rule(i, en) {
            // « every! 3 days » : l'écriture de Todoist
            let todoist = en && t[i].o.eq_ignore_ascii_case("every!");
            let tail = apres_tail(t, i + n, en).filter(|_| duree(&r));
            r.apres = tail.is_some() || (todoist && duree(&r));
            return Some((n + tail.unwrap_or(0), r, m));
        }
        num(&t[i].n, 3)?;
        let (n, mut r, _) = every_rule(t, i, en).filter(|(_, r, _)| duree(r))?;
        r.apres = true;
        Some((n + apres_tail(t, i + n, en)?, r, None))
    }

    // La règle seule à la position i : (mots, règle, moment).
    fn step_rule(&self, i: usize, en: bool) -> Option<(usize, Recur, Option<Moment>)> {
        let t = &self.t[..];
        let w = t[i].n.as_str();
        let un = match (w, en) {
            ("quotidiennement", false) | ("daily", true) => Some(RKind::Day),
            ("hebdomadairement", false) | ("weekly", true) => Some(RKind::Week(0)),
            ("mensuellement", false) | ("monthly", true) => Some(RKind::Month(0)),
            ("annuellement", false) | ("yearly" | "annually", true) => Some(RKind::Year(0, 0)),
            ("weekdays", true) => Some(RKind::Week(OUVRES)),
            // adjectifs : « le rapport annuel » n'est pas une consigne, sauf dans le champ Répéter
            ("quotidien" | "quotidienne", false) if self.champ => Some(RKind::Day),
            ("hebdomadaire", false) if self.champ => Some(RKind::Week(0)),
            ("mensuel" | "mensuelle", false) if self.champ => Some(RKind::Month(0)),
            ("annuel" | "annuelle", false) if self.champ => Some(RKind::Year(0, 0)),
            _ => None,
        };
        if let Some(k) = un {
            // "the weekly report", "daily news" : l'adjectif d'un nom
            let adjectif = en && (t.len() == 1 || !self.suite(i + 1) || matches!(self.avant(i), "the" | "a" | "my" | "our" | "your" | "this"));
            return (self.champ || !adjectif).then(|| (1, Recur::new(k, 1), None));
        }
        if let Some((n, mask)) = weekday_range(t, i, en) {
            return Some((n, Recur::new(RKind::Week(mask), 1), None));
        }
        // « une fois par semaine », "once a week"
        let (k, par) = if en { (1, w == "once" && matches!(self.w(i + 1), "a" | "per")) } else { (2, matches!(w, "une" | "1") && self.w(i + 1) == "fois" && self.w(i + 2) == "par") };
        if par && let Some(u) = unit(self.w(i + k + 1), en) {
            let (kind, n) = match u {
                'd' => (RKind::Day, 1),
                'w' => (RKind::Week(0), 1),
                'y' => (RKind::Year(0, 0), 1),
                't' => (RKind::Month(0), 3),
                's' => (RKind::Month(0), 6),
                _ => (RKind::Month(0), 1),
            };
            return Some((k + 2, Recur::new(kind, n), None));
        }
        if !en && let Some((n, r)) = alterne(t, i) {
            return Some((n, r, None));
        }
        // « le 15 du mois », « the last day of the month », « on the first monday of every month »
        let lead = match (w, en, t.get(i + 1).map(|x| x.n.as_str())) {
            ("le", false, _) | ("the", true, _) => 1,
            ("on", true, Some("the")) => 2,
            _ => 0,
        };
        if lead > 0 {
            return month_rule(t, i + lead, en, true).map(|(n, k)| (lead + n, Recur::new(k, 1), None));
        }
        let every = if en { matches!(w, "every" | "each") } else { matches!(w, "tous" | "toutes" | "chaque") || (self.champ && w == "les") };
        if !every {
            return None;
        }
        let skip = (!en && w != "chaque" && self.w(i + 1) == "les") as usize;
        every_rule(t, i + 1 + skip, en).map(|(n, r, m)| (1 + skip + n, r, m))
    }

    fn repetition(&self, i: usize) -> Option<(usize, Recur, Option<Moment>)> {
        self.step_repeat(i, false).or_else(|| if self.en { self.step_repeat(i, true) } else { None })
    }

    // « jusqu'au 31 décembre », « until Dec 31 » : (mots, date).
    fn step_fin(&self, i: usize) -> Option<(usize, NaiveDate)> {
        let fr = matches!(self.w(i), "jusqu'au" | "jusqu'a");
        if !fr && !(self.en && self.w(i) == "until") {
            return None;
        }
        self.numerique(i + 1, fr).or_else(|| self.jour(i + 1)).map(|(n, d)| (n + 1, d))
    }

    // « à partir du 3 janvier », « masquer jusqu'à lundi », « starting Jan 3 » : (mots, date).
    fn step_debut(&self, i: usize) -> Option<(usize, NaiveDate)> {
        let k = match (self.w(i), self.w(i + 1), self.w(i + 2)) {
            ("a", "partir", "du" | "de") => 3,
            ("masquer" | "masquee" | "cacher" | "cachee", "jusqu'au" | "jusqu'a", _) => 2,
            ("starting", ..) if self.en => 1,
            ("hide" | "hidden", "until", _) if self.en => 2,
            _ => return None,
        };
        let j = i + k + (self.en && self.w(i + k) == "on") as usize;
        // « du 15 » : le jour seul suffit, comme après « le »
        let solo = matches!(self.w(i + k - 1), "du" | "jusqu'au");
        self.numerique(j, solo).or_else(|| self.jour(j)).map(|(n, d)| (j - i + n, d))
    }

    // ------------------------------------------------------------------ un groupe de mots

    // Essaie de reconnaître un groupe de mots à la position i : (nombre de mots, effet).
    fn step(&self, i: usize, prec: Option<Kind>) -> Option<(usize, Hit)> {
        if let Some((n, d)) = self.step_debut(i) {
            return Some((n, Hit::Debut(d)));
        }
        if let Some((n, r, m)) = self.repetition(i) {
            return Some((n, Hit::Repeat(r, m)));
        }
        if self.rep
            && let Some((n, d)) = self.step_fin(i) {
                return Some((n, Hit::Until(d)));
            }
        if let Some((n, d)) = self.plage(i) {
            return Some((n, Hit::Plage(d)));
        }
        let t = &self.t[i];
        if t.o == "!" {
            return Some((1, Hit::Important));
        }
        if let Some(l) = t.o.strip_prefix('#').map(|l| l.trim_end_matches(PONCT))
            && !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
                return Some((1, Hit::List(l.to_string())));
            }
        if let Some(hit) = self.step_compteur(i) {
            return Some(hit);
        }
        self.step_relatif(i).or_else(|| self.step_moment(i, prec)).or_else(|| self.step_heure(i, prec)).or_else(|| self.step_date(i).map(|(n, d)| (n, Hit::Date(d))))
    }

    // « x8 », « 8x », « 8 fois », « 3 fois par semaine », "3 times a day".
    fn step_compteur(&self, i: usize) -> Option<(usize, Hit)> {
        let fois = self.w(i + 1) == "fois" || (self.en && self.w(i + 1) == "times");
        let (n, k) = match compteur(self.t[i].o) {
            Some(n) => (n, 1),
            None if fois => (nombre(self.w(i), self.en).filter(|n| (2..=999).contains(n))?, 2),
            None => return None,
        };
        let par = self.w(i + k) == "par" || (self.en && matches!(self.w(i + k), "a" | "per"));
        let reset = match self.w(i + k + 1) {
            "jour" | "day" if par => Reset::Jour,
            "semaine" | "week" if par => Reset::Semaine,
            // « vérifier deux fois », « 2 fois plus vite » : pas un compteur
            _ if num(self.w(i), 3).is_none() && k == 2 => return None,
            _ if k == 2 && matches!(self.w(i + 2), "plus" | "moins" | "more" | "less") => return None,
            _ => Reset::Jamais,
        };
        Some((k + if reset == Reset::Jamais { 0 } else { 2 }, Hit::Count(n, reset)))
    }
}

// « x8 », « 8x », en minuscules (« X5 » est un modèle).
fn compteur(o: &str) -> Option<u32> {
    let o = o.trim_end_matches(PONCT);
    o.strip_prefix('x').and_then(cnt).or_else(|| o.strip_suffix('x').and_then(cnt))
}

pub fn parse(input: &str, now: NaiveDateTime) -> Parsed {
    lire(input, now, english(), false)
}

/// Champ de date ou de répétition : « mensuel », « matin » y sont des consignes.
pub fn parse_champ(input: &str, now: NaiveDateTime) -> Parsed {
    lire(input, now, english(), true)
}

#[cfg(test)]
fn parse_in(input: &str, now: NaiveDateTime, en: bool) -> Parsed {
    lire(input, now, en, false)
}

fn lire(input: &str, now: NaiveDateTime, en: bool, champ: bool) -> Parsed {
    let t: Vec<Tok> = input.split_whitespace().map(|o| Tok { o, s: o.as_ptr() as usize - input.as_ptr() as usize, n: norm(o) }).collect();
    let mut l = Lecteur { t, now, en, champ, rep: false };
    l.rep = (0..l.t.len()).any(|i| l.repetition(i).is_some());
    let mut p = Parsed::default();
    let (mut heure, mut moment, mut until) = (None::<Heure>, None::<Moment>, None);
    let mut skip = vec![false; l.t.len()];
    let mut prec: Option<Kind> = None;
    let mut i = 0;
    while i < l.t.len() {
        let Some((n, hit)) = l.step(i, prec) else {
            (i, prec) = (i + 1, None);
            continue;
        };
        // le premier de chaque sorte gagne ; un second, ailleurs dans la phrase, reste dans le titre
        let deja = match &hit {
            Hit::Date(_) | Hit::Plage(_) | Hit::Ce(_) => p.due.is_some(),
            Hit::Time(_) => heure.is_some(),
            Hit::Moment(_) => moment.is_some(),
            Hit::Rel(_) => p.due.is_some() || heure.is_some(),
            Hit::Count(..) => p.target.is_some(),
            _ => false,
        };
        if deja && prec.is_none() {
            i += n;
            continue;
        }
        let garde = matches!(hit, Hit::Plage(_));
        let kind = match hit {
            Hit::Date(d) | Hit::Plage(d) => {
                p.due.get_or_insert(d);
                Kind::Date
            }
            Hit::Time(h) => {
                heure.get_or_insert(h);
                Kind::Time
            }
            Hit::Moment(m) => {
                moment.get_or_insert(m);
                Kind::Time
            }
            Hit::Ce(m) => {
                p.due.get_or_insert(now.date());
                moment.get_or_insert(m);
                Kind::Time
            }
            Hit::Rel(r) => {
                if !deja {
                    p.due = Some(r.date());
                    heure = Some(Heure { h: r.time(), moment: None, zone: None, douze: false });
                }
                Kind::Time
            }
            Hit::List(l) => {
                p.list.get_or_insert(l);
                Kind::List
            }
            Hit::Important => {
                p.important = true;
                Kind::Important
            }
            Hit::Count(c, r) => {
                if p.target.is_none() {
                    (p.target, p.reset) = (Some(c), r);
                }
                Kind::Count
            }
            Hit::Repeat(r, m) => {
                if p.repeat.is_none() {
                    p.repeat = Some(r);
                    moment = moment.or(m);
                }
                Kind::Repeat
            }
            Hit::Until(d) => {
                until.get_or_insert(d);
                Kind::Repeat
            }
            Hit::Debut(d) => {
                p.debut.get_or_insert(d);
                Kind::Date
            }
        };
        let last = &l.t[i + n - 1];
        p.spans.push((l.t[i].s..last.s + last.o.len(), kind));
        skip[i..i + n].fill(!garde);
        i += n;
        prec = Some(kind);
    }
    // une heure précise l'emporte sur « matin » ou « soir », qui disent seulement laquelle
    let time = heure.map(|x| {
        let h = x.h.hour();
        let plus = match x.moment.or(moment) {
            Some(Moment::ApresMidi) => (1..12).contains(&h),
            Some(Moment::Soir) => (5..12).contains(&h) || (x.douze && (1..5).contains(&h)),
            None => x.douze && h < 7, // "at 3" : l'après-midi ; "at 8" : le matin
            _ => false,
        };
        if plus { x.h.with_hour(h + 12).unwrap_or(x.h) } else { x.h }
    });
    let time = time.or(moment.map(Moment::heure));
    // récurrence sans date : première occurrence (demain si l'heure d'aujourd'hui est passée)
    if let Some(r) = p.repeat.as_mut() {
        r.until = until;
        if p.due.is_none() {
            // « tous les lundis à partir du 4 janvier » : la première à partir de ce jour
            let today = now.date().max(p.debut.unwrap_or_default());
            let passed = today == now.date() && time.is_some_and(|h| h <= now.time());
            p.due = r.first_from(today).filter(|d| !(passed && *d == today)).or_else(|| r.next_after(today, today));
        }
        match p.due {
            Some(due) => *r = r.clone().pinned(due),
            None => p.repeat = None, // la fin est déjà passée : rien à répéter
        }
    }
    // heure sans date : aujourd'hui si elle est après maintenant, sinon demain
    if let Some(h) = time {
        let d = *p.due.get_or_insert(if h > now.time() { now.date() } else { now.date().succ_opt().unwrap_or(now.date()) });
        let mut r = d.and_time(h);
        if let Some(z) = heure.and_then(|h| h.zone) {
            r = (r - chrono::Duration::minutes(z as i64)).and_utc().with_timezone(&chrono::Local).naive_local();
            p.due = Some(r.date());
        }
        p.remind = Some(r);
    }
    // le titre : ce qui reste, sans la ponctuation qui touchait un groupe retiré
    let reste: Vec<usize> = (0..l.t.len()).filter(|i| !skip[*i]).collect();
    let mots = |i: &usize| l.t[*i].o;
    p.title = reste.iter().map(mots).collect::<Vec<_>>().join(" ");
    if skip.first() == Some(&true) {
        p.title = p.title.trim_start_matches([':', ',', '-', '–', ' ']).to_string();
    }
    if skip.last() == Some(&true) {
        p.title = p.title.trim_end_matches([':', ',', '-', '–', ' ']).to_string();
    }
    if p.title.is_empty() {
        p.title = input.trim().to_string();
    }
    p
}

/// Champs « échéance » / « rappel » : None si rien compris.
pub fn parse_when(input: &str, now: NaiveDateTime) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let p = parse_champ(input, now);
    p.due.map(|d| (d, p.remind.map(|r| r.time())))
}

/// "aujourd'hui", "demain", "hier", "lun. 30 nov.", "12 mars 2027", suivi de " 18:00" si heure.
pub fn describe(d: NaiveDate, t: Option<NaiveTime>, today: NaiveDate) -> String {
    if english() {
        return describe_en(d, t, today);
    }
    const JOURS: [&str; 7] = ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."];
    const MOIS: [&str; 12] = [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc.",
    ];
    let m = MOIS[d.month0() as usize];
    let mut s = match (d - today).num_days() {
        0 => "aujourd'hui".to_string(),
        1 => "demain".to_string(),
        -1 => "hier".to_string(),
        _ if d.year() != today.year() => format!("{} {} {}", d.day(), m, d.year()),
        _ => format!("{} {} {}", JOURS[d.weekday().num_days_from_monday() as usize], d.day(), m),
    };
    if let Some(t) = t {
        s += &t.format(" %H:%M").to_string();
    }
    s
}

/// « 14:00 » / "2:00 PM".
pub fn heure(t: NaiveTime) -> String {
    t.format(if english() { "%-I:%M %p" } else { "%H:%M" }).to_string()
}

/// En-têtes de groupe : « ven. 11 » / "Fri 11".
pub fn describe_court(d: NaiveDate) -> String {
    if english() {
        return d.format("%a %-d").to_string();
    }
    const JOURS: [&str; 7] = ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."];
    format!("{} {}", JOURS[d.weekday().num_days_from_monday() as usize], d.day())
}

/// "today", "Mon, Nov 30", "Mar 12, 2027", suivi de ", 6:00 PM" si heure.
fn describe_en(d: NaiveDate, t: Option<NaiveTime>, today: NaiveDate) -> String {
    let mut s = match (d - today).num_days() {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        -1 => "yesterday".to_string(),
        _ if d.year() != today.year() => d.format("%b %-d, %Y").to_string(),
        _ => d.format("%a, %b %-d").to_string(),
    };
    if let Some(t) = t {
        s += &t.format(", %-I:%M %p").to_string();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(y: i32, m: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, mi, 0).unwrap()
    }
    fn da(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    // mercredi 25 novembre 2026, 10:00
    fn now() -> NaiveDateTime {
        dt(2026, 11, 25, 10, 0)
    }
    fn p(s: &str) -> Parsed {
        parse(s, now())
    }
    fn due(s: &str) -> Option<NaiveDate> {
        p(s).due
    }

    #[test]
    fn exemple_complet() {
        let r = p("beurre demain 18h #courses !");
        assert_eq!(r.title, "beurre");
        assert_eq!(r.due, Some(da(2026, 11, 26)));
        assert_eq!(r.remind, Some(dt(2026, 11, 26, 18, 0)));
        assert_eq!(r.list.as_deref(), Some("courses"));
        assert!(r.important);
    }

    #[test]
    fn spans_triees_et_exactes() {
        let r = p("beurre demain 18h");
        assert_eq!(r.spans, vec![(7..13, Kind::Date), (14..17, Kind::Time)]);
        let r = p("a #b ! x3");
        assert_eq!(r.spans.iter().map(|s| s.1).collect::<Vec<_>>(), [Kind::List, Kind::Important, Kind::Count]);
    }

    #[test]
    fn jours_de_semaine() {
        let r = p("appeler maman lundi");
        assert_eq!(r.title, "appeler maman");
        assert_eq!(r.due, Some(da(2026, 11, 30)));
        assert_eq!(r.remind, None);
        let r = p("voir Paul lundi prochain");
        assert_eq!((r.title.as_str(), r.due), ("voir Paul", Some(da(2026, 11, 30))));
        assert_eq!(due("x mercredi"), Some(da(2026, 12, 2))); // strictement après aujourd'hui
        assert_eq!(due("x dimanche"), Some(da(2026, 11, 29)));
    }

    #[test]
    fn relatifs() {
        assert_eq!(due("x Après-Demain"), Some(da(2026, 11, 27)));
        assert_eq!(due("x apres-demain"), Some(da(2026, 11, 27)));
        assert_eq!(due("x AUJOURD'HUI"), Some(da(2026, 11, 25)));
        assert_eq!(due("x auj"), Some(da(2026, 11, 25)));
        assert_eq!(due("x semaine prochaine"), Some(da(2026, 11, 30)));
        assert_eq!(due("payer dans 3 jours"), Some(da(2026, 11, 28)));
        assert_eq!(p("payer dans 3 jours").title, "payer");
        assert_eq!(due("x dans 2 semaines"), Some(da(2026, 12, 9)));
        assert_eq!(due("x dans 1 mois"), Some(da(2026, 12, 25)));
        assert_eq!(due("x dans 5j"), Some(da(2026, 11, 30)));
    }

    #[test]
    fn jour_du_mois() {
        let r = p("rapport le 12");
        assert_eq!((r.title.as_str(), r.due), ("rapport", Some(da(2026, 12, 12))));
        assert_eq!(due("x le 25"), Some(da(2026, 11, 25)));
        assert_eq!(due("x le 31"), Some(da(2026, 12, 31))); // novembre n'a que 30 jours
        assert_eq!(due("x le 28"), Some(da(2026, 11, 28)));
    }

    #[test]
    fn dates_numeriques_et_mois() {
        assert_eq!(due("x le 12/03"), Some(da(2027, 3, 12)));
        assert_eq!(due("x 12/03"), Some(da(2027, 3, 12)));
        assert_eq!(due("x 12/03/2027"), Some(da(2027, 3, 12)));
        assert_eq!(due("x 12/03/28"), Some(da(2028, 3, 12)));
        assert_eq!(due("x 12 mars"), Some(da(2027, 3, 12)));
        assert_eq!(due("x 12 mars 2028"), Some(da(2028, 3, 12)));
        assert_eq!(due("x 30 nov."), Some(da(2026, 11, 30)));
        assert_eq!(due("x 3 déc"), Some(da(2026, 12, 3)));
        assert_eq!(due("x 15 janv"), Some(da(2027, 1, 15)));
        assert_eq!(due("x 1 août"), Some(da(2027, 8, 1)));
        assert_eq!(due("x 29 fév"), Some(da(2028, 2, 29)));
        assert_eq!(due("x 25 nov"), Some(da(2026, 11, 25)));
        assert_eq!(due("x 24 nov"), Some(da(2027, 11, 24)));
    }

    #[test]
    fn heures() {
        let r = p("réunion 9h");
        assert_eq!((r.title.as_str(), r.remind), ("réunion", Some(dt(2026, 11, 26, 9, 0))));
        assert_eq!(r.due, Some(da(2026, 11, 26)));
        assert_eq!(p("x 18:30").remind, Some(dt(2026, 11, 25, 18, 30)));
        assert_eq!(p("x 10h").remind, Some(dt(2026, 11, 26, 10, 0))); // pas strictement après now
        let r = p("appel à 8h");
        assert_eq!((r.title.as_str(), r.remind), ("appel", Some(dt(2026, 11, 26, 8, 0))));
        assert_eq!(p("x a 14h30").remind, Some(dt(2026, 11, 25, 14, 30)));
        assert_eq!(p("x midi demain").remind, Some(dt(2026, 11, 26, 12, 0)));
        assert_eq!(p("x demain matin").remind, Some(dt(2026, 11, 26, 9, 0)));
        assert_eq!(p("x demain soir").remind, Some(dt(2026, 11, 26, 19, 0)));
    }

    #[test]
    fn date_et_heure() {
        let r = p("dentiste 3 déc à 14h30");
        assert_eq!(r.title, "dentiste");
        assert_eq!(r.remind, Some(dt(2026, 12, 3, 14, 30)));
        assert_eq!(r.due, Some(da(2026, 12, 3)));
    }

    #[test]
    fn dans_n_heures() {
        assert_eq!(parse_when("dans 2 h", now()), Some((da(2026, 11, 25), NaiveTime::from_hms_opt(12, 0, 0))));
        assert_eq!(parse_when("dans 2h", now()), Some((da(2026, 11, 25), NaiveTime::from_hms_opt(12, 0, 0))));
        assert_eq!(parse_when("dans 90 min", now()), Some((da(2026, 11, 25), NaiveTime::from_hms_opt(11, 30, 0))));
        assert_eq!(parse_when("dans 15 heures", now()), Some((da(2025 + 1, 11, 26), NaiveTime::from_hms_opt(1, 0, 0))));
        assert_eq!(p("sieste dans 2 heures").title, "sieste");
    }

    #[test]
    fn ce_soir_et_mars() {
        let r = p("voir Mars ce soir");
        assert_eq!(r.title, "voir Mars");
        assert_eq!(r.due, Some(da(2026, 11, 25)));
        assert_eq!(r.remind, Some(dt(2026, 11, 25, 19, 0)));
        let r = parse("x ce soir", dt(2026, 11, 25, 23, 0));
        assert_eq!(r.remind, Some(dt(2026, 11, 25, 19, 0))); // forcé aujourd'hui
        assert_eq!(due("mars"), None);
        assert_eq!(p("mars").title, "mars");
    }

    #[test]
    fn compteurs() {
        let r = p("sport x8");
        assert_eq!((r.title.as_str(), r.target), ("sport", Some(8)));
        let r = p("pompes 20 fois");
        assert_eq!((r.title.as_str(), r.target), ("pompes", Some(20)));
        assert_eq!(p("lire 8x").target, Some(8));
        assert_eq!(p("lire x999").target, Some(999));
        for s in ["a x0", "a x1", "a x1000", "a 99999999999 fois", "a 1 fois", "a x", "a 0x"] {
            assert_eq!(p(s).target, None, "{s}");
            assert_eq!(p(s).title, s, "{s}");
        }
    }

    #[test]
    fn important_et_liste() {
        let r = p("!");
        assert!(r.important);
        assert_eq!(r.title, "!");
        let r = p("acheter pain !");
        assert_eq!((r.title.as_str(), r.important), ("acheter pain", true));
        assert!(!p("super!").important);
        assert_eq!(p("a #été-2026_b").list.as_deref(), Some("été-2026_b"));
        assert_eq!(p("a #").list, None);
        assert_eq!(p("a #a#b").list, None);
    }

    #[test]
    fn jamais_consomme() {
        for s in ["le 99", "25h", "dans la rue", "dans 3", "dans 3 chats", "à la maison", "le chat", "42", "voir 12 chats", "a 24h"] {
            let r = p(s);
            assert_eq!(r, Parsed { title: s.to_string(), ..Default::default() }, "{s}");
        }
        assert_eq!(due("x 31/02"), None);
        assert_eq!(due("x 12/13"), None);
    }

    #[test]
    fn vide_et_robuste() {
        assert_eq!(p(""), Parsed::default());
        assert_eq!(p("   ").title, "");
        // titre vide -> saisie trimée telle quelle
        assert_eq!(p("  demain  ").title, "demain");
        assert_eq!(p("  demain  ").due, Some(da(2026, 11, 26)));
        for s in [
            "🎉", "🎉 fête demain 😀 18h", "éàü ñ 日本語 le 12 mars", "le", "dans", "à", "#", "x", "/", "//", "1/", "12/", "/12",
            "99999999999999999999 jours", "dans 99999999999 jours", "dans 9999 mois", "dans 9999 heures", "le 0", "0/0", "0:0",
            "h", ":", "18h:", "18:", "1h2", "ce", "semaine", "\u{0}", "a\u{200b}b", "İstanbul demain",
        ] {
            let r = p(s);
            for (rg, _) in &r.spans {
                assert!(s.is_char_boundary(rg.start) && s.is_char_boundary(rg.end), "{s}");
            }
            let _ = parse_when(s, now());
        }
        let s = "🎉 fête demain 😀";
        let r = p(s);
        assert_eq!(r.title, "🎉 fête 😀");
        assert_eq!(&s[r.spans[0].0.clone()], "demain");
    }

    #[test]
    fn parse_when_champs() {
        assert_eq!(parse_when("demain 18h", now()), Some((da(2026, 11, 26), NaiveTime::from_hms_opt(18, 0, 0))));
        assert_eq!(parse_when("lundi", now()), Some((da(2026, 11, 30), None)));
        assert_eq!(parse_when("12/03", now()), Some((da(2027, 3, 12), None)));
        assert_eq!(parse_when("blabla", now()), None);
        assert_eq!(parse_when("", now()), None);
    }

    #[test]
    fn premier_gagne() {
        let r = p("x demain lundi");
        assert_eq!(r.due, Some(da(2026, 11, 26)));
        assert_eq!(r.title, "x");
    }

    #[test]
    fn describe_formats() {
        let today = da(2026, 11, 25);
        assert_eq!(describe(today, None, today), "aujourd'hui");
        assert_eq!(describe(da(2026, 11, 26), None, today), "demain");
        assert_eq!(describe(da(2026, 11, 24), None, today), "hier");
        assert_eq!(describe(da(2026, 11, 30), None, today), "lun. 30 nov.");
        assert_eq!(describe(da(2026, 12, 3), None, today), "jeu. 3 déc.");
        assert_eq!(describe(da(2027, 3, 12), None, today), "12 mars 2027");
        assert_eq!(describe(da(2026, 11, 26), NaiveTime::from_hms_opt(18, 0, 0), today), "demain 18:00");
        assert_eq!(describe(today, NaiveTime::from_hms_opt(9, 5, 0), today), "aujourd'hui 09:05");
    }

    #[test]
    fn saisie_anglaise() {
        let p = |s: &str| parse_in(s, now(), true);
        let r = p("buy milk tomorrow 6pm #groceries !");
        assert_eq!((r.title.as_str(), r.remind, r.list.as_deref(), r.important), ("buy milk", Some(dt(2026, 11, 26, 18, 0)), Some("groceries"), true));
        for (s, d) in [
            ("x monday", da(2026, 11, 30)),
            ("x on Wednesday", da(2026, 12, 2)),
            ("x next friday", da(2026, 11, 27)),
            ("x next week", da(2026, 11, 30)),
            ("x in 3 days", da(2026, 11, 28)),
            ("x in 2 weeks", da(2026, 12, 9)),
            ("x Dec 3", da(2026, 12, 3)),
            ("x 3rd December", da(2026, 12, 3)),
            ("x on March 12 2028", da(2028, 3, 12)),
            ("x on the 12th", da(2026, 12, 12)),
            ("x 12/03", da(2026, 12, 3)),
        ] {
            assert_eq!((p(s).title.as_str(), p(s).due), ("x", Some(d)), "{s}");
        }
        for (s, h, m) in [("x tonight", 19, 0), ("x at 6:30 PM", 18, 30), ("x 12pm", 12, 0), ("x at 18:00", 18, 0), ("x in 2 hours", 12, 0)] {
            assert_eq!((p(s).title.as_str(), p(s).remind), ("x", Some(dt(2026, 11, 25, h, m))), "{s}");
        }
        assert_eq!(p("push-ups 20 times").target, Some(20));
        // le français reste compris, et les mots courants ne sont pas avalés
        assert_eq!(p("x demain").due, Some(da(2026, 11, 26)));
        for s in ["sit on the chair", "meet at the office", "the next step", "I may go", "13pm", "am I late", "日本pm", "in the box"] {
            assert_eq!(p(s).title, s);
        }
        // et en français, l'anglais n'est pas interprété
        assert_eq!(parse_in("x tomorrow", now(), false).due, None);
    }

    #[test]
    fn describe_anglais() {
        let today = da(2026, 11, 25);
        assert_eq!(describe_en(da(2026, 11, 26), NaiveTime::from_hms_opt(18, 0, 0), today), "tomorrow, 6:00 PM");
        assert_eq!(describe_en(da(2026, 11, 30), None, today), "Mon, Nov 30");
        assert_eq!(describe_en(da(2027, 3, 12), None, today), "Mar 12, 2027");
    }

    /// (phrase, titre, règle, première échéance) ; « now » = mercredi 25 novembre 2026, 10 h.
    type Cas<'a> = (&'a str, &'a str, Option<(RKind, u32)>, Option<NaiveDate>);
    fn phrases(en: bool, cas: &[Cas]) {
        for (s, titre, regle, due) in cas {
            let r = parse_in(s, now(), en);
            assert_eq!(r.title, *titre, "{s}");
            assert_eq!(r.repeat.as_ref().map(|x| (x.kind, x.every)), *regle, "{s}");
            assert_eq!(r.due, *due, "{s}");
        }
    }

    #[test]
    fn recurrences_en_francais() {
        let mercredi = Some(da(2026, 11, 25));
        phrases(
            false,
            &[
                ("payer le loyer tous les 1er du mois", "payer le loyer", Some((RKind::Month(1), 1)), Some(da(2026, 12, 1))),
                ("loyer le 5 de chaque mois", "loyer", Some((RKind::Month(5), 1)), Some(da(2026, 12, 5))),
                ("loyer chaque 31 du mois", "loyer", Some((RKind::Month(31), 1)), Some(da(2026, 11, 30))),
                ("standup tous les jours ouvrés", "standup", Some((RKind::Week(OUVRES), 1)), mercredi),
                ("standup chaque jour ouvré", "standup", Some((RKind::Week(OUVRES), 1)), mercredi),
                ("arroser tous les jours", "arroser", Some((RKind::Day, 1)), mercredi),
                ("arroser chaque jour", "arroser", Some((RKind::Day, 1)), mercredi),
                ("sport tous les lundis", "sport", Some((RKind::Week(0b1), 1)), Some(da(2026, 11, 30))),
                ("sport chaque lundi", "sport", Some((RKind::Week(0b1), 1)), Some(da(2026, 11, 30))),
                ("sport tous les lundis et jeudis", "sport", Some((RKind::Week(0b1001), 1)), Some(da(2026, 11, 26))),
                ("sport tous les lundis, mercredis et vendredis", "sport", Some((RKind::Week(0b10101), 1)), mercredi),
                ("tous les 3 jours arroser", "arroser", Some((RKind::Day, 3)), mercredi),
                ("ménage toutes les 2 semaines", "ménage", Some((RKind::Week(0b100), 2)), mercredi),
                ("ménage toutes les 2 semaines le mardi", "ménage", Some((RKind::Week(0b10), 2)), Some(da(2026, 12, 1))),
                ("ménage chaque semaine", "ménage", Some((RKind::Week(0b100), 1)), mercredi),
                ("courses tous les mois", "courses", Some((RKind::Month(25), 1)), mercredi),
                ("bilan tous les 3 mois le 10", "bilan", Some((RKind::Month(10), 3)), Some(da(2026, 12, 10))),
                ("bilan le dernier jour du mois", "bilan", Some((RKind::Month(-1), 1)), Some(da(2026, 11, 30))),
                ("bilan tous les derniers jours du mois", "bilan", Some((RKind::Month(-1), 1)), Some(da(2026, 11, 30))),
                ("réunion le premier lundi du mois", "réunion", Some((RKind::MonthNth(1, 0), 1)), Some(da(2026, 12, 7))),
                ("réunion chaque premier lundi du mois", "réunion", Some((RKind::MonthNth(1, 0), 1)), Some(da(2026, 12, 7))),
                ("réunion tous les derniers vendredis du mois", "réunion", Some((RKind::MonthNth(-1, 4), 1)), Some(da(2026, 11, 27))),
                ("anniversaire de Léa chaque année", "anniversaire de Léa", Some((RKind::Year(11, 25), 1)), mercredi),
                ("impôts tous les ans le 12 mai", "impôts", Some((RKind::Year(5, 12), 1)), Some(da(2027, 5, 12))),
                ("assurance tous les 2 ans", "assurance", Some((RKind::Year(11, 25), 2)), mercredi),
                ("sauvegarder quotidiennement", "sauvegarder", Some((RKind::Day, 1)), mercredi),
                ("sauvegarde quotidienne", "sauvegarde quotidienne", None, None),
            ],
        );
        // heure : le rappel suit l'occurrence ; déjà passée aujourd'hui = demain
        let r = parse_in("standup tous les jours ouvrés à 9h", now(), false);
        assert_eq!((r.due, r.remind), (Some(da(2026, 11, 26)), Some(dt(2026, 11, 26, 9, 0))));
        let r = parse_in("standup tous les jours à 18h", now(), false);
        assert_eq!((r.due, r.remind), (mercredi, Some(dt(2026, 11, 25, 18, 0))));
        // fin facultative
        let r = parse_in("cours tous les lundis jusqu'au 21 décembre", now(), false);
        assert_eq!((r.title.as_str(), r.repeat.as_ref().and_then(|x| x.until)), ("cours", Some(da(2026, 12, 21))));
        let r = parse_in("cours tous les lundis jusqu'au 21/12/2027", now(), false);
        assert_eq!(r.repeat.and_then(|x| x.until), Some(da(2027, 12, 21)));
        // fin déjà passée : rien à répéter
        let r = parse_in("cours tous les lundis jusqu'au 20/11/2026", now(), false);
        assert_eq!((r.repeat, r.due), (None, None));
        // sans récurrence, « jusqu'au » reste dans le titre
        assert!(parse_in("camper jusqu'au 3 mars", now(), false).repeat.is_none());
        // phrases ordinaires : rien d'avalé
        for s in ["tous les gens", "chaque chose", "le dernier mot", "le premier jour", "le 15 mars", "toutes les fois", "annuel", "tous les 7"] {
            let r = parse_in(s, now(), false);
            assert!(r.repeat.is_none() || s == "annuel", "{s}");
        }
        assert_eq!(parse_in("le dernier mot", now(), false).title, "le dernier mot");
    }

    #[test]
    fn recurrences_en_anglais() {
        let wed = Some(da(2026, 11, 25));
        phrases(
            true,
            &[
                ("standup every weekday", "standup", Some((RKind::Week(OUVRES), 1)), wed),
                ("standup weekdays", "standup", Some((RKind::Week(OUVRES), 1)), wed),
                ("pay rent every 1st of the month", "pay rent", Some((RKind::Month(1), 1)), Some(da(2026, 12, 1))),
                ("pay rent on the 15th of every month", "pay rent", Some((RKind::Month(15), 1)), Some(da(2026, 12, 15))),
                ("pay rent every month on the 15th", "pay rent", Some((RKind::Month(15), 1)), Some(da(2026, 12, 15))),
                ("pay rent every 15th", "pay rent", Some((RKind::Month(15), 1)), Some(da(2026, 12, 15))),
                ("gym every day", "gym", Some((RKind::Day, 1)), wed),
                ("gym daily", "gym", Some((RKind::Day, 1)), wed),
                ("gym every monday", "gym", Some((RKind::Week(0b1), 1)), Some(da(2026, 11, 30))),
                ("gym every monday and thursday", "gym", Some((RKind::Week(0b1001), 1)), Some(da(2026, 11, 26))),
                ("gym every mondays, wednesdays and fridays", "gym", Some((RKind::Week(0b10101), 1)), wed),
                ("clean every 2 weeks", "clean", Some((RKind::Week(0b100), 2)), wed),
                ("clean every other week", "clean", Some((RKind::Week(0b100), 2)), wed),
                ("clean every 2 weeks on tuesday", "clean", Some((RKind::Week(0b10), 2)), Some(da(2026, 12, 1))),
                ("water plants every 3 days", "water plants", Some((RKind::Day, 3)), wed),
                ("report every month", "report", Some((RKind::Month(25), 1)), wed),
                ("report monthly", "report", Some((RKind::Month(25), 1)), wed),
                ("report every 3 months", "report", Some((RKind::Month(25), 3)), wed),
                ("review the last day of the month", "review", Some((RKind::Month(-1), 1)), Some(da(2026, 11, 30))),
                ("review on the last day of every month", "review", Some((RKind::Month(-1), 1)), Some(da(2026, 11, 30))),
                ("meeting every first monday of the month", "meeting", Some((RKind::MonthNth(1, 0), 1)), Some(da(2026, 12, 7))),
                ("meeting every first monday", "meeting", Some((RKind::MonthNth(1, 0), 1)), Some(da(2026, 12, 7))),
                ("meeting the last friday of every month", "meeting", Some((RKind::MonthNth(-1, 4), 1)), Some(da(2026, 11, 27))),
                ("birthday every year", "birthday", Some((RKind::Year(11, 25), 1)), wed),
                ("renew yearly", "renew", Some((RKind::Year(11, 25), 1)), wed),
                ("renew every 2 years", "renew", Some((RKind::Year(11, 25), 2)), wed),
                ("review weekly", "review", Some((RKind::Week(0b100), 1)), wed),
                ("weekly review", "weekly review", None, None),
            ],
        );
        let r = parse_in("standup every weekday 9am", now(), true);
        assert_eq!((r.title.as_str(), r.due, r.remind), ("standup", Some(da(2026, 11, 26)), Some(dt(2026, 11, 26, 9, 0))));
        let r = parse_in("class every monday until Dec 21", now(), true);
        assert_eq!(r.repeat.and_then(|x| x.until), Some(da(2026, 12, 21)));
        let r = parse_in("class every monday until 12/21/2027", now(), true);
        assert_eq!(r.repeat.and_then(|x| x.until), Some(da(2027, 12, 21)));
        // phrases ordinaires
        for s in ["every thing is fine", "meet the last person", "stay until noon", "on the 15th", "weekly"] {
            let r = parse_in(s, now(), true);
            assert!(r.repeat.is_none() || s == "weekly", "{s}");
        }
        assert_eq!(parse_in("stay until noon", now(), true).title, "stay until noon");
        // l'anglais n'est lu qu'en interface anglaise
        assert!(parse_in("gym every day", now(), false).repeat.is_none());
        // et le français reste compris en interface anglaise
        assert!(parse_in("sport tous les lundis", now(), true).repeat.is_some());
    }

    #[test]
    fn repeter_apres_avoir_coche() {
        let wed = Some(da(2026, 11, 25));
        for (en, s, titre, kind, n) in [
            (false, "arroser tous les 3 jours après avoir coché", "arroser", RKind::Day, 3),
            (false, "arroser 3 jours après l'avoir fait", "arroser", RKind::Day, 3),
            (false, "draps 2 semaines après la coche", "draps", RKind::Week(0), 2),
            (false, "filtre chaque mois après avoir terminé", "filtre", RKind::Month(0), 1),
            (false, "vaccin 1 an après avoir coché", "vaccin", RKind::Year(0, 0), 1),
            (true, "water plants every 3 days after completion", "water plants", RKind::Day, 3),
            (true, "water plants 3 days after I check it", "water plants", RKind::Day, 3),
            (true, "water plants every! 3 days", "water plants", RKind::Day, 3),
            (true, "sheets 2 weeks after it's done", "sheets", RKind::Week(0), 2),
            (true, "arroser 3 jours après avoir coché", "arroser", RKind::Day, 3),
        ] {
            let p = parse_in(s, now(), en);
            let r = p.repeat.unwrap_or_else(|| panic!("{s}"));
            assert_eq!((p.title.as_str(), r.kind, r.every, r.apres, p.due), (titre, kind, n, true, wed), "{s}");
        }
        // le texte affiché se relit tel quel
        for k in [RKind::Day, RKind::Week(0), RKind::Month(0), RKind::Year(0, 0)] {
            for n in [1, 4] {
                let r = Recur { apres: true, ..Recur::new(k, n) };
                assert_eq!(parse_in(&r.describe(da(2026, 11, 25)), now(), false).repeat, Some(r));
            }
        }
        // ni avalé ni changé ailleurs
        assert_eq!(p("dormir 8 jours après la fête").title, "dormir 8 jours après la fête");
        let r = p("pilule tous les 2 jours après manger");
        assert_eq!((r.title.as_str(), r.repeat.map(|r| r.apres)), ("pilule après manger", Some(false)));
        assert!(!p("sport tous les lundis après avoir coché").repeat.unwrap().apres);
    }

    #[test]
    fn date_de_debut() {
        for (en, s, titre, debut, due) in [
            (false, "pneus à partir du 3 janvier", "pneus", da(2027, 1, 3), None),
            (false, "pneus à partir du 15", "pneus", da(2026, 12, 15), None),
            (false, "pneus à partir de lundi", "pneus", da(2026, 11, 30), None),
            (false, "impôts le 12 mai masquer jusqu'au 1/04", "impôts", da(2027, 4, 1), Some(da(2027, 5, 12))),
            (false, "cours tous les lundis à partir du 4 janvier", "cours", da(2027, 1, 4), Some(da(2027, 1, 4))),
            (false, "cours tous les mardis à partir du 4 janvier", "cours", da(2027, 1, 4), Some(da(2027, 1, 5))),
            (true, "tyres starting Jan 3", "tyres", da(2027, 1, 3), None),
            (true, "tyres starting on monday", "tyres", da(2026, 11, 30), None),
            (true, "taxes May 12 hide until April 1", "taxes", da(2027, 4, 1), Some(da(2027, 5, 12))),
        ] {
            let r = parse_in(s, now(), en);
            assert_eq!((r.title.as_str(), r.debut, r.due), (titre, Some(debut), due), "{s}");
        }
        for s in ["à partir", "à partir de là", "partir lundi", "masquer la fenêtre", "cacher jusqu'à"] {
            assert_eq!(p(s).debut, None, "{s}");
        }
        assert_eq!(parse_in("hide until", now(), true).debut, None);
    }

    /// Phrases de tous les jours (`src/phrases.txt`), dont une bonne part ne doit rien donner.
    /// 0.12.0 en lisait 60 sur les 152 premières.
    #[test]
    fn phrases_de_tous_les_jours() {
        // « ? » : un caractère quelconque, ou n'importe quoi quand il est seul
        let ok = |attendu: &str, obtenu: &str| attendu == "?" || (attendu.len() == obtenu.len() && attendu.contains('?') && attendu.bytes().zip(obtenu.bytes()).all(|(a, b)| a == b'?' || a == b)) || attendu == obtenu;
        let (mut n, mut fautes) = (0, vec![]);
        // les fuseaux dépendent de celui du PC : vérifiés seulement à l'heure de Paris
        let paris = dt(2026, 12, 23, 18, 0).and_utc().with_timezone(&chrono::Local).naive_local() == dt(2026, 12, 23, 19, 0);
        for l in include_str!("phrases.txt").lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            let c: Vec<&str> = l.split('|').collect();
            let en = c[0] == "en";
            if !paris && (c[2].contains("UTC") || c[2].contains("PST")) {
                continue;
            }
            let now = NaiveDateTime::parse_from_str(c[1], "%Y-%m-%d %H:%M").unwrap();
            let p = parse_in(c[2], now, en);
            let due = p.due.map_or("-".into(), |d| d.to_string());
            let h = p.remind.map_or("-".into(), |r| r.format("%H:%M").to_string());
            // la règle est décrite en français, quelle que soit la langue de la phrase
            let rep = p.repeat.as_ref().map_or("-".to_string(), |r| r.describe(p.due.unwrap_or(now.date())));
            let cible = p.target.map_or("-".into(), |t| t.to_string());
            let rt = if c[6] == "-" { rep == "-" } else if en { rep != "-" } else { rep.contains(c[6]) };
            n += 1;
            if !(ok(c[3], &p.title) && ok(c[4], &due) && ok(c[5], &h) && rt && ok(c[7], &cible)) {
                fautes.push(format!("[{}] « {} » → « {} », {due} {h}, {rep}, x{cible} | attendu « {} », {} {} {} x{}", c[0], c[2], p.title, c[3], c[4], c[5], c[6], c[7]));
            }
        }
        println!("{} phrases justes sur {n}", n - fautes.len());
        assert!(fautes.is_empty(), "{} fautes sur {n} :\n{}", fautes.len(), fautes.join("\n"));
    }

    #[test]
    fn rapidite() {
        let n = now();
        let s = "appeler maman demain à 18h30 #courses ! pour la réunion x8 le 12 mars";
        let k = 20_000;
        let t0 = std::time::Instant::now();
        for _ in 0..k {
            std::hint::black_box(parse(std::hint::black_box(s), n));
        }
        let us = t0.elapsed().as_secs_f64() * 1e6 / k as f64;
        println!("parse : {us:.2} µs par appel");
        if !cfg!(debug_assertions) {
            assert!(us < 50.0, "trop lent : {us} µs");
        }
    }
}
