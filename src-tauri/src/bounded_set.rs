use std::collections::{HashSet, VecDeque};
use std::hash::Hash;

pub struct BoundedSet<T> {
    queue: VecDeque<T>,
    set: HashSet<T>,
    capacity: usize,
}

impl<T: Eq + Hash + Clone> BoundedSet<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            queue: VecDeque::with_capacity(capacity),
            set: HashSet::with_capacity(capacity),
            capacity,
        }
    }

    pub fn insert(&mut self, value: T) {
        if self.set.contains(&value) {
            return;
        }
        if self.queue.len() == self.capacity {
            if let Some(oldest) = self.queue.pop_front() {
                self.set.remove(&oldest);
            }
        }
        self.queue.push_back(value.clone());
        self.set.insert(value);
    }

    pub fn contains(&self, value: &T) -> bool {
        self.set.contains(value)
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_contains() {
        let mut s = BoundedSet::new(10);
        s.insert("a".to_string());
        assert!(s.contains(&"a".to_string()));
        assert!(!s.contains(&"b".to_string()));
    }

    #[test]
    fn duplicate_not_inserted_twice() {
        let mut s = BoundedSet::new(10);
        s.insert("a".to_string());
        s.insert("a".to_string());
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn evicts_oldest_when_full() {
        let mut s = BoundedSet::new(3);
        s.insert("a".to_string());
        s.insert("b".to_string());
        s.insert("c".to_string());
        s.insert("d".to_string()); // evicts "a"
        assert!(!s.contains(&"a".to_string()));
        assert!(s.contains(&"b".to_string()));
        assert!(s.contains(&"c".to_string()));
        assert!(s.contains(&"d".to_string()));
        assert_eq!(s.len(), 3);
    }

    #[test]
    fn capacity_one_evicts_on_every_insert() {
        let mut s = BoundedSet::new(1);
        s.insert("a".to_string());
        s.insert("b".to_string());
        assert!(!s.contains(&"a".to_string()));
        assert!(s.contains(&"b".to_string()));
    }
}
