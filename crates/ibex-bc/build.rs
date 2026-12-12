fn main() {
    println!("cargo:rerun-if-changed=src/laser/laser_rt.h");
    println!("cargo:rerun-if-changed=src/laser/ibc_manifest.c");
    println!("cargo:rerun-if-changed=src/laser/ibc_header.c");
    println!("cargo:rerun-if-changed=src/laser/ibc_decode.c");
    println!("cargo:rerun-if-changed=src/laser/ibc_cfg.c");
    if std::env::var_os("CARGO_FEATURE_LASER_BC_VERIFY").is_some() {
        let mut build = cc::Build::new();
        build
            .file("src/laser/ibc_manifest.c")
            .file("src/laser/ibc_header.c")
            .file("src/laser/ibc_decode.c")
            .file("src/laser/ibc_cfg.c")
            .include("src/laser")
            .flag_if_supported("-std=c11")
            .flag_if_supported("-O3")
            .flag_if_supported("-fno-strict-aliasing")
            .flag_if_supported("-ffp-contract=off")
            .flag_if_supported("-fno-fast-math")
            .flag_if_supported("-Wall")
            .flag_if_supported("-Wextra")
            .flag_if_supported("-Wshadow")
            .flag_if_supported("-Wundef")
            .flag_if_supported("-Wstrict-prototypes")
            .flag_if_supported("-Wno-parentheses-equality")
            .flag_if_supported("-Wno-unused-function")
            .flag_if_supported("-Wno-unused-parameter");
        build.compile("ibex_bc_laser");
    }
}
