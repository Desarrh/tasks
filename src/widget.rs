//! Widget flottant du pomodoro : le bloc « Maintenant » (tâche, étape, minuteur, actions) dans
//! une petite fenêtre toujours au-dessus, qui ne prend jamais le focus et que la souris traverse.
//!
//! - Fenêtre Win32 à elle, sur son propre thread : `WS_EX_LAYERED | WS_EX_TRANSPARENT |
//!   WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`, peinte par `UpdateLayeredWindow`
//!   (alpha par pixel : fond réglable jusqu'à 0 %, sans contour autour du texte).
//! - « Prendre la main » (raccourci global, ou Ctrl+K dans Tasks) : la souris ne traverse plus,
//!   on peut déplacer le widget et cliquer ses boutons ; il redevient traversant 1,5 s après que
//!   la souris l'a quitté (ou 8 s sans y venir).
//! - Masqué par un raccourci global, et tout seul quand une appli est en plein écran
//!   (`SHQueryUserNotificationState`, ou fenêtre de premier plan qui couvre tout son écran).
//! - Coût : le thread dort dans `GetMessageW`. Il ne peint que quand ce qu'il montre change
//!   (une fois par seconde quand le minuteur tourne, rien sinon).

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use socle::theme::{self, Palette};
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Largeur du widget, en points.
pub const LARGEUR: f32 = 440.0;
/// Sans minuteur.
const COMPACT: (f32, f32) = (380.0, 76.0);
const MARGE: f32 = 20.0;
const RAYON: f32 = 14.0;

/// Ce que le widget envoie à l'appli.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// raccourci « afficher / masquer »
    Basculer,
    /// bouton n° 0 (pause), 1 (passer), 2 (étape faite)
    Bouton(usize),
    /// déplacé à la souris : coin haut gauche en pixels
    Deplace(i32, i32),
    /// un raccourci n'a pas pu être pris (déjà utilisé par une autre appli)
    ToucheIndisponible(usize),
}

/// Ce qu'il faut montrer : calculé par l'appli (textes déjà traduits), dessiné ici.
#[derive(Clone, Debug, PartialEq)]
pub struct Vue {
    /// l'appli veut le voir (réglage actif et pomodoro en cours)
    pub montrer: bool,
    /// minuteur et ses boutons ; sans lui, la tâche suivante et « Terminer » seulement
    pub pomo: bool,
    /// largeur du bloc avec minuteur, en points
    pub large: f32,
    pub pal: Palette,
    /// opacité du fond, 0..=1
    pub fond: f32,
    pub etiquette: String,
    pub droite: String,
    pub titre: String,
    /// (« Étape 2 sur 4 », titre de l'étape)
    pub etape: Option<(String, String)>,
    pub temps: String,
    pub phase: String,
    pub progres: f32,
    /// libellés des boutons ; vide = absent
    pub boutons: [String; 3],
    /// taille du texte de l'appli (Apparence) : tout le bloc grandit avec elle
    pub echelle: f32,
    /// rayon des coins (Apparence)
    pub rayon: f32,
    /// police choisie dans Apparence (`None` : celle de l'appli)
    pub police: Option<String>,
}

impl Default for Vue {
    fn default() -> Self {
        Vue { montrer: false, pomo: true, large: LARGEUR, pal: theme::palette(true), fond: 0.7, etiquette: String::new(), droite: String::new(), titre: String::new(), etape: None, temps: String::new(), phase: String::new(), progres: 0.0, boutons: Default::default(), echelle: 1.0, rayon: RAYON, police: None }
    }
}

/// Réglages du thread : raccourcis, plein écran, position.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Config {
    pub touche_montrer: String,
    pub touche_main: String,
    pub plein_ecran: bool,
    pub pos: Option<(i32, i32)>,
}

type Sink = Box<dyn Fn(Event) + Send>;
static SINK: Mutex<Option<Sink>> = Mutex::new(None);
static HWND_W: AtomicIsize = AtomicIsize::new(0);
static VUE: Mutex<Option<Vue>> = Mutex::new(None);
static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

const WM_MAJ: u32 = WM_APP + 1;
const WM_CONFIG: u32 = WM_APP + 2;
const WM_COIN: u32 = WM_APP + 3;
const WM_MAIN: u32 = WM_APP + 4;
const MINUTERIE_MAIN: usize = 1;
/// revoit le plein écran : une vidéo passe en F11 sans changer de fenêtre
const MINUTERIE_PLEIN: usize = 2;

fn send(e: Event) {
    if let Ok(s) = SINK.lock()
        && let Some(f) = s.as_ref() {
            f(e);
        }
}

fn post(msg: u32) {
    let h = HWND_W.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, msg, 0, 0) };
    }
}

/// Démarre le thread du widget. `hors_ecran` : mode test (règle n° 0), fenêtre loin de l'écran
/// et aucun raccourci global.
pub fn start(sink: Sink, polices: egui::FontDefinitions, config: Config, hors_ecran: bool) {
    if HWND_W.load(Ordering::Relaxed) != 0 {
        return;
    }
    if let Ok(mut s) = SINK.lock() {
        *s = Some(sink);
    }
    if let Ok(mut c) = CONFIG.lock() {
        *c = Some(config);
    }
    let _ = std::thread::Builder::new().name("widget".into()).spawn(move || run(polices, hors_ecran));
}

/// Nouvelle vue : le widget se redessine seulement si elle diffère de la précédente.
pub fn maj(v: Vue) {
    if let Ok(mut s) = VUE.lock() {
        *s = Some(v);
    }
    post(WM_MAJ);
}

pub fn config(c: Config) {
    if let Ok(mut s) = CONFIG.lock() {
        *s = Some(c);
    }
    post(WM_CONFIG);
}

/// Remet le widget dans le coin bas droit de l'écran principal.
pub fn au_coin() {
    post(WM_COIN);
}

/// Prendre la main (déplacer, cliquer) ou la rendre.
pub fn main() {
    post(WM_MAIN);
}

pub fn actif() -> bool {
    HWND_W.load(Ordering::Relaxed) != 0
}

// ---------------------------------------------------------------------------------------------
// Raccourcis
// ---------------------------------------------------------------------------------------------

/// « Ctrl+Alt+T » → (modificateurs, touche virtuelle). Il faut au moins Ctrl, Alt ou Win.
pub fn touche(s: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut vk = None;
    for part in s.split('+').map(|p| p.trim().to_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "maj" | "shift" => mods |= MOD_SHIFT,
            "win" => mods |= MOD_WIN,
            "" => return None,
            k => {
                let c: Vec<char> = k.chars().collect();
                vk = Some(if c.len() == 1 && (c[0].is_ascii_alphanumeric()) {
                    c[0].to_ascii_uppercase() as u32
                } else if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
                    VK_F1 as u32 + n - 1
                } else {
                    match k {
                        "espace" | "space" => VK_SPACE as u32,
                        "pause" => VK_PAUSE as u32,
                        "inser" | "insert" => VK_INSERT as u32,
                        _ => return None,
                    }
                });
            }
        }
    }
    if mods & (MOD_CONTROL | MOD_ALT | MOD_WIN) == 0 {
        return None;
    }
    vk.map(|v| (mods | MOD_NOREPEAT, v))
}

fn enregistrer_touches(h: HWND, c: &Config) {
    unsafe {
        UnregisterHotKey(h, 1);
        UnregisterHotKey(h, 2);
        for (id, s) in [(1, &c.touche_montrer), (2, &c.touche_main)] {
            if s.trim().is_empty() {
                continue;
            }
            match touche(s) {
                Some((m, vk)) if RegisterHotKey(h, id, m, vk) != 0 => {}
                _ => send(Event::ToucheIndisponible(id as usize - 1)),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Plein écran
// ---------------------------------------------------------------------------------------------

/// Une appli occupe tout l'écran (jeu, vidéo, présentation) : le widget s'efface.
pub fn plein_ecran(moi: HWND) -> bool {
    unsafe {
        let mut st: QUERY_USER_NOTIFICATION_STATE = 0;
        if SHQueryUserNotificationState(&mut st) == 0 && matches!(st, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE) {
            return true;
        }
        let fg = GetForegroundWindow();
        if fg.is_null() || fg == moi || fg == GetShellWindow() || fg == GetDesktopWindow() || IsZoomed(fg) != 0 {
            return false;
        }
        let mut nom = [0u16; 32];
        let n = GetClassNameW(fg, nom.as_mut_ptr(), nom.len() as i32).max(0) as usize;
        let nom = String::from_utf16_lossy(&nom[..n]);
        if nom == "WorkerW" || nom == "Progman" {
            return false;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(fg, &mut r) == 0 {
            return false;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

// ---------------------------------------------------------------------------------------------
// Dessin (aussi utilisé pour les captures de test, sans fenêtre)
// ---------------------------------------------------------------------------------------------

/// Hauteur du widget en points selon son contenu.
pub fn hauteur(v: &Vue) -> f32 {
    if !v.pomo {
        return COMPACT.1 * v.echelle;
    }
    ((if v.etape.is_some() { 186.0 } else { 156.0 }) + if a_l_etroit(v) { 30.0 } else { 0.0 }) * v.echelle
}

/// Largeur du widget en points (suit la taille du texte).
pub fn largeur(v: &Vue) -> f32 {
    if v.pomo { v.large } else { COMPACT.0 * v.echelle }
}

/// Pas la place des boutons à côté du temps : ils passent dessous.
fn a_l_etroit(v: &Vue) -> bool {
    v.large < 420.0 * v.echelle
}

fn texte(p: &egui::Painter, pos: Pos2, al: Align2, s: &str, font: FontId, c: Color32) -> Rect {
    let g = p.layout_no_wrap(s.to_string(), font, c);
    let r = al.anchor_size(pos, g.size());
    p.galley(r.min, g, c);
    r
}

/// Texte tronqué avec « … » s'il dépasse `max`.
fn couper(p: &egui::Painter, s: &str, font: &FontId, max: f32) -> String {
    if p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x <= max {
        return s.to_string();
    }
    let mut t: String = s.to_string();
    while t.pop().is_some() {
        let c = format!("{}…", t.trim_end());
        if p.layout_no_wrap(c.clone(), font.clone(), Color32::WHITE).size().x <= max {
            return c;
        }
    }
    "…".into()
}

/// Peint le bloc « Maintenant » à partir de `o` (coin haut gauche). `cadre` : fond et liseré
/// (widget) ; sans, le bloc est posé sur la fenêtre (onglet Pomodoro).
/// Renvoie les rectangles des boutons (en points).
pub fn peindre(p: &egui::Painter, o: Pos2, v: &Vue, survol: Option<usize>, main: bool, avec_cadre: bool) -> [Option<Rect>; 3] {
    let pal = &v.pal;
    let h = hauteur(v);
    // positions × taille du texte ; les polices sont déjà à cette taille
    let k = v.echelle;
    let cadre = Rect::from_min_size(o, vec2(largeur(v), h)).shrink(0.5);
    let rayon = CornerRadius::same(v.rayon.clamp(0.0, 255.0) as u8);
    let fond = if !avec_cadre { 1.0 } else if main { v.fond.max(0.35) } else { v.fond };
    let surface = if avec_cadre { theme::blend(pal.surface, pal.bg, 0.3) } else { Color32::TRANSPARENT };
    p.rect_filled(cadre, rayon, surface.gamma_multiply(fond));
    if main {
        p.rect_stroke(cadre, rayon, Stroke::new(1.5, pal.accent), StrokeKind::Inside);
    } else if avec_cadre && fond > 0.05 {
        let reflet = if pal.dark { Color32::WHITE.gamma_multiply(0.14 * fond) } else { pal.border.gamma_multiply(fond) };
        p.rect_stroke(cadre, rayon, Stroke::new(1.0, reflet), StrokeKind::Inside);
    }
    let f = |s: f32| FontId::proportional(s);
    let fb = |s: f32| FontId::new(s, theme::bold());
    let fd = |s: f32| FontId::new(s, theme::display());
    let x0 = o.x + MARGE * k;
    let x1 = o.x + largeur(v) - MARGE * k;

    if !v.pomo {
        // deux lignes : la tâche, puis son étape ou sa liste ; « Terminer » à droite
        let cy = o.y + h / 2.0;
        let g = p.layout_no_wrap(v.boutons[2].clone(), fb(14.0), pal.accent);
        let r = Rect::from_min_size(pos2(x1 - g.size().x, cy - g.size().y / 2.0), g.size());
        p.galley(r.min, g, pal.accent);
        if survol == Some(2) {
            p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, pal.accent));
        }
        let place = r.left() - x0 - 18.0 * k;
        texte(p, pos2(x0, cy - 10.0 * k), Align2::LEFT_CENTER, &couper(p, &v.titre, &fb(17.0), place), fb(17.0), pal.text);
        let sous = v.etape.as_ref().map_or(v.droite.clone(), |(n, s)| format!("{n}  {s}"));
        texte(p, pos2(x0, cy + 13.0 * k), Align2::LEFT_CENTER, &couper(p, &sous, &f(13.0), place), f(13.0), pal.muted);
        return [None, None, (!v.boutons[2].is_empty()).then(|| r.expand2(vec2(14.0, 14.0)))];
    }
    let mut y = o.y + (MARGE + 6.0) * k;
    let r = texte(p, pos2(x0, y), Align2::LEFT_CENTER, &v.etiquette, fb(11.0), pal.accent);
    if !v.droite.is_empty() {
        let d = couper(p, &v.droite, &f(12.0), x1 - r.right() - 16.0 * k);
        texte(p, pos2(x1, y), Align2::RIGHT_CENTER, &d, f(12.0), pal.muted);
    }
    y += 28.0 * k;
    let t = couper(p, &v.titre, &fb(21.0), x1 - x0);
    texte(p, pos2(x0, y), Align2::LEFT_CENTER, &t, fb(21.0), pal.text);
    if let Some((e, s)) = &v.etape {
        y += 30.0 * k;
        let r = texte(p, pos2(x0, y), Align2::LEFT_CENTER, e, f(14.0), pal.muted);
        let s = couper(p, s, &f(14.0), x1 - r.right() - 10.0 * k);
        texte(p, pos2(r.right() + 10.0 * k, y), Align2::LEFT_CENTER, &s, f(14.0), pal.text);
    }
    y += 50.0 * k;
    let r = texte(p, pos2(x0 - 2.0 * k, y), Align2::LEFT_CENTER, &v.temps, fd(52.0), pal.text);
    let bx = r.right() + 22.0 * k;
    let ph = couper(p, &v.phase, &f(13.0), x1 - bx);
    texte(p, pos2(bx, y - 12.0 * k), Align2::LEFT_CENTER, &ph, f(13.0), pal.muted);
    let jauge = Rect::from_min_size(pos2(bx, y + 2.0 * k), vec2(x1 - bx, 3.0));
    p.rect_filled(jauge, CornerRadius::same(1), pal.soft);
    p.rect_filled(Rect::from_min_max(jauge.min, pos2(jauge.left() + jauge.width() * v.progres.clamp(0.0, 1.0), jauge.bottom())), CornerRadius::same(1), pal.accent);
    let mut boutons = [None; 3];
    let mut x = if a_l_etroit(v) { x0 } else { bx };
    for (i, b) in v.boutons.iter().enumerate() {
        if b.is_empty() {
            continue;
        }
        let font = if i == 0 { fb(13.0) } else { f(13.0) };
        let c = if i == 0 { pal.accent } else { pal.text };
        let r = texte(p, pos2(x, y + if a_l_etroit(v) { 56.0 } else { 22.0 } * k), Align2::LEFT_CENTER, b, font, c);
        if survol == Some(i) {
            p.line_segment([pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())], Stroke::new(1.0, c));
        }
        boutons[i] = Some(r.expand2(vec2(6.0, 5.0)));
        x = r.right() + 24.0 * k;
    }
    boutons
}

/// Rendu complet du widget : pixels BGRA prémultipliés, `(largeur, hauteur, pixels)`.
pub struct Rendu {
    ctx: egui::Context,
    rend: EguiSoftwareRender,
    polices: egui::FontDefinitions,
    echelle: f32,
    police: Option<String>,
}

impl Rendu {
    pub fn new(polices: egui::FontDefinitions) -> Rendu {
        let ctx = egui::Context::default();
        ctx.set_fonts(polices.clone());
        Rendu { ctx, rend: EguiSoftwareRender::new(ColorFieldOrder::Bgra), polices, echelle: 1.0, police: None }
    }

    pub fn rendre(&mut self, v: &Vue, ppp: f32, survol: Option<usize>, main: bool) -> (usize, usize, Vec<[u8; 4]>, [Option<Rect>; 3]) {
        // taille et police de l'appli : polices refaites seulement quand l'une des deux change
        if v.echelle != self.echelle || v.police != self.police {
            let mut d = self.polices.clone();
            let fd = v.police.as_deref().and_then(theme::perso::chemin_police).and_then(|p| std::fs::read(p).ok()).map(egui::FontData::from_owned);
            theme::perso::ajuster_polices(&mut d, fd, v.echelle, v.echelle);
            self.ctx.set_fonts(d);
            self.echelle = v.echelle;
            self.police = v.police.clone();
        }
        let taille = vec2(largeur(v), hauteur(v));
        let (w, h) = ((taille.x * ppp).ceil() as usize, (taille.y * ppp).ceil() as usize);
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, taille)), ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let mut boutons = [None; 3];
        let mut out = self.ctx.run_ui(raw, |ui| {
            boutons = peindre(ui.painter(), Pos2::ZERO, v, survol, main, true);
        });
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let mut px = vec![[0u8; 4]; w * h];
        let mut cible = BufferMutRef::new(&mut px, w, h);
        self.rend.render(&mut cible, &prims, &out.textures_delta, out.pixels_per_point);
        out.textures_delta.clear(); // appliquées par le rendu ci-dessus
        (w, h, px, boutons)
    }
}

// ---------------------------------------------------------------------------------------------
// Fenêtre
// ---------------------------------------------------------------------------------------------

struct Etat {
    hwnd: HWND,
    rendu: Rendu,
    vue: Vue,
    config: Config,
    hors_ecran: bool,
    /// le premier plan est en plein écran
    cache_plein: bool,
    visible: bool,
    main: Option<MainPrise>,
    survol: Option<usize>,
    boutons: [Option<Rect>; 3],
    ppp: f32,
    taille: (i32, i32),
}

struct MainPrise {
    depuis: std::time::Instant,
    dedans: bool,
    sorti: Option<std::time::Instant>,
}

thread_local! {
    static ETAT: RefCell<Option<Etat>> = const { RefCell::new(None) };
}

fn avec<R>(f: impl FnOnce(&mut Etat) -> R) -> Option<R> {
    ETAT.with(|e| e.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f)))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Coin bas droit de la zone de travail de l'écran principal.
fn coin(w: i32, h: i32, ppp: f32) -> (i32, i32) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        let m = (24.0 * ppp) as i32;
        (mi.rcWork.right - w - m, mi.rcWork.bottom - h - m)
    }
}

/// Zone de travail de l'écran qui contient ce point.
fn zone_de(x: i32, y: i32) -> RECT {
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(POINT { x: x + 40, y: y + 20 }, MONITOR_DEFAULTTONEAREST), &mut mi);
        mi.rcWork
    }
}

/// Nouveau coin haut gauche quand le widget passe de `avant` à `apres` (tailles) : collé au côté de
/// l'écran dont il est le plus près, et jamais hors de la zone de travail.
fn suivre_bord((x, y): (i32, i32), avant: (i32, i32), apres: (i32, i32), z: RECT) -> POINT {
    let axe = |p: i32, a: i32, b: i32, min: i32, max: i32| {
        let p = if p + a / 2 > (min + max) / 2 { p + a - b } else { p };
        p.min(max - b).max(min)
    };
    POINT { x: axe(x, avant.0, apres.0, z.left, z.right), y: axe(y, avant.1, apres.1, z.top, z.bottom) }
}

/// Position gardée, si elle tombe encore sur un écran.
fn pos_valide(p: Option<(i32, i32)>) -> Option<(i32, i32)> {
    let (x, y) = p?;
    let mon = unsafe { MonitorFromPoint(POINT { x: x + 40, y: y + 20 }, MONITOR_DEFAULTTONULL) };
    (!mon.is_null()).then_some((x, y))
}

impl Etat {
    fn doit_montrer(&self) -> bool {
        self.vue.montrer && !(self.config.plein_ecran && self.cache_plein)
    }

    /// Montre, cache et peint selon l'état.
    fn appliquer(&mut self) {
        let montrer = self.doit_montrer();
        if !self.hors_ecran {
            // deux secondes, regroupées avec les autres réveils de Windows
            unsafe {
                if self.vue.montrer && self.config.plein_ecran {
                    SetCoalescableTimer(self.hwnd, MINUTERIE_PLEIN, 2000, None, 1000);
                } else {
                    KillTimer(self.hwnd, MINUTERIE_PLEIN);
                }
            }
        }
        if montrer {
            self.peindre();
            if !self.visible {
                unsafe {
                    SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                }
                self.visible = true;
            }
        } else if self.visible {
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.visible = false;
            self.rendre_main();
        }
    }

    fn peindre(&mut self) {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        self.ppp = dpi as f32 / 96.0;
        let main = self.main.is_some();
        let (w, h, px, boutons) = self.rendu.rendre(&self.vue, self.ppp, self.survol, main);
        self.boutons = boutons;
        let (w, h) = (w as i32, h as i32);
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(self.hwnd, &mut r);
            let mut pos = POINT { x: r.left, y: r.top };
            if self.taille != (0, 0) && self.taille != (w, h) && !self.hors_ecran {
                // il change de taille (minuteur lancé ou arrêté) : ses bords les plus proches de
                // ceux de l'écran restent en place
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
                pos = suivre_bord((pos.x, pos.y), self.taille, (w, h), mi.rcWork);
            }
            if self.taille == (0, 0) {
                // premier affichage : position gardée, sinon le coin de l'écran
                let (x, y) = if self.hors_ecran { (-32000, -32000) } else { pos_valide(self.config.pos).unwrap_or_else(|| coin(w, h, self.ppp)) };
                // la position gardée vient peut-être de l'autre taille : toujours dans l'écran
                pos = if self.hors_ecran { POINT { x, y } } else { suivre_bord((x, y), (w, h), (w, h), zone_de(x, y)) };
            }
            self.taille = (w, h);
            let ecran = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(ecran);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if !bmp.is_null() && !bits.is_null() {
                std::ptr::copy_nonoverlapping(px.as_ptr() as *const u8, bits as *mut u8, px.len() * 4);
                let old = SelectObject(dc, bmp);
                let taille = SIZE { cx: w, cy: h };
                let zero = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                UpdateLayeredWindow(self.hwnd, ecran, &pos, &taille, dc, &zero, 0, &blend, ULW_ALPHA);
                SelectObject(dc, old);
                DeleteObject(bmp);
            }
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut(), ecran);
        }
    }

    fn prendre_main(&mut self) {
        if !self.visible || self.main.is_some() {
            return self.rendre_main();
        }
        self.main = Some(MainPrise { depuis: std::time::Instant::now(), dedans: false, sorti: None });
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) & !(WS_EX_TRANSPARENT as isize);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex);
            SetTimer(self.hwnd, MINUTERIE_MAIN, 250, None);
        }
        self.peindre();
    }

    fn rendre_main(&mut self) {
        if self.main.take().is_none() {
            return;
        }
        self.survol = None;
        unsafe {
            KillTimer(self.hwnd, MINUTERIE_MAIN);
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) | WS_EX_TRANSPARENT as isize;
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex);
        }
        if self.visible {
            self.peindre();
        }
    }

    /// Minuterie (seulement quand on a la main) : la rendre quand la souris est partie.
    fn surveiller(&mut self) {
        let Some(m) = self.main.as_mut() else { return };
        let mut c = POINT { x: 0, y: 0 };
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            GetCursorPos(&mut c);
            GetWindowRect(self.hwnd, &mut r);
        }
        let dedans = c.x >= r.left && c.x < r.right && c.y >= r.top && c.y < r.bottom;
        let n = std::time::Instant::now();
        if dedans {
            m.dedans = true;
            m.sorti = None;
        } else if m.dedans {
            if m.sorti.get_or_insert(n).elapsed().as_millis() > 1500 {
                self.rendre_main();
            }
        } else if m.depuis.elapsed().as_secs() >= 8 {
            self.rendre_main();
        }
    }

    fn bouton_sous(&self, x: i32, y: i32) -> Option<usize> {
        let p = pos2(x as f32 / self.ppp, y as f32 / self.ppp);
        self.boutons.iter().position(|b| b.is_some_and(|b| b.contains(p)))
    }
}

unsafe extern "system" fn sur_premier_plan(_h: HWINEVENTHOOK, _ev: u32, _w: HWND, _o: i32, _c: i32, _t: u32, _ms: u32) {
    revoir_plein_ecran();
}

fn revoir_plein_ecran() {
    let change = avec(|e| {
        let p = plein_ecran(e.hwnd);
        let c = p != e.cache_plein;
        e.cache_plein = p;
        c
    });
    if change == Some(true) {
        avec(|e| e.appliquer());
    }
}

fn coords(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32)
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MAJ => {
            let v = VUE.lock().ok().and_then(|mut v| v.take());
            if let Some(v) = v {
                avec(|e| {
                    // le plein écran peut arriver sans changement de fenêtre (F11) : revu à chaque mise à jour
                    if e.config.plein_ecran && v.montrer {
                        e.cache_plein = plein_ecran(e.hwnd);
                    }
                    if v != e.vue || e.doit_montrer() != e.visible {
                        e.vue = v;
                        e.appliquer();
                    }
                });
            }
            0
        }
        WM_CONFIG => {
            let c = CONFIG.lock().ok().and_then(|c| c.clone());
            if let Some(c) = c {
                avec(|e| {
                    let touches = (c.touche_montrer != e.config.touche_montrer || c.touche_main != e.config.touche_main) && !e.hors_ecran;
                    e.config = c;
                    if touches {
                        enregistrer_touches(e.hwnd, &e.config);
                    }
                    e.appliquer();
                });
            }
            0
        }
        WM_COIN => {
            avec(|e| {
                let (x, y) = coin(e.taille.0, e.taille.1, e.ppp);
                if !e.hors_ecran {
                    unsafe { SetWindowPos(e.hwnd, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
                }
                send(Event::Deplace(x, y));
            });
            0
        }
        WM_MAIN => {
            avec(|e| e.prendre_main());
            0
        }
        WM_HOTKEY => {
            match wp {
                1 => send(Event::Basculer),
                2 => {
                    avec(|e| e.prendre_main());
                }
                _ => {}
            }
            0
        }
        WM_TIMER if wp == MINUTERIE_MAIN => {
            avec(|e| e.surveiller());
            0
        }
        WM_TIMER if wp == MINUTERIE_PLEIN => {
            revoir_plein_ecran();
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_NCHITTEST => {
            // boutons : zone cliente ; ailleurs : barre de titre (glisser pour déplacer)
            let (x, y) = coords(lp);
            let mut r: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetWindowRect(h, &mut r) };
            let sur_bouton = avec(|e| e.bouton_sous(x - r.left, y - r.top).is_some()).unwrap_or(false);
            if sur_bouton { HTCLIENT as LRESULT } else { HTCAPTION as LRESULT }
        }
        WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
            let (x, y) = if msg == WM_MOUSEMOVE {
                coords(lp)
            } else {
                let (sx, sy) = coords(lp);
                let mut r: RECT = unsafe { std::mem::zeroed() };
                unsafe { GetWindowRect(h, &mut r) };
                (sx - r.left, sy - r.top)
            };
            avec(|e| {
                let s = e.bouton_sous(x, y);
                if s != e.survol && e.main.is_some() {
                    e.survol = s;
                    e.peindre();
                }
            });
            unsafe { DefWindowProcW(h, msg, wp, lp) }
        }
        WM_LBUTTONUP => {
            let (x, y) = coords(lp);
            if let Some(Some(b)) = avec(|e| e.bouton_sous(x, y)) {
                send(Event::Bouton(b));
            }
            0
        }
        WM_EXITSIZEMOVE => {
            let mut r: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetWindowRect(h, &mut r) };
            send(Event::Deplace(r.left, r.top));
            0
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            avec(|e| {
                if e.visible {
                    e.peindre();
                }
            });
            0
        }
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

fn run(polices: egui::FontDefinitions, hors_ecran: bool) {
    unsafe {
        let inst = GetModuleHandleW(std::ptr::null());
        let classe = wide("TachesWidget");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: classe.as_ptr(), hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let titre = wide("Tasks — pomodoro");
        let h = CreateWindowExW(ex, classe.as_ptr(), titre.as_ptr(), WS_POPUP, -32000, -32000, 10, 10, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
        if h.is_null() {
            return;
        }
        let config = CONFIG.lock().ok().and_then(|c| c.clone()).unwrap_or_default();
        if !hors_ecran {
            enregistrer_touches(h, &config);
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, std::ptr::null_mut(), Some(sur_premier_plan), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        ETAT.with(|e| {
            *e.borrow_mut() = Some(Etat {
                hwnd: h,
                rendu: Rendu::new(polices),
                vue: Vue::default(),
                config,
                hors_ecran,
                cache_plein: false,
                visible: false,
                main: None,
                survol: None,
                boutons: [None; 3],
                ppp: 1.0,
                taille: (0, 0),
            })
        });
        HWND_W.store(h as isize, Ordering::Relaxed);
        // une vue a pu arriver avant la fenêtre
        PostMessageW(h, WM_MAJ, 0, 0);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raccourcis_lus() {
        assert_eq!(touche("Ctrl+Alt+T"), Some((MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'T' as u32)));
        assert_eq!(touche("ctrl + maj + f9"), Some((MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_F9 as u32)));
        assert_eq!(touche("Win+Shift+P"), Some((MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'P' as u32)));
        assert_eq!(touche("T"), None, "il faut Ctrl, Alt ou Win");
        assert_eq!(touche("Maj+T"), None);
        assert_eq!(touche("Ctrl+Alt+"), None);
        assert_eq!(touche("Ctrl+Truc"), None);
    }

    #[test]
    fn change_de_taille_dans_son_coin() {
        let z = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let f = |p, a, b| { let q = suivre_bord(p, a, b, z); (q.x, q.y) };
        let (petit, grand) = ((380, 76), (440, 186));
        assert_eq!(f((1516, 940), petit, grand), (1456, 830), "bas droit : les mêmes marges");
        assert_eq!(f((1456, 830), grand, petit), (1516, 940), "et retour");
        assert_eq!(f((24, 24), petit, grand), (24, 24), "haut gauche");
        assert_eq!(f((1556, 940), grand, grand), (1480, 854), "position gardée de l'autre taille : ramenée dans l'écran");
    }

    #[test]
    fn rendu_transparent_et_lisible() {
        let polices = theme::font_definitions(theme::FontOptions { bold: true, emoji: false, symbols: false });
        let mut r = Rendu::new(polices);
        let mut v = Vue { montrer: true, titre: "Écrire".into(), temps: "18:42".into(), phase: "Travail 2/4".into(), etiquette: "POMODORO".into(), boutons: ["Pause".into(), "Passer".into(), String::new()], ..Vue::default() };
        v.fond = 0.0;
        let (w, h, px, b) = r.rendre(&v, 1.0, None, false);
        assert_eq!((w, h), (LARGEUR as usize, hauteur(&v) as usize));
        assert!(px[w * 2 + w / 2][3] == 0, "fond à 0 % : transparent");
        assert!(px.iter().filter(|p| p[3] > 200).count() > 500, "le texte reste opaque");
        assert!(b[0].is_some() && b[1].is_some() && b[2].is_none());
        v.fond = 1.0;
        let (_, _, px, _) = r.rendre(&v, 1.0, None, false);
        assert_eq!(px[w * 30 + w / 2][3], 255, "fond opaque");
    }
}
