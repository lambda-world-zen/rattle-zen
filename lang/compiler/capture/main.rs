// Runs Gaucho's capture pass (lang/fork/gaucho/src/capture.rs) on each file named: prints ok, or
// refused: LINE:COL MESSAGE. A parse error prints parse: LINE:COL MESSAGE.
#![allow(dead_code)]
#[path = "../../fork/gaucho/src/syntax.rs"]
mod syntax;
#[path = "../../fork/gaucho/src/capture.rs"]
mod capture;

fn main() {
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).expect("read");
        let line = match syntax::parse(&text) {
            Err(r) => format!("parse: {}:{} {}", r.at.line, r.at.col, r.message),
            Ok(p) => match capture::check(&p) {
                Ok(()) => String::from("ok"),
                Err(r) => format!("refused: {}:{} {}", r.at.line, r.at.col, r.message),
            },
        };
        println!("{path}\t{line}");
    }
}
