fn main() {
    println!("cargo:rerun-if-changed=assets/mark.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/mark.ico")
        .set("ProductName", "JetFetch")
        .set("FileDescription", "JetFetch Download Manager")
        .set("OriginalFilename", "JetFetch.exe")
        .compile()
        .expect("compile desktop resources");
}
