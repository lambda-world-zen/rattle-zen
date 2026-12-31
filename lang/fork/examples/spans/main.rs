// Refusals placed in bytes, as the fork's printer needs them: Unicode before the mistake, \r\n and lone \r
// line ends, a mistake in the standard library, at the end of a file, and about the whole program.
#![allow(dead_code)]
// check.sh copies syntax.rs, check.rs and matrix.rs beside this file.
mod syntax;
mod check;
use syntax::Place;

struct Case {
    name: &'static str,
    library: &'static str,
    app: &'static str,
    // The bytes the place must cover (@eol: none, just before a line end; empty for the end or the program),
    // and how the refusal's words begin.
    covers: &'static str,
    message: &'static str,
    place: &'static str,
}

const CASES: [Case; 7] = [
    Case { name: "unknown name after Unicode, \\r\\n", library: "",
        app: "greeting : Text\r\ngreeting = \"¡Hola, ñandú!\"\r\nmain : Unit ->{Console} Unit\r\nmain =\r\n  print ((\\a b -> b) \"año\" nope)\r\n",
        covers: "n", message: "unknown name nope", place: "app" },
    Case { name: "null after lone \\r ends", library: "",
        app: "-- é\rbad : Option Nat\rbad = null\rmain : Unit ->{Console} Unit\rmain =\r  print 1\r",
        covers: "n", message: "null is reserved, choose a binding name", place: "app" },
    Case { name: "mixed ends, mistake on a Unicode character", library: "",
        app: "main : Unit ->{Console} Unit\nmain =\r\n  print \"ü\"\r  print 1 é\n",
        covers: "é", message: "", place: "app" },
    Case { name: "print without Console, two-byte and four-byte text before", library: "",
        app: "say : Nat -> Unit\r\nsay n = print n -- 😀 ñ\nmain : Unit ->{Console} Unit\nmain =\n  print 1\n",
        covers: "p", message: "print needs the Console ability", place: "app" },
    Case { name: "mistake in the standard library", library: "-- ñ\r\nbroken : Nat -> \n",
        app: "main : Unit ->{Console} Unit\nmain =\n  print 1\n",
        covers: "@eol", message: "expected name, found NEWLINE", place: "library" },
    Case { name: "file ends inside parentheses", library: "",
        app: "main : Unit ->{Console} Unit\r\nmain =\r\n  print (1 +\r\n",
        covers: "", message: "", place: "app end" },
    Case { name: "no main", library: "",
        app: "one : Nat\r\none = 1\r\n",
        covers: "", message: "a program needs main : Unit ->{Console} Unit", place: "program" },
];

fn main() {
    let prelude = std::fs::read_to_string("lang/std/typeclass/prelude.rz").unwrap();
    let mut failed = 0;
    for case in &CASES {
        let mut files = vec![(String::from("prelude.rz"), prelude.clone(), true)];
        if !case.library.is_empty() {
            files.push((String::from("library.rz"), String::from(case.library), true));
        }
        files.push((String::from("app.gh"), String::from(case.app), false));
        let texts: Vec<(&str, bool)> = files.iter().map(|f| (f.1.as_str(), f.2)).collect();
        let (got, words) = match check::check_sources(&files) {
            Ok(_) => (String::from("accepted"), String::new()),
            Err((r, _)) => {
                let at = match r.loc { check::Loc::At(at) => Some(at), check::Loc::Program => None };
                let shown = match syntax::place(at, &texts) {
                    Place::Bytes { file, library, start, len } => {
                        let text = texts[file as usize].0;
                        let mut bytes = &text[start as usize..(start + len) as usize];
                        // An empty range must sit just before the line's end.
                        if len == 0 && matches!(text.as_bytes().get(start as usize), Some(b'\n') | Some(b'\r')) {
                            bytes = "@eol";
                        }
                        format!("{} {bytes}", if library { "library" } else { "app" })
                    }
                    Place::End { file, library, start } => {
                        assert_eq!(start as usize, texts[file as usize].0.len());
                        format!("{} end", if library { "library" } else { "app" })
                    }
                    Place::Program => String::from("program"),
                };
                (shown, r.message)
            }
        };
        let want = if case.covers.is_empty() { case.place.to_string() } else { format!("{} {}", case.place, case.covers) };
        let ok = got == want && words.starts_with(case.message);
        println!("{:<5} {:<58} {got:<14} {words}", if ok { "ok" } else { "WRONG" }, case.name);
        if !ok {
            println!("      wanted {want} {}", case.message);
            failed += 1;
        }
    }
    std::process::exit(if failed == 0 { 0 } else { 1 });
}
