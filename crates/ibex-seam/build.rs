fn main() {
    println!("cargo:rerun-if-changed=src/laser/laser_rt.h");
    println!("cargo:rerun-if-changed=src/laser/ascii_simd.c");
    println!("cargo:rerun-if-changed=src/laser/ibsl_v1.c");
    if std::env::var_os("CARGO_FEATURE_LASER_SEAM").is_some() {
        let mut build = cc::Build::new();
        build
            .file("src/laser/ascii_simd.c")
            .file("src/laser/ibsl_v1.c")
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
        build.compile("ibex_seam_laser");
    }
}
