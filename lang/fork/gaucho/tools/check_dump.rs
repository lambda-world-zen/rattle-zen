// Checks each file given after the standard library, as the bootstrap does, and prints ok or where it is refused.
//   rustc --edition 2021 -D warnings check_dump.rs && ./check_dump ROOT FILE...   (ROOT holds lang/std)
#[allow(dead_code)]
#[path = "../src/syntax.rs"]
mod syntax;
#[allow(dead_code)]
#[path = "../src/check.rs"]
mod check;

const STD: [&str; 2] = ["lang/std/typeclass/prelude.rz", "lang/std/typeclass/concurrent.rz"];

fn main() {
    let mut args = std::env::args().skip(1);
    let root = args.next().expect("root folder");
    std::env::set_current_dir(&root).expect("root folder");
    for path in args {
        println!("== {path}");
        let mut files: Vec<(String, bool)> = STD.iter().map(|s| (s.to_string(), true)).collect();
        files.push((path.clone(), false));
        match check::check_files(&files) {
            Ok(_) => println!("ok"),
            Err((r, names)) => println!("refused {}: {}", check::place(r.loc, &names), r.message),
        }
    }
}
