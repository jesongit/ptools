fn main() {
    println!("cargo:rerun-if-changed=../../assets/ptools.ico");
    winresource::WindowsResource::new()
        .set("ProductName", "ptools")
        .set("FileDescription", "ptools application indexer")
        .set_icon("../../assets/ptools.ico")
        .compile()
        .expect("compile application plugin resources");
}
