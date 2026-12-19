//! Petites fenêtres à côté de la principale : saisie rapide (prend le focus) et rappels (ne le
//! prennent jamais). Créées à la demande, détruites à la fermeture : rien en mémoire au repos.

use crate::UserEvent;
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use std::num::NonZeroU32;
use socle::theme::Palette;
use std::rc::Rc;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowLevel};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Genre {
    Saisie,
    Rappels,
}

impl Genre {
    fn largeur(self) -> f32 {
        if self == Genre::Saisie { 620.0 } else { 400.0 }
    }
}

pub struct Petite {
    pub genre: Genre,
    pub window: Rc<Window>,
    egui: egui_winit::State,
    _context: softbuffer::Context<Rc<Window>>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    renderer: EguiSoftwareRender,
    ctx: egui::Context,
    /// hauteur du contenu à la dernière image, en points
    hauteur: f32,
    echelle: f32,
    /// a eu le focus : le perdre la ferme (saisie)
    active: bool,
    /// couleurs en place dans `ctx`
    pal: Option<Palette>,
}

/// Zone de travail : écran de la souris (saisie), ou principal (rappels).
fn zone(genre: Genre) -> RECT {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        if genre == Genre::Saisie && !socle::testmode::enabled() {
            GetCursorPos(&mut p);
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY), &mut mi);
        mi.rcWork
    }
}

impl Petite {
    /// `polices` : déjà à la taille du texte choisie dans Apparence.
    pub fn new(el: &ActiveEventLoop, genre: Genre, polices: egui::FontDefinitions, echelle: f32, proxy: EventLoopProxy<UserEvent>) -> Option<Petite> {
        let saisie = genre == Genre::Saisie;
        let hauteur = 90.0;
        let attrs = Window::default_attributes()
            .with_title(if saisie { "Tasks — saisie" } else { "Tasks — rappels" })
            .with_inner_size(LogicalSize::new(genre.largeur() * echelle, hauteur * echelle))
            .with_decorations(false)
            .with_resizable(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_visible(false)
            .with_active(false);
        let window = Rc::new(el.create_window(attrs).ok()?);
        let h = crate::hwnd_of(&window) as HWND;
        unsafe {
            // hors de la barre des tâches ; les rappels ne prennent jamais le focus, même cliqués
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) & !(WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_TOOLWINDOW | if saisie { 0 } else { WS_EX_NOACTIVATE }) as isize);
            let rond = DWMWCP_ROUND;
            DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const rond).cast(), 4);
        }
        let context = softbuffer::Context::new(window.clone()).ok()?;
        let surface = softbuffer::Surface::new(&context, window.clone()).ok()?;
        let ctx = egui::Context::default();
        ctx.set_fonts(polices);
        ctx.set_request_repaint_callback(move |i| {
            // seulement le réveil immédiat (survol, frappe) : rien n'est animé ici
            if i.delay.is_zero() {
                let _ = proxy.send_event(UserEvent::Petite(genre));
            }
        });
        let egui = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, &*window, Some(window.scale_factor() as f32), None, Some(4096));
        Some(Petite { genre, window, egui, _context: context, surface, renderer: EguiSoftwareRender::new(ColorFieldOrder::Bgra), ctx, hauteur, echelle, active: false, pal: None })
    }

    /// Taille du contenu et place à l'écran : saisie au tiers haut, rappels en haut à droite.
    fn placer(&self) {
        let z = zone(self.genre);
        let e = self.window.scale_factor() as f32;
        let (w, h) = ((self.genre.largeur() * self.echelle * e).round() as i32, (self.hauteur * e).round() as i32);
        let _ = self.window.request_inner_size(winit::dpi::PhysicalSize::new(w, h));
        let (x, y) = match self.genre {
            Genre::Saisie => ((z.left + z.right - w) / 2, z.top + (z.bottom - z.top) / 4),
            Genre::Rappels => (z.right - w - (16.0 * e) as i32, z.top + (16.0 * e) as i32),
        };
        self.window.set_outer_position(PhysicalPosition::new(x, y));
    }

    pub fn montrer(&self) {
        self.placer();
        let h = crate::hwnd_of(&self.window);
        if socle::testmode::enabled() {
            socle::testmode::hide(h); // règle n° 0
        } else if self.genre == Genre::Saisie {
            self.window.set_visible(true);
            self.window.focus_window();
        } else {
            unsafe { SetWindowPos(h as HWND, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        }
        self.window.request_redraw();
    }

    /// Un évènement de cette fenêtre. Vrai : la fermer.
    pub fn evenement(&mut self, ev: &WindowEvent) -> bool {
        if self.egui.on_window_event(&self.window, ev).repaint {
            self.window.request_redraw();
        }
        match ev {
            WindowEvent::CloseRequested => true,
            WindowEvent::Focused(true) => {
                self.active = true;
                false
            }
            WindowEvent::Focused(false) => self.genre == Genre::Saisie && std::mem::take(&mut self.active),
            WindowEvent::ScaleFactorChanged { .. } => {
                self.placer();
                false
            }
            _ => false,
        }
    }

    /// Dessine une image ; `f` rend la hauteur de son contenu. `capture` : l'image en PNG (essais).
    pub fn peindre(&mut self, pal: Palette, capture: Option<&std::path::Path>, mut f: impl FnMut(&mut egui::Ui) -> f32) {
        if self.pal != Some(pal) {
            self.pal = Some(pal);
            socle::theme::apply(&self.ctx, &pal);
            self.ctx.all_styles_mut(|s| s.visuals.text_cursor.blink = false);
        }
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        let mut raw = self.egui.take_egui_input(&self.window);
        socle::testmode::prepare_input(&mut raw);
        let mut voulue = self.hauteur;
        let mut out = self.ctx.run_ui(raw, |ui| voulue = f(ui));
        self.egui.handle_platform_output(&self.window, out.platform_output);
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        if self.surface.resize(w, h).is_ok()
            && let Ok(mut buf) = self.surface.buffer_mut() {
                let [r, g, b, _] = pal.surface.to_array();
                buf.fill(u32::from_be_bytes([0, r, g, b]));
                let mut cible = BufferMutRef::new(bytemuck::cast_slice_mut(&mut buf[..]), w.get() as usize, h.get() as usize);
                self.renderer.render(&mut cible, &prims, &out.textures_delta, out.pixels_per_point);
                if let Some(c) = capture.filter(|_| voulue == self.hauteur) {
                    let px: Vec<u8> = buf.iter().flat_map(|p| { let [_, r, g, b] = p.to_be_bytes(); [r, g, b, 255] }).collect();
                    let _ = image::save_buffer(c, &px, w.get(), h.get(), image::ColorType::Rgba8);
                }
                let _ = buf.present();
            }
        out.textures_delta.clear(); // appliquées par le rendu ci-dessus
        if voulue != self.hauteur {
            self.hauteur = voulue;
            self.placer();
            self.window.request_redraw();
        }
    }
}
