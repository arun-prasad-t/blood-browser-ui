fn main() {
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        println!("cargo::rerun-if-changed=package/icon.ico");
        winresource::WindowsResource::new().set_icon("package/icon.ico").compile().expect("the icon goes into the program");
    }
}
