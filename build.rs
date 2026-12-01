fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    let entry = if std::env::var_os("CARGO_FEATURE_DESKTOP").is_some() {
        "ui/desktop.slint"
    } else {
        "ui/app.slint"
    };
    slint_build::compile_with_config(entry, config).expect("Slint UI failed to compile");

    // Koda's icon in Explorer, the taskbar and Alt+Tab, plus the file details.
    // `winresource` is a build dependency only on Windows hosts (Cargo.toml), so the code that
    // names it must only be compiled there: the Android build runs on Linux in CI.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let version = env!("CARGO_PKG_VERSION");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("ui/icons/koda.ico")
            .set("ProductName", "Koda")
            .set("FileDescription", "Koda")
            .set("CompanyName", "Koda")
            .set("FileVersion", version)
            .set("ProductVersion", version);
        resource.compile().expect("Windows resources failed to compile");
    }
}
