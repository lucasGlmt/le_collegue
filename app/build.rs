//! Gives the program its icon and its name on Windows.

fn main() {
    println!("cargo:rerun-if-changed=windows/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new()
            .set_icon("windows/icon.ico")
            .set("ProductName", "Le Collègue")
            .set("FileDescription", "Le Collègue")
            .compile()
            .expect("the resources of the program can be compiled");
    }
}
