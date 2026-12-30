// Коммит, из которого собран шелл (вкладка «обновление»: есть ли на main что-то новее). Нет git
// или папка не репозиторий — пусто.
fn main() {
    // в песочнице nix нет .git: коммит передаёт flake
    let commit = std::env::var("HIKARI_COMMIT").ok().filter(|c| !c.is_empty()).unwrap_or_else(|| {
        std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    });
    println!("cargo:rerun-if-env-changed=HIKARI_COMMIT");
    println!("cargo:rustc-env=HIKARI_COMMIT={commit}");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/refs/heads");
    println!("cargo:rerun-if-changed=build.rs");
}
