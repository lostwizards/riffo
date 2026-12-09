// Windows: give riffo.exe its icon and version info (Explorer, taskbar, installer).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../assets/icon/icon.ico")
            .set("ProductName", "riff.o")
            .set("FileDescription", "riff.o")
            .set("CompanyName", "lostwizards");
        res.compile().expect("embedding the Windows icon");
    }
}
