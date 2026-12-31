// Prints the syntax tree of each file given, one declaration per line, or where it is refused.
//   rustc --edition 2021 -D warnings syntax_dump.rs && ./syntax_dump FILE...
#[allow(dead_code)]
#[path = "../src/syntax.rs"]
mod syntax;

fn main() {
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).expect("readable file");
        println!("== {path}");
        match syntax::parse(&text) {
            Ok(p) => print!("{}", p.show()),
            Err(r) => println!("refused {}: {}", syntax::where_(r.at), r.message),
        }
    }
}
