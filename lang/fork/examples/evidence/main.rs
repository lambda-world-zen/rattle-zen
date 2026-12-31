#![allow(dead_code)]
#[path = "../../gaucho/src/syntax.rs"]
mod syntax;
#[path = "../../gaucho/src/check.rs"]
mod check;
use check::{C, Evidence};

fn main() {
    let files = [
        ("lang/std/typeclass/prelude.rz".to_string(), true),
        ("lang/std/typeclass/concurrent.rz".to_string(), true),
        ("lang/fork/examples/evidence/choices.gh".to_string(), false),
    ];
    let checker = check::check_files(&files).unwrap_or_else(|(r, names)| panic!("{} {}", check::place(r.loc, &names), r.message));
    // Follow the same roots as lowering. The arena also contains discarded
    // let bodies and pristine templates, which must not satisfy this check.
    let mut seen = Vec::new();
    for decl in &checker.unit.decls {
        let check::CDecl::Def(def) = decl else { continue };
        if def.at.file != 2 { continue; }
        let mut pending = vec![def.body];
        while let Some(node) = pending.pop() {
            let expr = &checker.unit.core[node].0;
            for evidence in checker.evidence(node) {
                let C::Var(name) = expr else { panic!("unexpected dictionary on {expr:?}") };
                let source = match evidence {
                    Evidence::Instance(id) => {
                        let (class, head) = checker.instance_head(*id);
                        format!("{class} {head}")
                    }
                    Evidence::Given { argument, projections } => format!("{argument} {projections:?}"),
                };
                seen.push(format!("{} {name} {source}", def.name));
            }
            match expr {
                C::App(f, args) => {
                    pending.extend(args.iter().rev().copied());
                    pending.push(*f);
                }
                C::Lam(_, b) => pending.push(*b),
                C::Let(_, a, b) | C::Op(_, a, b) => pending.extend([*b, *a]),
                C::Var(_) | C::Con(_) | C::Nat(_) | C::Text(_) => {}
                _ => panic!("unexpected expression {expr:?}"),
            }
        }
    }
    assert_eq!(seen, [
        "bothMaps map 1 []",
        "bothMaps map 0 [0, 0]",
        "demo bothMaps Monad Option",
        "demo bothMaps Functor Result",
        "trigger later Tag Unit",
        "trigger later MonadError Option",
        "copied map Functor Option",
        "copied map Functor Option",
        "alias map 0 []",
    ]);
    println!("{} reachable dictionaries matched", seen.len());
}
