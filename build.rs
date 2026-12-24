fn main() {
    println!("cargo:rerun-if-changed=icons/pickaxe.ico");
    println!("cargo:rerun-if-changed=lang");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("icons/pickaxe.ico")
            .set("ProductName", "Twitch Drops Miner")
            .set("FileDescription", "Twitch Drops Miner");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=The icon can't be added: {error}");
        }
    }
}
