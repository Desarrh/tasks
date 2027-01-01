//! Zone de notification : icône, menu, info-bulle (mini-minuteur), notifications discrètes,
//! démarrage avec Windows. Une fenêtre cachée sur son propre thread reçoit les messages.
//! Jamais démarré en mode test (règle n° 0 : aucune notification réelle).

use socle::tr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub enum Event {
    Show,
    NewTask,
    Pomodoro,
    Dodo,
    /// installer la version trouvée
    Maj,
    Quit,
    /// sortie de veille ou heure changée : les rappels prévus entre-temps sont dus
    Reveil,
    /// session verrouillée, ou PC mis en veille
    Absent { verrou: bool },
    Deverrouille,
    /// raccourci global : petite fenêtre de saisie
    Saisie,
    /// raccourci refusé par Windows (déjà pris par une autre appli)
    ToucheIndisponible,
}

/// Pénombre présent : l'entrée « Dodo » apparaît dans le menu.
pub static DODO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

type Sink = Box<dyn Fn(Event) + Send>;
static SINK: Mutex<Option<Sink>> = Mutex::new(None);
/// version trouvée (ex. `v0.11.0`) : l'entrée « Mettre à jour » du menu en dépend
static MAJ: Mutex<Option<String>> = Mutex::new(None);

/// Posé par l'appli à chaque image ou réveil : le menu est construit à la demande, sur le thread de l'icône.
pub fn set_maj(tag: Option<String>) {
    if let Ok(mut m) = MAJ.lock()
        && *m != tag {
            *m = tag;
        }
}
static HWND_TRAY: AtomicIsize = AtomicIsize::new(0);
/// texte en attente pour l'info-bulle et la notification (posé par l'interface, lu par le thread)
static TIP: Mutex<String> = Mutex::new(String::new());
/// raccourci global de la saisie rapide
static TOUCHE: Mutex<String> = Mutex::new(String::new());
static NOTE: Mutex<Option<(String, String)>> = Mutex::new(None);

const WM_TRAY: u32 = WM_APP + 1;
const WM_SET_TIP: u32 = WM_APP + 2;
const WM_NOTIFY_NOW: u32 = WM_APP + 3;
const WM_TOUCHE: u32 = WM_APP + 4;

fn send(e: Event) {
    if let Ok(s) = SINK.lock()
        && let Some(f) = s.as_ref() {
            f(e);
        }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn copy_into(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn base(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

fn icon(hwnd: HWND, add: bool) {
    unsafe {
        let mut nid = base(hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        // icône n° 1 de l'exe à la petite taille de la zone de notification (16, 20 ou 24 px selon
        // l'échelle, chaque taille est dessinée dans l'ico)
        let t = GetSystemMetrics(SM_CXSMICON);
        nid.hIcon = LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, IMAGE_ICON, t, t, LR_SHARED) as HICON;
        if nid.hIcon.is_null() {
            nid.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
        }
        let tip = TIP.lock().map(|t| t.clone()).unwrap_or_default();
        copy_into(&mut nid.szTip, if tip.is_empty() { "Tasks" } else { &tip });
        Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &nid);
    }
}

fn menu(hwnd: HWND) {
    unsafe {
        let m = CreatePopupMenu();
        AppendMenuW(m, MF_STRING, 1, wide(tr!("Ouvrir Tasks")).as_ptr());
        AppendMenuW(m, MF_STRING, 2, wide(tr!("Nouvelle tâche")).as_ptr());
        AppendMenuW(m, MF_STRING, 7, wide(tr!("Saisie rapide")).as_ptr());
        AppendMenuW(m, MF_STRING, 3, wide(tr!("Pomodoro")).as_ptr());
        if DODO.load(std::sync::atomic::Ordering::Relaxed) {
            AppendMenuW(m, MF_STRING, 5, wide(tr!("Dodo")).as_ptr());
        }
        let maj = MAJ.lock().ok().and_then(|m| m.clone());
        if let Some(v) = maj {
            AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(m, MF_STRING, 6, wide(&tr!("Mettre à jour ({v})", v = v)).as_ptr());
        }
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(m, MF_STRING, 4, wide(tr!("Quitter Tasks")).as_ptr());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd); // pour que le menu se ferme au clic à côté
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null());
        DestroyMenu(m);
        match cmd {
            1 => send(Event::Show),
            2 => send(Event::NewTask),
            3 => send(Event::Pomodoro),
            4 => send(Event::Quit),
            5 => send(Event::Dodo),
            6 => send(Event::Maj),
            7 => send(Event::Saisie),
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    static TASKBAR: AtomicIsize = AtomicIsize::new(0);
    match msg {
        WM_TRAY => {
            match (lp as u32) & 0xffff {
                WM_LBUTTONUP => send(Event::Show),
                NIN_BALLOONUSERCLICK => send(Event::Show),
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(hwnd),
                _ => {}
            }
            0
        }
        WM_SET_TIP => {
            let mut nid = base(hwnd);
            nid.uFlags = NIF_TIP;
            let tip = TIP.lock().map(|t| t.clone()).unwrap_or_default();
            copy_into(&mut nid.szTip, if tip.is_empty() { "Tasks" } else { &tip });
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
            0
        }
        WM_TOUCHE => {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
            let t = TOUCHE.lock().map(|t| t.clone()).unwrap_or_default();
            unsafe { UnregisterHotKey(hwnd, 1) };
            if !t.is_empty() && !crate::widget::touche(&t).is_some_and(|(m, vk)| unsafe { RegisterHotKey(hwnd, 1, m, vk) } != 0) {
                send(Event::ToucheIndisponible);
            }
            0
        }
        WM_HOTKEY => {
            send(Event::Saisie);
            0
        }
        WM_NOTIFY_NOW => {
            if let Some((title, body)) = NOTE.lock().ok().and_then(|mut n| n.take()) {
                let mut nid = base(hwnd);
                nid.uFlags = NIF_INFO;
                copy_into(&mut nid.szInfoTitle, &title);
                copy_into(&mut nid.szInfo, &body);
                // discrète : sans son, respecte « ne pas déranger »
                nid.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
                unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
            }
            0
        }
        // les attentes de Windows ne comptent pas le temps de veille : sans ce réveil, un rappel
        // échu pendant la veille arriverait en retard de toute la durée de celle-ci
        WM_POWERBROADCAST if wp as u32 == PBT_APMRESUMEAUTOMATIC => {
            send(Event::Reveil);
            1
        }
        WM_POWERBROADCAST if wp as u32 == PBT_APMSUSPEND => {
            send(Event::Absent { verrou: false });
            1
        }
        WM_WTSSESSION_CHANGE => {
            match wp as u32 {
                WTS_SESSION_LOCK => send(Event::Absent { verrou: true }),
                WTS_SESSION_UNLOCK => send(Event::Deverrouille),
                _ => {}
            }
            0
        }
        WM_TIMECHANGE => {
            send(Event::Reveil);
            0
        }
        _ => {
            // l'Explorateur a redémarré : remettre l'icône
            if msg != 0 && msg as isize == TASKBAR.load(Ordering::Relaxed) {
                icon(hwnd, true);
            }
            if msg == WM_CREATE {
                TASKBAR.store(unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) } as isize, Ordering::Relaxed);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
    }
}

pub fn start(sink: Sink) {
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(sink);
    std::thread::Builder::new()
        .name("zone-notif".into())
        .spawn(|| unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let class = wide("TachesZoneNotif");
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&wc);
            // fenêtre jamais affichée (une fenêtre « message-only » ne reçoit pas TaskbarCreated)
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), wide("Tâches").as_ptr(), WS_POPUP, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
            if hwnd.is_null() {
                return;
            }
            HWND_TRAY.store(hwnd as isize, Ordering::Relaxed);
            icon(hwnd, true);
            windows_sys::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(hwnd, windows_sys::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION);
            PostMessageW(hwnd, WM_TOUCHE, 0, 0);
            PostMessageW(hwnd, WM_NOTIFY_NOW, 0, 0); // rappel échu avant que l'icône existe
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            icon(hwnd, false);
        })
        .ok();
}

fn post(msg: u32) {
    let h = HWND_TRAY.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, msg, 0, 0) };
    }
}

/// Raccourci global de la saisie rapide (vide : aucun). Pris quand l'icône existe, donc jamais
/// en mode test.
pub fn set_touche(t: &str) {
    if let Ok(mut x) = TOUCHE.lock() {
        *x = t.to_string();
    }
    post(WM_TOUCHE);
}

/// Info-bulle de l'icône (mini-minuteur du pomodoro). Sans effet si l'icône n'existe pas.
pub fn set_tip(text: &str) {
    if let Ok(mut t) = TIP.lock() {
        if *t == text {
            return;
        }
        *t = text.to_string();
    }
    post(WM_SET_TIP);
}

/// Notification Windows discrète (sans son). Au démarrage, elle attend l'icône ; en mode test
/// (jamais d'icône), rien ne s'affiche.
pub fn notify(title: &str, body: &str) {
    if let Ok(mut n) = NOTE.lock() {
        *n = Some((title.to_string(), body.to_string()));
    }
    post(WM_NOTIFY_NOW);
}

pub fn active() -> bool {
    HWND_TRAY.load(Ordering::Relaxed) != 0
}

/// À la fermeture : retirer l'icône tout de suite.
pub fn stop() {
    let h = HWND_TRAY.load(Ordering::Relaxed);
    if h != 0 {
        icon(h as HWND, false);
    }
}

/// Démarrage avec Windows : HKCU\…\Run, valeur « Taches ». Écrit par l'exe lui-même
/// (lancé via explorer.exe, pour échapper à la virtualisation MSIX).
pub fn autostart(on: bool) {
    use windows_sys::Win32::System::Registry::*;
    let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = wide("Taches");
    unsafe {
        let mut h = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_SET_VALUE, &mut h) != 0 {
            return;
        }
        if on {
            if let Ok(exe) = std::env::current_exe() {
                let v = wide(&format!("\"{}\" --demarrage", exe.display()));
                RegSetValueExW(h, name.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
            }
        } else {
            RegDeleteValueW(h, name.as_ptr());
        }
        RegCloseKey(h);
    }
}

/// L'entrée Run existe.
pub fn autostart_actif() -> bool {
    use windows_sys::Win32::System::Registry::*;
    let z = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (z("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), z("Taches"));
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) == 0 }
}

/// Au lancement : l'entrée Run fait foi. Absente, elle n'est pas créée (l'utilisateur coche s'il
/// veut) ; présente (installeur Copper, ancienne version), elle est gardée et vise cet exe.
pub fn autostart_au_lancement() -> bool {
    let on = autostart_actif();
    if on {
        autostart(true);
    }
    on
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Première installation : rien n'est ajouté au démarrage de Windows ; une entrée déjà là (case
    /// de l'installeur, ancienne version) reste, avec le chemin de cet exe. Ruche à part : le vrai
    /// registre n'est pas touché. Seul, car HKCU est détourné pour tout le processus :
    /// `cargo test demarrage_seulement_si_demande -- --ignored`.
    #[test]
    #[ignore]
    fn demarrage_seulement_si_demande() {
        use windows_sys::Win32::System::Registry::*;
        let z = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let d = std::env::temp_dir().join(format!("copper-ruche-tasks-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        unsafe {
            let (mut ruche, mut run) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(RegLoadAppKeyW(z(&d.join("r.hiv").to_string_lossy()).as_ptr(), &mut ruche, KEY_ALL_ACCESS, 0, 0), 0);
            assert_eq!(RegCreateKeyW(ruche, z("Software\\Microsoft\\Windows\\CurrentVersion\\Run").as_ptr(), &mut run), 0);
            assert_eq!(RegOverridePredefKey(HKEY_CURRENT_USER, ruche), 0);
            let vide = (autostart_au_lancement(), autostart_actif());
            let v = z("\"C:\\ancien.exe\" --demarrage");
            RegSetValueExW(run, z("Taches").as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
            let garde = autostart_au_lancement();
            let mut b = [0u16; 1024];
            let mut n = 2048u32;
            RegGetValueW(run, std::ptr::null(), z("Taches").as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), b.as_mut_ptr() as *mut _, &mut n);
            RegOverridePredefKey(HKEY_CURRENT_USER, std::ptr::null_mut());
            RegCloseKey(run);
            RegCloseKey(ruche);
            let _ = std::fs::remove_dir_all(&d);
            assert_eq!(vide, (false, false));
            let lu = String::from_utf16_lossy(&b[..n as usize / 2 - 1]);
            assert!(garde && lu == format!("\"{}\" --demarrage", std::env::current_exe().unwrap().display()), "{lu}");
        }
    }

    /// Messages donnés directement à la procédure, sans fenêtre ni icône.
    #[test]
    fn sortie_de_veille_reveille_l_appli() {
        let (tx, rx) = std::sync::mpsc::channel();
        *SINK.lock().unwrap() = Some(Box::new(move |e| {
            let _ = tx.send(match e {
                Event::Reveil => "reveil",
                Event::Absent { verrou: true } => "verrou",
                Event::Absent { .. } => "veille",
                Event::Deverrouille => "retour",
                _ => "autre",
            });
        }));
        unsafe {
            wndproc(std::ptr::null_mut(), WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as WPARAM, 0);
            wndproc(std::ptr::null_mut(), WM_TIMECHANGE, 0, 0);
            wndproc(std::ptr::null_mut(), WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as WPARAM, 0);
            wndproc(std::ptr::null_mut(), WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as WPARAM, 0);
            wndproc(std::ptr::null_mut(), WM_POWERBROADCAST, PBT_APMSUSPEND as WPARAM, 0);
        }
        *SINK.lock().unwrap() = None;
        assert_eq!(rx.iter().collect::<Vec<_>>(), ["reveil", "reveil", "verrou", "retour", "veille"]);
    }
}
