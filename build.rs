fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    winresource::WindowsResource::new()
        .set_icon("app.ico")
        .set("FileDescription", env!("CARGO_PKG_DESCRIPTION"))
        .set("ProductName", env!("CARGO_PKG_DESCRIPTION"))
        .set("OriginalFilename", "qwen-lite.exe")
        .compile()
}
