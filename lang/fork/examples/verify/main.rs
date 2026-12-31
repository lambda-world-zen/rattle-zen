// The checker's after-pass check (Checker::verify) against a real program and six ways of breaking its
// checked form: the clean form passes, and each break is refused for its own reason.
#![allow(dead_code)]
mod syntax;
mod check;
use check::{CDecl, Checker, FlatPat, C};

fn checked() -> Checker {
    let files = [
        ("lang/std/typeclass/prelude.rz".to_string(), true),
        ("lang/std/typeclass/concurrent.rz".to_string(), true),
        ("lang/fork/examples/verify/program.gh".to_string(), false),
    ];
    check::check_files(&files).unwrap_or_else(|(r, names)| panic!("{} {}", check::place(r.loc, &names), r.message))
}

fn body(c: &Checker, name: &str) -> usize {
    c.unit.decls.iter().find_map(|d| match d { CDecl::Def(d) if d.name == name => Some(d.body), _ => None }).unwrap()
}

/// The first node under `from`, in source order, that `want` picks.
#[derive(Clone, Copy)]
enum Want { Var(&'static str), Lam, Match, App }

fn picks(want: Want, c: &C) -> bool {
    match want {
        Want::Var(n) => matches!(c, C::Var(x) if x == n),
        Want::Lam => matches!(c, C::Lam(..)),
        Want::Match => matches!(c, C::Match(..)),
        Want::App => matches!(c, C::App(..)),
    }
}

fn find(c: &Checker, from: usize, want: Want) -> usize {
    let mut todo = vec![from];
    while let Some(e) = todo.pop() {
        let node = &c.unit.core[e].0;
        if picks(want, node) {
            return e;
        }
        match node {
            C::App(f, a) => { todo.extend(a.iter().rev()); todo.push(*f); }
            C::Lam(_, b) => todo.push(*b),
            C::Let(_, v, b) | C::Seq(v, b) | C::Op(_, v, b) => { todo.push(*b); todo.push(*v); }
            C::If(a, b, d) => { todo.push(*d); todo.push(*b); todo.push(*a); }
            C::Match(s, arms) => { todo.extend(arms.iter().rev().map(|x| x.1)); todo.push(*s); }
            _ => {}
        }
    }
    panic!("no such node under {from}")
}

fn main() {
    let mut failed = false;
    let mut report = |what: &str, c: &Checker, expect: Option<&str>| {
        let got = c.verify("the test").err().map(|r| r.message);
        let ok = match (&got, expect) {
            (None, None) => true,
            (Some(m), Some(e)) => m.contains(e),
            _ => false,
        };
        failed |= !ok;
        println!("{:<44} {}  {}", what, if ok { "ok" } else { "FAILED" }, got.unwrap_or_else(|| String::from("passes")));
    };
    report("the checked program", &checked(), None);

    let mut c = checked();
    let e = find(&c, body(&c, "adder"), Want::Var("a"));
    c.unit.core[e].0 = C::Var(String::from("nowhere"));
    report("a name nothing binds", &c, Some("unresolved name nowhere"));

    let mut c = checked();
    let e = find(&c, body(&c, "adder"), Want::Lam);
    if let C::Lam(_, b) = c.unit.core[e].0.clone() { c.unit.core[e].0 = C::Lam(String::from("b"), b); }
    let lam_body = find(&c, e, Want::Var("a"));
    c.unit.core[lam_body].0 = C::Var(String::from("c"));
    report("a lambda using what it does not capture", &c, Some("unresolved name c"));

    let mut c = checked();
    let e = find(&c, body(&c, "lifted"), Want::Var("pure"));
    c.unit.core[e].0 = C::Var(String::from("showNat"));
    report("a dictionary on a plain function", &c, Some("showNat needs 0 dictionaries and carries 1"));

    let mut c = checked();
    let e = find(&c, body(&c, "lifted"), Want::Var("adder"));
    c.unit.core[e].0 = C::Var(String::from("pure"));
    report("a constrained call without its dictionary", &c, Some("pure needs 1 dictionaries and carries 0"));

    let mut c = checked();
    let e = find(&c, body(&c, "shade"), Want::Match);
    if let C::Match(s, mut arms) = c.unit.core[e].0.clone() {
        arms.retain(|(p, _)| !matches!(p, FlatPat::Con(k, ..) if k == "Dark"));
        c.unit.core[e].0 = C::Match(s, arms);
    }
    report("a match missing a constructor", &c, Some("the match misses Dark"));

    let mut c = checked();
    let e = find(&c, body(&c, "show"), Want::Var("showNat"));
    c.unit.core[e].0 = C::Var(String::from("print"));
    report("print where the signature gives no Console", &c, Some("print runs where the signature gives no Console"));

    let mut c = checked();
    let e = find(&c, body(&c, "lifted"), Want::App);
    let at = c.unit.core[e].1;
    c.unit.core.push((C::Nat(1), at));
    let fresh = c.unit.core.len() - 1;
    if let C::App(f, _) = c.unit.core[e].0.clone() { c.unit.core[e].0 = C::App(f, vec![fresh]); }
    report("a node no pass gave a type", &c, Some("a node has no type"));

    println!("{}", if failed { "verify: some checks differ" } else { "verify: all as expected" });
    std::process::exit(failed as i32);
}
