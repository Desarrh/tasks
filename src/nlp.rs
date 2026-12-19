//! Saisie naturelle en français : "beurre demain 18h #courses !" -> titre, échéance, rappel, liste.
//! Interface en anglais : "milk tomorrow 6pm" est compris en plus (le français reste valable).
//! Pas de regex : on découpe en mots, on essaie de reconnaître des groupes de mots à chaque position.
use crate::recur::{Kind as RKind, OUVRES, Recur};
use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use std::ops::Range;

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
    pub repeat: Option<Recur>,         // « tous les lundis », « every weekday »…
    pub spans: Vec<(Range<usize>, Kind)>, // plages d'octets reconnues, triées
}

// Un mot : texte original, offset d'octet, forme normalisée (minuscules, sans accents).
struct Tok<'a> {
    o: &'a str,
    s: usize,
    n: String,
}

// Ce qu'un groupe de mots reconnu apporte.
enum Hit {
    Date(NaiveDate),
    Time(NaiveTime, bool), // bool : « ce soir » force aujourd'hui
    Rel(NaiveDateTime),    // « dans 2 heures »
    List(String),
    Important,
    Count(u32),
    Repeat(Recur),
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
    s.trim_end_matches(['.', ',', ';']).to_string()
}

// Nombre décimal pur de au plus `max` chiffres.
fn num(s: &str, max: usize) -> Option<u32> {
    if s.is_empty() || s.len() > max || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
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

// Sans année : première occurrence >= aujourd'hui (année suivante si passée ; 29 fév -> bissextile).
fn resolve(d: u32, m: u32, y: Option<i32>, today: NaiveDate) -> Option<NaiveDate> {
    match y {
        Some(y) => NaiveDate::from_ymd_opt(y, m, d),
        None => (today.year()..today.year() + 9)
            .find_map(|y| NaiveDate::from_ymd_opt(y, m, d).filter(|x| *x >= today)),
    }
}

// « le 12 » : ce mois si pas passé, sinon le prochain mois qui possède ce jour.
fn day_only(d: u32, today: NaiveDate) -> Option<NaiveDate> {
    let first = today.with_day(1)?;
    (0..14).find_map(|k| {
        first
            .checked_add_months(Months::new(k))?
            .with_day(d)
            .filter(|x| *x >= today)
    })
}

// Dates numériques ("12/03", "12/03/2027") ou "12 mars [2027]" ; `solo` autorise le jour seul (après « le »).
// En anglais (`en`), les dates chiffrées se lisent mois/jour.
fn date_core(t: &[Tok], i: usize, today: NaiveDate, solo: bool, en: bool) -> Option<(usize, NaiveDate)> {
    let w = t.get(i)?.n.as_str();
    if w.contains('/') {
        let p: Vec<&str> = w.split('/').collect();
        if p.len() < 2 || p.len() > 3 {
            return None;
        }
        let y = match p.get(2) {
            None => None,
            Some(y) if y.len() == 2 => Some(2000 + num(y, 2)? as i32),
            Some(y) if y.len() == 4 => Some(num(y, 4)? as i32),
            _ => return None,
        };
        let (d, m) = if en { (p[1], p[0]) } else { (p[0], p[1]) };
        return resolve(num(d, 2)?, num(m, 2)?, y, today).map(|d| (1, d));
    }
    let d = num(w, 2)?;
    if let Some(m) = t.get(i + 1).and_then(|x| month(&x.n)) {
        let y = t
            .get(i + 2)
            .filter(|x| x.n.len() == 4)
            .and_then(|x| num(&x.n, 4))
            .filter(|y| (2000..3000).contains(y));
        return resolve(d, m, y.map(|y| y as i32), today).map(|x| (2 + y.is_some() as usize, x));
    }
    if solo { day_only(d, today).map(|x| (1, x)) } else { None }
}

pub fn english() -> bool {
    socle::i18n::current() == "en"
}

fn month_en(w: &str) -> Option<u32> {
    const M: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let w = if w == "sept" { "sep" } else { w };
    M.iter().position(|m| *m == w || (w.len() == 3 && m.starts_with(w))).map(|i| i as u32 + 1)
}

// "3", "3rd" ; le booléen dit si le suffixe ordinal était là.
fn day_en(w: &str) -> Option<(u32, bool)> {
    let bare = ["st", "nd", "rd", "th"].iter().find_map(|s| w.strip_suffix(s));
    num(bare.unwrap_or(w), 2).map(|d| (d, bare.is_some()))
}

// "6pm", "6:30pm", ou "6" / "6:30" suivi de "pm" : (nombre de mots, heure).
fn time_en(t: &[Tok], i: usize) -> Option<(usize, NaiveTime)> {
    let w = t.get(i)?.n.as_str();
    let half = |s: &str| match s {
        "am" => Some(0),
        "pm" => Some(12),
        _ => None,
    };
    let (clock, pm, used) = match w.len().checked_sub(2).and_then(|k| Some((w.get(..k)?, half(w.get(k..)?)?))) {
        Some((c, pm)) => (c, pm, 1),
        None => (w, half(&t.get(i + 1)?.n)?, 2),
    };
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

// Mots anglais, essayés avant les français.
fn step_en(t: &[Tok], i: usize, today: NaiveDate) -> Option<(usize, Hit)> {
    let w = t.get(i)?.n.as_str();
    let nx = |k: usize| t.get(i + k).map(|x| x.n.as_str());
    let add = |n: u64| today.checked_add_days(Days::new(n));
    let date = |n: usize, d: Option<NaiveDate>| d.map(|d| (n, Hit::Date(d)));
    let at = |n: usize, h: u32, forced: bool| NaiveTime::from_hms_opt(h, 0, 0).map(|x| (n, Hit::Time(x, forced)));
    if let Some((n, h)) = time_en(t, i) {
        return Some((n, Hit::Time(h, false)));
    }
    match (w, nx(1)) {
        ("at", _) => return time_en(t, i + 1).or_else(|| nx(1).and_then(hm).map(|h| (1, h))).map(|(n, h)| (n + 1, Hit::Time(h, false))),
        ("noon", _) => return at(1, 12, false),
        ("morning", _) => return at(1, 9, false),
        ("evening", _) => return at(1, 19, false),
        ("tonight", _) => return at(1, 19, true),
        ("this", Some("morning")) => return at(2, 9, false),
        ("this", Some("evening")) => return at(2, 19, true),
        ("today", _) => return date(1, Some(today)),
        ("tomorrow", _) => return date(1, add(1)),
        (n, Some("times")) if cnt(n).is_some() => return cnt(n).map(|n| (2, Hit::Count(n))),
        _ => {}
    }
    let days = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    let cur = today.weekday().num_days_from_monday() as u64;
    // prochaine occurrence strictement après aujourd'hui
    let weekday = |s: &str| days.iter().position(|d| *d == s).map(|k| (k as u64 + 6 - cur) % 7 + 1);
    if let Some(delta) = weekday(w) {
        return date(1, add(delta));
    }
    match w {
        "next" => {
            let next = nx(1)?;
            date(2, if next == "week" { add(7 - cur) } else { add(weekday(next)?) })
        }
        "on" => match step_en(t, i + 1, today) {
            Some((n, hit @ Hit::Date(_))) => Some((n + 1, hit)),
            _ => None,
        },
        "the" => {
            let (d, ordinal) = day_en(nx(1)?)?;
            if ordinal { date(2, day_only(d, today)) } else { None }
        }
        // "dec 3", "3 dec", avec l'année en option
        _ => {
            let (m, d) = match (month_en(w), nx(1).and_then(day_en)) {
                (Some(m), Some((d, _))) => (m, d),
                _ => (nx(1).and_then(month_en)?, day_en(w)?.0),
            };
            let y = nx(2).filter(|y| y.len() == 4).and_then(|y| num(y, 4)).filter(|y| (2000..3000).contains(y));
            date(2 + y.is_some() as usize, resolve(d, m, y.map(|y| y as i32), today))
        }
    }
}

// ---------------------------------------------------------------------------- récurrences

// Jour de la semaine (0 = lundi), au singulier ou au pluriel.
fn weekday_name(w: &str, en: bool) -> Option<u8> {
    let w = w.strip_suffix('s').unwrap_or(w);
    let names = if en { ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"] } else { ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"] };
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

// Ce qui suit « tous les » / « every » : (mots, règle).
fn every_rule(t: &[Tok], j: usize, en: bool) -> Option<(usize, Recur)> {
    let w = t.get(j)?.n.as_str();
    let at = |k: usize| t.get(j + k).map(|x| x.n.as_str());
    if let Some((n, kind)) = month_rule(t, j, en, !en && num(w, 2).is_some()) {
        return Some((n, Recur::new(kind, 1)));
    }
    if let Some((n, mask)) = weekday_list(t, j, en) {
        return Some((n, Recur::new(RKind::Week(mask), 1)));
    }
    if en && matches!(w, "weekday" | "weekdays" | "workday" | "workdays") {
        return Some((1, Recur::new(RKind::Week(OUVRES), 1)));
    }
    // « 2 semaines », « semaine », « other week »
    let (every, k) = match (en && w == "other", num(w, 3).filter(|n| *n >= 1)) {
        (true, _) => (2, 1),
        (_, Some(n)) => (n, 1),
        _ => (1, 0),
    };
    let u = unit(at(k)?, en)?;
    let mut used = k + 1;
    let on = if en { "on" } else { "le" };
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
        'm' => {
            // « tous les mois le 15 », « every month on the 15th »
            let from = j + used + 1 + (en && at(used + 1) == Some("the")) as usize;
            match (at(used) == Some(on)).then(|| t.get(from).and_then(|x| month_day(&x.n, en))).flatten() {
                Some(d) => {
                    used = from - j + 1;
                    RKind::Month(d as i8)
                }
                None => RKind::Month(0),
            }
        }
        _ => RKind::Year(0, 0),
    };
    Some((used, Recur::new(kind, every)))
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

// Début d'une récurrence : la règle, puis « après avoir coché » (« tous les 3 jours après avoir
// coché », ou seulement « 3 jours après avoir coché »).
fn step_repeat(t: &[Tok], i: usize, en: bool) -> Option<(usize, Recur)> {
    let duree = |r: &Recur| matches!(r.kind, RKind::Day | RKind::Week(0) | RKind::Month(0) | RKind::Year(0, 0));
    if let Some((n, mut r)) = step_rule(t, i, en) {
        // « every! 3 days » : l'écriture de Todoist
        let todoist = en && t[i].n == "every!";
        let tail = apres_tail(t, i + n, en).filter(|_| duree(&r));
        r.apres = tail.is_some() || (todoist && duree(&r));
        return Some((n + tail.unwrap_or(0), r));
    }
    num(&t[i].n, 3)?;
    let (n, mut r) = every_rule(t, i, en).filter(|(_, r)| duree(r))?;
    r.apres = true;
    Some((n + apres_tail(t, i + n, en)?, r))
}

// La règle seule à la position i : (mots, règle).
fn step_rule(t: &[Tok], i: usize, en: bool) -> Option<(usize, Recur)> {
    let w = t[i].n.as_str();
    let one = |kind| Some((1, Recur::new(kind, 1)));
    match (w, en) {
        ("quotidien" | "quotidienne" | "quotidiennement", false) | ("daily", true) => return one(RKind::Day),
        ("hebdomadaire" | "hebdomadairement", false) | ("weekly", true) => return one(RKind::Week(0)),
        ("mensuel" | "mensuelle" | "mensuellement", false) | ("monthly", true) => return one(RKind::Month(0)),
        ("annuel" | "annuelle" | "annuellement", false) | ("yearly" | "annually", true) => return one(RKind::Year(0, 0)),
        ("weekdays", true) => return one(RKind::Week(OUVRES)),
        _ => {}
    }
    // « le 15 du mois », « the last day of the month », « on the first monday of every month »
    let lead = match (w, en, t.get(i + 1).map(|x| x.n.as_str())) {
        ("le", false, _) | ("the", true, _) => 1,
        ("on", true, Some("the")) => 2,
        _ => 0,
    };
    if lead > 0 {
        return month_rule(t, i + lead, en, true).map(|(n, k)| (lead + n, Recur::new(k, 1)));
    }
    let every = if en { matches!(w, "every" | "each" | "every!") } else { matches!(w, "tous" | "toutes" | "chaque") };
    if !every {
        return None;
    }
    let skip = (!en && w != "chaque" && t.get(i + 1).is_some_and(|x| x.n == "les")) as usize;
    every_rule(t, i + 1 + skip, en).map(|(n, r)| (1 + skip + n, r))
}

// « jusqu'au 31 décembre », « until Dec 31 » : (mots, date).
fn until_at(t: &[Tok], i: usize, today: NaiveDate, en: bool) -> Option<(usize, NaiveDate)> {
    if t[i].n != if en { "until" } else { "jusqu'au" } {
        return None;
    }
    if en
        && let Some((n, Hit::Date(d))) = step_en(t, i + 1, today) {
            return Some((n + 1, d));
        }
    date_core(t, i + 1, today, true, en).map(|(n, d)| (n + 1, d))
}

// « à partir du 3 janvier », « masquer jusqu'à lundi », « starting Jan 3 » : (mots, date).
fn debut_at(t: &[Tok], i: usize, now: NaiveDateTime, en: bool) -> Option<(usize, NaiveDate)> {
    let w = |k: usize| t.get(i + k).map_or("", |x| x.n.as_str());
    let k = match (w(0), w(1), w(2)) {
        ("a", "partir", "du" | "de") => 3,
        ("masquer" | "masquee" | "cacher" | "cachee", "jusqu'au" | "jusqu'a", _) => 2,
        ("starting", ..) if en => 1,
        ("hide" | "hidden", "until", _) if en => 2,
        _ => return None,
    };
    t.get(i + k)?;
    // « du 15 » : le jour seul suffit, comme après « le »
    if let Some((n, d)) = date_core(t, i + k, now.date(), w(k - 1) == "du" || w(k - 1) == "jusqu'au", en) {
        return Some((k + n, d));
    }
    match step(t, i + k, now, en, false)? {
        (n, Hit::Date(d)) => Some((k + n, d)),
        _ => None,
    }
}

// Essaie de reconnaître un groupe de mots à la position i : (nombre de mots, effet).
// `rep` : la saisie contient une récurrence (« jusqu'au » n'a de sens qu'avec elle).
fn step(t: &[Tok], i: usize, now: NaiveDateTime, en: bool, rep: bool) -> Option<(usize, Hit)> {
    if let Some((n, d)) = debut_at(t, i, now, en) {
        return Some((n, Hit::Debut(d)));
    }
    if let Some((n, r)) = step_repeat(t, i, false).or_else(|| step_repeat(t, i, en).filter(|_| en)) {
        return Some((n, Hit::Repeat(r)));
    }
    if rep
        && let Some((n, d)) = until_at(t, i, now.date(), false).or_else(|| until_at(t, i, now.date(), en).filter(|_| en)) {
            return Some((n, Hit::Until(d)));
        }
    if en
        && let Some(hit) = step_en(t, i, now.date()) {
            return Some(hit);
        }
    let today = now.date();
    let w = t[i].n.as_str();
    let nx = |k: usize| t.get(i + k).map(|x| x.n.as_str());
    let add = |n: u64| today.checked_add_days(Days::new(n));
    let date = |n: usize, d: Option<NaiveDate>| d.map(|d| (n, Hit::Date(d)));

    if t[i].o == "!" {
        return Some((1, Hit::Important));
    }
    if let Some(l) = t[i].o.strip_prefix('#')
        && !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            return Some((1, Hit::List(l.to_string())));
        }
    // compteur : x8, 8x, 8 fois
    if let Some(n) = w.strip_prefix('x').and_then(cnt).or_else(|| w.strip_suffix('x').and_then(cnt)) {
        return Some((1, Hit::Count(n)));
    }
    if nx(1) == Some("fois")
        && let Some(n) = cnt(w) {
            return Some((2, Hit::Count(n)));
        }
    // heures
    if let Some(h) = hm(w) {
        return Some((1, Hit::Time(h, false)));
    }
    if w == "a"
        && let Some(h) = nx(1).and_then(hm) {
            return Some((2, Hit::Time(h, false)));
        }
    let tm = |h| NaiveTime::from_hms_opt(h, 0, 0).unwrap();
    match (w, nx(1)) {
        ("midi", _) => return Some((1, Hit::Time(tm(12), false))),
        ("matin", _) => return Some((1, Hit::Time(tm(9), false))),
        ("soir", _) => return Some((1, Hit::Time(tm(19), false))),
        ("ce", Some("matin")) => return Some((2, Hit::Time(tm(9), false))),
        ("ce", Some("soir")) => return Some((2, Hit::Time(tm(19), true))),
        _ => {}
    }
    // jours de la semaine : prochaine occurrence strictement après aujourd'hui
    let jours = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    let cur = today.weekday().num_days_from_monday() as u64;
    if let Some(k) = jours.iter().position(|j| *j == w) {
        let delta = (k as u64 + 7 - cur) % 7;
        return date(1 + (nx(1) == Some("prochain")) as usize, add(if delta == 0 { 7 } else { delta }));
    }
    match w {
        "aujourd'hui" | "aujourdhui" | "auj" => date(1, Some(today)),
        "demain" => date(1, add(1)),
        "apres-demain" => date(1, add(2)),
        "semaine" if nx(1) == Some("prochaine") => date(2, add(7 - cur)),
        "le" => date_core(t, i + 1, today, true, en).map(|(n, d)| (n + 1, Hit::Date(d))),
        w if w == "dans" || (en && w == "in") => {
            let a = nx(1)?;
            let p = a.find(|c: char| !c.is_ascii_digit()).unwrap_or(a.len());
            let n = num(&a[..p], 4)?;
            let (unit, used) = if p < a.len() { (&a[p..], 2) } else { (nx(2)?, 3) };
            let rel = |d: chrono::Duration| {
                let r = now.checked_add_signed(d)?;
                Some(Hit::Rel(r.date().and_time(NaiveTime::from_hms_opt(r.hour(), r.minute(), 0)?)))
            };
            let hit = match unit {
                "jour" | "jours" | "j" | "day" | "days" => add(n as u64).map(Hit::Date),
                "semaine" | "semaines" | "sem" | "week" | "weeks" => add(n as u64 * 7).map(Hit::Date),
                "mois" | "month" | "months" => today.checked_add_months(Months::new(n)).map(Hit::Date),
                "heure" | "heures" | "h" | "hour" | "hours" | "hr" | "hrs" => rel(chrono::Duration::hours(n as i64)),
                "minute" | "minutes" | "min" | "mins" => rel(chrono::Duration::minutes(n as i64)),
                _ => None,
            };
            hit.map(|h| (used, h))
        }
        _ => date_core(t, i, today, false, en).map(|(n, d)| (n, Hit::Date(d))),
    }
}

pub fn parse(input: &str, now: NaiveDateTime) -> Parsed {
    parse_in(input, now, english())
}

fn parse_in(input: &str, now: NaiveDateTime, en: bool) -> Parsed {
    let t: Vec<Tok> = input
        .split_whitespace()
        .map(|o| Tok { o, s: o.as_ptr() as usize - input.as_ptr() as usize, n: norm(o) })
        .collect();
    let mut p = Parsed::default();
    let (mut time, mut forced, mut until) = (None, false, None);
    let mut skip = vec![false; t.len()];
    let rep = (0..t.len()).any(|i| step_repeat(&t, i, false).or_else(|| step_repeat(&t, i, en).filter(|_| en)).is_some());
    let mut i = 0;
    while i < t.len() {
        let Some((n, hit)) = step(&t, i, now, en, rep) else {
            i += 1;
            continue;
        };
        // le premier de chaque sorte gagne, mais tout est consommé (retiré du titre)
        let kind = match hit {
            Hit::Date(d) => {
                p.due.get_or_insert(d);
                Kind::Date
            }
            Hit::Time(h, f) => {
                if time.is_none() {
                    (time, forced) = (Some(h), f);
                }
                Kind::Time
            }
            Hit::Rel(r) => {
                if p.due.is_none() && time.is_none() {
                    (p.due, time) = (Some(r.date()), Some(r.time()));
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
            Hit::Count(c) => {
                p.target.get_or_insert(c);
                Kind::Count
            }
            Hit::Repeat(r) => {
                p.repeat.get_or_insert(r);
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
        let last = &t[i + n - 1];
        p.spans.push((t[i].s..last.s + last.o.len(), kind));
        skip[i..i + n].fill(true);
        i += n;
    }
    // récurrence sans date : première occurrence (demain si l'heure d'aujourd'hui est passée)
    if let Some(r) = p.repeat.as_mut() {
        r.until = until;
        if p.due.is_none() {
            // « tous les lundis à partir du 4 janvier » : la première à partir de ce jour
            let today = now.date().max(p.debut.unwrap_or_default());
            let passed = today == now.date() && time.is_some_and(|h| !forced && h <= now.time());
            p.due = r.first_from(today).filter(|d| !(passed && *d == today)).or_else(|| r.next_after(today, today));
        }
        match p.due {
            Some(due) => *r = r.clone().pinned(due),
            None => p.repeat = None, // la fin est déjà passée : rien à répéter
        }
    }
    // heure sans date : aujourd'hui si elle est après maintenant, sinon demain
    if let Some(h) = time {
        let d = *p.due.get_or_insert(if forced || h > now.time() {
            now.date()
        } else {
            now.date().succ_opt().unwrap_or(now.date())
        });
        p.remind = Some(d.and_time(h));
    }
    p.title = t.iter().zip(&skip).filter(|(_, s)| !**s).map(|(x, _)| x.o).collect::<Vec<_>>().join(" ");
    if p.title.is_empty() {
        p.title = input.trim().to_string();
    }
    p
}

/// Champs « échéance » / « rappel » : None si rien compris.
pub fn parse_when(input: &str, now: NaiveDateTime) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let p = parse(input, now);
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
                ("sauvegarde quotidienne", "sauvegarde", Some((RKind::Day, 1)), mercredi),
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
                ("weekly review", "review", Some((RKind::Week(0b100), 1)), wed),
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
        assert_eq!(parse_in("stay until noon", now(), true).title, "stay until");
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
