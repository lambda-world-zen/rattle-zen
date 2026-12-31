// Specialisation dispatch: saved class evidence resolved against concrete caller dictionaries.
#![allow(dead_code)]
// check.sh copies syntax.rs and check.rs beside this file.
mod syntax;
mod check;
use check::{Checker, Target};

fn head(c: &Checker, id: usize) -> String {
    let (class, head) = c.instance_head(id);
    format!("{class} {head}")
}

fn show(c: &Checker, t: &Target, ds: &[usize]) -> String {
    let what = match t {
        Target::Def(n) => n.clone(),
        Target::Method { instance, member } => format!("{}.{}", head(c, *instance), c.member(*instance, *member).name),
    };
    let ds: Vec<String> = ds.iter().map(|d| head(c, *d)).collect();
    if ds.is_empty() { what } else { format!("{what} [{}]", ds.join(", ")) }
}

fn calls(c: &mut Checker, t: Target, ds: &[usize]) -> Vec<String> {
    let found = c.specialize(&t, ds).unwrap_or_else(|e| panic!("{e}"));
    found.iter().map(|x| format!("{} -> {}", x.name, show(c, &x.target, &x.dicts))).collect()
}

fn main() {
    let files = [
        ("lang/std/typeclass/prelude.rz".to_string(), true),
        ("lang/std/typeclass/concurrent.rz".to_string(), true),
        ("lang/fork/examples/dispatch/dispatch.gh".to_string(), false),
    ];
    let mut c = check::check_files(&files).unwrap_or_else(|(r, names)| panic!("{} {}", check::place(r.loc, &names), r.message));
    let mut checks = 0;
    let d = |c: &Checker, class: &str, h: &str| c.instance_of(class, h).unwrap_or_else(|| panic!("no {class} {h}"));
    let def = |n: &str| Target::Def(n.to_string());

    // The same generic body, four concrete dictionaries: a superclass slot followed to the right Functor,
    // and each method replaced by that instance's checked body.
    for h in ["Option", "Result", "Effect", "List"] {
        let monad = d(&c, "Monad", h);
        let got = calls(&mut c, def("viaMonad"), &[monad]);
        assert_eq!(got, [
            format!("bind -> Monad {h}.bind"),
            format!("incr -> incr [Functor {h}]"),
            format!("pure -> Applicative {h}.pure"),
        ], "{h}");
        let functor = d(&c, "Functor", h);
        assert_eq!(calls(&mut c, def("incr"), &[functor]), [format!("map -> Functor {h}.map")]);
        let (body, at) = { let m = c.member(d(&c, "Functor", h), 0); (m.name.clone(), m.at.file) };
        assert_eq!(body, "map");
        assert_eq!(at, if h == "List" { 2 } else { 0 }, "{h}'s map comes from its own file");
        checks += 3;
    }

    // Two constraints on one parameter, the error type fixed by the signature.
    for h in ["Result", "Effect"] {
        let ds = [d(&c, "Monad", h), d(&c, "MonadError", h)];
        let got = calls(&mut c, def("failing"), &ds);
        assert_eq!(got, [
            format!("raise -> MonadError {h}.raise"),
            format!("viaMonad -> viaMonad [Monad {h}]"),
            format!("pure -> Applicative {h}.pure"),
        ]);
        checks += 1;
    }

    // Concrete evidence needs no caller: each case names its own dictionaries.
    for (case, want) in [
        ("optionCase", "viaMonad -> viaMonad [Monad Option]"),
        ("listCase", "viaMonad -> viaMonad [Monad List]"),
        ("resultCase", "failing -> failing [Monad Result, MonadError Result]"),
        ("effectCase", "failing -> failing [Monad Effect, MonadError Effect]"),
    ] {
        assert_eq!(calls(&mut c, def(case), &[]), [want.to_string()]);
        checks += 1;
    }

    // Everything the list case reaches, each specialisation once, recursion included. append takes no
    // dictionary, so it needs no copy and is not listed.
    let all = c.specializations(def("listCase"), Vec::new()).unwrap();
    let shown: Vec<String> = all.iter().map(|(t, ds)| show(&c, t, ds)).collect();
    let want = ["listCase", "viaMonad [Monad List]", "Monad List.bind", "incr [Functor List]", "Applicative List.pure", "Functor List.map"];
    assert_eq!(shown, want.iter().map(|s| s.to_string()).collect::<Vec<String>>());
    checks += 1;
    let all = c.specializations(def("effectCase"), Vec::new()).unwrap();
    let shown: Vec<String> = all.iter().map(|(t, ds)| show(&c, t, ds)).collect();
    assert!(shown.contains(&"MonadError Effect.raise".to_string()), "{shown:?}");
    assert!(shown.contains(&"Functor Result.map".to_string()), "Effect's map runs Result's: {shown:?}");
    checks += 1;

    // Mismatched dictionaries are refused with the reason.
    let refused = |c: &mut Checker, t: Target, ds: Vec<usize>| c.specialize(&t, &ds).err().expect("refusal");
    let cases = [
        (def("viaMonad"), vec![d(&c, "Functor", "Option")], "viaMonad: dictionary 1 is Functor Option, wanted Monad"),
        (def("viaMonad"), vec![], "viaMonad takes 1 dictionaries, given 0"),
        (def("incr"), vec![d(&c, "Functor", "List"), d(&c, "Functor", "Option")], "incr takes 1 dictionaries, given 2"),
        (def("failing"), vec![d(&c, "Monad", "Option"), d(&c, "MonadError", "Result")],
            "failing: MonadError Result gives Result where Monad Option fixes Option"),
        (def("failing"), vec![d(&c, "Monad", "Option"), d(&c, "MonadError", "Option")],
            "failing: MonadError Option gives Unit where the signature says Text"),
        (def("failing"), vec![d(&c, "MonadError", "Result"), d(&c, "Monad", "Result")],
            "failing: dictionary 1 is MonadError Result, wanted Monad"),
        (def("nothing"), vec![], "unknown definition nothing"),
    ];
    for (t, ds, want) in cases {
        assert_eq!(refused(&mut c, t, ds), want);
        checks += 1;
    }
    println!("{checks} dispatch checks passed");
}
