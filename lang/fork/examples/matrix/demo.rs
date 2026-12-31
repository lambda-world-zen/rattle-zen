pub mod matrix;
use matrix::{check, compile, run, same, select, value_at, Ctor, Lit, MatchError, Pat, Row, Sigs, Step};

// Bit = Low | High, Duo = Both Bit Bit, Opt = None | Some Duo.
const LOW: usize = 0;
const HIGH: usize = 1;
const BOTH: usize = 2;
const NONE: usize = 3;
const SOME: usize = 4;
// The match-observation fixture's types: Mark = Hit Nat | Miss, Box = Wrap Mark | Empty.
const HIT: usize = 5;
const MISS: usize = 6;
const WRAP: usize = 7;
const EMPTY: usize = 8;
const NAMES: [&str; 9] = ["Low", "High", "Both", "None", "Some", "Hit", "Miss", "Wrap", "Empty"];
const NAT: usize = 99;
// Field types of each constructor, for enumerating values.
fn fields(c: usize) -> Vec<usize> {
    match c {
        BOTH => vec![0, 0],
        SOME => vec![1],
        HIT => vec![NAT],
        WRAP => vec![3],
        _ => vec![],
    }
}

fn sigs() -> Sigs {
    let c = |ty, arity| Ctor { ty, arity };
    Sigs {
        ctors: vec![c(0, 0), c(0, 0), c(1, 2), c(2, 0), c(2, 1), c(3, 1), c(3, 0), c(4, 1), c(4, 0)],
        types: vec![vec![LOW, HIGH], vec![BOTH], vec![NONE, SOME], vec![HIT, MISS], vec![WRAP, EMPTY]],
    }
}

fn k(c: usize) -> Pat {
    Pat::Con(c, vec![])
}
fn both(a: Pat, b: Pat) -> Pat {
    Pat::Con(BOTH, vec![a, b])
}
fn wild(p: &Pat) -> bool {
    matches!(p, Pat::Wild)
}
fn row(p: Pat) -> Row {
    Row { pats: vec![p], guarded: false }
}
fn guarded(p: Pat) -> Row {
    Row { pats: vec![p], guarded: true }
}

fn show(p: &Pat, top: bool) -> String {
    match p {
        Pat::Wild => String::from("_"),
        Pat::Lit(Lit::Nat(n)) => n.to_string(),
        Pat::Lit(Lit::Text(s)) => format!("\"{s}\""),
        Pat::Con(c, qs) if qs.is_empty() => NAMES[*c].to_string(),
        Pat::Con(c, qs) => {
            let mut s = NAMES[*c].to_string();
            for q in qs {
                s.push(' ');
                s.push_str(&show(q, false));
            }
            if top { s } else { format!("({s})") }
        }
        Pat::Or(alts) => alts.iter().map(|a| show(a, false)).collect::<Vec<_>>().join(" | "),
        Pat::As(x, inner) => format!("x{x}@{}", show(&inner[0], false)),
    }
}

fn verdict(r: Result<(), MatchError>) -> String {
    match r {
        Ok(()) => String::from("covered"),
        Err(MatchError::Missing(w)) => format!("missing {}", w.iter().map(|p| show(p, w.len() == 1)).collect::<Vec<_>>().join(" ")),
        Err(MatchError::Unreachable(i)) => format!("arm {} can never run", i + 1),
        Err(MatchError::DeadAlternative { row, column, alt }) => format!("arm {} column {} alternative {} can never match", row + 1, column + 1, alt + 1),
        Err(MatchError::Arity { ctor, have, want }) => format!("{} has {want} field(s), the pattern names {have}", NAMES[ctor]),
        Err(MatchError::UnknownConstructor(c)) => format!("unknown constructor {c}"),
        Err(MatchError::Mixed) => String::from("one column mixes kinds of value"),
    }
}

fn expect(what: &str, got: String, want: &str) -> usize {
    println!("{what}: {got}");
    assert!(got == want, "{what}: expected {want}");
    1
}

fn main() {
    let s = sigs();
    let bits = [LOW, HIGH];
    let mut pairs = Vec::new();
    for a in bits {
        for b in bits {
            pairs.push((a, b));
        }
    }
    let mut passed = 0;
    // All sixteen subsets of the four pairs: every incomplete one names an input none of its arms takes.
    for mask in 0..16usize {
        let mut rows = Vec::new();
        for (i, (a, b)) in pairs.iter().enumerate() {
            if mask & (1 << i) != 0 {
                rows.push(row(both(k(*a), k(*b))));
            }
        }
        if rows.is_empty() {
            rows.push(guarded(Pat::Wild));
        }
        let bitsof = (0..4).map(|i| if mask & (1 << i) != 0 { '1' } else { '0' }).collect::<String>();
        match check(&s, &rows, 1) {
            Ok(()) => {
                assert!(mask == 15);
                let mut out = Vec::new();
                for (a, b) in &pairs {
                    out.push((select(&rows, &[both(k(*a), k(*b))], &[false; 4]).unwrap() + 1).to_string());
                }
                println!("{bitsof} covered, runs {}", out.join(" "));
                assert!(out.join(" ") == "1 2 3 4");
            }
            Err(MatchError::Missing(w)) => {
                let (x, y) = match &w[0] {
                    Pat::Con(BOTH, f) => (f[0].clone(), f[1].clone()),
                    Pat::Wild => (Pat::Wild, Pat::Wild),
                    _ => panic!("odd witness"),
                };
                // Every input the witness stands for must be one no arm covers.
                for (i, (a, b)) in pairs.iter().enumerate() {
                    let fits = (wild(&x) || same(&x, &k(*a))) && (wild(&y) || same(&y, &k(*b)));
                    assert!(!(fits && mask & (1 << i) != 0), "{bitsof}: witness overlaps an arm");
                }
                let value = both(if wild(&x) { k(LOW) } else { x.clone() }, if wild(&y) { k(LOW) } else { y.clone() });
                assert!(select(&rows, &[value], &[false; 4]).is_none());
                println!("{bitsof} missing {}", show(&w[0], true));
            }
            Err(e) => panic!("{bitsof}: {}", verdict(Err(e))),
        }
        passed += 1;
    }
    let some = |p| Pat::Con(SOME, vec![p]);
    let or = |a, b| Pat::Or(vec![a, b]);
    let nat = |n| Pat::Lit(Lit::Nat(n));
    let text = |t: &str| Pat::Lit(Lit::Text(t.to_string()));
    passed += expect("nested", verdict(check(&s, &[row(some(both(k(LOW), Pat::Wild))), row(k(NONE))], 1)), "missing Some (Both High _)");
    passed += expect("nested complete", verdict(check(&s, &[row(some(both(k(LOW), Pat::Wild))), row(some(both(k(HIGH), Pat::Wild))), row(k(NONE))], 1)), "covered");
    passed += expect("alternatives", verdict(check(&s, &[row(both(or(k(LOW), k(HIGH)), k(LOW))), row(both(Pat::Wild, k(HIGH)))], 1)), "covered");
    passed += expect("alternative taken", verdict(check(&s, &[row(k(LOW)), row(or(k(HIGH), k(LOW)))], 1)), "arm 2 column 1 alternative 2 can never match");
    passed += expect("arm after alternatives", verdict(check(&s, &[row(or(k(LOW), k(HIGH))), row(Pat::Wild)], 1)), "arm 2 can never run");
    passed += expect("nested alternative missing", verdict(check(&s, &[row(some(both(or(k(LOW), k(HIGH)), k(HIGH)))), row(k(NONE))], 1)), "missing Some (Both Low Low)");
    passed += expect("numbers", verdict(check(&s, &[row(nat(0)), row(nat(1))], 1)), "missing 2");
    passed += expect("numbers with default", verdict(check(&s, &[row(nat(0)), row(Pat::Wild)], 1)), "covered");
    passed += expect("texts", verdict(check(&s, &[row(text("")), row(text("?"))], 1)), "missing \"??\"");
    passed += expect("repeated literal", verdict(check(&s, &[row(nat(3)), row(nat(3))], 1)), "arm 2 can never run");
    passed += expect("number beside text", verdict(check(&s, &[row(nat(0)), row(text("a"))], 1)), "one column mixes kinds of value");
    passed += expect("guarded row", verdict(check(&s, &[guarded(k(LOW)), row(k(HIGH))], 1)), "missing Low");
    passed += expect("guard then default", verdict(check(&s, &[guarded(k(LOW)), row(Pat::Wild)], 1)), "covered");
    passed += expect("guard after default", verdict(check(&s, &[row(Pat::Wild), guarded(k(LOW))], 1)), "arm 2 can never run");
    let g = [guarded(k(LOW)), row(Pat::Wild)];
    passed += expect("guard false falls through", (select(&g, &[k(LOW)], &[false, false]).unwrap() + 1).to_string(), "2");
    passed += expect("guard true runs", (select(&g, &[k(LOW)], &[true, false]).unwrap() + 1).to_string(), "1");
    let two = Row { pats: vec![k(LOW), nat(0)], guarded: false };
    passed += expect("two scrutinees", verdict(check(&s, &[two], 2)), "missing High _");
    passed += expect("wrong field count", verdict(check(&s, &[row(Pat::Con(BOTH, vec![k(LOW)]))], 1)), "Both has 2 field(s), the pattern names 1");
    passed += expect("unknown constructor", verdict(check(&s, &[row(k(99))], 1)), "unknown constructor 99");
    passed += trees(&s);
    println!("{passed} matrix checks passed");
}

fn values(s: &Sigs, ty: usize) -> Vec<Pat> {
    if ty == NAT {
        return vec![Pat::Lit(Lit::Nat(0)), Pat::Lit(Lit::Nat(4)), Pat::Lit(Lit::Nat(12))];
    }
    let mut out = Vec::new();
    for c in &s.types[ty] {
        let mut partial: Vec<Vec<Pat>> = vec![vec![]];
        for f in fields(*c) {
            let mut grown = Vec::new();
            for p in &partial {
                for v in values(s, f) {
                    let mut q = p.clone();
                    q.push(v);
                    grown.push(q);
                }
            }
            partial = grown;
        }
        for p in partial {
            out.push(Pat::Con(*c, p));
        }
    }
    out
}

// Runs the tree on every value of the type with every guard answer, and compares with first-match order.
fn agree(s: &Sigs, what: &str, rows: &[Row], ty: usize) -> usize {
    let d = compile(s, rows).ok().unwrap();
    let mut runs = 0;
    for v in values(s, ty) {
        for answer in [false, true] {
            let guards = vec![answer; rows.len()];
            let (got, steps) = run(&d, &[v.clone()], &guards);
            let mut looked: Vec<Vec<usize>> = Vec::new();
            for st in &steps {
                if let Step::Look(at) = st {
                    assert!(!looked.contains(at), "{what}: {} looked at twice", show(&v, true));
                    looked.push(at.clone());
                }
            }
            let want = select(rows, &[v.clone()], &guards);
            assert!(got.as_ref().map(|g| g.0) == want, "{what}: {} runs the wrong arm", show(&v, true));
            runs += 1;
        }
    }
    println!("{what}: same arm as first-match order on {runs} runs, no value looked at twice ({} nodes)", d.nodes.len());
    1
}

fn trees(s: &Sigs) -> usize {
    let mut passed = 0;
    let x = |n: usize, p: Pat| Pat::As(n, vec![p]);
    let wrap = |p| Pat::Con(WRAP, vec![p]);
    let hit = |p| Pat::Con(HIT, vec![p]);
    // The fixture: | Wrap (Hit n) if probe n -> small | Wrap (Hit _) -> large | Wrap Miss | Empty -> absent
    let rows = [
        Row { pats: vec![wrap(hit(x(0, Pat::Wild)))], guarded: true },
        row(wrap(hit(Pat::Wild))),
        row(Pat::Or(vec![wrap(k(MISS)), k(EMPTY)])),
    ];
    assert!(check(s, &rows, 1).is_ok());
    let d = compile(s, &rows).ok().unwrap();
    let labels = ["small", "large", "absent"];
    let mut trace = String::new();
    for v in [wrap(hit(Pat::Lit(Lit::Nat(4)))), wrap(hit(Pat::Lit(Lit::Nat(12)))), wrap(k(MISS)), k(EMPTY)] {
        // The scrutinee is evaluated once, before the tree; the guard is probe n, n < 10.
        trace.push_str("input\n");
        let n = match value_at(&[v.clone()], &[0, 0, 0]) {
            Some(Pat::Lit(Lit::Nat(n))) => *n,
            _ => 99,
        };
        let (got, steps) = run(&d, &[v.clone()], &[n < 10, false, false]);
        for st in &steps {
            match st {
                Step::Guard(_) => trace.push_str("guard\n"),
                Step::Body(_) => trace.push_str("body\n"),
                Step::Look(_) => {}
            }
        }
        let (arm, bound) = got.unwrap();
        if arm == 0 {
            assert!(bound.len() == 1 && bound[0].0 == 0 && same(&bound[0].1, &Pat::Lit(Lit::Nat(4))), "n bound to 4");
        }
        trace.push_str(labels[arm]);
        trace.push('\n');
    }
    print!("{trace}");
    // tools/gaucho-match/order.out, copied: what the bootstrap compiler's programs print.
    let fixture = "input\nguard\nbody\nsmall\ninput\nguard\nbody\nlarge\ninput\nbody\nabsent\ninput\nbody\nabsent\n";
    passed += expect("match-observation order", String::from(if trace == fixture { "exact" } else { "differs" }), "exact");
    passed += agree(s, "fixture rows", &rows, 4);
    // Every subset of the four pairs, and the nested, alternative and guarded cases above.
    let mut pairs = Vec::new();
    for a in [LOW, HIGH] {
        for b in [LOW, HIGH] {
            pairs.push((a, b));
        }
    }
    let mut subsets = 0;
    for mask in 0..16usize {
        let mut rows = Vec::new();
        for (i, (a, b)) in pairs.iter().enumerate() {
            if mask & (1 << i) != 0 {
                rows.push(Row { pats: vec![both(k(*a), x(i, k(*b)))], guarded: i == 1 });
            }
        }
        rows.push(row(x(9, Pat::Wild)));
        subsets += agree(s, &format!("subset {mask:04b} with a guarded arm and a default"), &rows, 1);
    }
    passed += expect("all sixteen subsets agree", subsets.to_string(), "16");
    let some = |p| Pat::Con(SOME, vec![p]);
    let or = |a, b| Pat::Or(vec![a, b]);
    passed += agree(s, "nested", &[row(some(both(k(LOW), Pat::Wild))), row(some(both(k(HIGH), x(1, Pat::Wild)))), row(k(NONE))], 2);
    passed += agree(s, "nested alternatives", &[row(some(both(or(k(LOW), k(HIGH)), k(HIGH)))), guarded(some(x(2, Pat::Wild))), row(Pat::Wild)], 2);
    passed += agree(s, "numbers", &[row(wrap(hit(Pat::Lit(Lit::Nat(4))))), guarded(wrap(hit(x(3, Pat::Wild)))), row(wrap(hit(Pat::Lit(Lit::Nat(12))))), row(Pat::Wild)], 4);
    passed
}
