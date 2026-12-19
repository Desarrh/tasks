// Icône et nom de l'application dans l'exe.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("FileDescription", "Tasks")
            .set("TachesCli", "ajouter comprendre lister cocher modifier dater reporter supprimer restaurer decocher sauter pause montrer listes exporter")
            .set("ProductName", "Tasks")
            .set("InternalName", "tasks")
            .set("OriginalFilename", "Tasks.exe")
            .set("CompanyName", "Desarrh")
            .set("LegalCopyright", "GPL-3.0-or-later");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icône non intégrée : {e}");
        }
    }
}
