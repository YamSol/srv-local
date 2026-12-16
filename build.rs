//! Embute o ícone e os metadados de versão no srv-local.exe e no srvctl.exe.

fn main() {
    println!("cargo:rerun-if-changed=assets/srv-local.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/srv-local.ico")
            .set("ProductName", "srv-local")
            .set(
                "FileDescription",
                "srv-local — instâncias Docker do servidor de casa",
            );
        if let Err(err) = res.compile() {
            println!("cargo:warning=ícone não embutido: {err}");
        }
    }
}
