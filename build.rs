fn main() {
    if std::env::var_os("CARGO_FEATURE_COUNTERS").is_some() {
        cc::Build::new().file("counters.c").compile("counters");
        println!("cargo:rerun-if-changed=counters.c");
    }
}
