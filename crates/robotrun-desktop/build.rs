//! The UI bundle (`ui/dist`, built by `pnpm build`) is embedded into the
//! server; rebuild when it changes, and embed an empty folder when it is not
//! built yet (the server then says how to build it). With the `desktop`
//! feature, Tauri's build step runs too.
fn main() {
    let dist = std::path::Path::new("ui/dist");
    if !dist.exists() {
        let _ = std::fs::create_dir_all(dist);
    }
    println!("cargo:rerun-if-changed=ui/dist");
    #[cfg(feature = "desktop")]
    tauri_build::build();
}
