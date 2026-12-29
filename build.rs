//! Generate Q31 coefficients at build time from their mathematical definitions.
use std::{env, f64::consts::PI, fs, path::PathBuf};
fn q(x: f64) -> i32 {
    ((x * (1u64 << 31) as f64).round() as i32).max(-i32::MAX)
}
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let trig: Vec<_> = (0..=432).map(|i| q((PI * i as f64 / 864.).cos())).collect();
    let window = |i: usize| (PI / 2. * (PI * (i as f64 + 0.5) / 216.).sin().powi(2)).sin();
    let win: Vec<_> = (0..108).map(|i| q(window(i))).collect();
    let squared: Vec<_> = (0..108).map(|i| q(window(i).powi(2))).collect();
    let tw: Vec<_> = (0..432)
        .map(|i| {
            let t = -2. * PI * i as f64 / 432.;
            [q(t.cos()), q(t.sin())]
        })
        .collect();
    let rotations: Vec<_> = [108, 864]
        .into_iter()
        .map(|n| {
            let angle = PI / (8. * n as f64);
            [q(angle.cos()), q(angle.sin())]
        })
        .collect();
    let file = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("table.rs");
    fs::write(file,format!("pub(crate) const SQUARED:[i32;108]={squared:?};\nconst TRIG:[i32;433]={trig:?};\nconst WINDOW:[i32;108]={win:?};\nconst TW:[Pair;432]={tw:?};\nconst ROT:[Pair;2]={rotations:?};\n")).unwrap();
}
