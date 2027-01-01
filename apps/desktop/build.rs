//! The program file's icon and version on Windows, and what the updater was
//! told at build time (src/updater).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-env-changed=TREM_UPDATER_ENDPOINT");
    println!("cargo:rerun-if-env-changed=TREM_UPDATER_PUBKEY");
    #[cfg(windows)]
    windows_resource();
}

#[cfg(windows)]
fn windows_resource() {
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("icons/icon.ico")
        .set("ProductName", "TREM-Lite")
        .set("FileDescription", "TREM Lite")
        .set("CompanyName", "ExpTech");
    resource.compile().expect("the program's resources");
}
