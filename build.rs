//! Puts the icon, name and version into the exe.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=assets/float.ico");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/float.ico").set("FileDescription", "Float").set("ProductName", "Float");
    res.compile()
}
