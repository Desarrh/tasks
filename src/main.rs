#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(feature = "capture")]
mod capture;
mod cli;
mod export;
mod fichier;
mod historique;
mod liens;
mod model;
mod nlp;
mod petite;
mod recur;
mod sound;
mod tray;
mod widget;

use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use std::num::NonZeroU32;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// Rendu CPU (comme l'Explorateur et Mémoire) : pas de contexte GPU, ~0 % au repos.
struct Gfx {
    window: Rc<Window>,
    egui: egui_winit::State,
    _context: softbuffer::Context<Rc<Window>>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    /// partagé avec le suivi de la fenêtre (le socle redessine le fond pendant un déplacement)
    renderer: Rc<RefCell<EguiSoftwareRender>>,
}

enum UserEvent {
    RepaintAt(Instant),
    Tray(tray::Event),
    /// arguments d'une 2e instance
    Args(Vec<String>),
    Widget(widget::Event),
    /// Copper demande la fermeture (sur un autre fil)
    Quitter,
    /// la mise à jour a changé d'état (installation finie ou échouée), même fenêtre cachée
    MajReveil,
    /// une petite fenêtre (saisie rapide, rappels) demande une image
    Petite(petite::Genre),
}

struct Runner {
    ctx: egui::Context,
    proxy: winit::event_loop::EventLoopProxy<UserEvent>,
    gfx: Option<Gfx>,
    petites: Vec<petite::Petite>,
    app: Option<app::App>,
    next_repaint: Option<Instant>,
    visible: bool,
    start_hidden: bool,
    args: Vec<String>,
    title: String,
    frames: u32,
    attente: u32,
    started: Instant,
    /// la mise à jour à l'essai est validée
    confirme: bool,
    /// prochaine recherche de mise à jour fenêtre cachée
    maj_cache: Instant,
    /// rappels déjà dessinés dans leur petite fenêtre
    rappels_vus: (Vec<u64>, Option<i64>),
    /// un échec d'installation a déjà été annoncé
    echec_dit: bool,
    /// l'enregistrement à la fermeture a échoué et c'est dit : la demande suivante quitte
    quitter_quand_meme: bool,
    /// première image à vide faite (egui n'a pas de polices avant) ; ses textures attendent la première vraie image
    amorce: Option<egui::TexturesDelta>,
    /// le rendu a été vidé pendant que la fenêtre était cachée
    polices_a_redonner: bool,
    /// elle était agrandie à la dernière fermeture : à refaire à la première ouverture
    agrandir: bool,
    /// séquence à capturer (`TACHES_SEQUENCE`, feature `capture`)
    #[cfg(feature = "capture")]
    seq: Option<capture::Seq>,
}

pub const ANCIEN: &str = "Taches";
pub const NOUVEAU: &str = "Tasks";
static NOM: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Tout au début de `main` : déplace les données de l'ancien nom Taches (hors mode test, sauf
/// `SOCLE_RENOMMAGE=1`). Le nom renvoyé sert à tout pendant la session.
fn init_nom() -> &'static str {
    let force = std::env::var_os("SOCLE_RENOMMAGE").is_some_and(|v| v == "1");
    NOM.get_or_init(|| if !socle::testmode::enabled() || force { socle::instance::renommage(ANCIEN, NOUVEAU) } else { NOUVEAU })
}

/// Nom du dossier et de l'instance : Tasks (Taches si l'ancien tourne encore ou si la copie a échoué).
pub fn nom() -> &'static str {
    NOM.get().copied().unwrap_or(NOUVEAU)
}

/// Nom de l'instance unique. En mode test il n'y en a pas (le vrai Tasks ne doit rien recevoir),
/// sauf un nom d'essai donné par `TACHES_INSTANCE`.
pub fn instance_nom() -> Option<String> {
    if socle::testmode::enabled() { std::env::var("TACHES_INSTANCE").ok().filter(|n| n.starts_with("TasksEssai")) } else { Some(nom().into()) }
}

/// Données : `%APPDATA%\Tasks\taches.json` (anciennement `Taches`) ; `TACHES_DIR` pour les tests et essais.
fn data_path() -> PathBuf {
    let dir = std::env::var_os("TACHES_DIR").map(PathBuf::from).unwrap_or_else(|| socle::paths::config_dir(nom()));
    dir.join("taches.json")
}

fn hwnd_of(w: &Window) -> isize {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match w.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Taille et place de la fenêtre hors agrandissement, même réduite ou agrandie.
fn placement(h: isize) -> Option<model::Fenetre> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, IsZoomed, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED};
    unsafe {
        let mut w: WINDOWPLACEMENT = std::mem::zeroed();
        w.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(h as _, &mut w) == 0 {
            return None;
        }
        let r = w.rcNormalPosition;
        Some(model::Fenetre { rect: [r.left, r.top, r.right, r.bottom], agrandie: IsZoomed(h as _) != 0 || w.flags & WPF_RESTORETOMAXIMIZED != 0 })
    }
}

/// Remet la fenêtre, encore cachée, où elle était, ou dans l'écran le plus proche si sa barre de
/// titre ne serait plus sur aucun (Windows ne le fait que pour une fenêtre visible).
fn placer(h: isize, f: &model::Fenetre) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SetWindowPlacement, WINDOWPLACEMENT};
    let [mut left, mut top, mut right, mut bottom] = f.rect;
    let (w, h_) = (right.saturating_sub(left), bottom.saturating_sub(top));
    if w < 200 || h_ < 200 {
        return;
    }
    unsafe {
        let titre = RECT { left: left + 60, top, right: right - 60, bottom: top + 30 };
        if MonitorFromRect(&titre, MONITOR_DEFAULTTONULL).is_null() {
            let mut m: MONITORINFO = std::mem::zeroed();
            m.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(MonitorFromRect(&titre, MONITOR_DEFAULTTONEAREST), &mut m) == 0 {
                return;
            }
            let e = m.rcWork;
            (left, top) = (left.min(e.right - w).max(e.left), top.min(e.bottom - h_).max(e.top));
            (right, bottom) = (left + w, top + h_);
        }
    }
    // deux fois : arriver sur un écran d'une autre échelle change la taille
    for _ in 0..2 {
        unsafe {
            let mut w: WINDOWPLACEMENT = std::mem::zeroed();
            w.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            (w.showCmd, w.rcNormalPosition) = (SW_HIDE as u32, RECT { left, top, right, bottom });
            SetWindowPlacement(h as _, &w);
        }
    }
}

impl Runner {
    fn paint(&mut self) {
        let (Some(gfx), Some(app)) = (self.gfx.as_mut(), self.app.as_mut()) else { return };
        let size = gfx.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        let mut raw = gfx.egui.take_egui_input(&gfx.window);
        socle::testmode::prepare_input(&mut raw);
        #[cfg(feature = "capture")]
        if let Some(s) = self.seq.as_mut() {
            s.entree(&mut raw, self.ctx.pixels_per_point(), app.hab.fond_actif().source.est_uni() || app.hab.calques().is_some());
        }
        let mut out = self.ctx.run_ui(raw, |ui| app.frame(ui));
        if let Some(mut avant) = self.amorce.take() {
            avant.append(std::mem::take(&mut out.textures_delta)); // polices de l'image à vide
            out.textures_delta = avant;
        }
        if std::mem::take(&mut self.polices_a_redonner) {
            out.textures_delta.push(egui::TextureId::default(), atlas(&self.ctx));
        }
        gfx.egui.handle_platform_output(&gfx.window, out.platform_output);
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        if gfx.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buf) = gfx.surface.buffer_mut() else { return };
        app.hab.composer(&self.ctx, &mut buf, w.get() as usize, h.get() as usize);
        {
            let px: &mut [[u8; 4]] = bytemuck::cast_slice_mut(&mut buf[..]);
            let mut target = BufferMutRef::new(px, w.get() as usize, h.get() as usize);
            gfx.renderer.borrow_mut().render(&mut target, &prims, &out.textures_delta, out.pixels_per_point);
        }
        out.textures_delta.clear(); // appliquées par le rendu ci-dessus
        #[cfg(feature = "capture")]
        if self.seq.as_mut().is_some_and(|s| s.image(&buf, w.get(), h.get())) {
            std::process::exit(0);
        }
        let _ = buf.present();
        self.frames += 1;
        confirmer(&mut self.confirme); // première image affichée : la mise à jour à l'essai est validée
        // le fond d'image se prépare sur un thread : la capture l'attend (2 s au plus)
        let pret = app.hab.fond_actif().source.est_uni() || app.hab.calques().is_some() || self.attente > 120;
        if self.frames == 8 && !pret {
            self.frames = 7;
            self.attente += 1;
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        // essais : `TACHES_CAPTURE=fichier.png` avec le mode test → capture PrintWindow puis sortie
        if self.frames == 8 && socle::testmode::enabled()
            && let (Some(out), Some(g)) = (std::env::var_os("TACHES_CAPTURE"), &self.gfx) {
                if let Some((w, h, px)) = socle::testmode::capture(hwnd_of(&g.window)) {
                    // seulement la zone cliente (sans le cadre de la fenêtre)
                    let (cx, cy, cw, ch) = client_dans_fenetre(hwnd_of(&g.window)).unwrap_or((0, 0, w, h));
                    let mut img = image::RgbaImage::from_raw(w, h, px).unwrap_or_default();
                    let img = image::imageops::crop(&mut img, cx, cy, cw.min(w - cx), ch.min(h - cy)).to_image();
                    let _ = img.save(&out);
                }
                std::process::exit(0);
            }
        // essais : `TACHES_ESSAI=cacher` cache la fenêtre après huit images (mesure de mémoire)
        if self.frames == 8 && socle::testmode::enabled() && std::env::var("TACHES_ESSAI").is_ok_and(|e| e == "cacher") {
            return self.hide();
        }
        if self.frames < 8 && socle::testmode::enabled() && (std::env::var_os("TACHES_CAPTURE").is_some() || std::env::var("TACHES_ESSAI").is_ok_and(|e| e == "cacher")) {
            self.redraw();
        }
        #[cfg(feature = "capture")]
        if self.seq.is_some() {
            self.redraw();
        }
        self.after();
    }

    /// Fenêtre cachée (zone de notification) : la recherche quotidienne et le menu doivent vivre
    /// aussi. Au plus une fois par heure, et à chaque réponse d'une recherche.
    fn maj_en_cache(&mut self) {
        if self.visible {
            return;
        }
        if let Some(a) = self.app.as_mut() {
            passe_cachee(&self.ctx, a, &mut self.amorce);
            a.maj_debut(&self.ctx);
        }
        // démarrage caché (`--demarrage`) : aucune image n'est dessinée, mais l'appli tourne
        if self.app.is_some() && self.started.elapsed() > std::time::Duration::from_secs(3) {
            confirmer(&mut self.confirme);
        }
    }

    /// Ouvre ou ferme la saisie rapide et les rappels, selon ce que veut l'appli. Renvoie quand
    /// revoir le plein écran : des rappels en attendent la fin, ou doivent lui céder la place.
    fn petites(&mut self, el: &ActiveEventLoop) -> Option<std::time::Duration> {
        let a = self.app.as_ref()?;
        if self.visible && self.frames == 0 {
            return None; // thème et police sont adoptés à la première image
        }
        // règle n° 0 : en essai, seulement si on le demande (et alors invisibles)
        let test = socle::testmode::enabled();
        let mut revoir = None;
        let secondes = std::time::Duration::from_secs;
        for (genre, voulue) in [(petite::Genre::Saisie, a.saisie_ouverte), (petite::Genre::Rappels, (!a.data.rappels.is_empty() || a.absence_min().is_some()) && (!test || std::env::var("TACHES_ESSAI").is_ok_and(|e| e == "rappels" || e == "absence")))] {
            let i = self.petites.iter().position(|p| p.genre == genre);
            match (i, voulue) {
                (Some(i), false) => {
                    self.petites.remove(i);
                }
                // un jeu ou une vidéo en plein écran : les rappels attendent la fin
                (None, true) if genre == petite::Genre::Rappels && !test && widget::plein_ecran(std::ptr::null_mut()) => revoir = Some(secondes(20)),
                // lancé pendant que le panneau est ouvert : il s'efface, et reviendra
                (Some(i), true) if genre == petite::Genre::Rappels && !test && widget::plein_ecran(hwnd_of(&self.petites[i].window) as _) => {
                    self.petites.remove(i);
                    revoir = Some(secondes(20));
                }
                (None, true) => {
                    let (polices, k) = a.polices_petites();
                    if let Some(p) = petite::Petite::new(el, genre, polices, k, self.proxy.clone()) {
                        p.montrer();
                        self.petites.push(p);
                    }
                    if genre == petite::Genre::Rappels && !test {
                        revoir = Some(secondes(2));
                    }
                }
                (Some(i), true) if genre == petite::Genre::Rappels => {
                    if self.rappels_vus.0 != a.data.rappels || self.rappels_vus.1 != a.absence_min() {
                        self.petites[i].window.request_redraw();
                    }
                    if !test {
                        revoir = Some(secondes(2));
                    }
                }
                _ => {}
            }
        }
        if self.rappels_vus.0 != a.data.rappels || self.rappels_vus.1 != a.absence_min() {
            self.rappels_vus = (a.data.rappels.clone(), a.absence_min());
        }
        revoir
    }

    fn peindre_petite(&mut self, i: usize) {
        let (Some(p), Some(a)) = (self.petites.get_mut(i), self.app.as_mut()) else { return };
        let genre = p.genre;
        // essais : `TACHES_CAPTURE_PETITE=fichier.png` écrit l'image puis quitte
        let capture = std::env::var_os("TACHES_CAPTURE_PETITE").filter(|_| socle::testmode::enabled()).map(PathBuf::from);
        p.peindre(a.pal_petite(), capture.as_deref(), |ui| if genre == petite::Genre::Saisie { a.saisie_ui(ui) } else { a.rappels_ui(ui) });
        if capture.is_some_and(|c| c.exists()) {
            std::process::exit(0);
        }
        // la fenêtre principale ne montre rien de la saisie tant que la tâche n'est pas ajoutée
        if genre == petite::Genre::Rappels || !a.saisie_ouverte {
            self.redraw();
        }
    }

    /// Applique ce que l'app a demandé (cacher, quitter, titre).
    fn after(&mut self) {
        let Some(app) = self.app.as_mut() else { return };
        let out = std::mem::take(&mut app.out);
        if out.quit {
            self.quit();
        }
        if out.relire {
            self.relire();
        }
        if out.hide {
            self.hide();
        }
        if out.montrer {
            self.show();
        }
        if let (Some(g), Some(a)) = (&self.gfx, &self.app)
            && a.title != self.title {
                self.title = a.title.clone();
                g.window.set_title(&self.title);
            }
    }

    fn retenir_fenetre(&mut self) {
        if let (true, Some(g), Some(a)) = (self.visible && !socle::testmode::enabled(), &self.gfx, self.app.as_mut())
            && let Some(f) = placement(hwnd_of(&g.window)) {
                a.set_fenetre(f);
            }
    }

    fn quit(&mut self) {
        self.retenir_fenetre();
        if let Some(a) = self.app.as_mut()
            && a.flush().is_err()
            && !self.quitter_quand_meme
            && !socle::arret::en_cours() {
                // disque plein, fichier tenu par un autre programme : l'erreur est affichée
                self.quitter_quand_meme = true;
                return self.show();
            }
        tray::stop();
        std::process::exit(0);
    }

    /// L'appli et ses branchements : au démarrage, et quand le fichier de tâches redevient lisible.
    fn nouvelle_app(&self, window: &Window, renderer: &Rc<RefCell<EguiSoftwareRender>>) -> app::App {
        let mut a = app::App::new(&self.ctx, data_path());
        a.hab.set_fenetre(hwnd_of(window)); // fond « Windows » calé sur le bureau
        // fenêtre cachée, egui n'annonce que la première demande d'image : le socle nous réveille lui-même
        let p = self.proxy.clone();
        a.maj.reveiller_par(move || {
            let _ = p.send_event(UserEvent::MajReveil);
        });
        // déplacement fluide : le socle redessine le fond avant que la fenêtre bouge
        let r = renderer.clone();
        a.hab.suivre(move |px, w, h| {
            if let Ok(mut r) = r.try_borrow_mut() {
                r.blit_canvas_to_buffer(&mut BufferMutRef::new(bytemuck::cast_slice_mut(px), w, h));
            }
        });
        let p = self.proxy.clone();
        a.widget_sink = Some(Box::new(move |e| {
            let _ = p.send_event(UserEvent::Widget(e));
        }));
        tray::DODO.store(a.penombre.is_some(), std::sync::atomic::Ordering::Relaxed);
        if let Some(msg) = socle::crash::pending_toast(crash_nom(), "Tasks") {
            a.toasts.error(msg);
        }
        if !socle::testmode::enabled() {
            if !a.bloque() {
                tray::autostart(a.data.settings.demarrage_windows);
            }
            tray::set_touche(&a.data.settings.saisie_touche);
        }
        a
    }

    fn relire(&mut self) {
        let Some(g) = &self.gfx else { return };
        let mut a = self.nouvelle_app(&g.window, &g.renderer);
        for args in self.app.take().map(|a| a.en_attente).unwrap_or_default() {
            a.on_args(&args);
        }
        socle::i18n::set(&a.data.settings.langue);
        if self.visible {
            a.on_show();
        }
        self.app = Some(a);
        self.redraw();
    }

    fn hide(&mut self) {
        if self.gfx.is_some() {
            // sans icône dans la zone de notification, fermer = quitter (sinon l'app serait introuvable)
            if !tray::active() && !socle::testmode::enabled() {
                return self.quit();
            }
        }
        self.retenir_fenetre();
        if let Some(g) = self.gfx.as_ref().filter(|_| !socle::testmode::enabled()) {
            g.window.set_visible(false);
        }
        self.visible = false;
        self.liberer();
    }

    /// Fenêtre cachée : ses images (surface, canevas et formes gardées par le rendu) sont rendues,
    /// soit deux à trois fois largeur × hauteur × 4 octets.
    fn liberer(&mut self) {
        let Some(g) = self.gfx.as_mut() else { return };
        let _ = g.surface.resize(NonZeroU32::MIN, NonZeroU32::MIN);
        // le rendu garde aussi les textures : on ne le remplace que s'il n'y a que celle des
        // polices, redonnée entière à la prochaine image (`paint`)
        if self.frames > 0 && self.ctx.tex_manager().read().num_allocated() == 1 {
            *g.renderer.borrow_mut() = EguiSoftwareRender::new(ColorFieldOrder::Bgra);
            self.polices_a_redonner = true;
        }
    }

    fn show(&mut self) {
        let Some(g) = &self.gfx else { return };
        if let Some(a) = self.app.as_mut() {
            a.on_show();
        }
        if !socle::testmode::enabled() {
            g.window.set_visible(true);
            if std::mem::take(&mut self.agrandir) {
                g.window.set_maximized(true);
            }
            g.window.set_minimized(false);
            g.window.focus_window();
        }
        self.visible = true;
        g.window.request_redraw();
    }

    fn redraw(&self) {
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }
}

impl ApplicationHandler<UserEvent> for Runner {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let test = socle::testmode::enabled();
        let attrs = Window::default_attributes()
            .with_title("Tasks")
            .with_inner_size(LogicalSize::new(1080.0, 700.0))
            .with_min_inner_size(LogicalSize::new(340.0, 360.0))
            .with_window_icon(window_icon())
            .with_visible(false)
            .with_active(false);
        let window = Rc::new(el.create_window(attrs).expect("création de la fenêtre"));
        if test {
            socle::testmode::hide(hwnd_of(&window));
            // essais : `TACHES_ECHELLE=1.25` → 1280 × 800 points à cette échelle (cadrage des maquettes)
            if let Some(e) = std::env::var("TACHES_ECHELLE").ok().and_then(|v| v.parse::<f32>().ok()) {
                let l = std::env::var("TACHES_LARGEUR").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1280.0);
                let _ = window.request_inner_size(winit::dpi::PhysicalSize::new((l * e) as u32, (800.0 * e) as u32));
                self.ctx.set_zoom_factor(e / window.scale_factor() as f32);
            }
        }
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("surface");
        let egui = egui_winit::State::new(self.ctx.clone(), egui::ViewportId::ROOT, &*window, Some(window.scale_factor() as f32), None, Some(8192));
        let renderer = Rc::new(RefCell::new(EguiSoftwareRender::new(ColorFieldOrder::Bgra)));
        // essais : `TACHES_BUREAU=image.png` impose ce fond d'écran au fond « Windows » (le vrai n'est jamais lu)
        if let (true, Some(img)) = (test, std::env::var_os("TACHES_BUREAU")) {
            use socle::theme::bureau::{Ajustement, Bureau, EcranBureau, RectI};
            socle::theme::bureau::imposer(Some(Bureau { ecrans: vec![EcranBureau { rect: RectI::new(0, 0, 1920, 1080), image: Some(PathBuf::from(img)) }], mode: Ajustement::Remplir, couleur: 0x20_20_20 }));
        }
        let mut a = self.nouvelle_app(&window, &renderer);
        if let Some(f) = a.data.settings.fenetre.filter(|_| !test) {
            placer(hwnd_of(&window), &f);
            self.agrandir = f.agrandie;
        }
        a.on_args(&std::mem::take(&mut self.args));
        a.essai();
        // essais : `TACHES_WIDGET_CAPTURE=fichier.png` rend le widget sans fenêtre, sur une image
        if test
            && let Some(out) = std::env::var_os("TACHES_WIDGET_CAPTURE") {
                let fond = std::env::var_os("TACHES_WIDGET_FOND").map(PathBuf::from);
                passe_cachee(&self.ctx, &mut a, &mut self.amorce); // le thème partagé, comme le widget réel
                a.capture_widget(std::path::Path::new(&out), fond.as_deref());
                std::process::exit(0);
            }
        self.app = Some(a);
        self.gfx = Some(Gfx { window, egui, _context: context, surface, renderer });
        if test || !self.start_hidden {
            self.show();
        }
    }

    fn window_event(&mut self, _el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(i) = self.petites.iter().position(|p| p.window.id() == id) {
            if matches!(event, WindowEvent::RedrawRequested) {
                self.peindre_petite(i);
            } else if self.petites[i].evenement(&event)
                && let Some(a) = self.app.as_mut() {
                    match self.petites[i].genre {
                        petite::Genre::Saisie => a.saisie_ouverte = false,
                        petite::Genre::Rappels => a.fermer_rappels(),
                    }
                }
            return;
        }
        let Some(gfx) = self.gfx.as_mut() else { return };
        let resp = gfx.egui.on_window_event(&gfx.window, &event);
        match event {
            WindowEvent::CloseRequested => {
                if let Some(a) = self.app.as_mut() {
                    let _ = a.save_now(); // un échec est dit et réessayé
                }
                self.hide();
            }
            // cachée, elle ne se dessine plus : elle reprendrait la mémoire rendue par `liberer`
            WindowEvent::RedrawRequested if self.visible => self.paint(),
            WindowEvent::RedrawRequested => {}
            // fond « Windows » : il suit la fenêtre sur le bureau
            WindowEvent::Moved(_) if self.app.as_ref().is_some_and(|a| a.hab.suit_le_bureau()) => gfx.window.request_redraw(),
            _ => {
                if resp.repaint {
                    gfx.window.request_redraw();
                }
            }
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, ev: UserEvent) {
        match ev {
            UserEvent::RepaintAt(t) => {
                if t <= Instant::now() {
                    self.maj_en_cache(); // réponse d'une recherche pendant que la fenêtre est cachée
                    self.redraw();
                } else {
                    self.next_repaint = Some(self.next_repaint.map_or(t, |n| n.min(t)));
                }
            }
            UserEvent::Tray(e) => match e {
                tray::Event::Show => self.show(),
                tray::Event::NewTask => {
                    self.show();
                    if let Some(a) = self.app.as_mut() {
                        a.focus_new();
                    }
                }
                tray::Event::Pomodoro => {
                    if let Some(a) = self.app.as_mut() {
                        a.pomodoro_toggle();
                    }
                    self.redraw();
                }
                tray::Event::Dodo => {
                    if let Some(a) = self.app.as_mut() {
                        a.dodo();
                    }
                    self.redraw();
                }
                tray::Event::Maj => {
                    if let Some(a) = self.app.as_ref() {
                        a.maj.installer(&self.ctx);
                    }
                }
                tray::Event::Quit => self.quit(),
                tray::Event::Saisie => match self.app.as_mut() {
                    Some(a) if a.bloque() => self.show(),
                    Some(a) => a.saisie_ouverte = !a.saisie_ouverte,
                    None => {}
                },
                tray::Event::ToucheIndisponible => {
                    if let Some(a) = self.app.as_mut() {
                        a.saisie_prise = true;
                    }
                }
                tray::Event::Absent { verrou } => {
                    if let Some(a) = self.app.as_mut() {
                        a.absent(app::now(), verrou);
                    }
                }
                tray::Event::Deverrouille => {
                    if let Some(a) = self.app.as_mut() {
                        a.de_retour();
                    }
                }
                tray::Event::Reveil => {} // `about_to_wait` suit : rappels échus, jour suivant
            },
            UserEvent::Petite(g) => self.petites.iter().filter(|p| p.genre == g).for_each(|p| p.window.request_redraw()),
            UserEvent::Quitter => self.quit(),
            UserEvent::MajReveil => {
                if let Some(a) = self.app.as_mut() {
                    a.maj_debut(&self.ctx); // installation finie : quitter
                    match a.maj.etat() {
                        socle::update::Etat::Echec(e) if !self.visible && !self.echec_dit => {
                            self.echec_dit = true;
                            tray::notify("Tasks", &e.to_string());
                        }
                        socle::update::Etat::Echec(_) => {}
                        _ => self.echec_dit = false,
                    }
                }
                self.after();
            }
            UserEvent::Widget(e) => {
                if let Some(a) = self.app.as_mut() {
                    a.on_widget(e);
                }
                self.redraw();
            }
            UserEvent::Args(args) => {
                if let Some(a) = self.app.as_mut() {
                    a.on_args(&args);
                }
                if !args.iter().any(|x| x == "--demarrage") && !cli::modifie(&args) {
                    self.show();
                } else {
                    self.redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // logique de fond (rappels, pomodoro, jour suivant, enregistrement) même fenêtre cachée
        let mut next = self.next_repaint;
        if !self.visible && Instant::now() >= self.maj_cache {
            self.maj_cache = Instant::now() + std::time::Duration::from_secs(3600);
            self.maj_en_cache();
        }
        if !self.visible {
            // réveil toutes les heures, pour que la recherche quotidienne parte même sans autre évènement
            let t = if self.confirme { self.maj_cache } else { self.started + std::time::Duration::from_secs(4) }; // démarrage caché : essai validé après 4 s
            next = Some(next.map_or(t, |n| n.min(t)));
            if !self.confirme && Instant::now() >= t {
                self.maj_en_cache();
            }
        }
        if let Some(a) = self.app.as_mut() {
            if let Some(m) = a.blocage_tick() {
                tray::notify("Tasks", m);
            }
            let (changed, wake) = a.tick();
            if changed && self.visible {
                self.redraw();
            }
            if let Some(w) = wake {
                let t = Instant::now() + w;
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        self.after();
        if let Some(d) = self.petites(el) {
            let t = Instant::now() + d;
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        if let Some(t) = self.next_repaint
            && t <= Instant::now() {
                self.next_repaint = None;
                self.redraw();
            }
        match next {
            Some(t) if t > Instant::now() => el.set_control_flow(ControlFlow::WaitUntil(t)),
            Some(_) => el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + std::time::Duration::from_millis(16))),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if let Some(a) = self.app.as_mut() {
            let _ = a.flush();
        }
        tray::stop();
    }
}

/// La texture des polices, entière.
fn atlas(ctx: &egui::Context) -> egui::epaint::ImageDelta {
    let options = ctx.tex_manager().read().meta(egui::TextureId::default()).map_or(egui::TextureOptions::LINEAR, |m| m.options);
    egui::epaint::ImageDelta::full(ctx.fonts(|f| f.image()), options)
}

/// Fenêtre cachée : une image egui à vide, pour que l'habillage adopte le thème partagé (`debut`
/// s'appelle dans `run_ui`, et egui n'a pas de polices avant sa première image). Ses textures sont
/// gardées pour la première vraie image.
fn passe_cachee(ctx: &egui::Context, a: &mut app::App, en_attente: &mut Option<egui::TexturesDelta>) {
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| a.habillage_cache(ui.ctx()));
    let delta = std::mem::take(&mut out.textures_delta);
    match en_attente {
        Some(d) => d.append(delta),
        None => *en_attente = Some(delta),
    }
}

/// La version installée par une mise à jour tourne : fin de l'essai, copies de l'exe remises
/// au même contenu (Tasks.exe et Taches.exe). Une seule fois ; sans effet hors essai.
fn confirmer(fait: &mut bool) {
    if !*fait {
        *fait = true;
        if socle::update::confirm_started() {
            socle::update::accorder_copies(&["Tasks.exe", "Taches.exe"]);
        }
    }
}

/// Zone cliente dans le rectangle de la fenêtre : (x, y, largeur, hauteur) en pixels.
fn client_dans_fenetre(hwnd: isize) -> Option<(u32, u32, u32, u32)> {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};
    unsafe {
        let h = hwnd as windows_sys::Win32::Foundation::HWND;
        let (mut w, mut c): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
        let mut o = POINT { x: 0, y: 0 };
        if GetWindowRect(h, &mut w) == 0 || GetClientRect(h, &mut c) == 0 || ClientToScreen(h, &mut o) == 0 {
            return None;
        }
        Some(((o.x - w.left).max(0) as u32, (o.y - w.top).max(0) as u32, c.right as u32, c.bottom as u32))
    }
}

fn window_icon() -> Option<winit::window::Icon> {
    let img = image::load_from_memory(include_bytes!("../assets/icon64.png")).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

/// Nom du journal de plantage : en mode test, jamais celui de l'utilisateur.
fn crash_nom() -> &'static str {
    if socle::testmode::enabled() { "TasksTest" } else { nom() }
}

/// Dépôt et noms de l'exe pour la mise à jour (le zip contient `Tasks.exe`).
pub fn updater() -> socle::update::Updater {
    socle::update::Updater { repo: "Desarrh/tasks", current: env!("CARGO_PKG_VERSION"), asset_suffix: "windows-x64.zip", exe_name: Some("Tasks.exe") }
}

fn main() {
    // une version à l'essai qui plante est remplacée tout de suite par l'ancienne
    socle::update::rollback_on_panic();
    init_nom();
    socle::crash::install(crash_nom(), env!("CARGO_PKG_VERSION"));
    socle::update::cleanup_old();
    // sans --apres-maj ni --retour-maj
    let args: Vec<String> = socle::update::arguments();
    let test = socle::testmode::enabled();
    if test {
        sound::MUTE.store(true, std::sync::atomic::Ordering::Relaxed); // règle n° 0 : aucun son
    }
    // avant les commandes : la langue décide aussi des mots compris à la saisie
    // (la fenêtre, elle, la prend en lisant ses tâches : le fichier n'est lu qu'une fois)
    let fenetre = args.iter().all(|a| a == "--demarrage");
    let langue = if fenetre { String::new() } else { fichier::langue(&data_path()) };
    socle::i18n::init(&[("en", include_str!("../lang/en.txt"))], &langue);
    // commandes sans fenêtre (Lanceur) : jamais d'interface ici
    if let Some(code) = cli::run(&args, &data_path()) {
        std::process::exit(code);
    }
    let start_hidden = args.iter().any(|a| a == "--demarrage");
    let mut instance = None;
    if test {
        // règle n° 0 : ni notification, ni icône pendant les tests
        socle::testmode::low_priority();
    }
    if let Some(nom) = instance_nom() {
        match socle::instance::start(&nom, &args) {
            socle::instance::Start::Forwarded => return,
            socle::instance::Start::Primary(i) => instance = Some(i),
            socle::instance::Start::Alone => {}
        }
    }
    // à l'essai : trois démarrages sans première image et l'ancienne version revient
    if socle::update::startup() == socle::update::Startup::RolledBack {
        return;
    }
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().expect("boucle d’événements");
    let proxy = event_loop.create_proxy();
    if !test {
        // Copper, ou Windows qui s'arrête : fermeture demandée sur un autre fil ; enregistre et quitte
        let p = proxy.clone();
        socle::copper::ecouter(move || {
            let _ = p.send_event(UserEvent::Quitter);
        });
    }
    if let Some(i) = instance {
        let p = proxy.clone();
        i.listen(move |a| {
            let _ = p.send_event(UserEvent::Args(a));
        });
    }
    if !test {
        let p = proxy.clone();
        tray::start(Box::new(move |e| {
            let _ = p.send_event(UserEvent::Tray(e));
        }));
    }
    let ctx = egui::Context::default();
    let p2 = proxy.clone();
    ctx.set_request_repaint_callback(move |info| {
        let _ = p2.send_event(UserEvent::RepaintAt(Instant::now() + info.delay));
    });
    let mut runner = Runner { ctx, proxy, gfx: None, petites: Vec::new(), app: None, next_repaint: None, visible: false, start_hidden, args, title: String::new(), frames: 0, attente: 0, started: Instant::now(), confirme: false, maj_cache: Instant::now(), rappels_vus: Default::default(), echec_dit: false, quitter_quand_meme: false, amorce: None, polices_a_redonner: false, agrandir: false, #[cfg(feature = "capture")] seq: capture::Seq::charger("TACHES_SEQUENCE") };
    let _ = event_loop.run_app(&mut runner);
}

#[cfg(test)]
mod tests_fenetre {
    use super::{placement, placer};
    use crate::model::Fenetre;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, IsWindowVisible, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW};

    /// Une vraie fenêtre, jamais montrée.
    #[test]
    fn fenetre_remise_a_sa_place() {
        let classe: Vec<u16> = "STATIC\0".encode_utf16().collect();
        unsafe {
            let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, classe.as_ptr(), std::ptr::null(), WS_OVERLAPPEDWINDOW, 0, 0, 900, 600, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null()) as isize;
            assert!(h != 0);
            let f = Fenetre { rect: [40, 60, 440, 760], agrandie: false };
            placer(h, &f);
            assert_eq!(placement(h), Some(f));
            placer(h, &Fenetre { rect: [1, 1, 20, 20], agrandie: false });
            assert_eq!(placement(h), Some(f), "taille absurde ignorée");
            // écran débranché : ramenée dans un écran présent, à la même taille
            placer(h, &Fenetre { rect: [30000, 30000, 30400, 30700], agrandie: false });
            let [left, top, right, bottom] = placement(h).unwrap().rect;
            assert_eq!((right - left, bottom - top), (400, 700));
            assert!(!MonitorFromRect(&RECT { left, top, right, bottom: top + 30 }, MONITOR_DEFAULTTONULL).is_null(), "{left} {top}");
            // seul le bas dépasserait à l'écran : la barre de titre reste à portée
            placer(h, &Fenetre { rect: [40, -500, 440, 200], agrandie: false });
            assert!(placement(h).unwrap().rect[1] >= 0);
            assert_eq!(IsWindowVisible(h as _), 0, "jamais montrée");
            DestroyWindow(h as _);
        }
    }
}

#[cfg(test)]
mod tests_renommage {
    /// Faux profil : `%APPDATA%\\Taches` et `%LOCALAPPDATA%\\Taches` → Tasks, ancien en `.migre`.
    #[test]
    fn migration_taches_vers_tasks() {
        let t = std::env::temp_dir().join(format!("tasks-migration-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (roam, local) = (t.join("Roaming"), t.join("Local"));
        std::fs::create_dir_all(roam.join(super::ANCIEN)).unwrap();
        std::fs::create_dir_all(local.join(super::ANCIEN).join("fonds")).unwrap();
        std::fs::write(roam.join(super::ANCIEN).join("taches.json"), b"{\"version\":1}").unwrap();
        std::fs::write(local.join(super::ANCIEN).join("fonds").join("f.bin"), b"f").unwrap();
        let m = socle::paths::migrer_dans(&[roam.clone(), local.clone()], super::ANCIEN, super::NOUVEAU);
        assert!(!matches!(m, socle::paths::Migration::Echec(_)));
        assert_eq!(std::fs::read(roam.join("Tasks").join("taches.json")).unwrap(), b"{\"version\":1}");
        assert_eq!(std::fs::read(local.join("Tasks").join("fonds").join("f.bin")).unwrap(), b"f");
        assert!(roam.join("Taches.migre").is_dir() && local.join("Taches.migre").is_dir() && !roam.join("Taches").exists());
        let _ = std::fs::remove_dir_all(&t);
    }
}

/// Essai d'une vraie mise à jour (`cargo test -- --ignored essai_maj`), à lancer après la
/// publication d'une version : tout se passe dans un dossier temporaire, sans fenêtre visible, et
/// la copie de l'utilisateur n'est pas touchée.
#[cfg(test)]
mod essai_maj {
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// Étape 2, dans la copie de l'exe de test : se fait passer pour la 0.0.1 et se remplace par la
    /// version publiée. Sans effet quand elle n'est pas lancée par l'étape 1.
    #[test]
    #[ignore]
    fn essai_maj_etape() {
        if std::env::var_os("TACHES_ESSAI_MAJ").is_none() {
            return;
        }
        let u = socle::update::Updater { current: "0.0.1", ..super::updater() };
        let r = u.check().expect("recherche").expect("une version publiée");
        u.install(&r, &|_| {}).expect("installation");
    }

    /// Sans console : elle prendrait le focus, même sur un jeu en plein écran.
    fn commande(exe: impl AsRef<std::ffi::OsStr>) -> Command {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(exe);
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    }

    fn sha256(exe: &std::path::Path) -> String {
        let o = commande("certutil").args(["-hashfile"]).arg(exe).arg("SHA256").output().expect("certutil");
        String::from_utf8_lossy(&o.stdout).lines().nth(1).unwrap_or("").replace(' ', "").to_lowercase()
    }

    /// Étape 1 : copie l'exe de test sous le nom de l'appli, le lance sur l'étape 2, vérifie
    /// l'empreinte (`TACHES_SHA` : celle de l'exe publié), puis lance le résultat dix secondes.
    #[test]
    #[ignore]
    fn essai_maj_reelle() {
        let dir = std::env::temp_dir().join(format!("tasks-essai-maj-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("profil")).unwrap();
        let exe = dir.join("Tasks.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let profil = dir.join("profil");
        let env = |c: &mut Command| {
            c.env("SOCLE_TEST", "1").env("APPDATA", &profil).env("LOCALAPPDATA", &profil).env("TACHES_DIR", profil.join("donnees"));
        };
        let mut c = commande(&exe);
        c.args(["--exact", "essai_maj::essai_maj_etape", "--ignored", "--nocapture", "--test-threads=1"]).env("TACHES_ESSAI_MAJ", "1");
        env(&mut c);
        assert!(c.status().unwrap().success(), "étape 2 en échec");
        let empreinte = sha256(&exe);
        eprintln!("empreinte de l'exe obtenu : {empreinte}");
        if let Ok(attendue) = std::env::var("TACHES_SHA") {
            assert_eq!(empreinte, attendue.to_lowercase(), "l'exe obtenu n'est pas celui publié");
        }
        let mut c = commande(&exe);
        env(&mut c);
        let mut enfant = c.stdin(Stdio::null()).spawn().expect("lancement");
        std::thread::sleep(Duration::from_secs(10));
        let tourne = enfant.try_wait().unwrap().is_none();
        let temoin = dir.join("Tasks.exe.essai").exists();
        let _ = enfant.kill(); // le processus lancé ici, par son handle
        let _ = enfant.wait();
        assert!(tourne, "la nouvelle version s'est arrêtée");
        assert!(!temoin, "le témoin d'essai est resté");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
