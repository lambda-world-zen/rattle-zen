// Native seed primitives. An Array's elements live in one shared buffer:
// using a value again only counts one more holder, never copies. An update
// writes in place when its value is the only holder, and copies the buffer
// first only when another holder still sees it, so an alias kept by the
// caller is never changed. No mutable view escapes.
use std::sync::Arc;

#[derive(Clone)]
pub struct Array<T>(Arc<Vec<T>>);

impl<T> Array<T> {
    pub fn new() -> Self {
        Self(Arc::new(Vec::new()))
    }
    pub fn from_vec(items: Vec<T>) -> Self {
        Self(Arc::new(items))
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn at(&self, index: usize) -> Option<&T> {
        self.0.get(index)
    }
    pub fn items(&self) -> &[T] {
        &self.0
    }
    // The buffer to change: this one when nobody else holds it, else a copy.
    fn own(&mut self) -> &mut Vec<T>
    where
        T: Clone,
    {
        if Arc::get_mut(&mut self.0).is_none() {
            self.0 = Arc::new(self.0.as_ref().clone());
        }
        Arc::get_mut(&mut self.0).expect("a fresh buffer has one holder")
    }
    pub fn into_vec(self) -> Vec<T>
    where
        T: Clone,
    {
        match Arc::try_unwrap(self.0) {
            Ok(items) => items,
            Err(shared) => shared.as_ref().clone(),
        }
    }
    pub fn push(mut self, value: T) -> Self
    where
        T: Clone,
    {
        self.own().push(value);
        self
    }
    pub fn set(mut self, index: usize, value: T) -> Option<Self>
    where
        T: Clone,
    {
        if index >= self.len() {
            return None;
        }
        self.own()[index] = value;
        Some(self)
    }
    pub fn slice(&self, start: usize, end: usize) -> Option<Self>
    where
        T: Clone,
    {
        self.0.get(start..end).map(|xs| Self::from_vec(xs.to_vec()))
    }
}

impl<T: Ord + Clone> Array<T> {
    /// Keep the first occurrence of each key, in encounter order.
    pub fn distinct(&self) -> Self {
        let mut seen = Set::new();
        let mut result = Self::new();
        for key in self.items() {
            if !seen.contains(key) {
                seen = seen.put(key.clone());
                result = result.push(key.clone());
            }
        }
        result
    }
}

// Persistent AVL tree. Height and count belong to each immutable subtree.
// Only nodes on the update path and rotation pivots need rebuilding.
#[derive(Clone)]
pub struct Map<K, V>(Option<Arc<Node<K, V>>>);

struct Node<K, V> {
    key: K,
    value: V,
    left: Map<K, V>,
    right: Map<K, V>,
    height: usize,
    count: usize,
}

impl<K: Ord + Clone, V: Clone> Map<K, V> {
    pub fn new() -> Self {
        Self(None)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.count)
    }
    fn height(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.height)
    }

    fn node(left: Self, key: K, value: V, right: Self) -> Self {
        Self(Some(Arc::new(Node {
            height: 1 + left.height().max(right.height()),
            count: 1 + left.len() + right.len(),
            key,
            value,
            left,
            right,
        })))
    }

    // Each rotation requires a nonempty child on the heavy side.
    fn rotate_left(&self) -> Self {
        let n = self.0.as_ref().unwrap();
        let p = n.right.0.as_ref().unwrap();
        let left = Self::node(
            n.left.clone(),
            n.key.clone(),
            n.value.clone(),
            p.left.clone(),
        );
        Self::node(left, p.key.clone(), p.value.clone(), p.right.clone())
    }
    fn rotate_right(&self) -> Self {
        let n = self.0.as_ref().unwrap();
        let p = n.left.0.as_ref().unwrap();
        let right = Self::node(
            p.right.clone(),
            n.key.clone(),
            n.value.clone(),
            n.right.clone(),
        );
        Self::node(p.left.clone(), p.key.clone(), p.value.clone(), right)
    }
    fn balance(mut left: Self, key: K, value: V, mut right: Self) -> Self {
        if left.height() > right.height() + 1 {
            let l = left.0.as_ref().unwrap();
            if l.right.height() > l.left.height() {
                left = left.rotate_left();
            }
            return Self::node(left, key, value, right).rotate_right();
        }
        if right.height() > left.height() + 1 {
            let r = right.0.as_ref().unwrap();
            if r.left.height() > r.right.height() {
                right = right.rotate_right();
            }
            return Self::node(left, key, value, right).rotate_left();
        }
        Self::node(left, key, value, right)
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        let n = self.0.as_ref()?;
        if key < &n.key {
            n.left.get(key)
        } else if key > &n.key {
            n.right.get(key)
        } else {
            Some(&n.value)
        }
    }
    pub fn put(&self, key: K, value: V) -> Self {
        let Some(n) = &self.0 else {
            return Self::node(Self::new(), key, value, Self::new());
        };
        if key < n.key {
            Self::balance(
                n.left.put(key, value),
                n.key.clone(),
                n.value.clone(),
                n.right.clone(),
            )
        } else if key > n.key {
            Self::balance(
                n.left.clone(),
                n.key.clone(),
                n.value.clone(),
                n.right.put(key, value),
            )
        } else {
            Self::node(n.left.clone(), key, value, n.right.clone())
        }
    }
    fn remove_min(&self) -> (K, V, Self) {
        let n = self.0.as_ref().unwrap();
        if n.left.is_empty() {
            return (n.key.clone(), n.value.clone(), n.right.clone());
        }
        let (key, value, left) = n.left.remove_min();
        (
            key,
            value,
            Self::balance(left, n.key.clone(), n.value.clone(), n.right.clone()),
        )
    }
    pub fn cut(&self, key: &K) -> Self {
        let Some(n) = &self.0 else {
            return Self::new();
        };
        if key < &n.key {
            Self::balance(
                n.left.cut(key),
                n.key.clone(),
                n.value.clone(),
                n.right.clone(),
            )
        } else if key > &n.key {
            Self::balance(
                n.left.clone(),
                n.key.clone(),
                n.value.clone(),
                n.right.cut(key),
            )
        } else if n.right.is_empty() {
            n.left.clone()
        } else {
            let (k, v, right) = n.right.remove_min();
            Self::balance(n.left.clone(), k, v, right)
        }
    }
    fn collect(&self, items: &mut Vec<(K, V)>) {
        if let Some(n) = &self.0 {
            n.left.collect(items);
            items.push((n.key.clone(), n.value.clone()));
            n.right.collect(items);
        }
    }
    pub fn entries(&self) -> Array<(K, V)> {
        let mut items = Vec::with_capacity(self.len());
        self.collect(&mut items);
        Array::from_vec(items)
    }
}

#[derive(Clone)]
pub struct Set<K>(Map<K, ()>);

impl<K: Ord + Clone> Set<K> {
    pub fn new() -> Self {
        Self(Map::new())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn contains(&self, key: &K) -> bool {
        self.0.get(key).is_some()
    }
    pub fn put(&self, key: K) -> Self {
        Self(self.0.put(key, ()))
    }
    pub fn cut(&self, key: &K) -> Self {
        Self(self.0.cut(key))
    }
    pub fn keys(&self) -> Array<K> {
        Array::from_vec(self.0.entries().into_vec().into_iter().map(|(k, _)| k).collect())
    }
    pub fn union(&self, other: &Self) -> Self {
        let mut out = self.clone();
        for key in other.keys().into_vec() {
            out = out.put(key);
        }
        out
    }
    pub fn both(&self, other: &Self) -> Self {
        let mut out = Self::new();
        for key in self.keys().into_vec() {
            if other.contains(&key) {
                out = out.put(key);
            }
        }
        out
    }
    pub fn minus(&self, other: &Self) -> Self {
        let mut out = self.clone();
        for key in other.keys().into_vec() {
            out = out.cut(&key);
        }
        out
    }
}
