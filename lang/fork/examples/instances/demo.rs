pub mod infer;
pub mod instances;
use infer::{Infer, TYPE};
use instances::{Head, InstanceError, Instances};
fn main() {
    let mut s = Infer::new();
    let k = s.arrow(TYPE, TYPE);
    let kk = s.arrow(TYPE, k);
    let result = s.named(10, kk);
    let e = s.fresh(TYPE);
    let err = s.fresh(TYPE);
    let a = s.apply(result, e).ok().unwrap();
    let b = s.apply(result, err).ok().unwrap();
    let f = Head::of(&s, 0, a).unwrap();
    let other = Head::of(&s, 0, b).unwrap();
    let option = Head {
        class: 0,
        constructor: 20,
    };
    let app = Head::of(&s, 1, a).unwrap();
    let monad = Head::of(&s, 2, a).unwrap();
    // Monad requires Applicative, which requires Functor. Declare the child first.
    let parents = vec![vec![], vec![0usize], vec![1usize]];
    let table = Instances::collect(&parents, &[monad, option, app, f])
        .ok()
        .unwrap();
    assert!(table.lookup(monad).ok() == Some(0));
    assert!(table.lookup(option).ok() == Some(1));
    assert!(table.lookup(app).ok() == Some(2));
    assert!(table.lookup(other).ok() == Some(3));
    let missing = Head {
        class: 1,
        constructor: 20,
    };
    assert!(matches!(
        table.lookup(missing),
        Err(InstanceError::Missing(Head {
            class: 1,
            constructor: 20
        }))
    ));
    assert!(matches!(
        Instances::collect(&parents, &[monad, option, app]),
        Err(InstanceError::MissingSuper {
            instance: 2,
            required: Head {
                class: 0,
                constructor: 10
            }
        })
    ));
    assert!(matches!(
        Instances::collect(&parents, &[f, option, other]),
        Err(InstanceError::Duplicate {
            first: 0,
            second: 2
        })
    ));
    assert!(matches!(
        Instances::collect(&parents, &[other, f]),
        Err(InstanceError::Duplicate {
            first: 0,
            second: 1
        })
    ));
    assert!(matches!(
        Instances::collect(&[], &[f]),
        Err(InstanceError::UnknownClass(0))
    ));
    let var = s.fresh(k);
    assert!(Head::of(&s, 0, var).is_none());
    assert!(s.unify(var, a).is_ok());
    assert!(matches!(
        Head::of(&s, 0, var),
        Some(Head {
            class: 0,
            constructor: 10
        })
    ));
    println!("11 instance checks passed");
}
