fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico")
            .set_manifest_file("assets/app.manifest")
            .set("FileDescription", "Viper Companion")
            .set("ProductName", "Viper Companion")
            .set("OriginalFilename", "ViperCompanion.exe")
            .set("LegalCopyright", "MIT License");
        res.compile().expect("failed to compile Windows resources");
    }
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
}
