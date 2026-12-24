fn main() {
    println!("cargo:rerun-if-changed=assets");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/stats-overlay.ico");
    r.set_manifest_file("assets/app.manifest");
    r.set("ProductName", "Stats Overlay");
    r.set("FileDescription", "Stats Overlay");
    r.set_language(0x0416); // português (Brasil)
    r.compile().expect("falha ao embutir ícone e manifesto");
}
