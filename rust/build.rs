//! What Windows shows about the exe: its name and version (Properties, Task Manager, the "do you trust this" question).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=POE2_UPDATE_REPO");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set("ProductName", "PoE2 Assistant").set("FileDescription", "PoE2 Assistant").set("LegalCopyright", "Vladimir Milenko, MIT licence").set("OriginalFilename", "PoE2 Assistant.exe");
        if let Err(e) = r.compile() {
            println!("cargo:warning=the exe has no version details: {e}");
        }
    }
}
