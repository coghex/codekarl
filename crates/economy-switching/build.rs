//! Names this crate's own test build, since `ck-economy` takes the planner's source by path for its tests (see its crate root).

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-cfg=planner_tests");
}
