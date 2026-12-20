//! Adresses web dans un texte (titre, note) : où elles sont, et les ouvrir.

use std::ops::Range;

/// Plages d'octets des adresses : `http://`, `https://` ou `www.`, jusqu'à l'espace suivant, sans la
/// ponctuation qui ferme la phrase.
pub fn trouver(s: &str) -> Vec<Range<usize>> {
    let debut = |w: &str| ["https://", "http://", "www."].iter().filter_map(|p| w.to_ascii_lowercase().find(p)).min();
    s.split_whitespace()
        .filter_map(|mot| {
            let i = debut(mot)?;
            // « voirwww.x » n'est pas une adresse, « (https://x) » en contient une
            if mot[..i].chars().next_back().is_some_and(char::is_alphanumeric) {
                return None;
            }
            let mut u = &mot[i..];
            while let Some(c) = u.chars().next_back().filter(|c| ".,;:!?\"'»”’>]}".contains(*c) || (*c == ')' && !u.contains('('))) {
                u = &u[..u.len() - c.len_utf8()];
            }
            let corps = u.split_once("://").map_or(&u[u.len().min(4)..], |x| x.1);
            let a = mot.as_ptr() as usize - s.as_ptr() as usize + i;
            corps.starts_with(char::is_alphanumeric).then_some(a..a + u.len())
        })
        .collect()
}

/// Ouvre une adresse rendue par [`trouver`] dans le navigateur. Rien en mode test.
pub fn ouvrir(u: &str) {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    if socle::paths::en_essai() {
        return;
    }
    // jamais autre chose qu'une page web : le texte vient peut-être d'ailleurs
    let u = if u.contains("://") { u.to_string() } else { format!("https://{u}") };
    let large = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe { ShellExecuteW(std::ptr::null_mut(), large("open").as_ptr(), large(&u).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresses() {
        for (s, attendu) in [
            ("lire https://a.fr/x?y=1#z.", vec!["https://a.fr/x?y=1#z"]),
            ("(voir www.été.fr), puis HTTP://B.com !", vec!["www.été.fr", "HTTP://B.com"]),
            ("https://fr.wikipedia.org/wiki/Rust_(langage)", vec!["https://fr.wikipedia.org/wiki/Rust_(langage)"]),
            ("« https://a.fr »\nhttps://b.fr", vec!["https://a.fr", "https://b.fr"]),
            ("rien ici, file:///C:/x javascript:alert(1) voirwww.a.fr https:// www. http://,", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(trouver(s).into_iter().map(|r| &s[r]).collect::<Vec<_>>(), attendu, "{s}");
        }
    }
}
