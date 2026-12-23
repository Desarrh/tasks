//! Dessin, style « registre » (maquette A) : rail des vues et des listes | échéancier en tableau
//! groupé par échéance | détail de la tâche ; barre d'état en bas. Mêmes nombres que
//! `socle/examples/maquettes_taches.rs` (`taches_registre`).

use super::*;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Align2, CornerRadius, FontId, Frame, Id, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use socle::icons::{self, Look};
use socle::ui::raccourcis::{Entree, Raccourci};

const RAIL: f32 = 212.0;
const DETAIL: f32 = 330.0;
const ETAT: f32 = 26.0;
const LIGNE: f32 = 38.0;
/// Sous cette largeur de fenêtre, le rail ne s'affiche plus qu'à la demande.
const RAIL_MIN: f32 = 560.0;
/// Largeur minimale de la liste à côté du panneau de détail ; en dessous, il la remplace.
const LISTE_MIN: f32 = 320.0;

fn f(s: f32) -> FontId {
    FontId::proportional(s)
}
fn fb(s: f32) -> FontId {
    FontId::new(s, theme::bold())
}
fn fd(s: f32) -> FontId {
    FontId::new(s, theme::display())
}
/// Facteur des rayons (coins choisis dans Apparence / 14, le rayon de l'identité TACHES) ; mis à
/// jour à chaque image, 1 sans personnalisation.
static COINS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

fn cr(r: f32) -> CornerRadius {
    let k = f32::from_bits(COINS.load(std::sync::atomic::Ordering::Relaxed));
    CornerRadius::same((r * k).round().clamp(0.0, 255.0) as u8)
}

fn texte(ui: &Ui, pos: Pos2, al: Align2, s: &str, font: FontId, c: Color32) -> Rect {
    ui.painter().text(pos, al, s, font, c)
}

/// Texte tronqué (« … ») à `max` points, posé à gauche ou à droite de `pos`.
fn texte_max(ui: &Ui, pos: Pos2, al: Align2, s: &str, font: FontId, c: Color32, max: f32) -> Rect {
    let g = socle::ui::trunc(ui, s, font, c, max.max(10.0));
    let r = al.anchor_size(pos, g.size());
    ui.painter().galley(r.min, g, c);
    r
}

fn trait_h(ui: &Ui, x0: f32, x1: f32, y: f32, c: Color32) {
    ui.painter().line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, c));
}

fn trait_v(ui: &Ui, x: f32, y0: f32, y1: f32, c: Color32) {
    ui.painter().line_segment([pos2(x, y0), pos2(x, y1)], Stroke::new(1.0, c));
}

fn icone(ui: &Ui, c: Pos2, taille: f32, ic: Icon, col: Color32) {
    icons::paint(ui.painter(), Rect::from_center_size(c, vec2(taille, taille)), ic, col);
}

/// Barre de progression fine et nette.
fn jauge(ui: &Ui, r: Rect, v: f32, fond: Color32, plein: Color32) {
    ui.painter().rect_filled(r, cr(1.0), fond);
    ui.painter().rect_filled(Rect::from_min_max(r.min, pos2(r.left() + r.width() * v.clamp(0.0, 1.0), r.bottom())), cr(1.0), plein);
}

/// Coche ronde : vide, faite, ou compteur (arc + nombre).
fn coche(ui: &Ui, c: Pos2, rayon: f32, t: &Task, p: &Colors, survol: bool) {
    let pt = ui.painter();
    if t.is_done() {
        pt.circle_filled(c, rayon, p.accent);
        icone(ui, c, rayon * 1.3, Icon::Check, p.on_accent);
    } else if t.target > 0 {
        pt.circle_stroke(c, rayon, Stroke::new(1.4, p.border));
        let frac = t.count as f32 / t.target as f32;
        if frac > 0.0 {
            let pas = (40.0 * frac).ceil() as usize + 1;
            let pts: Vec<Pos2> = (0..pas)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac * i as f32 / (pas - 1) as f32;
                    c + vec2(a.cos(), a.sin()) * rayon
                })
                .collect();
            pt.add(egui::Shape::line(pts, Stroke::new(2.5, p.accent)));
        }
        pt.text(c, Align2::CENTER_CENTER, t.count.to_string(), f(rayon * 1.05), p.text);
    } else {
        pt.circle_stroke(c, rayon, Stroke::new(1.4, if survol { p.accent } else { p.muted }));
    }
}

/// Petit bouton icône (infobulle), sans fond au repos.
fn bouton(ui: &mut Ui, r: Rect, id: Id, ic: Icon, col: Color32, p: &Colors, tip: &str) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, cr(4.0), p.hover_bg);
    }
    icons::paint(ui.painter(), r.shrink((r.width() - 14.0).max(0.0) / 2.0), ic, if resp.hovered() { p.text } else { col });
    resp.on_hover_text(tip)
}

/// « 14:00 » si le rappel tombe le jour affiché, sinon « 14/12 9:00 ».
fn heure_rappel(r: NaiveDateTime, jour: Option<NaiveDate>) -> String {
    use chrono::Datelike;
    let heure = nlp::heure(r.time());
    if Some(r.date()) == jour {
        return heure;
    }
    let (a, b) = if nlp::english() { (r.month(), r.day()) } else { (r.day(), r.month()) };
    format!("{a}/{b} {heure}")
}

/// Bouton du panneau des rappels, à droite de `pos` (son milieu gauche).
fn bouton_rappel(ui: &mut Ui, p: &Colors, id: Id, pos: Pos2, k: f32, s: &str, principal: bool) -> egui::Response {
    let g = ui.painter().layout_no_wrap(s.to_string(), if principal { fb(13.0) } else { f(13.0) }, if principal { p.on_accent } else { p.text });
    let r = Rect::from_min_size(pos - vec2(0.0, 14.0 * k), vec2(g.size().x + 24.0, 28.0 * k));
    let resp = ui.interact(r, id, Sense::click());
    let fond = if principal { p.accent.gamma_multiply(if resp.hovered() { 0.85 } else { 1.0 }) } else if resp.hovered() { p.hover_bg } else { p.soft };
    ui.painter().rect_filled(r, cr(6.0), fond);
    ui.painter().galley(r.center() - g.size() / 2.0, g, p.text);
    resp
}

/// Texte dont les adresses web sont à la couleur d'accent.
fn texte_et_liens(s: &str, font: &FontId, col: Color32, accent: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut i = 0;
    let mut mettre = |a: &str, c| job.append(a, 0.0, TextFormat { font_id: font.clone(), color: c, ..Default::default() });
    for r in crate::liens::trouver(s) {
        mettre(&s[i..r.start], col);
        mettre(&s[r.clone()], accent);
        i = r.end;
    }
    mettre(&s[i..], col);
    job
}

/// Champ à plusieurs lignes (titre, note) : un clic sur une adresse l'ouvre, ailleurs on écrit.
#[allow(clippy::too_many_arguments)]
fn champ_liens(ui: &mut Ui, zone: Rect, id: Id, texte: &mut String, font: FontId, col: Color32, p: &Colors, lignes: usize, vide: &str) -> egui::Response {
    let accent = p.accent;
    let f2 = font.clone();
    let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, l: f32| {
        let mut job = texte_et_liens(buf.as_str(), &f2, col, accent);
        job.wrap.max_width = l;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let avant = ui.memory(|m| m.has_focus(id));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(zone));
    let champ = egui::TextEdit::multiline(texte).id(id).desired_rows(lignes).desired_width(zone.width()).font(font).frame(Frame::NONE).margin(Margin::ZERO).hint_text(RichText::new(vide).color(p.muted)).layouter(&mut layouter);
    let out = champ.show(&mut cu);
    let resp = out.response.response;
    if let Some(pos) = resp.hover_pos() {
        let v = pos - out.galley_pos;
        let i = out.galley.cursor_from_pos(v).index;
        let dessus = out.galley.rect.contains(v.to_pos2());
        let sous = |r: &std::ops::Range<usize>| (texte[..r.start].chars().count()..texte[..r.end].chars().count()).contains(&i.into());
        if let Some(r) = crate::liens::trouver(texte).into_iter().find(|r| dessus && sous(r)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                crate::liens::ouvrir(&texte[r]);
                if !avant {
                    resp.surrender_focus();
                }
            }
        }
    }
    resp
}

/// Lignes d'un texte collé, sans puces, cases ni lignes vides.
fn lignes_collees(s: &str) -> impl Iterator<Item = &str> {
    s.lines()
        .map(|l| {
            let mut l = l.trim();
            for puce in ["- ", "* ", "• ", "[ ] ", "[x] ", "☐ "] {
                l = l.strip_prefix(puce).unwrap_or(l).trim_start();
            }
            l
        })
        .filter(|l| !l.is_empty())
}

/// Titre d'un groupe d'échéance (`App::rang`).
fn nom_groupe(rang: u8) -> &'static str {
    match rang {
        0 => tr!("En retard"),
        1 => tr!("Aujourd'hui"),
        2 => tr!("Demain"),
        3 => tr!("Cette semaine"),
        4 => tr!("Plus tard"),
        _ => tr!("Sans date"),
    }
}

impl App {
    /// Taille du texte (au moins 1 : les positions suivent un texte agrandi, jamais rétréci).
    pub(super) fn k(&self) -> f32 {
        self.hab.apparence.taille_texte.max(1.0)
    }

    /// Hauteur d'une ligne de tâche : 29 points × densité × taille du texte.
    fn ligne(&self) -> f32 {
        (LIGNE * self.hab.densite() * self.k()).round()
    }

    pub fn frame(&mut self, root: &mut Ui) {
        let ctx = root.ctx().clone();
        self.hab.debut(&ctx);
        if self.blocage.is_some() {
            return self.blocage_ui(root);
        }
        self.maj_debut(&ctx);
        COINS.store((f32::from(self.hab.arrondi()) / f32::from(theme::identite::TACHES.perso.arrondi)).to_bits(), std::sync::atomic::Ordering::Relaxed);
        let k = self.k();
        let p = *self.hab.palette();
        if p != self.pal {
            self.pal = p;
            no_blink(&ctx);
        }
        let n = now();
        self.anim.retain(|(_, t)| super::instant().saturating_duration_since(*t) < Duration::from_millis(700));
        if !self.anim.is_empty() {
            ctx.request_repaint();
        }
        if let Some(t) = self.sel
            && self.data.get(t).is_none() {
                self.sel = None;
            }
        if self.sel.is_none_or(|s| !self.choix.contains(&s)) || self.choix.iter().any(|i| self.data.get(*i).is_none()) {
            self.choix.clear();
        }
        if self.step_for.is_some() && self.step_for != self.sel {
            self.poser_etape();
        }
        self.ranger(n);
        let cmds = self.commands();
        self.palette.handle_shortcut(&ctx);
        if let Some(id) = self.palette.show(&ctx, &self.pal, &cmds) {
            self.run(&ctx, &id);
        }
        socle::ui::help_window(&ctx, &self.pal, &mut self.help, &cmds);
        let modal = self.palette.is_open() || self.help || self.settings_open || self.confirm_delete_list.is_some() || self.sauvegardes.is_some();
        if !modal {
            self.keys(&ctx);
            self.hab.gerer_depot(&ctx);
        }
        if self.settings_open {
            self.settings_ui(&ctx);
        }
        if let Some(l) = self.confirm_delete_list {
            self.confirm_list_ui(&ctx, l);
        }
        if self.sauvegardes.is_some() {
            self.sauvegardes_ui(&ctx);
        }
        let pal = self.pal;
        let mut acts: Vec<Act> = Vec::new();
        // une seule surface de verre (toute la fenêtre) quand il y a une image de fond
        self.hab.marquer(&ctx, ctx.content_rect(), 0.0);

        egui::Panel::bottom("etat").exact_size((ETAT * k).round()).resizable(false).show_separator_line(false).frame(Frame::NONE.fill(pal.chrome).inner_margin(Margin::symmetric(16, 0))).show(root, |ui| {
            self.barre_etat(ui);
        });
        // place disponible, en points à la taille du texte : le rail puis la liste s'effacent
        // quand elle manque, rien ne se superpose
        let l = ctx.content_rect().width() / k;
        let suggere = self.suggest_open && self.view == View::MyDay;
        self.volet_plein = l - DETAIL < LISTE_MIN;
        let volet = suggere || (self.sel.is_some() && (!self.volet_plein || self.detail_ouvert));
        if self.sel.is_none() {
            self.detail_ouvert = false;
        }
        self.sans_rail = l < RAIL_MIN || (volet && !self.volet_plein && l - RAIL - DETAIL < LISTE_MIN);
        if !self.sans_rail {
            self.rail_ouvert = false;
            egui::Panel::left("barre").exact_size((RAIL * k).round()).resizable(false).show_separator_line(false).frame(Frame::NONE.fill(pal.side)).show(root, |ui| {
                self.rail(ui, &mut acts);
            });
        }
        if volet && !self.volet_plein {
            egui::Panel::right("detail").exact_size((DETAIL * k).round()).resizable(false).show_separator_line(false).frame(Frame::NONE.fill(pal.surface)).show(root, |ui| {
                let r = ui.max_rect();
                trait_v(ui, r.left(), r.top(), r.bottom(), pal.border);
                self.volet(ui, suggere, &mut acts, n);
            });
        }
        let fond = if self.rail_ouvert { pal.side } else if volet && self.volet_plein { pal.surface } else { pal.bg };
        egui::CentralPanel::default().frame(Frame::NONE.fill(fond)).show(root, |ui| {
            if self.rail_ouvert {
                self.rail(ui, &mut acts);
            } else if volet && self.volet_plein {
                self.volet(ui, suggere, &mut acts, n);
            } else if self.view == View::Pomodoro {
                self.pomo_view(ui);
            } else if self.view == View::Corbeille {
                self.corbeille_view(ui, &mut acts);
            } else {
                self.main(ui, &mut acts, n);
            }
        });
        for a in acts {
            self.apply(a);
        }
        // avancement ou erreur d'une installation, en bas de la fenêtre, au-dessus de la barre d'état
        egui::Area::new(Id::unique("maj-bandeau")).order(egui::Order::Foreground).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -(ETAT * k + 10.0))).show(&ctx, |ui| {
            ui.set_max_width((ctx.content_rect().width() - 40.0).clamp(320.0, 560.0));
            self.maj.bandeau(ui, &pal);
        });
        // étiquette qui suit la souris pendant un glisser
        if let Some(d) = egui::DragAndDrop::payload::<DragTask>(&ctx)
            && let (Some(pos), Some(t)) = (ctx.pointer_latest_pos(), self.data.get(d.0)) {
                egui::Area::new(Id::unique("glisse")).order(egui::Order::Tooltip).fixed_pos(pos + vec2(14.0, 6.0)).interactable(false).show(&ctx, |ui| {
                    Frame::new().fill(self.hab.palette_base().surface).stroke(Stroke::new(1.0, pal.accent)).corner_radius(cr(6.0)).inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                        let k = self.groupe(d.0).len();
                        let s = if k > 1 { tr!("{n} tâche|{n} tâches", n = k) } else { t.title.clone() };
                        ui.label(RichText::new(s).color(pal.text));
                    });
                });
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        if self.hab.modifie() {
            self.data.settings.apparence = self.hab.apparence.clone();
            self.touch();
        }
        self.noter();
    }

    /// Le fichier de tâches n'a pas pu être lu : à la place de tout le reste, de quoi repartir.
    fn blocage_ui(&mut self, root: &mut Ui) {
        self.pal = *self.hab.palette();
        let p = self.pal;
        let today = self.today;
        let Some(b) = &self.blocage else { return };
        let mut choix: Option<Option<PathBuf>> = None;
        let mut dossier = false;
        self.hab.marquer(root.ctx(), root.ctx().content_rect(), 0.0);
        egui::CentralPanel::default().frame(Frame::NONE.fill(p.bg).inner_margin(Margin::same(20))).show(root, |ui| {
            let haut = ui.available_height();
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let bouton = |ui: &mut Ui, s: &str, plein: bool| {
                        let t = RichText::new(s).font(if plein { fb(13.5) } else { f(13.5) }).color(if plein { p.on_accent } else { p.text });
                        ui.add(egui::Button::new(t).fill(if plein { p.accent } else { p.soft }).min_size(vec2(0.0, 32.0)).wrap()).clicked()
                    };
                    ui.add_space((haut * 0.22).min(150.0));
                    ui.label(RichText::new(if b.abime { tr!("Fichier de tâches illisible") } else { tr!("Fichier de tâches occupé") }).font(fd(22.0)).color(p.text));
                    ui.add_space(4.0);
                    ui.label(RichText::new(if b.abime { tr!("Il est gardé tel quel.") } else { tr!("Un autre programme le tient. Nouvel essai chaque seconde.") }).color(p.muted));
                    ui.add_space(16.0);
                    for (i, s) in b.sauvegardes.iter().take(3).enumerate() {
                        let jour = if s.jour == today { tr!("aujourd'hui").to_string() } else { long_date(s.jour) };
                        if bouton(ui, &tr!("Reprendre {jour} : {n} tâche|Reprendre {jour} : {n} tâches", jour = jour, n = s.taches), i == 0) {
                            choix = Some(Some(s.path.clone()));
                        }
                    }
                    if b.abime && bouton(ui, tr!("Repartir d'une liste vide"), false) {
                        choix = Some(None);
                    }
                    if bouton(ui, tr!("Ouvrir le dossier"), false) {
                        dossier = true;
                    }
                    ui.add_space(12.0);
                    self.toasts.ui(ui, &p);
                });
            });
        });
        if dossier {
            montrer_dossier(&self.path, true);
        }
        if let Some(par) = choix {
            self.debloquer(par.as_deref());
        }
    }

    /// Panneau de droite : suggestions ou détail de la tâche choisie.
    fn volet(&mut self, ui: &mut Ui, suggere: bool, acts: &mut Vec<Act>, n: NaiveDateTime) {
        if suggere {
            self.suggestions_ui(ui, acts, n);
        } else if let Some(id) = self.sel {
            self.detail(ui, id, acts, n);
        }
    }

    /// Titre d'une vue, précédé du bouton qui ramène le rail quand il est caché.
    fn titre_vue(&mut self, ui: &mut Ui, x: f32, y: f32, max: f32) -> Rect {
        let p = self.pal;
        let mut x = x;
        if self.sans_rail {
            if bouton(ui, Rect::from_center_size(pos2(x + 10.0, y + 2.0), vec2(28.0, 28.0)), Id::unique("rail-ouvrir"), Icon::Panel, p.muted, &p, tr!("Listes")).clicked() {
                // juste à l'étroit à cause du panneau : le fermer suffit
                if ui.ctx().content_rect().width() / self.k() >= RAIL_MIN {
                    (self.sel, self.suggest_open) = (None, false);
                } else {
                    self.rail_ouvert = true;
                }
            }
            x += 36.0;
        }
        texte_max(ui, pos2(x, y), Align2::LEFT_CENTER, &self.view_title(), fd(30.0), p.text, max - if self.sans_rail { 36.0 } else { 0.0 })
    }

    /// Marges d'une vue : plus fines quand la place manque.
    fn marges(main: Rect) -> (f32, f32) {
        if main.width() < 520.0 { (main.left() + 16.0, main.right() - 16.0) } else { (main.left() + 28.0, main.right() - 24.0) }
    }

    // ------------------------------------------------------------------ barre d'état

    fn barre_etat(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let r = ui.max_rect();
        // à l'étroit, un message prend la place des icônes ; ailleurs il s'arrête avant elles
        let etroit = r.width() < 480.0;
        let message = self.toasts.current().is_some();
        trait_h(ui, r.left() - 16.0, r.right() + 16.0, r.top(), p.border);
        ui.horizontal_centered(|ui| {
            if message {
                let l = if etroit { r.width() } else { r.width() - 260.0 };
                ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(r.min, vec2(l, r.height()))).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    self.toasts.ui(ui, &p);
                });
                if etroit {
                    return;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let b = |ui: &mut Ui, ic: Icon, tip: &str| {
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    bouton(ui, r, Id::unique(("etat", tip)), ic, p.muted, &p, tip).clicked()
                };
                if b(ui, Icon::Help, &format!("{}  F1", tr!("Aide"))) {
                    self.help = true;
                }
                if b(ui, Icon::Settings, &format!("{}  {}", tr!("Réglages"), socle::i18n::keys("Ctrl+,"))) {
                    self.settings_open = true;
                    self.settings_tab = 0;
                }
                if b(ui, if p.dark { Icon::Sun } else { Icon::Moon }, tr!("Thème clair / sombre")) {
                    let ctx = ui.ctx().clone();
                    self.flip_theme(&ctx);
                }
                let son = if self.data.settings.sons { Icon::Volume } else { Icon::Mute };
                if b(ui, son, tr!("Sons")) {
                    self.data.settings.sons = !self.data.settings.sons;
                    self.touch();
                }
                if b(ui, Icon::Command, &format!("{}  Ctrl+K", tr!("Commandes"))) {
                    self.palette.open();
                }
                // toujours visible, quelle que soit la vue : un clic installe
                self.maj.pastille(ui, &p);
            });
        });
    }

    // ------------------------------------------------------------------ rail

    /// Champ de recherche : dans le rail, ou dans la vue Recherche quand le rail est caché.
    fn champ_recherche(&mut self, ui: &mut Ui, sr: Rect) {
        let p = self.pal;
        let sid = Id::unique("recherche");
        let focus = ui.memory(|m| m.has_focus(sid));
        ui.painter().rect(sr, cr(6.0), p.bg, Stroke::new(1.0, if focus { p.accent } else { p.border }), StrokeKind::Inside);
        icone(ui, pos2(sr.left() + 16.0, sr.center().y), 14.0, Icon::Search, p.muted);
        let before = self.query.clone();
        let te = Rect::from_min_max(pos2(sr.left() + 30.0, sr.top() + 6.0), pos2(sr.right() - 8.0, sr.bottom() - 6.0));
        let r = ui.place(te, egui::TextEdit::singleline(&mut self.query).id(sid).frame(Frame::NONE).margin(Margin::ZERO).font(f(13.0)).hint_text(RichText::new(tr!("Rechercher")).color(p.muted)));
        let r = r.on_hover_text("Ctrl+F");
        if self.focus_search {
            r.request_focus();
            self.focus_search = false;
        }
        if self.query != before && !self.query.is_empty() && self.view != View::Search {
            self.set_view(View::Search);
        }
        if r.has_focus() && self.query.is_empty() && self.view == View::Search && ui.input(|i| i.key_pressed(Key::Escape)) {
            let v = self.prev_view;
            self.set_view(v);
        }
        if r.gained_focus() && !self.query.is_empty() {
            self.set_view(View::Search);
        }
    }

    fn rail(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        let rail = ui.max_rect();
        let ligne = p.border;
        trait_v(ui, rail.right(), rail.top(), rail.bottom(), ligne);
        let x0 = rail.left() + 16.0;
        let x1 = rail.right() - 14.0;

        // recherche
        let sr = Rect::from_min_max(pos2(x0 - 4.0, rail.top() + 16.0), pos2(x1 + 4.0, rail.top() + 46.0));
        self.champ_recherche(ui, sr);

        // vues
        // pas des lignes du rail : 32 points × densité × taille du texte
        let pas = (32.0 * self.hab.densite() * self.k()).round();
        let mut y = rail.top() + 70.0 * self.k();
        let vues = [(View::MyDay, Icon::Sun, tr!("Ma journée")), (View::Important, Icon::Star, tr!("Important")), (View::Planned, Icon::Clock, tr!("Planifié")), (View::List(DEFAULT_LIST), Icon::Home, "")];
        for (v, ic, nom) in vues {
            let nom = if nom.is_empty() { self.data.list_name(DEFAULT_LIST).to_string() } else { nom.to_string() };
            let r = Rect::from_min_max(pos2(rail.left() + 8.0, y - pas / 2.0 + 1.0), pos2(rail.right() - 8.0, y + pas / 2.0 - 1.0));
            let resp = ui.interact(r, Id::unique(("vue", format!("{v:?}"))), Sense::click());
            let depot = resp.dnd_hover_payload::<DragTask>().is_some();
            self.ligne_rail(ui, r, &resp, self.view == v || depot, Some(ic), &nom, self.count(v));
            if resp.clicked() {
                self.set_view(v);
            }
            if let Some(d) = resp.dnd_release_payload::<DragTask>() {
                self.drop_on(v, d.0);
            }
            y += pas;
        }
        y += 12.0;
        texte(ui, pos2(x0, y), Align2::LEFT_CENTER, &tr!("Listes").to_uppercase(), fb(11.0), p.muted);
        y += 11.0;

        // listes perso (défilent si elles sont nombreuses), puis « Nouvelle liste »
        let py = rail.bottom() - 70.0;
        let zone = Rect::from_min_max(pos2(rail.left(), y), pos2(rail.right(), py - 18.0));
        let lists: Vec<(u64, String, String)> = self.data.lists.iter().filter(|l| l.id != DEFAULT_LIST).map(|l| (l.id, l.name.clone(), l.icon.clone())).collect();
        let mut cu = ui.new_child(UiBuilder::new().max_rect(zone));
        egui::ScrollArea::vertical().id_salt("listes").auto_shrink([false, false]).show(&mut cu, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            for (id, name, icon) in lists {
                let (row, resp) = ui.allocate_exact_size(vec2(w, pas - 2.0), Sense::click_and_drag());
                let r = Rect::from_min_max(pos2(row.left() + 8.0, row.top()), pos2(row.right() - 8.0, row.bottom()));
                if let Some((rid, text)) = &mut self.rename
                    && *rid == id {
                        let te = ui.place(r.shrink2(vec2(16.0, 3.0)), egui::TextEdit::singleline(text).font(f(13.5)).id(Id::unique(("renommer", id))));
                        if !te.has_focus() && !te.lost_focus() {
                            te.request_focus();
                        }
                        if te.lost_focus() {
                            let name = text.trim().to_string();
                            let esc = ui.input(|i| i.key_pressed(Key::Escape));
                            if !esc && !name.is_empty() {
                                if let Some(l) = self.data.lists.iter_mut().find(|l| l.id == id) {
                                    l.name = name;
                                }
                                self.touch();
                            }
                            self.rename = None;
                        }
                        continue;
                    }
                let v = View::List(id);
                let depot = resp.dnd_hover_payload::<DragTask>().is_some() || resp.dnd_hover_payload::<DragList>().is_some();
                // icône choisie, sinon un simple point (comme la maquette)
                let ic = (icon != "liste").then(|| list_icon(&icon));
                self.ligne_rail(ui, r, &resp, self.view == v || depot, ic, &name, self.count(v));
                if resp.clicked() {
                    self.set_view(v);
                }
                if resp.double_clicked() {
                    self.rename = Some((id, name.clone()));
                }
                if resp.dragged() {
                    resp.dnd_set_drag_payload(DragList(id));
                }
                if let Some(d) = resp.dnd_release_payload::<DragTask>() {
                    acts.push(Act::Tous(Geste::Deplacer(id), d.0));
                }
                if let Some(d) = resp.dnd_release_payload::<DragList>()
                    && d.0 != id {
                        self.data.move_list(d.0, id);
                        self.touch();
                    }
                self.list_menu(&resp, id);
            }
            ui.add_space(4.0);
            let (row, resp) = ui.allocate_exact_size(vec2(w, pas - 2.0), Sense::click());
            let c = if resp.hovered() { p.text } else { p.muted };
            let y = row.center().y;
            icone(ui, pos2(row.left() + 22.0, y), 14.0, Icon::Plus, c);
            texte(ui, pos2(row.left() + 40.0, y), Align2::LEFT_CENTER, tr!("Nouvelle liste"), f(13.0), c);
            if resp.on_hover_text(socle::i18n::keys("Ctrl+Maj+N")).clicked() {
                self.new_list();
            }
            // corbeille : seulement quand elle contient quelque chose
            if !self.data.corbeille.is_empty() || self.view == View::Corbeille {
                let (row, resp) = ui.allocate_exact_size(vec2(w, pas - 2.0), Sense::click());
                let r = Rect::from_min_max(pos2(row.left() + 8.0, row.top()), pos2(row.right() - 8.0, row.bottom()));
                self.ligne_rail(ui, r, &resp, self.view == View::Corbeille, Some(Icon::Trash), tr!("Corbeille"), self.data.corbeille.len());
                if resp.clicked() {
                    self.set_view(View::Corbeille);
                }
            }
        });

        // pomodoro en bas du rail : une ligne de chiffres, pas d'anneau
        let bloc = Rect::from_min_max(pos2(rail.left(), py - 14.0), pos2(rail.right(), rail.bottom()));
        let resp = ui.interact(bloc, Id::unique("rail-pomo"), Sense::click());
        if self.view == View::Pomodoro || resp.dnd_hover_payload::<DragTask>().is_some() {
            ui.painter().rect_filled(bloc, cr(0.0), p.sel_bg);
        } else if resp.hovered() {
            ui.painter().rect_filled(bloc, cr(0.0), p.hover_bg);
        }
        trait_h(ui, rail.left(), rail.right(), py - 14.0, ligne);
        let v = self.vue_pomo(false, false);
        let actif = self.pomo.is_some();
        let tete = if actif { format!("{} · {}", tr!("Pomodoro"), v.phase.split(" · ").next().unwrap_or_default()) } else { tr!("Pomodoro").to_string() };
        texte_max(ui, pos2(x0, py), Align2::LEFT_CENTER, &tete.to_uppercase(), fb(11.0), p.muted, x1 - x0);
        texte(ui, pos2(x0, py + 28.0), Align2::LEFT_CENTER, &v.temps, fd(26.0), if actif { p.text } else { p.muted });
        if self.pomo.as_ref().is_some_and(|x| !x.running()) {
            texte(ui, pos2(x1, py + 30.0), Align2::RIGHT_CENTER, tr!("en pause"), f(12.0), p.muted);
        }
        jauge(ui, Rect::from_min_size(pos2(x0, py + 48.0), vec2(x1 - x0, 3.0)), v.progres, p.soft, p.accent);
        if let Some(d) = resp.dnd_release_payload::<DragTask>() {
            self.drop_on(View::Pomodoro, d.0);
        }
        if resp.on_hover_text(format!("{}  Ctrl+0", tr!("Onglet Pomodoro"))).clicked() {
            self.set_view(View::Pomodoro);
        }
    }

    /// Une ligne du rail : surlignage, barre d'accent, icône (ou point), nom, compte.
    #[allow(clippy::too_many_arguments)]
    fn ligne_rail(&self, ui: &Ui, r: Rect, resp: &egui::Response, sel: bool, ic: Option<Icon>, nom: &str, k: usize) {
        let p = &self.pal;
        let x0 = r.left() + 8.0;
        let x1 = r.right() - 6.0;
        let y = r.center().y;
        if sel {
            ui.painter().rect_filled(r, cr(5.0), p.sel_bg);
            ui.painter().rect_filled(Rect::from_center_size(pos2(r.left() + 1.5, r.center().y), vec2(3.0, 16.0)), cr(1.0), p.accent);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, cr(5.0), p.hover_bg);
        }
        match ic {
            Some(ic) => icone(ui, pos2(x0 + 6.0, y), 15.0, ic, if sel { p.accent } else { p.muted }),
            None => {
                ui.painter().circle_filled(pos2(x0 + 6.0, y), 2.5, if sel { p.accent } else { p.muted });
            }
        }
        let kw = if k > 0 { texte(ui, pos2(x1, y), Align2::RIGHT_CENTER, &k.to_string(), f(12.5), p.muted).width() + 8.0 } else { 0.0 };
        texte_max(ui, pos2(x0 + 24.0, y), Align2::LEFT_CENTER, nom, if sel { fb(13.5) } else { f(13.5) }, p.text, x1 - kw - x0 - 24.0);
    }

    fn list_menu(&mut self, r: &egui::Response, id: u64) {
        r.context_menu(|ui| {
            if ui.button(tr!("Renommer   F2")).clicked() {
                self.rename = Some((id, self.data.list_name(id).to_string()));
                ui.close();
            }
            ui.menu_button(tr!("Icône"), |ui| {
                egui::Grid::new("icones").spacing(vec2(2.0, 2.0)).show(ui, |ui| {
                    for (i, (name, icon)) in LIST_ICONS.iter().enumerate() {
                        if icons::button(ui, *icon, 30.0, Look::tool(&self.pal), tr!(name)).clicked() {
                            if let Some(l) = self.data.lists.iter_mut().find(|l| l.id == id) {
                                l.icon = name.to_string();
                            }
                            self.touch();
                            ui.close();
                        }
                        if i % 5 == 4 {
                            ui.end_row();
                        }
                    }
                });
            });
            let i = self.data.lists.iter().position(|l| l.id == id).unwrap_or(0);
            if i > 1 && ui.button(tr!("Monter")).clicked() {
                self.data.lists.swap(i, i - 1);
                self.touch();
                ui.close();
            }
            if i + 1 < self.data.lists.len() && ui.button(tr!("Descendre")).clicked() {
                self.data.lists.swap(i, i + 1);
                self.touch();
                ui.close();
            }
            ui.separator();
            if ui.button(RichText::new(tr!("Supprimer la liste…")).color(self.pal.del)).clicked() {
                self.confirm_delete_list = Some(id);
                ui.close();
            }
        });
    }

    // ------------------------------------------------------------------ échéancier

    fn main(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, n: NaiveDateTime) {
        let p = self.pal;
        let main = ui.max_rect();
        let (mx0, mx1) = Self::marges(main);
        self.ranger(n); // une touche vient peut-être de changer de vue
        let (act, done, masquees) = (self.affiche.act.clone(), self.affiche.done.clone(), self.affiche.masquees.clone());

        // en-tête : titre affiche, compte, date. La date raccourcit, puis disparaît, avant le titre
        let large = |ui: &Ui, s: &str, font: FontId| ui.painter().layout_no_wrap(s.to_string(), font, p.text).size().x;
        let eclair = if self.view == View::MyDay { 32.0 } else { 0.0 };
        let reste = mx1 - mx0 - if self.sans_rail { 36.0 } else { 0.0 } - large(ui, &self.view_title(), fd(30.0)) - eclair - 20.0;
        let date = [long_date(self.today), nlp::describe_court(self.today)].into_iter().find(|d| large(ui, d, f(13.0)) <= reste).unwrap_or_default();
        let dr = texte(ui, pos2(mx1, main.top() + 46.0), Align2::RIGHT_CENTER, &date, f(13.0), p.muted);
        let fin = dr.left() - eclair;
        let titre = self.titre_vue(ui, mx0, main.top() + 40.0, fin - mx0 - 12.0);
        let compte = act.len().to_string();
        if !act.is_empty() && titre.right() + 14.0 + large(ui, &compte, f(13.0)) + 12.0 <= fin {
            texte(ui, pos2(titre.right() + 14.0, main.top() + 46.0), Align2::LEFT_CENTER, &compte, f(13.0), p.muted);
        }
        if self.view == View::MyDay {
            let r = Rect::from_center_size(pos2(fin + 14.0, main.top() + 46.0), vec2(24.0, 24.0));
            let c = if self.suggest_open { p.accent } else { p.muted };
            if bouton(ui, r, Id::unique("suggestions"), Icon::Bolt, c, &p, &format!("{}  Ctrl+J", tr!("Suggestions"))).clicked() {
                self.suggest_open = !self.suggest_open;
            }
        }

        // saisie naturelle, avec ce qui a été compris
        let mut y = main.top() + 72.0;
        if self.view != View::Search {
            y = self.add_field(ui, Rect::from_min_max(pos2(mx0, y), pos2(mx1, y)), n, false);
        } else if self.sans_rail {
            self.champ_recherche(ui, Rect::from_min_size(pos2(mx0, y), vec2(mx1 - mx0, 34.0)));
            y += 34.0;
        } else {
            y += 8.0;
        }

        // colonnes : la liste part en premier, puis le rappel, puis l'échéance, qui passe alors
        // sous le titre avec le reste
        let k = self.k();
        let l = (mx1 - mx0) / k;
        let c_titre = mx0 + 34.0 * k;
        let c_rap = (l >= 560.0).then_some(mx1 - 34.0 * k);
        let c_ech = (l >= 440.0).then_some(mx1 - if c_rap.is_some() { if nlp::english() { 214.0 } else { 196.0 } } else { 132.0 } * k);
        let c_liste = (l >= 680.0 && !matches!(self.view, View::List(_))).then_some(mx1 - 330.0 * k);
        if c_ech.is_some() {
            y += 26.0;
            let cols = [(Some(c_titre), tr!("Tâche"), Align2::LEFT_CENTER), (c_ech, tr!("Échéance"), Align2::LEFT_CENTER), (c_rap, tr!("Rappel"), Align2::RIGHT_CENTER), (c_liste, tr!("Liste"), Align2::LEFT_CENTER)];
            for (x, nom, al) in cols {
                if let Some(x) = x {
                    texte(ui, pos2(x, y), al, &nom.to_uppercase(), fb(10.5), p.muted);
                }
            }
        }
        y += 12.0;
        trait_h(ui, mx0, mx1, y, p.border);

        self.shown.clear();
        self.shown.extend(act.iter().map(|l| l.0));
        if self.show_done {
            self.shown.extend(done.iter().map(|l| l.0));
        }
        if self.show_hidden {
            self.shown.extend(masquees.iter().map(|l| l.0));
        }
        let table = Rect::from_min_max(pos2(mx0 - 8.0, y + 1.0), pos2(mx1 + 8.0, main.bottom()));
        let mut cu = ui.new_child(UiBuilder::new().max_rect(table));
        let geo = Cols { mx0, mx1, c_titre, c_liste, c_ech, c_rap };
        egui::ScrollArea::vertical().id_salt(("table", format!("{:?}", self.view))).auto_shrink([false, false]).animated(false).show(&mut cu, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if act.is_empty() && done.is_empty() && self.view == View::Search && !self.query.trim().is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| ui.label(RichText::new(tr!("Aucun résultat")).color(p.muted)));
            }
            let groupes = matches!(self.view, View::Planned | View::MyDay | View::Important);
            let mut group = None;
            for (i, id) in act.iter().enumerate() {
                let g = if groupes { self.tache(*id).map(|t| self.rang(t)) } else { None };
                if g != group {
                    group = g;
                    // triées : les tâches d'un groupe se suivent
                    let siennes = || act[i..].iter().take_while(|l| self.tache(**l).map(|t| self.rang(t)) == g);
                    if self.entete_groupe(ui, g.unwrap_or(5), siennes().count(), &geo) {
                        acts.push(Act::Rattraper(siennes().map(|l| l.0).collect()));
                    }
                }
                self.row(ui, *id, acts, n, &geo);
            }
            if !done.is_empty() {
                ui.add_space(8.0);
                let arrow = if self.show_done { "▾" } else { "▸" };
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                texte(ui, pos2(mx0, r.center().y), Align2::LEFT_CENTER, &tr!("{a}  Terminées ({k})", a = arrow, k = done.len()), f(12.5), if resp.hovered() { p.text } else { p.muted });
                if resp.on_hover_text("Ctrl+H").clicked() {
                    self.show_done = !self.show_done;
                }
                if self.show_done {
                    for id in done.iter() {
                        self.row(ui, *id, acts, n, &geo);
                    }
                }
            }
            if !masquees.is_empty() {
                ui.add_space(8.0);
                let arrow = if self.show_hidden { "▾" } else { "▸" };
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                texte(ui, pos2(mx0, r.center().y), Align2::LEFT_CENTER, &tr!("{a}  Masquées ({k})", a = arrow, k = masquees.len()), f(12.5), if resp.hovered() { p.text } else { p.muted });
                if resp.on_hover_text(tr!("Pas encore commencées")).clicked() {
                    self.show_hidden = !self.show_hidden;
                }
                if self.show_hidden {
                    for id in masquees.iter() {
                        self.row(ui, *id, acts, n, &geo);
                    }
                }
            }
            ui.add_space(12.0);
        });
    }

    /// « EN RETARD 2 », « AUJOURD'HUI ven. 11 »… Vrai : clic sur « → Aujourd'hui » du retard.
    fn entete_groupe(&self, ui: &mut Ui, g: u8, k: usize, geo: &Cols) -> bool {
        let p = &self.pal;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let y = r.top() + 20.0;
        let retard = g == 0;
        let t = texte(ui, pos2(geo.mx0, y), Align2::LEFT_CENTER, &nom_groupe(g).to_uppercase(), fb(11.0), if retard { p.accent } else { p.text });
        let sous = match g {
            1 => nlp::describe_court(self.today),
            2 => nlp::describe_court(self.today + CDur::days(1)),
            _ => k.to_string(),
        };
        texte(ui, pos2(t.right() + 8.0, y), Align2::LEFT_CENTER, &sous, f(11.5), p.muted);
        if !retard {
            return false;
        }
        let b = texte(ui, pos2(geo.mx1, y), Align2::RIGHT_CENTER, &format!("→ {}", tr!("Aujourd'hui")), f(13.0), p.accent);
        let resp = ui.interact(b.expand(6.0), Id::unique("rattraper"), Sense::click());
        if resp.hovered() {
            trait_h(ui, b.left(), b.right(), b.bottom(), p.accent);
        }
        resp.on_hover_text(tr!("Tout le retard à aujourd'hui")).clicked()
    }

    /// Champ d'ajout (saisie naturelle, aperçu en direct). Renvoie le bas du cadre. `rapide` : la
    /// petite fenêtre de saisie, de hauteur fixe, qui garde le focus et se ferme après l'ajout.
    fn add_field(&mut self, ui: &mut Ui, at: Rect, n: NaiveDateTime, rapide: bool) -> f32 {
        let p = self.pal;
        let id = Id::unique("ajout");
        let ecrit = ui.memory(|m| m.has_focus(id));
        let vue = if rapide { View::List(DEFAULT_LIST) } else { self.view };
        // plusieurs lignes collées : une tâche chacune, dans le même ordre
        let colle = ui.input_mut(|i| {
            let k = i.events.iter().position(|e| ecrit && matches!(e, egui::Event::Paste(s) if lignes_collees(s).count() > 1))?;
            if let egui::Event::Paste(s) = i.events.remove(k) { Some(s) } else { None }
        });
        if let Some(s) = colle {
            let v: Vec<&str> = lignes_collees(&s).collect();
            for l in v.iter().rev() {
                if self.add_parsed(l, vue).is_none() {
                    // rien qu'une date : gardée telle quelle plutôt que perdue
                    self.data.add_task(if let View::List(l) = vue { l } else { DEFAULT_LIST }, l, n);
                    self.touch();
                }
            }
            self.toasts.ok(tr!("{n} tâches ajoutées", n = v.len()));
            self.saisie_ouverte &= !rapide;
        }
        // « #cou » : la liste « Courses » se propose, Tab l'accepte
        let au_bout = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range()).is_some_and(|c| c.is_empty() && usize::from(c.primary.index) == self.new_text.chars().count());
        let fin = (ecrit && au_bout).then(|| self.fin_de_liste(&self.new_text)).flatten();
        if let Some(f) = fin.as_ref().filter(|_| ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab))) {
            self.new_text.push_str(f);
            self.new_text.push(' ');
            let mut s = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            s.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(self.new_text.chars().count()))));
            egui::TextEdit::store_state(ui.ctx(), id, s);
        }
        let parsed = (!self.new_text.trim().is_empty()).then(|| nlp::parse(&self.new_text, n));
        let mut bits: Vec<String> = Vec::new();
        if let Some(parsed) = &parsed {
            // l'heure est celle du rappel, au jour de l'échéance
            match (parsed.due, parsed.remind) {
                (d, Some(r)) if d.is_none_or(|d| d == r.date()) => bits.push(nlp::describe(r.date(), Some(r.time()), self.today)),
                (d, r) => {
                    bits.extend(d.map(|d| nlp::describe(d, None, self.today)));
                    bits.extend(r.map(|r| tr!("Rappel {d}", d = nlp::describe(r.date(), Some(r.time()), self.today))));
                }
            }
            if let Some(d) = parsed.debut {
                bits.push(tr!("dès {d}", d = nlp::describe(d, None, self.today)));
            }
            if let Some(r) = &parsed.repeat {
                bits.push(r.describe(parsed.due.unwrap_or(self.today)));
            }
            if let Some(l) = &parsed.list {
                let exists = self.data.find_list(l).is_some();
                bits.push(if exists { format!("#{l}") } else { format!("#{}", tr!("{l} (nouvelle)", l = l)) });
            }
            if parsed.important {
                bits.push(tr!("Important").into());
            }
            if let Some(k) = parsed.target {
                bits.push(format!("×{k}"));
            }
        }
        let h = if bits.is_empty() && !rapide { 40.0 } else { 62.0 };
        let ir = Rect::from_min_size(at.min, vec2(at.width(), h));
        let focused = ui.memory(|m| m.has_focus(id));
        ui.painter().rect(ir, cr(6.0), p.surface, Stroke::new(1.0, if focused { p.accent } else { p.border }), StrokeKind::Inside);
        icone(ui, pos2(ir.left() + 18.0, ir.top() + 20.0), 14.0, Icon::Plus, p.accent);
        let font = f(14.5);
        let (fc, ac, abg) = (p.text, p.accent, p.sel_bg);
        let f2 = font.clone();
        let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
            let text = buf.as_str();
            let parsed = nlp::parse(text, n);
            let mut job = LayoutJob::default();
            let mut at = 0;
            let plain = TextFormat { font_id: f2.clone(), color: fc, ..Default::default() };
            let hi = TextFormat { font_id: f2.clone(), color: ac, background: abg, ..Default::default() };
            for (range, _) in parsed.spans.iter() {
                if range.start < at || range.end > text.len() {
                    continue;
                }
                job.append(&text[at..range.start], 0.0, plain.clone());
                job.append(&text[range.clone()], 0.0, hi.clone());
                at = range.end;
            }
            job.append(&text[at..], 0.0, plain);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let te = Rect::from_min_max(pos2(ir.left() + 34.0, ir.top() + 9.0), pos2(ir.right() - 14.0, ir.top() + 31.0));
        let suite = self.new_text.rsplit(char::is_whitespace).next().filter(|m| m.starts_with('#')).and(fin);
        if let Some(s) = &suite {
            let w = ui.painter().layout_no_wrap(self.new_text.clone(), font.clone(), p.text).size().x;
            texte_max(ui, pos2(te.left() + w, te.top() + 9.0), Align2::LEFT_CENTER, s, font.clone(), p.muted, te.width() - w);
        }
        let r = ui.place(
            te,
            egui::TextEdit::singleline(&mut self.new_text).lock_focus(suite.is_some()).id(id).frame(Frame::NONE).margin(Margin::ZERO).hint_text(RichText::new(tr!("Ajouter une tâche")).color(p.muted)).font(font).layouter(&mut layouter),
        );
        let mut submitted = false;
        if rapide && !r.has_focus() && !r.lost_focus() {
            r.request_focus();
        } else if !rapide && self.focus_new {
            r.request_focus();
            self.focus_new = false;
        }
        // ↓ depuis le champ : on passe dans la liste
        if !rapide && r.has_focus() && ui.input(|i| i.key_pressed(Key::ArrowDown)) {
            r.surrender_focus();
            self.sel = self.shown.first().copied();
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            submitted = true;
            r.request_focus();
        }
        if let Some(parsed) = parsed.filter(|_| !bits.is_empty()) {
            let s = format!("{}  ·  {}", parsed.title, bits.join("  ·  "));
            texte_max(ui, pos2(ir.left() + 34.0, ir.top() + 44.0), Align2::LEFT_CENTER, &s, f(12.0), p.muted, ir.width() - 48.0);
        } else if rapide {
            texte_max(ui, pos2(ir.left() + 34.0, ir.top() + 44.0), Align2::LEFT_CENTER, tr!("beurre demain 18h #courses !"), f(12.0), p.muted, ir.width() - 48.0);
        }
        if submitted {
            let text = std::mem::take(&mut self.new_text);
            match self.add_parsed(&text, vue) {
                Some(id) if rapide => {
                    self.toasts.ok(tr!("Ajoutée : {t}", t = self.data.get(id).map_or("", |t| t.title.as_str())));
                    self.saisie_ouverte = false;
                }
                // partie dans une autre liste : dire où
                Some(id) => {
                    if let Some(t) = self.data.get(id).filter(|t| !self.de_la_vue(t, vue)) {
                        self.toasts.ok(tr!("Ajoutée à {l}", l = self.data.list_name(t.list)));
                    }
                }
                None => self.new_text = text,
            }
        }
        ir.bottom()
    }

    /// Ce qui manque au « #mot » en fin de texte pour nommer une liste existante.
    pub(super) fn fin_de_liste(&self, texte: &str) -> Option<String> {
        let debut = texte.rsplit(char::is_whitespace).next()?.strip_prefix('#').filter(|d| !d.is_empty())?;
        if self.data.find_list(debut).is_some() {
            return None;
        }
        let plie = socle::fuzzy::fold(debut).replace('_', "-");
        let noms = self.data.lists.iter().map(|l| mot_dise(self.data.list_label(l)));
        noms.filter_map(|n| n.strip_prefix(&plie).filter(|r| !r.is_empty()).map(str::to_string)).next()
    }

    /// Saisie rapide : le champ d'ajout seul, dans sa petite fenêtre. Rend la hauteur du contenu.
    pub fn saisie_ui(&mut self, ui: &mut Ui) -> f32 {
        let p = self.pal;
        self.pal = self.pal_petite();
        let r = ui.max_rect();
        std::mem::swap(&mut self.new_text, &mut self.saisie_text);
        let bas = self.add_field(ui, Rect::from_min_max(r.min + vec2(12.0, 12.0), pos2(r.right() - 12.0, r.top() + 12.0)), now(), true);
        std::mem::swap(&mut self.new_text, &mut self.saisie_text);
        self.pal = p;
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.saisie_ouverte = false;
        }
        bas - r.top() + 12.0
    }

    /// Rappels en attente, chacun avec ses actions. Rend la hauteur du contenu.
    pub fn rappels_ui(&mut self, ui: &mut Ui) -> f32 {
        let p = self.pal_petite();
        let n = now();
        let r = ui.max_rect();
        let k = self.k();
        let (x0, x1) = (r.left() + 18.0, r.right() - 18.0);
        let mut y = r.top() + 22.0 * k;
        let ids = self.data.rappels.clone();
        let absence = self.absence_min();
        let tete = if absence.is_some() { tr!("Pomodoro") } else if ids.len() > 1 { tr!("Rappels") } else { tr!("Rappel") };
        texte(ui, pos2(x0, y), Align2::LEFT_CENTER, &tete.to_uppercase(), fb(11.0), p.accent);
        if bouton(ui, Rect::from_center_size(pos2(x1 - 6.0, y), vec2(24.0, 24.0)), Id::unique("rappels-fermer"), Icon::Close, p.muted, &p, tr!("Fermer")).clicked() {
            self.fermer_rappels();
        }
        y += 16.0 * k;
        if let Some(min) = absence {
            y += 16.0 * k;
            texte(ui, pos2(x0, y), Align2::LEFT_CENTER, &tr!("Absent {n} min", n = min), fb(14.5), p.text);
            y += 30.0 * k;
            let mut x = x0;
            for (i, b) in [tr!("Garder"), tr!("Jeter")].into_iter().enumerate() {
                let resp = bouton_rappel(ui, &p, Id::unique(("absence", i)), pos2(x, y), k, b, i == 0);
                x = resp.rect.right() + 8.0;
                if resp.on_hover_text(if i == 0 { tr!("Compter ces minutes") } else { tr!("Reprendre où j'en étais") }).clicked() {
                    self.trancher(i == 0);
                }
            }
            y += 26.0 * k;
            if !ids.is_empty() {
                trait_h(ui, x0, x1, y, p.soft);
            }
        }
        for id in ids.iter().take(RAPPELS_MONTRES) {
            let Some(t) = self.data.get(*id).cloned() else { continue };
            let Some(prevu) = t.remind else { continue };
            // l'heure prévue, sans « il y a » : rien à redessiner avec le temps qui passe
            let quand = if prevu.date() == n.date() { nlp::heure(prevu.time()) } else { nlp::describe(prevu.date(), Some(prevu.time()), n.date()) };
            y += 16.0 * k;
            let tr_ = texte_max(ui, pos2(x0, y), Align2::LEFT_CENTER, &t.title, fb(14.5), p.text, x1 - x0 - 110.0 * k);
            let resp = ui.interact(tr_.expand(3.0), Id::unique(("rappel-titre", id)), Sense::click());
            if resp.hovered() {
                trait_h(ui, tr_.left(), tr_.right(), tr_.bottom(), p.muted);
            }
            if resp.on_hover_text(tr!("Ouvrir Tasks")).clicked() {
                self.set_view(View::List(t.list));
                (self.sel, self.detail_ouvert) = (Some(*id), true);
                self.out.montrer = true;
            }
            texte(ui, pos2(x1, y), Align2::RIGHT_CENTER, &quand, f(12.0), p.muted);
            y += 30.0 * k;
            let fait = if t.target > 0 { format!("+1 ({}/{})", t.count, t.target) } else { tr!("Terminer").to_string() };
            let mut x = x0;
            for (i, b) in [fait.as_str(), tr!("10 min"), tr!("1 h"), tr!("Demain")].into_iter().enumerate() {
                let resp = bouton_rappel(ui, &p, Id::unique(("rappel", id, i)), pos2(x, y), k, b, i == 0);
                x = resp.rect.right() + 8.0;
                if resp.clicked() {
                    self.rappel_action(*id, i);
                }
            }
            y += 26.0 * k;
            if ids.last() != Some(id) {
                trait_h(ui, x0, x1, y, p.soft);
            }
        }
        if ids.len() > RAPPELS_MONTRES {
            y += 14.0 * k;
            texte(ui, pos2(x0, y), Align2::LEFT_CENTER, &tr!("+ {n} autre|+ {n} autres", n = ids.len() - RAPPELS_MONTRES), f(12.0), p.muted);
            y += 12.0 * k;
        }
        y - r.top() + 2.0
    }

    /// Corbeille : tâches et listes supprimées, la plus récente d'abord.
    fn corbeille_view(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        let main = ui.max_rect();
        let (mx0, mx1) = Self::marges(main);
        let titre = self.titre_vue(ui, mx0, main.top() + 40.0, mx1 - mx0 - 60.0);
        let mut droite = mx1;
        if !self.data.corbeille.is_empty() {
            let vr = texte(ui, pos2(mx1, main.top() + 46.0), Align2::RIGHT_CENTER, tr!("Vider"), f(13.0), p.del);
            let resp = ui.interact(vr.expand(6.0), Id::unique("corbeille-vider"), Sense::click());
            if resp.hovered() {
                trait_h(ui, vr.left(), vr.right(), vr.bottom(), p.del);
            }
            if resp.clicked() {
                self.data.corbeille.clear();
                self.toasts.info(tr!("Corbeille vidée"));
                self.touch();
            }
            droite = vr.left() - 16.0;
        }
        let jours = tr!("{n} j", n = CORBEILLE_JOURS);
        if droite - titre.right() > 60.0 {
            texte(ui, pos2(titre.right() + 14.0, main.top() + 46.0), Align2::LEFT_CENTER, &jours, f(13.0), p.muted);
        }
        let mut y = main.top() + 90.0;
        let k = self.k();
        // à l'étroit : la liste part, puis la date
        let l = (mx1 - mx0) / k;
        let c_date = if l >= 440.0 { mx1 - 200.0 * k } else { mx1 - 80.0 * k };
        let c_liste = if l >= 600.0 { mx1 - 340.0 * k } else { c_date };
        for (x, nom, voir) in [(mx0 + 30.0 * k, tr!("Tâche"), true), (c_liste, tr!("Liste"), c_liste < c_date), (c_date, tr!("Supprimée"), l >= 440.0)] {
            if !voir {
                continue;
            }
            texte(ui, pos2(x, y), Align2::LEFT_CENTER, &nom.to_uppercase(), fb(10.5), p.muted);
        }
        y += 12.0;
        trait_h(ui, mx0, mx1, y, p.border);
        let mut cu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(mx0 - 8.0, y + 1.0), pos2(mx1 + 8.0, main.bottom()))));
        egui::ScrollArea::vertical().id_salt("corbeille").auto_shrink([false, false]).show(&mut cu, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.data.corbeille.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| ui.label(RichText::new(tr!("Vide")).color(p.muted)));
            }
            for j in self.data.corbeille.iter().rev() {
                let (id, nom, liste, ic) = match (&j.liste, j.taches.first()) {
                    (Some(l), _) => (l.id, l.name.clone(), tr!("{n} tâche|{n} tâches", n = j.taches.len()), list_icon(&l.icon)),
                    (_, Some(t)) => (t.id, t.title.clone(), self.data.list_name(t.list).to_string(), Icon::Check),
                    _ => continue,
                };
                let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), self.ligne()), Sense::hover());
                if r.hovered() {
                    ui.painter().rect_filled(row, cr(4.0), p.hover_bg);
                }
                let cy = row.center().y;
                icone(ui, pos2(mx0 + 9.0, cy), 13.0, ic, p.muted);
                texte_max(ui, pos2(mx0 + 30.0 * k, cy), Align2::LEFT_CENTER, &nom, f(16.0), p.text, c_liste - mx0 - 44.0 * k);
                if c_liste < c_date {
                    texte_max(ui, pos2(c_liste, cy), Align2::LEFT_CENTER, &liste, f(14.0), p.muted, c_date - c_liste - 12.0);
                }
                if l >= 440.0 {
                    texte_max(ui, pos2(c_date, cy), Align2::LEFT_CENTER, &nlp::describe(j.le.date(), None, self.today), f(14.0), p.muted, 110.0 * k);
                }
                let g = texte(ui, pos2(mx1, cy), Align2::RIGHT_CENTER, tr!("Restaurer"), f(13.0), p.accent);
                let resp = ui.interact(g.expand(5.0), Id::unique(("restaurer", id)), Sense::click());
                if resp.hovered() {
                    trait_h(ui, g.left(), g.right(), g.bottom(), p.accent);
                }
                if resp.clicked() {
                    acts.push(Act::Restaurer(id));
                }
                trait_h(ui, mx0, mx1, row.bottom(), p.soft);
            }
        });
    }

    /// Ce qui suit le titre : « étape 2/4 », « chaque jour », « 3/5 étapes », « note ».
    fn suite(&self, t: &Task) -> String {
        if let Some(d) = t.debut.filter(|_| t.masquee(self.today)) {
            return tr!("dès {d}", d = nlp::describe(d, None, self.today));
        }
        if let (Some(r), 0) = (&t.repeat, t.target) {
            return r.describe(t.due.unwrap_or(self.today));
        }
        if t.target > 0 {
            return match t.reset {
                Reset::Jamais => format!("{}/{}", t.count, t.target),
                Reset::Jour => tr!("chaque jour").into(),
                Reset::Semaine => tr!("chaque semaine").into(),
            };
        }
        if !t.steps.is_empty() {
            return match (t.sequential, t.next_step()) {
                (true, Some(i)) => tr!("étape {i}/{n}", i = i + 1, n = t.steps.len()),
                _ => tr!("{k}/{n} étape|{k}/{n} étapes", k = t.steps_done(), n = t.steps.len()),
            };
        }
        if !t.note.trim().is_empty() {
            return tr!("note").into();
        }
        String::new()
    }

    /// Vrai : à l'étroit, l'échéance, le rappel, la suite ou la liste passent sous le titre.
    fn deux_lignes(&self, t: &Task, g: &Cols) -> bool {
        let jour = t.due.or(t.remind.map(|r| r.date()));
        let proche = matches!(self.view, View::Planned | View::MyDay | View::Important) && jour.is_some_and(|d| matches!((d - self.today).num_days(), 0 | 1));
        g.c_ech.is_none() && ((jour.is_some() && !proche) || !matches!(self.view, View::List(_)) || t.remind.is_some_and(|r| !t.reminded || r.date() >= self.today) || !self.suite(t).is_empty())
    }

    fn row(&mut self, ui: &mut Ui, l: Ligne, acts: &mut Vec<Act>, n: NaiveDateTime, g: &Cols) {
        let Some(t) = self.tache(l) else { return };
        let id = t.id;
        let sous = self.deux_lignes(t, g);
        let taille = vec2(ui.available_width(), self.ligne() + if sous { 14.0 * self.k() } else { 0.0 });
        // hors de la vue : la place seulement (sauf la tâche qu'on glisse, ou vers qui défiler)
        if !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, taille))
            && !(self.vers_sel && self.sel == Some(id))
            && egui::DragAndDrop::payload::<DragTask>(ui.ctx()).is_none_or(|d| d.0 != id) {
                ui.allocate_space(taille);
                return;
            }
        let t = t.clone();
        let p = self.pal;
        let today = self.today;
        // à l'étroit, l'échéance, le rappel et la liste passent sous le titre
        let k = self.k();
        let jour = t.due.or(t.remind.map(|r| r.date()));
        let done = t.is_done();
        let rappel = t.remind.filter(|r| !t.reminded || r.date() >= today).map(|r| heure_rappel(r, jour));
        let date = jour.map(|d| (nlp::describe(d, None, today), if d < today && !done { p.accent } else if d == today { p.text } else { p.muted }));
        let suite = self.suite(&t);
        let dessous = if g.c_ech.is_none() {
            let liste = (!matches!(self.view, View::List(_))).then(|| self.data.list_name(t.list).to_string());
            [rappel.clone(), Some(suite.clone()).filter(|s| !s.is_empty()), liste].into_iter().flatten().collect::<Vec<_>>().join(" · ")
        } else {
            String::new()
        };
        // « aujourd'hui » et « demain » sont déjà le titre de leur groupe
        let groupe = matches!(self.view, View::Planned | View::MyDay | View::Important) && jour.is_some_and(|d| d == today || d == today + CDur::days(1));
        let date = date.filter(|_| g.c_ech.is_some() || !groupe);
        debug_assert_eq!(sous, g.c_ech.is_none() && (date.is_some() || !dessous.is_empty()));
        let (row, r) = ui.allocate_exact_size(taille, Sense::click_and_drag());
        let sel = self.sel == Some(id);
        if sel && std::mem::take(&mut self.vers_sel) {
            ui.scroll_to_rect(row, None);
        }
        let drop_here = matches!(self.view, View::List(_)) && r.dnd_hover_payload::<DragTask>().is_some_and(|d| d.0 != id);
        if sel || self.choix.contains(&id) {
            ui.painter().rect_filled(row, cr(4.0), p.sel_bg);
        } else if r.hovered() {
            ui.painter().rect_filled(row, cr(4.0), p.hover_bg);
        }
        if drop_here {
            trait_h(ui, row.left(), row.right(), row.top(), p.accent);
        }
        let cy = row.center().y - if sous { 9.0 * k } else { 0.0 };
        // coche, avec l'éclat quand on vient de la cocher
        let c = pos2(g.mx0 + 11.0, cy);
        let anim = self.anim.iter().rev().find(|a| a.0 == id).map(|a| super::instant().saturating_duration_since(a.1).as_secs_f32() / 0.6).filter(|k| *k < 1.0);
        if let Some(k) = anim {
            let a = (1.0 - k) * 0.8;
            ui.painter().circle_stroke(c, 9.5 + 14.0 * k, Stroke::new(2.0, p.accent.gamma_multiply(a)));
            for i in 0..8 {
                let ang = i as f32 * std::f32::consts::TAU / 8.0;
                let d = 8.0 + 5.0 + 12.0 * k;
                ui.painter().circle_filled(c + vec2(ang.cos(), ang.sin()) * d, 2.0 * (1.0 - k), GOLD.gamma_multiply(a));
            }
        }
        let rad = 9.5 * anim.map_or(1.0, |k| 1.0 + 0.25 * (k * std::f32::consts::PI).sin());
        let check = ui.interact(Rect::from_center_size(c, vec2(26.0, 26.0)), Id::unique(("coche", id)), Sense::click());
        coche(ui, c, rad, &t, &p, check.hovered());
        let tip = if t.target > 0 && !done { format!("+1 ({}/{})", t.count, t.target) } else if done { tr!("Décocher").into() } else { tr!("Terminer").into() };
        let check = check.on_hover_text(tip);
        if check.clicked() {
            acts.push(Act::Toggle(id));
        }
        if check.secondary_clicked() && t.target > 0 {
            acts.push(Act::Back(id));
        }
        // étoile
        let sr = Rect::from_center_size(pos2(g.mx1 - 6.0, cy), vec2(22.0, 22.0));
        let star = ui.interact(sr, Id::unique(("etoile", id)), Sense::click());
        icone(ui, sr.center(), 15.0, Icon::Star, if t.important { p.accent } else if star.hovered() { p.muted } else { p.border });
        if star.on_hover_text(format!("{}  Ctrl+I", tr!("Important"))).clicked() {
            acts.push(Act::Star(id));
        }
        // rappel, échéance, liste
        let mut fin = g.mx1 - 24.0;
        if let (Some(x), Some(h)) = (g.c_rap, &rappel) {
            fin = texte(ui, pos2(x, cy), Align2::RIGHT_CENTER, h, f(14.0), p.text).left() - 8.0;
        }
        if let (Some(x), Some((d, col))) = (g.c_ech, &date) {
            texte_max(ui, pos2(x, cy), Align2::LEFT_CENTER, d, f(14.0), *col, fin - x);
        }
        let mut right = g.c_ech.unwrap_or(g.mx1 - 10.0) - 14.0;
        if let Some(x) = g.c_liste {
            texte_max(ui, pos2(x, cy), Align2::LEFT_CENTER, self.data.list_name(t.list), f(14.0), p.muted, right - x);
            right = x - 14.0;
        }
        if sous {
            let y = cy + 20.0 * k;
            let mut x = g.c_titre;
            if let Some((d, col)) = &date {
                x = texte(ui, pos2(x, y), Align2::LEFT_CENTER, d, f(13.0), *col).right();
            }
            let sep = if date.is_some() && !dessous.is_empty() { " · " } else { "" };
            texte_max(ui, pos2(x, y), Align2::LEFT_CENTER, &format!("{sep}{dessous}"), f(13.0), p.muted, g.mx1 - x);
        }
        // la tâche cochée reste 5 s en place avec « Annuler »
        if done && !t.settled(n) {
            let left = UNDO_SECS as f32 - (n - t.done_at.unwrap_or(n)).num_milliseconds() as f32 / 1000.0;
            let s = tr!("Annuler {s}", s = left.ceil().max(1.0) as i32);
            let ur = texte(ui, pos2(right, cy), Align2::RIGHT_CENTER, &s, fb(12.0), p.accent);
            let u = ui.interact(ur.expand(4.0), Id::unique(("annuler", id)), Sense::click());
            if u.clicked() {
                acts.push(Act::Toggle(id));
            }
            right = ur.left() - 12.0;
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        // titre (adresses cliquables) et suite
        let suite = if g.c_ech.is_some() { suite } else { String::new() };
        let font = if sel { fb(16.0) } else { f(16.0) };
        let col = if done { p.muted } else { p.text };
        let maxw = (right - g.c_titre - if suite.is_empty() { 0.0 } else { 70.0 }).max(40.0);
        let adresses = crate::liens::trouver(&t.title);
        let gal = if self.view == View::Search {
            socle::ui::highlighted(ui, &t.title, &self.query, font, col, p.accent, maxw)
        } else if adresses.is_empty() {
            socle::ui::trunc(ui, &t.title, font, col, maxw)
        } else {
            let mut job = texte_et_liens(&t.title, &font, col, p.accent);
            job.wrap = egui::text::TextWrapping::truncate_at_width(maxw);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let tr_ = Rect::from_min_size(pos2(g.c_titre, cy - gal.size().y / 2.0), gal.size());
        for (i, a) in adresses.iter().enumerate() {
            let x = |o: usize| tr_.left() + gal.pos_from_cursor(egui::text::CCursor::new(t.title[..o].chars().count())).left();
            let zone = Rect::from_min_max(pos2(x(a.start), tr_.top()), pos2(x(a.end).max(x(a.start) + 12.0).min(tr_.right()), tr_.bottom()));
            let resp = ui.interact(zone, Id::unique(("lien", id, i)), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.on_hover_text(&t.title[a.clone()]).clicked() {
                crate::liens::ouvrir(&t.title[a.clone()]);
            }
        }
        ui.painter().galley(tr_.min, gal, col);
        if done {
            trait_h(ui, tr_.left(), tr_.right(), tr_.center().y + 1.0, col);
        }
        let mut x = tr_.right() + 10.0;
        if !suite.is_empty() && x < right - 20.0 {
            x = texte_max(ui, pos2(x, cy + 1.0), Align2::LEFT_CENTER, &suite, f(13.0), p.muted, right - x).right() + 8.0;
        }
        if self.pomo.as_ref().is_some_and(|x| x.task == Some(id)) && x < right - 14.0 {
            icone(ui, pos2(x + 6.0, cy), 14.0, Icon::Clock, p.accent);
        }
        trait_h(ui, g.mx0, g.mx1, row.bottom(), p.soft);
        // interactions de la ligne
        if r.clicked() {
            let m = ui.input(|i| i.modifiers);
            acts.push(if m.command || m.shift { Act::Choisir(id, m.shift) } else { Act::Select(id) });
        }
        if r.double_clicked() {
            self.focus_title = true;
        }
        if r.dragged() {
            r.dnd_set_drag_payload(DragTask(id));
        }
        if matches!(self.view, View::List(_))
            && let Some(d) = r.dnd_release_payload::<DragTask>() {
                acts.push(Act::Reorder(d.0, id));
            }
        r.context_menu(|ui| {
            if ui.button(if t.in_my_day(today) { tr!("Retirer de Ma journée   Ctrl+D") } else { tr!("Ajouter à Ma journée   Ctrl+D") }).clicked() {
                acts.push(Act::Tous(Geste::MaJournee, id));
                ui.close();
            }
            if ui.button(if t.important { tr!("Retirer l'importance   Ctrl+I") } else { tr!("Important   Ctrl+I") }).clicked() {
                acts.push(Act::Tous(Geste::Etoile, id));
                ui.close();
            }
            ui.menu_button(tr!("Échéance"), |ui| {
                let quand = [(tr!("Aujourd'hui"), Some(today)), (tr!("Demain"), Some(today + CDur::days(1))), (tr!("Lundi"), Some(week_start(today) + CDur::days(7))), (tr!("Aucune"), None)];
                for (nom, d) in quand {
                    if ui.button(nom).clicked() {
                        acts.push(Act::Tous(Geste::Dater(d), id));
                        ui.close();
                    }
                }
            });
            if self.pomo.as_ref().is_some_and(|x| x.task == Some(id)) && ui.button(tr!("Arrêter le pomodoro")).clicked() {
                acts.push(Act::Pomo(id));
                ui.close();
            }
            if t.repeat.is_some() && !done && ui.button(tr!("Sauter cette fois")).clicked() {
                acts.push(Act::Sauter(id));
                ui.close();
            }
            ui.menu_button(tr!("Déplacer vers"), |ui| {
                for l in &self.data.lists {
                    if (l.id != t.list || self.choix.contains(&id)) && ui.button(self.data.list_label(l)).clicked() {
                        acts.push(Act::Tous(Geste::Deplacer(l.id), id));
                        ui.close();
                    }
                }
            });
            if ui.button(tr!("Dupliquer   Ctrl+Maj+D")).clicked() {
                acts.push(Act::Tous(Geste::Dupliquer, id));
                ui.close();
            }
            ui.separator();
            if ui.button(RichText::new(tr!("Supprimer   Suppr")).color(p.del)).clicked() {
                acts.push(Act::Tous(Geste::Supprimer, id));
                ui.close();
            }
        });
    }

    // ------------------------------------------------------------------ pomodoro

    /// Onglet Pomodoro : le bloc « Maintenant » (le même que le widget), puis la tâche attachée.
    fn pomo_view(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let main = ui.max_rect();
        let (mx0, mx1) = Self::marges(main);
        let titre = self.titre_vue(ui, mx0, main.top() + 40.0, mx1 - mx0);
        if self.data.free_spent > 0 {
            texte_max(ui, pos2(titre.right() + 14.0, main.top() + 46.0), Align2::LEFT_CENTER, &tr!("Libre : {t}", t = fmt_spent(self.data.free_spent)), f(13.0), p.muted, mx1 - titre.right() - 14.0);
        }
        let mut v = self.vue_pomo(false, false);
        v.large = (mx1 - mx0 + 40.0).min(v.large);
        let o = pos2(mx0 - 20.0, main.top() + 72.0);
        let rects = widget::peindre(ui.painter(), o, &v, None, false, false);
        for (i, r) in rects.iter().enumerate() {
            let Some(r) = r else { continue };
            let resp = ui.interact(*r, Id::unique(("pomo-bouton", i)), Sense::click());
            if resp.hovered() {
                ui.painter().line_segment([pos2(r.left() + 6.0, r.bottom() - 5.0), pos2(r.right() - 6.0, r.bottom() - 5.0)], Stroke::new(1.0, if i == 0 { p.accent } else { p.text }));
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let tip = match i {
                0 => tr!("Espace"),
                1 => tr!("Phase suivante"),
                _ => "",
            };
            let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
            if resp.clicked() {
                self.bouton_pomo(i);
            }
        }
        let mut y = o.y + widget::hauteur(&v) + 6.0;
        trait_h(ui, mx0, mx1, y, p.border);
        y += 22.0;
        // tâche attachée (facultative), réinitialiser, temps passé
        let today = self.today;
        let mut cands: Vec<(u64, String, bool)> = self.data.tasks.iter().filter(|t| !t.is_done()).map(|t| (t.id, t.title.clone(), t.in_my_day(today))).collect();
        cands.sort_by_key(|c| !c.2);
        let cur = self.pomo.as_ref().map_or(self.pomo_task, |x| x.task);
        let cur_name = cur.and_then(|i| self.data.get(i)).map_or(tr!("Session libre").to_string(), |t| t.title.clone());
        let mut pick = cur;
        texte(ui, pos2(mx0, y), Align2::LEFT_CENTER, &tr!("Tâche").to_uppercase(), fb(11.0), p.muted);
        let zone = Rect::from_min_max(pos2(mx0 + 92.0, y - 13.0), pos2(mx1, y + 13.0));
        {
            let ui = &mut ui.new_child(UiBuilder::new().max_rect(zone).layout(Layout::left_to_right(Align::Center)));
            {
                egui::ComboBox::from_id_salt("pomo-tache").truncate().selected_text(cur_name).width((zone.width() - 40.0).min(360.0)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut pick, None, tr!("Session libre"));
                    for (id, title, _) in &cands {
                        ui.selectable_value(&mut pick, Some(*id), title);
                    }
                });
                let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                if self.pomo.is_some() && bouton(ui, r, Id::unique("pomo-reset"), Icon::Reset, p.muted, &p, tr!("Réinitialiser")).clicked() {
                    self.pomo_stop();
                }
            }
        }
        if pick != cur {
            self.pomo_task = pick;
            if let Some(x) = self.pomo.as_mut() {
                x.task = pick;
            }
        }
        y += 34.0;
        if let Some(t) = pick.and_then(|i| self.data.get(i)) {
            texte(ui, pos2(mx0, y), Align2::LEFT_CENTER, &tr!("Temps passé").to_uppercase(), fb(11.0), p.muted);
            texte(ui, pos2(mx0 + 92.0, y), Align2::LEFT_CENTER, &fmt_spent(t.spent), f(13.0), p.text);
        }
    }

    // ------------------------------------------------------------------ suggestions

    fn suggestions_ui(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, n: NaiveDateTime) {
        let p = self.pal;
        let d = ui.max_rect();
        let dx0 = d.left() + 22.0;
        let dx1 = d.right() - 22.0;
        let y = d.top() + 30.0;
        texte(ui, pos2(dx0, y), Align2::LEFT_CENTER, tr!("Suggestions"), fb(18.0), p.text);
        if bouton(ui, Rect::from_center_size(pos2(dx1 - 8.0, y), vec2(24.0, 24.0)), Id::unique("sug-fermer"), Icon::Close, p.muted, &p, &format!("{}  {}", tr!("Fermer"), socle::i18n::keys("Échap"))).clicked() {
            self.suggest_open = false;
        }
        let sug = self.data.suggestions(n);
        let zone = Rect::from_min_max(pos2(d.left(), y + 20.0), d.max);
        let mut cu = ui.new_child(UiBuilder::new().max_rect(zone));
        if sug.is_empty() {
            texte(&cu, pos2(dx0, y + 50.0), Align2::LEFT_CENTER, tr!("Aucune"), f(13.0), p.muted);
            return;
        }
        egui::ScrollArea::vertical().id_salt("sug").auto_shrink([false, false]).show(&mut cu, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            let mut last: Option<Why> = None;
            for (k, (id, why)) in sug.iter().enumerate() {
                let Some(t) = self.data.get(*id) else { continue };
                if last != Some(*why) {
                    last = Some(*why);
                    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                    texte(ui, pos2(dx0, r.top() + 20.0), Align2::LEFT_CENTER, &why.label().to_uppercase(), fb(11.0), if *why == Why::EnRetard { p.accent } else { p.muted });
                }
                let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r.shrink2(vec2(10.0, 0.0)), cr(4.0), p.hover_bg);
                }
                let cy = r.center().y;
                if k < 9 {
                    texte(ui, pos2(dx0 + 6.0, cy), Align2::CENTER_CENTER, &(k + 1).to_string(), fb(13.0), p.accent);
                }
                let pourquoi = match (why, t.due) {
                    (Why::EnRetard, Some(d)) => nlp::describe(d, None, self.today),
                    _ => self.data.list_name(t.list).to_string(),
                };
                let pr = texte(ui, pos2(dx1, cy), Align2::RIGHT_CENTER, &pourquoi, f(12.0), p.muted);
                texte_max(ui, pos2(dx0 + 24.0, cy), Align2::LEFT_CENTER, &t.title, f(13.5), p.text, pr.left() - dx0 - 34.0);
                if resp.on_hover_text(tr!("Ajouter à Ma journée")).clicked() {
                    acts.push(Act::AddSuggestion(*id));
                }
            }
        });
    }

    // ------------------------------------------------------------------ détail

    fn detail(&mut self, ui: &mut Ui, id: u64, acts: &mut Vec<Act>, n: NaiveDateTime) {
        let p = self.pal;
        let today = self.today;
        if self.detail_for != Some(id) {
            self.detail_for = Some(id);
            let t = self.data.get(id).cloned().unwrap_or_default();
            self.due_text = t.due.map(|d| nlp::describe(d, None, today)).unwrap_or_default();
            self.debut_text = t.debut.map(|d| nlp::describe(d, None, today)).unwrap_or_default();
            self.debut_edited = false;
            self.pause_text.clear();
            self.remind_text = t.remind.map(|r| nlp::describe(r.date(), Some(r.time()), today)).unwrap_or_default();
            self.all_steps = false;
            (self.due_edited, self.remind_edited, self.repeat_edited) = (false, false, false);
            let anchor = t.due.unwrap_or(today);
            self.repeat_text = t.repeat.as_ref().map(|r| r.describe(anchor)).unwrap_or_default();
            self.until_text = t.repeat.as_ref().and_then(|r| r.until).map(|d| nlp::describe(d, None, today)).unwrap_or_default();
        }
        let Some(ix) = self.data.tasks.iter().position(|t| t.id == id) else { return };
        let d = ui.max_rect();
        let dx0 = d.left() + 22.0;
        let dx1 = d.right() - 22.0;
        // bas : supprimer
        let by = d.bottom() - 22.0;
        trait_h(ui, d.left(), d.right(), by - 20.0, p.border);
        let sup = Rect::from_min_max(pos2(dx0 - 4.0, by - 13.0), pos2(dx1 + 4.0, by + 13.0));
        let sr = ui.interact(sup, Id::unique("d-supprimer"), Sense::click());
        let c = if sr.hovered() { p.del } else { p.muted };
        icone(ui, pos2(dx0 + 6.0, by), 14.0, Icon::Trash, c);
        texte(ui, pos2(dx0 + 22.0, by), Align2::LEFT_CENTER, tr!("Supprimer"), f(12.5), c);
        if sr.on_hover_text(socle::i18n::keys("Suppr")).clicked() {
            acts.push(Act::Delete(id));
        }
        let zone = Rect::from_min_max(pos2(d.left(), d.top()), pos2(d.right(), by - 21.0));
        let mut cu = ui.new_child(UiBuilder::new().max_rect(zone));
        let mut changed = false;
        egui::ScrollArea::vertical().id_salt("detail").auto_shrink([false, false]).show(&mut cu, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            ui.add_space(14.0);
            let k = self.k();
            if self.volet_plein {
                let (r, _) = ui.allocate_exact_size(vec2(w, 30.0 * k), Sense::hover());
                let cy = r.top() + 10.0 * k;
                icone(ui, pos2(dx0 + 5.0, cy), 14.0, Icon::ChevronLeft, p.accent);
                let t = texte_max(ui, pos2(dx0 + 20.0, cy), Align2::LEFT_CENTER, &self.view_title(), f(14.0), p.accent, dx1 - dx0 - 20.0);
                let zone = Rect::from_min_max(pos2(dx0 - 4.0, r.top() - 4.0), pos2(t.right() + 8.0, r.bottom() - 4.0));
                if ui.interact(zone, Id::unique("d-retour"), Sense::click()).on_hover_text(socle::i18n::keys("Échap")).clicked() {
                    self.sel = None;
                }
            }
            // titre : coche, texte sur deux lignes au besoin, étoile
            {
                let t = &self.data.tasks[ix];
                let done = t.is_done();
                let imp = t.important;
                let top = ui.cursor().min.y;
                let c = pos2(dx0 + 9.0, top + 16.0);
                let ch = ui.interact(Rect::from_center_size(c, vec2(24.0, 24.0)), Id::unique("d-coche"), Sense::click());
                coche(ui, c, 9.0, t, &p, ch.hovered());
                if ch.clicked() {
                    acts.push(Act::Toggle(id));
                }
                let st = Rect::from_center_size(pos2(dx1 - 4.0, top + 16.0), vec2(24.0, 24.0));
                let s = ui.interact(st, Id::unique("d-etoile"), Sense::click());
                icone(ui, st.center(), 16.0, Icon::Star, if imp { p.accent } else if s.hovered() { p.muted } else { p.border });
                if s.on_hover_text(format!("{}  Ctrl+I", tr!("Important"))).clicked() {
                    acts.push(Act::Star(id));
                }
                let t = &mut self.data.tasks[ix];
                let mut title = t.title.clone();
                let tr_ = Rect::from_min_max(pos2(dx0 + 28.0, top + 4.0), pos2(dx1 - 22.0, top + 60.0 * k));
                let resp = champ_liens(ui, tr_, Id::unique("d-titre"), &mut title, fb(18.0), if done { p.muted } else { p.text }, &p, 1, "");
                if self.focus_title {
                    resp.request_focus();
                    self.focus_title = false;
                }
                if title.contains('\n') {
                    title = title.replace('\n', " ").trim().to_string();
                    resp.surrender_focus();
                }
                if title != t.title && !title.trim().is_empty() {
                    t.title = title;
                    changed = true;
                }
                let bas = resp.rect.bottom().max(top + 28.0 * k);
                ui.allocate_space(vec2(w, bas - top + 2.0));
            }
            // liste (menu) · créée le…
            {
                let t = &self.data.tasks[ix];
                let liste = self.data.list_name(t.list).to_string();
                let cree = tr!("créée {d}", d = nlp::describe(t.created.date(), None, today));
                let (r, _) = ui.allocate_exact_size(vec2(w, 18.0 * k), Sense::hover());
                let lr = texte(ui, pos2(dx0 + 28.0, r.center().y), Align2::LEFT_CENTER, &liste, f(12.0), p.muted);
                let lresp = ui.interact(lr.expand(3.0), Id::unique("d-liste"), Sense::click());
                if lresp.hovered() {
                    trait_h(ui, lr.left(), lr.right(), lr.bottom(), p.muted);
                }
                let cur = t.list;
                egui::Popup::menu(&lresp).show(|ui| {
                    for l in &self.data.lists {
                        if ui.selectable_label(l.id == cur, self.data.list_label(l)).clicked() && l.id != cur {
                            acts.push(Act::MoveTo(id, l.id));
                        }
                    }
                });
                lresp.on_hover_text(cree);
            }
            ui.add_space(12.0);
            changed |= self.detail_etapes(ui, ix, id, acts, dx0, dx1);
            // une étape ajoutée à une série terminée retire l'occurrence suivante
            let Some(ix) = self.data.tasks.iter().position(|t| t.id == id) else { return };
            changed |= self.detail_proprietes(ui, ix, id, acts, n, dx0, dx1);
            // note
            ui.add_space(20.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
            texte(ui, pos2(dx0, r.center().y), Align2::LEFT_CENTER, &tr!("Note").to_uppercase(), fb(11.0), p.muted);
            ui.add_space(6.0);
            let t = &mut self.data.tasks[ix];
            let nr = Rect::from_min_size(pos2(dx0, ui.cursor().min.y), vec2(dx1 - dx0, 60.0));
            let resp = champ_liens(ui, nr, Id::unique(("d-note", id)), &mut t.note, f(14.0), p.text, &p, 3, tr!("Ajouter"));
            changed |= resp.changed();
            ui.allocate_space(vec2(w, resp.rect.height() + 12.0));
        });
        if changed {
            if let Some(t) = self.data.get_mut(id) {
                t.touched = n;
            }
            self.touch();
        }
    }

    /// Étapes : en-tête et jauge, étapes (une à une si demandé), ajout.
    #[allow(clippy::too_many_arguments)]
    fn detail_etapes(&mut self, ui: &mut Ui, ix: usize, id: u64, acts: &mut Vec<Act>, dx0: f32, dx1: f32) -> bool {
        let p = self.pal;
        let w = ui.available_width();
        let mut changed = false;
        let (total, k, seq, next) = {
            let t = &self.data.tasks[ix];
            (t.steps.len(), t.steps_done(), t.sequential, t.next_step())
        };
        let (r, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
        let y = r.center().y;
        texte(ui, pos2(dx0, y), Align2::LEFT_CENTER, &tr!("Étapes").to_uppercase(), fb(11.0), p.muted);
        // une à une : la dernière termine la tâche
        let ur = Rect::from_center_size(pos2(dx1 - 8.0, y), vec2(22.0, 22.0));
        let tip = tr!("Une à une");
        if bouton(ui, ur, Id::unique("d-une-a-une"), Icon::ListView, if seq { p.accent } else { p.border }, &p, tip).clicked() {
            let t = &mut self.data.tasks[ix];
            t.sequential = !t.sequential;
            changed = true;
        }
        if total > 0 {
            texte(ui, pos2(ur.left() - 6.0, y), Align2::RIGHT_CENTER, &format!("{k}/{total}"), f(12.0), p.muted);
            ui.add_space(10.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 3.0), Sense::hover());
            jauge(ui, Rect::from_min_max(pos2(dx0, r.top()), pos2(dx1, r.bottom())), k as f32 / total as f32, p.soft, p.accent);
            ui.add_space(8.0);
        } else {
            ui.add_space(6.0);
        }
        // Alt+↑ / Alt+↓ : l'étape où l'on écrit change de place, le curseur la suit
        let champ = |i: usize| Id::unique(("d-etape-txt", id, i));
        if let Some(i) = (0..total).find(|i| ui.memory(|m| m.has_focus(champ(*i)))) {
            let (haut, bas) = ui.input_mut(|e| (e.consume_key(Modifiers::ALT, Key::ArrowUp), e.consume_key(Modifiers::ALT, Key::ArrowDown)));
            let j = if haut { i.checked_sub(1) } else { Some(i + 1).filter(|j| bas && *j < total) };
            if let Some(j) = j {
                self.data.tasks[ix].steps.swap(i, j);
                ui.memory_mut(|m| m.request_focus(champ(j)));
                self.all_steps |= seq; // sinon elle pourrait se cacher parmi les suivantes
                changed = true;
            }
        }
        let mut remove: Option<usize> = None;
        let mut hidden = 0;
        for i in 0..total {
            let locked = seq && next.is_some_and(|nx| i > nx);
            if locked && !self.all_steps {
                hidden += 1;
                continue;
            }
            let (row, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
            let cy = row.center().y;
            let s = &self.data.tasks[ix].steps[i];
            let c = pos2(dx0 + 7.0, cy);
            let ch = ui.interact(Rect::from_center_size(c, vec2(20.0, 20.0)), Id::unique(("d-etape", i)), Sense::click());
            if s.done {
                ui.painter().circle_filled(c, 7.0, p.accent);
                icone(ui, c, 9.0, Icon::Check, p.on_accent);
            } else {
                ui.painter().circle_stroke(c, 7.0, Stroke::new(1.3, if locked { p.border } else if ch.hovered() { p.accent } else { p.muted }));
            }
            if ch.clicked() && !locked {
                acts.push(Act::Step(id, i));
            }
            let col = if s.done || locked { p.muted } else { p.text };
            let done = s.done;
            let te = Rect::from_min_max(pos2(dx0 + 24.0, cy - 9.0), pos2(dx1 - 22.0, cy + 9.0));
            let s = &mut self.data.tasks[ix].steps[i];
            let r = ui.place(te, egui::TextEdit::singleline(&mut s.title).text_color(col).font(f(13.0)).frame(Frame::NONE).margin(Margin::ZERO).id(champ(i)));
            changed |= r.changed();
            if done && !r.has_focus() {
                let g = ui.painter().layout_no_wrap(s.title.clone(), f(13.0), col);
                trait_h(ui, te.left(), te.left() + g.size().x.min(te.width()), cy + 1.0, col);
            }
            if resp.hovered() || ui.rect_contains_pointer(row) {
                let xr = Rect::from_center_size(pos2(dx1 - 8.0, cy), vec2(20.0, 20.0));
                if bouton(ui, xr, Id::unique(("d-etape-x", i)), Icon::Close, p.muted, &p, tr!("Supprimer l'étape")).clicked() {
                    remove = Some(i);
                }
            }
        }
        if hidden > 0 {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
            texte(ui, pos2(dx0 + 24.0, r.center().y), Align2::LEFT_CENTER, &tr!("+ {n}", n = hidden), f(12.0), if resp.hovered() { p.text } else { p.muted });
            if resp.clicked() {
                self.all_steps = true;
            }
        } else if seq && self.all_steps {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
            texte(ui, pos2(dx0 + 24.0, r.center().y), Align2::LEFT_CENTER, tr!("Réduire"), f(12.0), if resp.hovered() { p.text } else { p.muted });
            if resp.clicked() {
                self.all_steps = false;
            }
        }
        if let Some(i) = remove {
            self.data.tasks[ix].steps.remove(i);
            changed = true;
        }
        let (row, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
        let te = Rect::from_min_max(pos2(dx0 + 24.0, row.center().y - 9.0), pos2(dx1, row.center().y + 9.0));
        let sid = Id::unique("d-nouvelle-etape");
        if self.step_text.is_empty() && !ui.memory(|m| m.has_focus(sid)) {
            texte(ui, pos2(te.left(), te.center().y), Align2::LEFT_CENTER, tr!("Ajouter"), f(12.5), p.accent);
        }
        let r = ui.place(te, egui::TextEdit::singleline(&mut self.step_text).font(f(12.5)).frame(Frame::NONE).margin(Margin::ZERO).id(sid));
        if r.changed() {
            self.step_for = Some(id);
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.step_text.trim().is_empty() {
            self.poser_etape();
            r.request_focus();
        } else if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            (self.step_for, self.step_text) = (None, String::new());
        }
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
        trait_h(ui, dx0, dx1, r.top(), p.border);
        changed
    }

    /// Le champ demandé par la ligne « + » (ou Ctrl+T) prend le clavier.
    fn donner_focus(&mut self, c: Champ, resp: &egui::Response) {
        if self.focus_champ == Some(c) {
            resp.request_focus();
            self.focus_champ = None;
        }
    }

    /// Propriétés en tableau clé / valeur : échéance, rappel, Ma journée, compteur, pomodoro.
    #[allow(clippy::too_many_arguments)]
    fn detail_proprietes(&mut self, ui: &mut Ui, ix: usize, id: u64, acts: &mut Vec<Act>, n: NaiveDateTime, dx0: f32, dx1: f32) -> bool {
        let p = self.pal;
        let today = self.today;
        let w = ui.available_width();
        let vx = dx0 + 92.0;
        let mut changed = false;
        let ligne = |ui: &mut Ui, cle: &str| -> Rect {
            let (r, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
            texte(ui, pos2(dx0, r.top() + 22.0), Align2::LEFT_CENTER, cle, f(12.5), p.muted);
            trait_h(ui, dx0, dx1, r.bottom(), p.soft);
            r
        };

        // seulement ce qui est rempli, ou qu'on vient de demander par la ligne « + »
        if self.champs.0 != id {
            self.champs = (id, 0);
        }
        if self.focus_due {
            self.champs.1 |= Champ::Echeance as u8;
            self.focus_champ = Some(Champ::Echeance);
            self.focus_due = false;
        }
        let ouverts = self.champs.1;
        let remplis = {
            let t = &self.data.tasks[ix];
            let v = [(Champ::Echeance, t.due.is_some()), (Champ::Debut, t.debut.is_some()), (Champ::Rappel, t.remind.is_some()), (Champ::Repeter, t.repeat.is_some()), (Champ::MaJournee, t.in_my_day(today)), (Champ::Compteur, t.target > 0)];
            v.into_iter().filter(|x| x.1).fold(0, |m, x| m | x.0 as u8)
        };
        let voir = |c: Champ| (ouverts | remplis) & c as u8 != 0;

        // échéance : saisie naturelle, choix rapides dans le menu à droite
        if voir(Champ::Echeance) {
            let r = ligne(ui, tr!("Échéance"));
            let cy = r.top() + 22.0;
            let due_id = Id::unique("d-echeance");
            let te = Rect::from_min_max(pos2(vx, cy - 9.0), pos2(dx1 - 26.0, cy + 9.0));
            let late = self.data.tasks[ix].due.is_some_and(|d| d < today);
            let resp = ui.place(te, egui::TextEdit::singleline(&mut self.due_text).id(due_id).font(fb(13.0)).text_color(if late { p.accent } else { p.text }).frame(Frame::NONE).margin(Margin::ZERO).hint_text(RichText::new(tr!("aucune")).color(p.muted)));
            self.donner_focus(Champ::Echeance, &resp);
            self.due_edited |= resp.changed();
            if resp.has_focus() && !self.due_text.trim().is_empty() {
                let msg = match nlp::parse_when(&self.due_text, n) {
                    Some((d, _)) => format!("→ {}", nlp::describe(d, None, today)),
                    None => tr!("pas compris").into(),
                };
                texte(ui, pos2(vx, cy + 15.0), Align2::LEFT_CENTER, &msg, f(11.0), p.accent);
            }
            // « lun. 7 déc. » relu tel quel donnerait l'an prochain : sans frappe, on ne relit pas
            if resp.lost_focus() && std::mem::take(&mut self.due_edited) {
                let t = &mut self.data.tasks[ix];
                if self.due_text.trim().is_empty() {
                    t.dater(None);
                } else if let Some((d, _)) = nlp::parse_when(&self.due_text, n) {
                    t.dater(Some(d));
                }
                self.due_text = t.due.map(|d| nlp::describe(d, None, today)).unwrap_or_default();
                changed = true;
            }
            let mr = Rect::from_center_size(pos2(dx1 - 8.0, cy), vec2(22.0, 22.0));
            let m = bouton(ui, mr, Id::unique("d-echeance-menu"), Icon::ChevronDown, p.muted, &p, &socle::i18n::keys("Ctrl+T"));
            egui::Popup::menu(&m).show(|ui| {
                let quick = [(tr!("Aujourd'hui"), Some(today)), (tr!("Demain"), Some(today + CDur::days(1))), (tr!("Semaine pro."), Some(week_start(today) + CDur::days(7))), (tr!("Aucune"), None)];
                for (label, d) in quick {
                    if ui.button(label).clicked() {
                        self.data.tasks[ix].dater(d);
                        self.due_text = d.map(|d| nlp::describe(d, None, today)).unwrap_or_default();
                        changed = true;
                    }
                }
            });
        }

        // date de début : la tâche reste masquée jusque-là
        if voir(Champ::Debut) {
            let r = ligne(ui, tr!("Début"));
            let cy = r.top() + 22.0;
            let te = Rect::from_min_max(pos2(vx, cy - 9.0), pos2(dx1 - 26.0, cy + 9.0));
            let resp = ui.place(te, egui::TextEdit::singleline(&mut self.debut_text).id(Id::unique("d-debut")).font(f(13.0)).frame(Frame::NONE).margin(Margin::ZERO).hint_text(RichText::new(tr!("aucun")).color(p.muted)));
            self.donner_focus(Champ::Debut, &resp);
            self.debut_edited |= resp.changed();
            if resp.has_focus() && !self.debut_text.trim().is_empty() {
                let msg = match nlp::parse_when(&self.debut_text, n) {
                    Some((d, _)) => format!("→ {}", tr!("dès {d}", d = nlp::describe(d, None, today))),
                    None => tr!("pas compris").into(),
                };
                texte(ui, pos2(vx, cy + 15.0), Align2::LEFT_CENTER, &msg, f(11.0), p.accent);
            }
            if resp.lost_focus() && std::mem::take(&mut self.debut_edited) {
                let t = &mut self.data.tasks[ix];
                if self.debut_text.trim().is_empty() {
                    t.debut = None;
                } else if let Some((d, _)) = nlp::parse_when(&self.debut_text, n) {
                    t.debut = Some(d);
                }
                self.debut_text = t.debut.map(|d| nlp::describe(d, None, today)).unwrap_or_default();
                changed = true;
            }
            let mr = Rect::from_center_size(pos2(dx1 - 8.0, cy), vec2(22.0, 22.0));
            let m = bouton(ui, mr, Id::unique("d-debut-menu"), Icon::ChevronDown, p.muted, &p, tr!("Masquer jusqu'au…"));
            egui::Popup::menu(&m).show(|ui| {
                let due = self.data.tasks[ix].due;
                let mut quick = vec![(tr!("Demain"), Some(today + CDur::days(1))), (tr!("Semaine pro."), Some(week_start(today) + CDur::days(7)))];
                if let Some(d) = due.filter(|d| *d > today) {
                    quick.push((tr!("Jour de l'échéance"), Some(d)));
                }
                quick.push((tr!("Aucun"), None));
                for (label, d) in quick {
                    if ui.button(label).clicked() {
                        self.data.tasks[ix].debut = d;
                        self.debut_text = d.map(|d| nlp::describe(d, None, today)).unwrap_or_default();
                        changed = true;
                    }
                }
            });
        }

        // rappel
        if voir(Champ::Rappel) {
            let r = ligne(ui, tr!("Rappel"));
            let cy = r.top() + 22.0;
            let te = Rect::from_min_max(pos2(vx, cy - 9.0), pos2(dx1 - 26.0, cy + 9.0));
            let resp = ui.place(te, egui::TextEdit::singleline(&mut self.remind_text).id(Id::unique("d-rappel")).font(f(13.0)).frame(Frame::NONE).margin(Margin::ZERO).hint_text(RichText::new(tr!("aucun")).color(p.muted)));
            self.donner_focus(Champ::Rappel, &resp);
            self.remind_edited |= resp.changed();
            if resp.has_focus() && !self.remind_text.trim().is_empty() {
                let msg = match nlp::parse_when(&self.remind_text, n) {
                    Some((d, t)) => format!("→ {}", nlp::describe(d, Some(t.unwrap_or_else(nlp::heure_rappel)), today)),
                    None => tr!("pas compris").into(),
                };
                texte(ui, pos2(vx, cy + 15.0), Align2::LEFT_CENTER, &msg, f(11.0), p.accent);
            }
            if resp.lost_focus() && std::mem::take(&mut self.remind_edited) {
                let t = &mut self.data.tasks[ix];
                if self.remind_text.trim().is_empty() {
                    t.rappeler(None);
                } else if let Some((d, tm)) = nlp::parse_when(&self.remind_text, n) {
                    t.rappeler(Some(d.and_time(tm.unwrap_or_else(nlp::heure_rappel))));
                }
                self.remind_text = t.remind.map(|r| nlp::describe(r.date(), Some(r.time()), today)).unwrap_or_default();
                changed = true;
            }
            let mr = Rect::from_center_size(pos2(dx1 - 8.0, cy), vec2(22.0, 22.0));
            let m = bouton(ui, mr, Id::unique("d-rappel-menu"), Icon::ChevronDown, p.muted, &p, tr!("Rappel"));
            egui::Popup::menu(&m).show(|ui| {
                let in1h = n + CDur::hours(1);
                let soir = today.and_time(nlp::heure_soir());
                let matin = nlp::heure_rappel();
                let mut quick = vec![(tr!("Dans 1 h"), Some(in1h.with_second(0).unwrap_or(in1h)))];
                if soir > n {
                    quick.push((tr!("Ce soir"), Some(soir)));
                }
                let demain = format!("{} {}", tr!("Demain"), nlp::heure(matin));
                quick.push((&demain, Some((today + CDur::days(1)).and_time(matin))));
                quick.push((tr!("Aucun"), None));
                for (label, r) in quick {
                    if ui.button(label).clicked() {
                        self.data.tasks[ix].rappeler(r);
                        self.remind_text = r.map(|r| nlp::describe(r.date(), Some(r.time()), today)).unwrap_or_default();
                        changed = true;
                    }
                }
            });
        }

        // répéter : saisie naturelle, préréglages et réglage fin dans le menu
        if voir(Champ::Repeter) {
            let r = ligne(ui, tr!("Répéter"));
            let cy = r.top() + 22.0;
            let te = Rect::from_min_max(pos2(vx, cy - 9.0), pos2(dx1 - 26.0, cy + 9.0));
            let resp = ui.place(te, egui::TextEdit::singleline(&mut self.repeat_text).id(Id::unique("d-repeter")).font(f(13.0)).frame(Frame::NONE).margin(Margin::ZERO).hint_text(RichText::new(tr!("jamais")).color(p.muted)));
            self.donner_focus(Champ::Repeter, &resp);
            self.repeat_edited |= resp.changed();
            let typed = || nlp::parse_champ(&self.repeat_text, n);
            if resp.has_focus() && !self.repeat_text.trim().is_empty() {
                let msg = match typed().repeat {
                    Some(r) => format!("→ {}", r.describe(typed().due.unwrap_or(today))),
                    None => tr!("pas compris").into(),
                };
                texte(ui, pos2(vx, cy + 15.0), Align2::LEFT_CENTER, &msg, f(11.0), p.accent);
            }
            // sans frappe, on ne relit pas le texte affiché
            if resp.lost_focus() && std::mem::take(&mut self.repeat_edited) {
                if self.repeat_text.trim().is_empty() {
                    self.data.set_repeat(id, None, today);
                } else if let Some(r) = typed().repeat {
                    self.data.set_repeat(id, Some(r), today);
                }
                let t = &self.data.tasks[ix];
                self.repeat_text = t.repeat.as_ref().map(|r| r.describe(t.due.unwrap_or(today))).unwrap_or_default();
                self.due_text = t.due.map(|d| nlp::describe(d, None, today)).unwrap_or_default();
                changed = true;
            }
            let mr = Rect::from_center_size(pos2(dx1 - 8.0, cy), vec2(22.0, 22.0));
            let m = bouton(ui, mr, Id::unique("d-repeter-menu"), Icon::ChevronDown, p.muted, &p, tr!("Répéter"));
            if std::mem::take(&mut self.essai_menu) {
                egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&m));
            }
            egui::Popup::menu(&m).show(|ui| {
                if self.repeat_menu(ui, ix, today, n) {
                    changed = true;
                }
            });
        }

        // Ma journée
        if voir(Champ::MaJournee) {
            let r = ligne(ui, tr!("Ma journée"));
            let cy = r.top() + 22.0;
            let mine = self.data.tasks[ix].in_my_day(today);
            let vr = texte(ui, pos2(vx, cy), Align2::LEFT_CENTER, if mine { tr!("oui") } else { tr!("non") }, f(13.0), p.text);
            let resp = ui.interact(Rect::from_min_max(pos2(vx - 4.0, cy - 11.0), pos2(vr.right().max(vx + 60.0), cy + 11.0)), Id::unique("d-majournee"), Sense::click());
            if resp.hovered() {
                trait_h(ui, vr.left(), vr.right(), vr.bottom(), p.text);
            }
            if resp.on_hover_text("Ctrl+D").clicked() {
                acts.push(Act::MyDay(id));
            }
        }

        // compteur (habitude)
        if voir(Champ::Compteur) {
            let r = ligne(ui, tr!("Compteur"));
            let cy = r.top() + 22.0;
            {
                let t = &mut self.data.tasks[ix];
                let zone = Rect::from_min_max(pos2(vx, cy - 11.0), pos2(dx1 - 26.0, cy + 11.0));
                let target_avant = t.target;
                let vise = self.focus_champ.take_if(|c| *c == Champ::Compteur).is_some();
                {
                    let ui = &mut ui.new_child(UiBuilder::new().max_rect(zone).layout(Layout::left_to_right(Align::Center)));
                    {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        // valeur à plat comme les autres lignes ; le cadre n'apparaît qu'au survol
                        ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
                        if t.target > 0 {
                            ui.label(RichText::new(format!("{}/", t.count)).font(f(13.0)).color(p.accent));
                        }
                        let aucun = tr!("aucun").to_string();
                        let resp = ui.add(egui::DragValue::new(&mut t.target).range(0..=999).speed(0.1).custom_formatter(move |v, _| if v < 0.5 { aucun.clone() } else { format!("{v:.0}") }));
                        if vise {
                            resp.request_focus();
                        }
                        if t.target > 0 {
                            let per = match t.reset {
                                Reset::Jamais => "",
                                Reset::Jour => tr!("chaque jour"),
                                Reset::Semaine => tr!("chaque semaine"),
                            };
                            ui.label(RichText::new(per).font(f(12.5)).color(p.muted));
                        }
                    }
                }
                if t.target != target_avant {
                    t.count = t.count.min(t.target);
                    if t.target > 0 && t.count < t.target && t.done_at.is_some() {
                        t.done_at = None;
                    }
                    changed = true;
                }
            }
            if self.data.tasks[ix].target > 0 {
                let mr = Rect::from_center_size(pos2(dx1 - 8.0, cy), vec2(22.0, 22.0));
                let m = bouton(ui, mr, Id::unique("d-compteur-menu"), Icon::ChevronDown, p.muted, &p, tr!("Compteur"));
                egui::Popup::menu(&m).show(|ui| {
                    if ui.button("+1").clicked() {
                        acts.push(Act::Toggle(id));
                    }
                    if ui.button("−1").clicked() {
                        acts.push(Act::Back(id));
                    }
                    if ui.button(tr!("Zéro")).clicked() {
                        let t = &mut self.data.tasks[ix];
                        t.count = 0;
                        t.done_at = None;
                        changed = true;
                    }
                    ui.separator();
                    let t = &mut self.data.tasks[ix];
                    for (k, label) in [(Reset::Jamais, tr!("Jamais")), (Reset::Jour, tr!("Chaque jour")), (Reset::Semaine, tr!("Chaque semaine"))] {
                        if ui.selectable_label(t.reset == k, label).clicked() && t.reset != k {
                            t.reset = k;
                            t.period = match k {
                                Reset::Jamais => None,
                                Reset::Jour => Some(today),
                                Reset::Semaine => Some(week_start(today)),
                            };
                            changed = true;
                        }
                    }
                });
            }
        }

        // pomodoro : jamais proposé, montré seulement s'il a servi ou s'il tourne pour cette tâche
        let running = self.pomo.as_ref().is_some_and(|x| x.task == Some(id));
        let spent = self.data.tasks[ix].spent;
        if running || spent > 0 {
            let r = ligne(ui, tr!("Pomodoro"));
            let cy = r.top() + 22.0;
            let (v, col) = if running { (self.pomo_label().unwrap_or_default(), p.accent) } else { (fmt_spent(spent), p.text) };
            texte_max(ui, pos2(vx, cy), Align2::LEFT_CENTER, &v, f(13.0), col, dx1 - vx - 30.0);
            if running {
                let mr = Rect::from_center_size(pos2(dx1 - 8.0, cy), vec2(22.0, 22.0));
                if bouton(ui, mr, Id::unique("d-pomo"), Icon::Stop, p.accent, &p, &format!("{}  Ctrl+P", tr!("Arrêter le pomodoro"))).clicked() {
                    acts.push(Act::Pomo(id));
                }
            }
        }

        // une seule ligne pour tout ce qui n'est pas rempli
        let manque: Vec<(Champ, &str)> = [(Champ::Echeance, tr!("Échéance")), (Champ::Rappel, tr!("Rappel")), (Champ::Repeter, tr!("Répéter")), (Champ::Debut, tr!("Début")), (Champ::MaJournee, tr!("Ma journée")), (Champ::Compteur, tr!("Compteur"))].into_iter().filter(|(c, _)| !voir(*c)).collect();
        if !manque.is_empty() {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let cy = r.top() + 20.0;
            icone(ui, pos2(dx0 + 6.0, cy), 13.0, Icon::Plus, p.accent);
            let noms = manque.iter().take(2).map(|m| m.1).collect::<Vec<_>>().join(", ");
            let suite = if manque.len() > 2 { "…" } else { "" };
            texte_max(ui, pos2(dx0 + 22.0, cy), Align2::LEFT_CENTER, &format!("{noms}{suite}"), f(12.5), if resp.hovered() { p.text } else { p.muted }, dx1 - dx0 - 22.0);
            egui::Popup::menu(&resp).show(|ui| {
                for (c, nom) in manque {
                    if ui.button(nom).clicked() {
                        if c == Champ::MaJournee {
                            acts.push(Act::MyDay(id));
                        } else {
                            self.champs.1 |= c as u8;
                            self.focus_champ = Some(c);
                        }
                    }
                }
            });
        }
        changed
    }

    /// Menu « répéter » : préréglages, puis réglage fin de la règle en cours.
    pub(super) fn repeat_menu(&mut self, ui: &mut Ui, ix: usize, today: NaiveDate, n: NaiveDateTime) -> bool {
        use crate::recur::{Kind as K, OUVRES, Recur};
        use chrono::Datelike;
        let id = self.data.tasks[ix].id;
        let anchor = self.data.tasks[ix].due.unwrap_or(today);
        let mut changed = false;
        let presets: [(&str, Option<Recur>); 7] = [
            (tr!("Aucune"), None),
            (tr!("Chaque jour"), Some(Recur::new(K::Day, 1))),
            (tr!("Jours ouvrés"), Some(Recur::new(K::Week(OUVRES), 1))),
            (tr!("Chaque semaine"), Some(Recur::new(K::Week(0), 1))),
            (tr!("Chaque mois"), Some(Recur::new(K::Month(0), 1))),
            (tr!("Dernier jour du mois"), Some(Recur::new(K::Month(-1), 1))),
            (tr!("Chaque année"), Some(Recur::new(K::Year(0, 0), 1))),
        ];
        for (label, rule) in presets {
            if ui.button(label).clicked() {
                self.data.set_repeat(id, rule, today);
                changed = true;
                ui.close();
            }
        }
        let Some(mut r) = self.data.tasks[ix].repeat.clone() else {
            if changed {
                self.sync_repeat_texts(ix, today);
            }
            return changed;
        };
        ui.separator();
        let before = r.clone();
        let unit_of = |k: K| match k {
            K::Day => 0,
            K::Week(_) => 1,
            K::Month(_) | K::MonthNth(..) => 2,
            K::Year(..) => 3,
        };
        let units = [tr!("jours"), tr!("semaines"), tr!("mois"), tr!("ans")];
        let mut unit = unit_of(r.kind);
        ui.horizontal(|ui| {
            ui.label(tr!("Tous les"));
            ui.add(egui::DragValue::new(&mut r.every).range(1..=99));
            egui::ComboBox::from_id_salt("rep-unite").selected_text(units[unit]).show_ui(ui, |ui| {
                for (k, u) in units.iter().enumerate() {
                    ui.selectable_value(&mut unit, k, *u);
                }
            });
        });
        if unit != unit_of(r.kind) {
            r.kind = match unit {
                0 => K::Day,
                1 if r.apres => K::Week(0),
                2 if r.apres => K::Month(0),
                3 if r.apres => K::Year(0, 0),
                1 => K::Week(1 << anchor.weekday().num_days_from_monday()),
                2 => K::Month(anchor.day() as i8),
                _ => K::Year(anchor.month() as u8, anchor.day() as u8),
            };
        }
        let jours = [tr!("lun."), tr!("mar."), tr!("mer."), tr!("jeu."), tr!("ven."), tr!("sam."), tr!("dim.")];
        match r.kind {
            _ if r.apres => {} // seule la durée compte
            K::Week(mut mask) => {
                ui.horizontal(|ui| {
                    for (b, name) in jours.iter().enumerate() {
                        if ui.selectable_label(mask & (1 << b) != 0, *name).clicked() && (mask ^ (1 << b)) != 0 {
                            mask ^= 1 << b;
                        }
                    }
                });
                r.kind = K::Week(mask);
            }
            K::Month(_) | K::MonthNth(..) => {
                let modes = [tr!("Jour du mois"), tr!("Dernier jour du mois"), tr!("Jour de la semaine")];
                let mut mode = match r.kind {
                    K::Month(-1) => 1,
                    K::Month(_) => 0,
                    _ => 2,
                };
                let was = mode;
                egui::ComboBox::from_id_salt("rep-mois").selected_text(modes[mode]).show_ui(ui, |ui| {
                    for (k, m) in modes.iter().enumerate() {
                        ui.selectable_value(&mut mode, k, *m);
                    }
                });
                if mode != was {
                    r.kind = match mode {
                        0 => K::Month(anchor.day() as i8),
                        1 => K::Month(-1),
                        _ => K::MonthNth(1, anchor.weekday().num_days_from_monday() as u8),
                    };
                }
                match &mut r.kind {
                    K::Month(d) if *d > 0 => {
                        let mut v = *d as i32;
                        ui.add(egui::DragValue::new(&mut v).range(1..=31));
                        *d = v as i8;
                    }
                    K::MonthNth(rank, wd) => {
                        let ranks = [(1i8, tr!("premier")), (2, tr!("deuxième")), (3, tr!("troisième")), (4, tr!("quatrième")), (-1, tr!("dernier"))];
                        ui.horizontal(|ui| {
                            let shown = ranks.iter().find(|x| x.0 == *rank).map_or("", |x| x.1);
                            egui::ComboBox::from_id_salt("rep-rang").selected_text(shown).show_ui(ui, |ui| {
                                for (v, name) in ranks {
                                    ui.selectable_value(rank, v, name);
                                }
                            });
                            egui::ComboBox::from_id_salt("rep-jour").selected_text(jours[*wd as usize % 7]).show_ui(ui, |ui| {
                                for (b, name) in jours.iter().enumerate() {
                                    ui.selectable_value(wd, b as u8, *name);
                                }
                            });
                        });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        ui.horizontal(|ui| {
            ui.label(tr!("Jusqu'au"));
            let resp = ui.add(egui::TextEdit::singleline(&mut self.until_text).desired_width(120.0).hint_text(tr!("jamais")));
            if resp.changed() {
                if self.until_text.trim().is_empty() {
                    r.until = None;
                } else if let Some((d, _)) = nlp::parse_when(&self.until_text, n) {
                    r.until = Some(d);
                }
            }
        });
        if matches!(r.kind, K::Day) || r.apres {
            ui.checkbox(&mut r.apres, tr!("Depuis la coche"));
        }
        if r != before {
            self.data.tasks[ix].repeat = Some(r);
            changed = true;
        }
        if !self.data.tasks[ix].is_done() {
            ui.separator();
            if ui.button(tr!("Sauter cette fois")).clicked() {
                match self.data.sauter(id, n) {
                    Some(_) => changed = true,
                    None => self.toasts.info(tr!("Dernière fois")),
                }
                ui.close();
            }
            ui.horizontal(|ui| {
                ui.label(tr!("Pause jusqu'au"));
                let resp = ui.add(egui::TextEdit::singleline(&mut self.pause_text).desired_width(120.0).hint_text(tr!("lundi")));
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    match nlp::parse_when(&self.pause_text, n).and_then(|(d, _)| self.data.pause(id, d, n)) {
                        Some(_) => changed = true,
                        None => self.toasts.info(tr!("pas compris")),
                    }
                    self.pause_text.clear();
                    ui.close();
                }
            });
        }
        if changed {
            self.sync_repeat_texts(ix, today);
        }
        changed
    }

    /// Réécrit les champs échéance et répéter du détail après un réglage au menu.
    fn sync_repeat_texts(&mut self, ix: usize, today: NaiveDate) {
        let t = &self.data.tasks[ix];
        self.repeat_text = t.repeat.as_ref().map(|r| r.describe(t.due.unwrap_or(today))).unwrap_or_default();
        self.due_text = t.due.map(|d| nlp::describe(d, None, today)).unwrap_or_default();
        self.remind_text = t.remind.map(|r| nlp::describe(r.date(), Some(r.time()), today)).unwrap_or_default();
    }

    // ------------------------------------------------------------------ réglages

    fn settings_ui(&mut self, ctx: &egui::Context) {
        let p = self.pal;
        let mut s = self.data.settings.clone();
        let mut onglet = self.settings_tab;
        let mut coin = false;
        // Apparence sur deux colonnes (une seule dépasserait la fenêtre)
        let k = self.k();
        let large = if onglet == 1 { 780.0 } else { 560.0 } * k;
        let etroit = ctx.content_rect().width() < 560.0 * k;
        let m = socle::ui::modal(ctx, "reglages", &p, large, if etroit { 16.0 } else { 60.0 }, |ui| {
            ui.horizontal(|ui| {
                if !etroit {
                    ui.label(RichText::new(tr!("Réglages")).font(fb(18.0)).color(p.text));
                    ui.add_space(16.0);
                }
                socle::ui::segmented(ui, &p, &mut onglet, &[((!etroit).then_some(Icon::Settings), tr!("Général")), ((!etroit).then_some(Icon::Image), tr!("Apparence")), ((!etroit).then_some(Icon::Clock), tr!("Widget"))]);
            });
            ui.add_space(10.0);
            // à l'étroit, les réglages du socle sont plus larges que la fenêtre : ils défilent
            egui::ScrollArea::new([etroit, true]).max_height(ctx.content_rect().height() - 200.0).auto_shrink([false, true]).show(ui, |ui| match onglet {
                1 => {
                    self.maj.bloc(ui, &p);
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(8.0);
                    if ui.available_width() < 620.0 * k {
                        self.hab.reglages_fond(ui);
                        ui.separator();
                        self.hab.reglages_perso(ui);
                        return;
                    }
                    ui.horizontal_top(|ui| {
                        let l = (ui.available_width() - 24.0) / 2.0;
                        ui.vertical(|ui| {
                            ui.set_width(l);
                            self.hab.reglages_fond(ui);
                        });
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.set_width(l);
                            self.hab.reglages_perso(ui);
                        });
                    });
                }
                2 => {
                    ui.checkbox(&mut s.widget, tr!("Afficher"));
                    ui.add_space(6.0);
                    egui::Grid::new("widget").num_columns(2).spacing(vec2(14.0, 8.0)).show(ui, |ui| {
                        ui.label(tr!("Opacité"));
                        ui.add(egui::Slider::new(&mut s.widget_fond, 0.0..=1.0).custom_formatter(|x, _| format!("{:.0} %", x * 100.0)));
                        ui.end_row();
                    });
                    ui.add_space(6.0);
                    // Raccourcis globaux du widget : éditeur du socle (capture des touches, conflits).
                    // Un raccourci que l'éditeur ne sait pas écrire (Win+…) reste tel quel tant qu'on n'y touche pas.
                    let mut liste = [(&s.widget_touche, "montrer", tr!("Afficher / masquer"), "Ctrl+Alt+T"), (&s.widget_touche_main, "main", tr!("Déplacer, cliquer"), "Ctrl+Alt+W")]
                        .map(|(k, id, nom, defaut)| {
                            let mut e = Entree::new(id, nom, Raccourci::lire(defaut));
                            e.raccourci = Raccourci::lire(k);
                            e
                        });
                    if let Some(i) = socle::ui::raccourcis::editeur(ui, &p, Id::unique("taches-rac"), "Tasks", &mut liste) {
                        let t = liste[i].raccourci.map(|r| r.texte()).unwrap_or_default();
                        if t.is_empty() || widget::touche(&t).is_some() {
                            *(if i == 0 { &mut s.widget_touche } else { &mut s.widget_touche_main }) = t;
                        } else {
                            self.toasts.error(tr!("{k} : Ctrl ou Alt requis", k = socle::i18n::keys(&t)));
                        }
                    }
                    for (i, e) in liste.iter().enumerate() {
                        if self.touche_prise[i] {
                            ui.colored_label(p.del, format!("{} : {}", e.nom, tr!("déjà pris")));
                        }
                    }
                    ui.add_space(6.0);
                    ui.checkbox(&mut s.widget_plein_ecran, tr!("Masquer en plein écran"));
                    ui.add_space(6.0);
                    if ui.button(tr!("Remettre au coin")).clicked() {
                        coin = true;
                    }
                }
                _ => {
                    self.maj.bloc(ui, &p);
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(tr!(socle::i18n::txt::LANGUE));
                        socle::i18n::setting(ui, &mut s.langue);
                    });
                    ui.add_space(6.0);
                    ui.checkbox(&mut s.sons, tr!("Sons"));
                    ui.horizontal(|ui| {
                        ui.label(tr!("Volume"));
                        let mut v = (s.volume * 100.0).round() as i32;
                        if ui.add(egui::Slider::new(&mut v, 0..=100).suffix(" %")).changed() {
                            s.volume = v as f32 / 100.0;
                        }
                        if ui.button(tr!("Essayer")).clicked() && s.sons {
                            sound::play(Sound::Done, s.volume);
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr!("POMODORO (MIN)")).font(fb(11.0)).color(p.muted));
                    egui::Grid::new("pomo").num_columns(2).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                        ui.label(tr!("Travail"));
                        ui.add(egui::DragValue::new(&mut s.pomo_travail).range(1..=240));
                        ui.end_row();
                        ui.label(tr!("Petite pause"));
                        ui.add(egui::DragValue::new(&mut s.pomo_pause).range(1..=120));
                        ui.end_row();
                        ui.label(tr!("Longue pause"));
                        ui.add(egui::DragValue::new(&mut s.pomo_longue).range(1..=120));
                        ui.end_row();
                        ui.label(tr!("Longue pause tous les"));
                        ui.add(egui::DragValue::new(&mut s.pomo_cycles).range(1..=12).suffix(format!(" {}", tr!("cycles"))));
                        ui.end_row();
                    });
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr!("Heures").to_uppercase()).font(fb(11.0)).color(p.muted));
                    egui::Grid::new("heures").num_columns(2).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                        for (nom, h) in [(tr!("Matin"), &mut s.heure_matin), (tr!("Soir"), &mut s.heure_soir), (tr!("Rappel"), &mut s.heure_rappel)] {
                            ui.label(nom);
                            let lue = |m: f64| NaiveTime::from_num_seconds_from_midnight_opt(m as u32 * 60, 0).unwrap_or_default();
                            let mut m = h.num_seconds_from_midnight() / 60;
                            let champ = egui::DragValue::new(&mut m).range(0..=1439).custom_formatter(|m, _| nlp::heure(lue(m))).custom_parser(|s| nlp::lire_heure(s, now()).map(|h| f64::from(h.num_seconds_from_midnight() / 60)));
                            if ui.add(champ).changed() {
                                *h = lue(f64::from(m));
                            }
                            ui.end_row();
                        }
                    });
                    ui.add_space(8.0);
                    let mut e = [Entree::new("saisie", tr!("Saisie rapide"), Raccourci::lire("Ctrl+Alt+N"))];
                    e[0].raccourci = Raccourci::lire(&s.saisie_touche);
                    if socle::ui::raccourcis::editeur(ui, &p, Id::unique("taches-rac-saisie"), "Tasks", &mut e).is_some() {
                        let t = e[0].raccourci.map(|r| r.texte()).unwrap_or_default();
                        if t.is_empty() || widget::touche(&t).is_some() {
                            s.saisie_touche = t;
                        } else {
                            self.toasts.error(tr!("{k} : Ctrl ou Alt requis", k = socle::i18n::keys(&t)));
                        }
                    }
                    if self.saisie_prise {
                        ui.colored_label(p.del, format!("{} : {}", tr!("Saisie rapide"), tr!("déjà pris")));
                    }
                    ui.add_space(6.0);
                    ui.checkbox(&mut s.notifications, tr!("Rappels"));
                    ui.checkbox(&mut s.suggestions_matin, tr!("Suggestions le matin"));
                    ui.checkbox(&mut s.demarrage_windows, tr!("Démarrer avec Windows"));
                    ui.add_space(8.0);
                    ui.label(RichText::new(format!("socle {}", socle::VERSION)).size(theme::taille::META).color(p.muted)).on_hover_text(self.path.display().to_string());
                }
            });
            ui.add_space(8.0);
            ui.button(tr!("Fermer")).clicked()
        });
        self.settings_tab = onglet;
        // l'onglet Apparence écrit dans `hab.apparence` : enregistré par `frame` (hab.modifie)
        s.apparence = self.data.settings.apparence.clone();
        if s != self.data.settings {
            if s.demarrage_windows != self.data.settings.demarrage_windows && !socle::testmode::enabled() {
                tray::autostart(s.demarrage_windows);
            }
            if s.langue != self.data.settings.langue {
                self.detail_for = None;
            }
            if s.widget_touche != self.data.settings.widget_touche || s.widget_touche_main != self.data.settings.widget_touche_main {
                self.touche_prise = [false; 2];
            }
            if s.saisie_touche != self.data.settings.saisie_touche {
                self.saisie_prise = false;
                tray::set_touche(&s.saisie_touche);
            }
            nlp::regler_heures(s.heure_matin, s.heure_soir, s.heure_rappel);
            self.data.settings = s;
            self.touch();
        }
        if coin {
            self.data.settings.widget_pos = None;
            widget::au_coin();
            self.touch();
        }
        if m.close || m.inner {
            self.settings_open = false;
        }
    }

    /// Sauvegardes lisibles, la plus récente en haut : un clic la reprend.
    fn sauvegardes_ui(&mut self, ctx: &egui::Context) {
        let p = self.pal;
        let today = self.today;
        let v = self.sauvegardes.take().unwrap_or_default();
        let mut prise = None;
        let m = socle::ui::modal(ctx, "sauvegardes", &p, 340.0, 60.0, |ui| {
            ui.label(RichText::new(tr!("Restaurer")).font(fb(15.0)).color(p.text));
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(ctx.content_rect().height() - 200.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, s) in v.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, cr(4.0), p.hover_bg);
                    }
                    let n = tr!("{n} tâche|{n} tâches", n = s.taches);
                    let nr = texte(ui, pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, &n, f(12.5), p.muted);
                    let jour = if s.jour == today { tr!("aujourd'hui").to_string() } else { long_date(s.jour) };
                    texte_max(ui, pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, &jour, f(14.0), p.text, nr.left() - r.left() - 20.0);
                    if resp.clicked() {
                        prise = Some(i);
                    }
                }
            });
            ui.add_space(8.0);
            ui.button(tr!("Fermer")).clicked()
        });
        if let Some(s) = prise.and_then(|i| v.get(i)) {
            self.restaurer_sauvegarde(s);
        } else if !(m.close || m.inner) {
            self.sauvegardes = Some(v);
        }
    }

    fn confirm_list_ui(&mut self, ctx: &egui::Context, id: u64) {
        let p = self.pal;
        let name = self.data.list_name(id).to_string();
        let k = self.data.tasks.iter().filter(|t| t.list == id).count();
        let mut go = false;
        let m = socle::ui::modal(ctx, "suppr-liste", &p, 380.0, 120.0, |ui| {
            ui.label(RichText::new(tr!("Supprimer la liste « {l} » ?", l = name)).font(fb(15.0)).color(p.text));
            ui.label(RichText::new(tr!("{n} tâche à la corbeille|{n} tâches à la corbeille", n = k)).color(p.muted));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new(tr!("Supprimer")).color(p.del)).clicked() {
                    go = true;
                }
                ui.button(tr!("Annuler")).clicked()
            })
            .inner
        });
        if go {
            self.data.remove_list(id, now());
            if self.view == View::List(id) {
                self.set_view(View::List(DEFAULT_LIST));
            }
            self.touch();
            self.confirm_delete_list = None;
        } else if m.close || m.inner {
            self.confirm_delete_list = None;
        }
    }
}

/// Abscisses des colonnes de l'échéancier.
pub(super) struct Cols {
    mx0: f32,
    mx1: f32,
    c_titre: f32,
    /// absentes quand la place manque
    c_liste: Option<f32>,
    c_ech: Option<f32>,
    c_rap: Option<f32>,
}
