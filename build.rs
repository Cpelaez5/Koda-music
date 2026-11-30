fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint UI failed to compile");

    // Koda's icon in Explorer, the taskbar and Alt+Tab, plus the file details.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("ui/icons/koda.ico")
            .set("ProductName", "Koda")
            .set("FileDescription", "Koda")
            .set("CompanyName", "Koda");
        resource.compile().expect("Windows resources failed to compile");
    }
}
