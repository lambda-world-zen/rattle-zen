// Class names are interned symbols. Dense class IDs are declaration indices,
// shared with Instances. Each dictionary stores parents in source order.
use super::infer::{Error, Infer, Kind};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ClassError {
    Duplicate(usize),
    UnknownParent(usize),
    ParentKind(usize, Error),
}

pub struct Classes {
    names: Vec<usize>,
    kinds: Vec<Kind>,
    parents: Vec<Vec<usize>>,
}

pub struct Projection {
    pub given: usize,
    pub slots: Vec<usize>,
}

impl Classes {
    pub fn new() -> Classes {
        Classes {
            names: Vec::new(),
            kinds: Vec::new(),
            parents: Vec::new(),
        }
    }

    pub fn id(&self, name: usize) -> Option<usize> {
        self.names.iter().position(|&n| n == name)
    }

    pub fn parents(&self) -> &[Vec<usize>] {
        &self.parents
    }

    // Only earlier declarations are visible, ruling out cycles. As with
    // inference, discard this compilation on a kind error.
    pub fn declare(
        &mut self,
        s: &mut Infer,
        name: usize,
        first: Kind,
        supers: &[usize],
    ) -> Result<usize, ClassError> {
        if self.id(name).is_some() {
            return Err(ClassError::Duplicate(name));
        }
        let mut ids = Vec::new();
        for &parent in supers {
            let id = self.id(parent).ok_or(ClassError::UnknownParent(parent))?;
            if let Err(e) = s.unify_kind(self.kinds[id], first) {
                return Err(ClassError::ParentKind(parent, e));
            }
            ids.push(id);
        }
        let id = self.names.len();
        self.names.push(name);
        self.kinds.push(first);
        self.parents.push(ids);
        Ok(id)
    }

    // Each pair is (class ID, rigid parameter ID). Match the bootstrap's
    // stack order: last given first, then last superclass first. The caller
    // unifies any additional class arguments after selecting evidence.
    pub fn project(
        &self,
        given: &[(usize, usize)],
        class: usize,
        rigid: usize,
    ) -> Option<Projection> {
        if class >= self.names.len() {
            return None;
        }
        let mut seen = vec![false; self.names.len()];
        let mut stack = Vec::new();
        for (i, &(c, r)) in given.iter().enumerate() {
            if r == rigid && c < self.names.len() {
                stack.push((c, i, 0usize, 0usize));
            }
        }
        let mut slots = Vec::new();
        while let Some((c, i, depth, slot)) = stack.pop() {
            if seen[c] {
                continue;
            }
            seen[c] = true;
            if depth == 0 {
                slots.clear();
            } else {
                slots.truncate(depth - 1);
                slots.push(slot);
            }
            if c == class {
                return Some(Projection { given: i, slots });
            }
            for (j, &parent) in self.parents[c].iter().enumerate() {
                stack.push((parent, i, depth + 1, j));
            }
        }
        None
    }
}
