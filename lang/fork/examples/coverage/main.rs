// Small evaluator only for the first-order coverage and observation fixtures.
// Exercise the actual flat expressions after checking, including let scopes.
#![allow(dead_code)]
#[path = "../../gaucho/src/syntax.rs"]
mod syntax;
#[path = "../../gaucho/src/check.rs"]
mod check;
use check::{C, CDecl, FlatPat, Unit};
use std::collections::HashMap;

#[derive(Clone)]
struct Value(String, Vec<Value>);
type Env = HashMap<String, Value>;

fn eval(u: &Unit, e: usize, env: &Env) -> Value {
    let get = |e| eval(u, e, env);
    let atom = |s: &str| Value(s.to_string(), vec![]);
    match &u.core[e].0 {
        C::Var(x) => env[x].clone(),
        C::Nat(n) => atom(&n.to_string()),
        C::Text(t) | C::Con(t) => atom(t),
        C::Bool(b) => atom(if *b { "True" } else { "False" }),
        C::Seq(a, b) => { get(*a); get(*b) }
        C::Let(x, v, b) => {
            let mut inner = env.clone();
            inner.insert(x.clone(), get(*v));
            eval(u, *b, &inner)
        }
        C::If(c, y, n) => get(if get(*c).0 == "True" { *y } else { *n }),
        C::Op(op, a, b) if op == "==" => atom(if get(*a).0 == get(*b).0 { "True" } else { "False" }),
        C::Op(op, a, b) if op == "<" => {
            let nat = |e| get(e).0.parse::<u64>().unwrap();
            atom(if nat(*a) < nat(*b) { "True" } else { "False" })
        }
        C::App(h, args) => {
            let vs: Vec<_> = args.iter().copied().map(get).collect();
            match &u.core[*h].0 {
                C::Con(c) => Value(c.clone(), vs),
                C::Var(n) if n == "print" => { println!("{}", vs[0].0); atom("()") }
                C::Var(n) => call(u, n, vs),
                h => panic!("unexpected function {h:?}"),
            }
        }
        C::Match(s, arms) => {
            let Value(c, fields) = get(*s);
            for (p, body) in arms {
                let mut inner = env.clone();
                match p {
                    FlatPat::Con(n, xs, _) if *n == c => {
                        assert_eq!(xs.len(), fields.len());
                        inner.extend(xs.iter().map(|x| x.0.clone()).zip(fields));
                    }
                    FlatPat::Var(n, _) => { inner.insert(n.clone(), Value(c, fields)); }
                    _ => continue,
                }
                return eval(u, *body, &inner);
            }
            panic!("missing branch for {c}")
        }
        x => panic!("unexpected expression {x:?}"),
    }
}

fn call(u: &Unit, name: &str, args: Vec<Value>) -> Value {
    for decl in &u.decls {
        if let CDecl::Def(d) = decl {
            if d.name == name {
                assert_eq!(d.params.len(), args.len());
                let env = d.params.iter().map(|p| p.0.clone()).zip(args).collect();
                return eval(u, d.body, &env);
            }
        }
    }
    panic!("missing {name}")
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    match check::check_files(&[(args[2].clone(), false)]) {
        Ok(c) => if args[1] == "run" { call(&c.unit, "main", vec![]); },
        Err((r, names)) => {
            eprintln!("{}: {}", check::place(r.loc, &names), r.message);
            std::process::exit(1);
        }
    }
}
