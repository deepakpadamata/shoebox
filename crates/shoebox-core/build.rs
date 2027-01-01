fn main() {
    // Build ID: SHOEBOX_BUILD_ID env, else git short SHA, else "dev".
    // Tagged on every build alongside the version (docs/notes/testing-framework.md).
    let id = std::env::var("SHOEBOX_BUILD_ID").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        std::process::Command::new("git")
            .args(["rev-parse", "--short=12", "HEAD"])
            .output().ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "dev".into())
    });
    println!("cargo:rustc-env=SHOEBOX_BUILD_ID={id}");
    println!("cargo:rerun-if-env-changed=SHOEBOX_BUILD_ID");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
}
