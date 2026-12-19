//! Tâches récurrentes : la règle (« tous les lundis », « le dernier jour du mois »…) et le calcul
//! de l'occurrence suivante. Dates seules (`NaiveDate`) : les changements d'heure n'y changent rien.
//! Sans interface ; la saisie en langage naturel est dans `nlp.rs`.

use chrono::{Datelike, Days, Months, NaiveDate};
use serde::{Deserialize, Serialize};
use socle::tr;

/// Jours ouvrés : lundi à vendredi.
pub const OUVRES: u8 = 0b001_1111;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    /// tous les `every` jours
    #[default]
    Day,
    /// jours de la semaine (bit 0 = lundi), toutes les `every` semaines ; 0 = le jour de l'échéance
    Week(u8),
    /// jour du mois 1..=31 (le 31 d'un mois court devient le dernier jour), -1 = dernier jour,
    /// 0 = le jour de l'échéance ; tous les `every` mois
    Month(i8),
    /// « le premier lundi du mois » : (rang 1..=4 ou -1 pour le dernier, jour 0 = lundi)
    MonthNth(i8, u8),
    /// même date chaque année : (mois, jour), (0, 0) = la date de l'échéance ; le 29 février
    /// devient le 28 les années ordinaires
    Year(u8, u8),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Recur {
    pub kind: Kind,
    /// intervalle, au moins 1
    pub every: u32,
    /// dernière date possible d'une occurrence
    pub until: Option<NaiveDate>,
    /// l'intervalle part du jour où l'on coche, pas de l'échéance (« 3 jours après avoir coché »)
    pub apres: bool,
}

impl Default for Recur {
    fn default() -> Self {
        Recur { kind: Kind::Day, every: 1, until: None, apres: false }
    }
}

fn last_day(y: i32, m: u32) -> u32 {
    let first = NaiveDate::from_ymd_opt(y, m, 1).unwrap_or_default();
    first.checked_add_months(Months::new(1)).and_then(|d| d.pred_opt()).map_or(28, |d| d.day())
}

/// n-ième (1..=4) ou dernier (-1) jour `wd` (0 = lundi) du mois.
fn nth_weekday(y: i32, m: u32, nth: i8, wd: u8) -> Option<NaiveDate> {
    if nth > 0 {
        let first = NaiveDate::from_ymd_opt(y, m, 1)?;
        let lead = (wd as u32 + 7 - first.weekday().num_days_from_monday()) % 7;
        NaiveDate::from_ymd_opt(y, m, 1 + lead + 7 * (nth as u32 - 1))
    } else {
        let last = NaiveDate::from_ymd_opt(y, m, last_day(y, m))?;
        let back = (last.weekday().num_days_from_monday() + 7 - wd as u32) % 7;
        last.checked_sub_days(Days::new(back as u64))
    }
}

fn week_start(d: NaiveDate) -> NaiveDate {
    d - chrono::Duration::days(d.weekday().num_days_from_monday() as i64)
}

impl Recur {
    pub fn new(kind: Kind, every: u32) -> Self {
        Recur { kind, every: every.max(1), until: None, apres: false }
    }

    /// Longueur d'une période en jours, un peu trop grande (pour sauter les périodes déjà passées).
    fn period_days(&self) -> i64 {
        let e = self.every.max(1) as i64;
        match self.kind {
            Kind::Day => e,
            Kind::Week(_) => 7 * e,
            Kind::Month(_) | Kind::MonthNth(..) => 31 * e,
            Kind::Year(..) => 366 * e,
        }
    }

    /// Occurrences de la k-ième période après celle de `anchor` (la période 0 contient `anchor`).
    fn period(&self, anchor: NaiveDate, k: i64) -> Vec<NaiveDate> {
        let e = self.every.max(1) as i64;
        match self.kind {
            Kind::Day => anchor.checked_add_days(Days::new((k * e) as u64)).into_iter().collect(),
            Kind::Week(mask) => {
                let mask = if mask == 0 { 1 << anchor.weekday().num_days_from_monday() } else { mask };
                let Some(ws) = week_start(anchor).checked_add_days(Days::new((7 * e * k) as u64)) else { return vec![] };
                (0..7u64).filter(|b| mask & (1 << b) != 0).filter_map(|b| ws.checked_add_days(Days::new(b))).collect()
            }
            Kind::Month(_) | Kind::MonthNth(..) | Kind::Year(..) => {
                let year = matches!(self.kind, Kind::Year(..));
                let (step, base) = if year { (12 * e, anchor.year() as i64 * 12) } else { (e, anchor.year() as i64 * 12 + anchor.month0() as i64) };
                let idx = base + step * k;
                let (y, m) = ((idx.div_euclid(12)) as i32, (idx.rem_euclid(12)) as u32 + 1);
                let (m, day) = match self.kind {
                    Kind::Year(mo, dd) if mo > 0 => (mo as u32, dd as u32),
                    Kind::Year(..) => (anchor.month(), anchor.day()),
                    _ => (m, anchor.day()),
                };
                let d = match self.kind {
                    Kind::Month(-1) => NaiveDate::from_ymd_opt(y, m, last_day(y, m)),
                    Kind::Month(0) | Kind::Year(..) => NaiveDate::from_ymd_opt(y, m, day.min(last_day(y, m))),
                    Kind::Month(n) => NaiveDate::from_ymd_opt(y, m, (n.max(1) as u32).min(last_day(y, m))),
                    Kind::MonthNth(n, wd) => nth_weekday(y, m, n, wd),
                    _ => None,
                };
                d.into_iter().collect()
            }
        }
    }

    /// Première occurrence strictement après `after`, la règle partant de `anchor` (la date de
    /// l'occurrence qu'on vient de finir). None si la règle est finie (`until`).
    pub fn next_after(&self, anchor: NaiveDate, after: NaiveDate) -> Option<NaiveDate> {
        let skip = ((after - anchor).num_days() / self.period_days() - 2).max(0);
        for k in skip..skip + 200_000 {
            if let Some(d) = self.period(anchor, k).into_iter().find(|d| *d > after && *d >= anchor) {
                return self.until.is_none_or(|u| d <= u).then_some(d);
            }
        }
        None
    }

    /// Occurrence qui suit celle du `due` quand on la termine (ou la saute) le `jour` : après
    /// l'échéance et après ce jour, ou N jours après ce jour pour une règle « après avoir coché ».
    pub fn suivante(&self, due: NaiveDate, jour: NaiveDate) -> Option<NaiveDate> {
        if !self.apres {
            return self.next_after(due, due.max(jour));
        }
        let n = self.every.max(1);
        let d = match self.kind {
            Kind::Day => jour.checked_add_days(Days::new(n as u64)),
            Kind::Week(_) => jour.checked_add_days(Days::new(7 * n as u64)),
            Kind::Month(_) | Kind::MonthNth(..) => jour.checked_add_months(Months::new(n)),
            Kind::Year(..) => jour.checked_add_months(Months::new(12 * n)),
        }?;
        self.until.is_none_or(|u| d <= u).then_some(d)
    }

    /// Première occurrence aujourd'hui ou après : la prochaine date de la règle, sans attendre
    /// l'intervalle (« toutes les 2 semaines le mardi » commence mardi prochain).
    pub fn first_from(&self, from: NaiveDate) -> Option<NaiveDate> {
        let first = Recur { every: 1, until: None, ..self.clone() }.next_after(from, from.pred_opt()?)?;
        self.until.is_none_or(|u| first <= u).then_some(first)
    }

    /// Règle fixée sur la date de la première occurrence : « chaque semaine » devient « chaque
    /// mercredi », « chaque mois » « le 17 », « chaque année » « le 17 décembre » (sans dérive
    /// d'un mois court au suivant).
    pub fn pinned(mut self, due: NaiveDate) -> Recur {
        if self.apres {
            return self; // seule la durée compte
        }
        self.kind = match self.kind {
            Kind::Week(0) => Kind::Week(1 << due.weekday().num_days_from_monday()),
            Kind::Month(0) => Kind::Month(due.day() as i8),
            Kind::Year(0, 0) => Kind::Year(due.month() as u8, due.day() as u8),
            k => k,
        };
        self
    }

    /// Texte lisible : « chaque lundi et jeudi », « le dernier jour du mois »…
    pub fn describe(&self, anchor: NaiveDate) -> String {
        let n = self.every.max(1);
        let mut s = match self.kind {
            Kind::Day if self.apres => tr!("{n} jour après avoir coché|{n} jours après avoir coché", n = n),
            Kind::Week(_) if self.apres => tr!("{n} semaine après avoir coché|{n} semaines après avoir coché", n = n),
            Kind::Month(_) | Kind::MonthNth(..) if self.apres => tr!("{n} mois après avoir coché|{n} mois après avoir coché", n = n),
            Kind::Year(..) if self.apres => tr!("{n} an après avoir coché|{n} ans après avoir coché", n = n),
            Kind::Day if n == 1 => tr!("tous les jours").to_string(),
            Kind::Day => tr!("tous les {n} jours", n = n),
            Kind::Week(m) if m == OUVRES && n == 1 => tr!("les jours ouvrés").to_string(),
            Kind::Week(m) => {
                let m = if m == 0 { 1 << anchor.weekday().num_days_from_monday() } else { m };
                let names: Vec<&str> = (0..7).filter(|b| m & (1 << b) != 0).map(|b| jour(b)).collect();
                let list = match names.split_last() {
                    Some((last, rest)) if !rest.is_empty() => tr!("{a} et {b}", a = rest.join(", "), b = last),
                    _ => names.join(""),
                };
                match (n, self.kind) {
                    (1, _) => tr!("chaque {d}", d = list),
                    _ => tr!("toutes les {n} semaines : {d}", n = n, d = list),
                }
            }
            Kind::Month(d) => {
                let jour = match d {
                    -1 => tr!("le dernier jour").to_string(),
                    0 => tr!("le {d}", d = ordinal(anchor.day())),
                    d => tr!("le {d}", d = ordinal(d as u32)),
                };
                if n == 1 { tr!("{j} de chaque mois", j = jour) } else { tr!("{j}, tous les {n} mois", j = jour, n = n) }
            }
            Kind::MonthNth(r, wd) => {
                let j = tr!("le {r} {d}", r = rang(r), d = jour(wd as u32));
                if n == 1 { tr!("{j} de chaque mois", j = j) } else { tr!("{j}, tous les {n} mois", j = j, n = n) }
            }
            Kind::Year(..) if n == 1 => tr!("chaque année").to_string(),
            Kind::Year(..) => tr!("tous les {n} ans", n = n),
        };
        if let Some(u) = self.until {
            s += &tr!(", jusqu'au {d}", d = long_date(u));
        }
        s
    }
}

/// « 12 mars 2027 » / "Mar 12, 2027".
fn long_date(d: NaiveDate) -> String {
    const MOIS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    if crate::nlp::english() {
        return d.format("%b %-d, %Y").to_string();
    }
    format!("{} {} {}", d.day(), MOIS[d.month0() as usize], d.year())
}

fn jour(b: u32) -> &'static str {
    [tr!("lundi"), tr!("mardi"), tr!("mercredi"), tr!("jeudi"), tr!("vendredi"), tr!("samedi"), tr!("dimanche")][b as usize % 7]
}

fn rang(r: i8) -> &'static str {
    match r {
        1 => tr!("premier"),
        2 => tr!("deuxième"),
        3 => tr!("troisième"),
        4 => tr!("quatrième"),
        _ => tr!("dernier"),
    }
}

/// « 1er » / « 15 » en français ; « 1st », « 22nd », « 15th » en anglais.
fn ordinal(n: u32) -> String {
    if !crate::nlp::english() {
        return if n == 1 { "1er".into() } else { n.to_string() };
    }
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    /// Les `k` premières occurrences depuis `from`, comme l'appli : chaque suivante part de la
    /// précédente.
    fn suite(r: &Recur, from: NaiveDate, k: usize) -> Vec<NaiveDate> {
        let mut out = vec![];
        let mut cur = r.first_from(from);
        while let Some(x) = cur {
            out.push(x);
            if out.len() == k {
                break;
            }
            cur = r.next_after(x, x);
        }
        out
    }

    #[test]
    fn tableau_de_dates() {
        // (règle, point de départ, occurrences attendues)
        let lundi = 0b1;
        let cas: Vec<(Recur, NaiveDate, Vec<NaiveDate>)> = vec![
            // tous les jours, à cheval sur la fin d'année
            (Recur::new(Kind::Day, 1), d(2026, 12, 30), vec![d(2026, 12, 30), d(2026, 12, 31), d(2027, 1, 1)]),
            (Recur::new(Kind::Day, 3), d(2026, 2, 26), vec![d(2026, 2, 26), d(2026, 3, 1), d(2026, 3, 4)]),
            // changements d'heure (29 mars et 25 octobre 2026) : un jour par jour
            (Recur::new(Kind::Day, 1), d(2026, 3, 28), vec![d(2026, 3, 28), d(2026, 3, 29), d(2026, 3, 30)]),
            (Recur::new(Kind::Day, 1), d(2026, 10, 24), vec![d(2026, 10, 24), d(2026, 10, 25), d(2026, 10, 26)]),
            // jours ouvrés : un jeudi, puis le week-end sauté
            (Recur::new(Kind::Week(OUVRES), 1), d(2026, 12, 17), vec![d(2026, 12, 17), d(2026, 12, 18), d(2026, 12, 21), d(2026, 12, 22)]),
            // départ un samedi : premier jour ouvré = lundi
            (Recur::new(Kind::Week(OUVRES), 1), d(2026, 12, 19), vec![d(2026, 12, 21), d(2026, 12, 22)]),
            // tous les lundis, depuis un mercredi
            (Recur::new(Kind::Week(lundi), 1), d(2026, 12, 16), vec![d(2026, 12, 21), d(2026, 12, 28), d(2027, 1, 4)]),
            // lundi et jeudi
            (Recur::new(Kind::Week(0b1001), 1), d(2026, 12, 16), vec![d(2026, 12, 17), d(2026, 12, 21), d(2026, 12, 24)]),
            // toutes les 2 semaines le jour de départ (un mercredi)
            (Recur::new(Kind::Week(0), 2), d(2026, 12, 16), vec![d(2026, 12, 16), d(2026, 12, 30), d(2027, 1, 13)]),
            // toutes les 2 semaines lundi et vendredi, départ mercredi : semaine suivante sautée
            (Recur::new(Kind::Week(0b10001), 2), d(2026, 12, 16), vec![d(2026, 12, 18), d(2026, 12, 28), d(2027, 1, 1), d(2027, 1, 11)]),
            // le 1er du mois, le 15, le 31 (mois courts = dernier jour)
            (Recur::new(Kind::Month(1), 1), d(2026, 12, 16), vec![d(2027, 1, 1), d(2027, 2, 1)]),
            (Recur::new(Kind::Month(15), 1), d(2026, 12, 16), vec![d(2027, 1, 15), d(2027, 2, 15)]),
            (Recur::new(Kind::Month(31), 1), d(2027, 1, 20), vec![d(2027, 1, 31), d(2027, 2, 28), d(2027, 3, 31), d(2027, 4, 30)]),
            (Recur::new(Kind::Month(31), 1), d(2028, 1, 31), vec![d(2028, 1, 31), d(2028, 2, 29), d(2028, 3, 31)]),
            (Recur::new(Kind::Month(30), 1), d(2028, 1, 31), vec![d(2028, 2, 29), d(2028, 3, 30)]),
            // dernier jour du mois, toutes les 2 mois, bissextile
            (Recur::new(Kind::Month(-1), 1), d(2027, 12, 31), vec![d(2027, 12, 31), d(2028, 1, 31), d(2028, 2, 29), d(2028, 3, 31)]),
            (Recur::new(Kind::Month(-1), 2), d(2028, 1, 10), vec![d(2028, 1, 31), d(2028, 3, 31), d(2028, 5, 31)]),
            // même jour du mois que le départ, le 31
            (Recur::new(Kind::Month(0), 1).pinned(d(2026, 12, 31)), d(2026, 12, 31), vec![d(2026, 12, 31), d(2027, 1, 31), d(2027, 2, 28), d(2027, 3, 31)]),
            // premier lundi, dernier vendredi, deuxième mardi
            (Recur::new(Kind::MonthNth(1, 0), 1), d(2026, 12, 16), vec![d(2027, 1, 4), d(2027, 2, 1), d(2027, 3, 1)]),
            (Recur::new(Kind::MonthNth(-1, 4), 1), d(2026, 12, 16), vec![d(2026, 12, 25), d(2027, 1, 29), d(2027, 2, 26)]),
            (Recur::new(Kind::MonthNth(2, 1), 1), d(2026, 12, 1), vec![d(2026, 12, 8), d(2027, 1, 12)]),
            // chaque année, le 29 février
            (Recur::new(Kind::Year(0, 0), 1).pinned(d(2028, 2, 29)), d(2028, 2, 29), vec![d(2028, 2, 29), d(2029, 2, 28), d(2030, 2, 28), d(2031, 2, 28), d(2032, 2, 29)]),
            (Recur::new(Kind::Year(0, 0), 2), d(2026, 12, 25), vec![d(2026, 12, 25), d(2028, 12, 25)]),
            // « toutes les 2 semaines le mardi » commence mardi prochain, puis tous les 14 jours
            (Recur::new(Kind::Week(0b10), 2), d(2026, 12, 16), vec![d(2026, 12, 22), d(2027, 1, 5), d(2027, 1, 19)]),
            // « tous les 2 mois le 15 » commence le 15 prochain
            (Recur::new(Kind::Month(15), 2), d(2026, 12, 16), vec![d(2027, 1, 15), d(2027, 3, 15), d(2027, 5, 15)]),
        ];
        for (r, from, attendu) in cas {
            assert_eq!(suite(&r, from, attendu.len()), attendu, "{:?} depuis {from}", r);
        }
    }

    #[test]
    fn occurrence_manquee_une_seule() {
        // « tous les lundis » finie en retard : la suivante est après aujourd'hui, jamais une pile
        let r = Recur::new(Kind::Week(0b1), 1);
        let due = d(2026, 12, 7);
        let apres_vacances = d(2026, 12, 30); // mercredi, 3 semaines plus tard
        assert_eq!(r.next_after(due, due.max(apres_vacances)), Some(d(2027, 1, 4)));
        // finie en avance : la suivante suit l'échéance, pas aujourd'hui
        assert_eq!(r.next_after(due, due.max(d(2026, 12, 3))), Some(d(2026, 12, 14)));
        // tous les jours, 400 jours de retard : un seul pas
        let jour = Recur::new(Kind::Day, 1);
        assert_eq!(jour.next_after(d(2025, 1, 1), d(2026, 2, 5)), Some(d(2026, 2, 6)));
        // toutes les 3 semaines : le rythme du départ est gardé
        let r3 = Recur::new(Kind::Week(0), 3);
        assert_eq!(r3.next_after(d(2026, 12, 2), d(2027, 1, 20)), Some(d(2027, 2, 3)));
    }

    #[test]
    fn apres_avoir_coche() {
        let r = |k, n| Recur { apres: true, ..Recur::new(k, n) };
        // en retard, en avance ou à l'heure : seul le jour de la coche compte
        for due in [d(2026, 12, 1), d(2026, 12, 19), d(2026, 12, 30)] {
            assert_eq!(r(Kind::Day, 10).suivante(due, d(2026, 12, 19)), Some(d(2026, 12, 29)));
        }
        assert_eq!(r(Kind::Week(0), 2).suivante(d(2026, 12, 1), d(2026, 12, 19)), Some(d(2027, 1, 2)));
        assert_eq!(r(Kind::Month(0), 1).suivante(d(2026, 12, 1), d(2027, 1, 31)), Some(d(2027, 2, 28)));
        assert_eq!(r(Kind::Year(0, 0), 1).suivante(d(2026, 12, 1), d(2028, 2, 29)), Some(d(2029, 2, 28)));
        let mut fin = r(Kind::Day, 10);
        fin.until = Some(d(2026, 12, 28));
        assert_eq!(fin.suivante(d(2026, 12, 1), d(2026, 12, 19)), None);
        assert_eq!(r(Kind::Week(0), 1).pinned(d(2026, 12, 19)), r(Kind::Week(0), 1));
        assert_eq!(r(Kind::Day, 1).describe(d(2026, 12, 19)), "1 jour après avoir coché");
        assert_eq!(r(Kind::Month(0), 3).describe(d(2026, 12, 19)), "3 mois après avoir coché");
    }

    #[test]
    fn fin_facultative() {
        let mut r = Recur::new(Kind::Week(0b1), 1);
        r.until = Some(d(2026, 12, 28));
        assert_eq!(suite(&r, d(2026, 12, 14), 9), vec![d(2026, 12, 14), d(2026, 12, 21), d(2026, 12, 28)]);
        assert_eq!(r.next_after(d(2026, 12, 14), d(2026, 12, 28)), None);
    }

    #[test]
    fn lecture_des_anciens_fichiers() {
        // règle écrite avec des champs en moins ou en plus : lue sans erreur
        let r: Recur = serde_json::from_str(r#"{"kind":{"Week":5}}"#).unwrap();
        assert_eq!((r.kind, r.every, r.until), (Kind::Week(5), 1, None));
        let r: Recur = serde_json::from_str(&serde_json::to_string(&Recur::new(Kind::MonthNth(-1, 4), 2)).unwrap()).unwrap();
        assert_eq!(r, Recur::new(Kind::MonthNth(-1, 4), 2));
    }

    #[test]
    fn texte_de_la_regle() {
        let a = d(2026, 12, 16); // mercredi
        assert_eq!(Recur::new(Kind::Day, 1).describe(a), "tous les jours");
        assert_eq!(Recur::new(Kind::Week(OUVRES), 1).describe(a), "les jours ouvrés");
        assert_eq!(Recur::new(Kind::Week(0b1001), 1).describe(a), "chaque lundi et jeudi");
        assert_eq!(Recur::new(Kind::Week(0), 1).describe(a), "chaque mercredi");
        assert_eq!(Recur::new(Kind::Week(0), 2).describe(a), "toutes les 2 semaines : mercredi");
        assert_eq!(Recur::new(Kind::Month(1), 1).describe(a), "le 1er de chaque mois");
        assert_eq!(Recur::new(Kind::Month(-1), 1).describe(a), "le dernier jour de chaque mois");
        assert_eq!(Recur::new(Kind::MonthNth(1, 0), 1).describe(a), "le premier lundi de chaque mois");
        assert_eq!(Recur::new(Kind::Year(0, 0), 1).describe(a), "chaque année");
        let mut r = Recur::new(Kind::Day, 2);
        r.until = Some(d(2027, 3, 12));
        assert_eq!(r.describe(a), "tous les 2 jours, jusqu'au 12 mars 2027");
    }
}
