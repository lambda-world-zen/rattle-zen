pub mod classes;
pub mod infer;
pub mod instances;
use classes::{ClassError, Classes};
use infer::{Error, Infer, TYPE};
use instances::{Head, Instances};
fn main() {
    let mut s = Infer::new();
    let mut cs = Classes::new();
    let k = s.arrow(TYPE, TYPE);
    assert!(matches!(
        cs.declare(&mut s, 40, k, &[10]),
        Err(ClassError::UnknownParent(10))
    ));
    assert!(matches!(
        cs.declare(&mut s, 10, k, &[10]),
        Err(ClassError::UnknownParent(10))
    ));
    assert!(matches!(cs.declare(&mut s, 10, k, &[]), Ok(0)));
    assert!(matches!(
        cs.declare(&mut s, 10, k, &[]),
        Err(ClassError::Duplicate(10))
    ));
    assert!(matches!(cs.declare(&mut s, 20, k, &[10]), Ok(1)));
    assert!(matches!(cs.declare(&mut s, 30, k, &[10]), Ok(2)));
    assert!(matches!(cs.declare(&mut s, 40, k, &[20, 30]), Ok(3)));
    let given = [(3usize, 7usize), (2, 8)];
    let a = cs.project(&given, 0, 7).unwrap();
    assert!(a.given == 0 && a.slots == vec![1usize, 0]);
    let b = cs.project(&given, 1, 7).unwrap();
    assert!(b.given == 0 && b.slots == vec![0usize]);
    let c = cs.project(&given, 2, 8).unwrap();
    assert!(c.given == 1 && c.slots.is_empty());
    assert!(cs.project(&given, 1, 8).is_none());
    assert!(cs.project(&given, 0, 9).is_none());
    assert!(cs.project(&[(0, 7), (3, 7)], 0, 7).unwrap().given == 1);
    let mut heads = Vec::new();
    for class in 0..4usize {
        heads.push(Head {
            class,
            constructor: 99,
        });
    }
    let table = Instances::collect(cs.parents(), &heads).ok().unwrap();
    assert!(table.lookup(heads[3]).ok() == Some(3));
    assert!(matches!(
        cs.declare(&mut s, 50, TYPE, &[10]),
        Err(ClassError::ParentKind(10, Error::KindMismatch))
    ));
    assert!(cs.id(50).is_none());
    println!("16 class checks passed");
}
