// Classes are resolved and their inheritance graph checked before this pass.
// Dictionary IDs index the caller's declarations in source order. A successful
// lookup selects the declaration whose fresh argument types must then unify.
use super::infer::{Infer, Ty};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Head {
    pub class: usize,
    pub constructor: usize,
}

impl Head {
    // The same key covers Result e and Result err. An unresolved head has
    // no global key, so inference can defer it or use a local constraint.
    pub fn of(s: &Infer, class: usize, arg: Ty) -> Option<Head> {
        let mut t = arg;
        while let Some((f, _)) = s.parts(t) {
            t = f;
        }
        Some(Head {
            class,
            constructor: s.symbol(t)?,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InstanceError {
    UnknownClass(usize),
    Duplicate { first: usize, second: usize },
    MissingSuper { instance: usize, required: Head },
    Missing(Head),
}

pub struct Instances {
    // One bucket per class, each holding (constructor, dictionary).
    classes: Vec<Vec<(usize, usize)>>,
}

impl Instances {
    pub fn collect(supers: &[Vec<usize>], heads: &[Head]) -> Result<Instances, InstanceError> {
        let mut table = Instances {
            classes: Vec::new(),
        };
        for _ in supers {
            table.classes.push(Vec::new());
        }
        for (second, &head) in heads.iter().enumerate() {
            match table.lookup(head) {
                Ok(first) => return Err(InstanceError::Duplicate { first, second }),
                Err(InstanceError::Missing(_)) => {
                    table.classes[head.class].push((head.constructor, second))
                }
                Err(e) => return Err(e),
            }
        }
        // Direct checks suffice because every parent is checked in turn.
        for (instance, &head) in heads.iter().enumerate() {
            for &class in &supers[head.class] {
                let required = Head {
                    class,
                    constructor: head.constructor,
                };
                match table.lookup(required) {
                    Err(InstanceError::Missing(_)) => {
                        return Err(InstanceError::MissingSuper { instance, required })
                    }
                    Err(e) => return Err(e),
                    Ok(_) => {}
                }
            }
        }
        Ok(table)
    }

    pub fn lookup(&self, head: Head) -> Result<usize, InstanceError> {
        if head.class >= self.classes.len() {
            return Err(InstanceError::UnknownClass(head.class));
        }
        for &(constructor, dictionary) in &self.classes[head.class] {
            if constructor == head.constructor {
                return Ok(dictionary);
            }
        }
        Err(InstanceError::Missing(head))
    }
}
