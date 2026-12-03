fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set("CompanyName", "LamersV")
            .set("LegalCopyright", "© 2026 LamersV")
            .set("ProductName", "Mozaik")
            .set("FileDescription", "Mozaik MCP server");
        if let Err(e) = res.compile() {
            println!("cargo:warning=metadados do executável não aplicados: {e}");
        }
    }
}
