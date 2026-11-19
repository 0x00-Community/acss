use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::limits;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Atom(u32);

impl Atom {
    pub(crate) const fn raw(self) -> u32 {
        self.0
    }
}

impl Atom {
    pub const OVERFLOW: Atom = Atom(u32::MAX);
}

#[derive(Default)]
pub struct Atoms {
    map: HashMap<Arc<str>, Atom>,
    names: Vec<Option<Arc<str>>>,
    free: Vec<u32>,
    swept_at: usize,
    overflow_logged: bool,
}

impl Atoms {
    pub fn intern(&mut self, text: &str) -> Atom {
        if let Some(atom) = self.map.get(text) {
            return *atom;
        }
        if self.map.len() >= limits::DOCUMENT_ATOMS {
            if !self.overflow_logged {
                self.overflow_logged = true;
                log::warn!("acss: the document has {} atoms, new strings no longer become atoms", self.map.len());
            }
            return Atom::OVERFLOW;
        }
        let name: Arc<str> = Arc::from(text);
        let atom = match self.free.pop() {
            Some(index) => {
                if let Some(slot) = self.names.get_mut(index as usize) {
                    *slot = Some(name.clone());
                }
                Atom(index)
            }
            None => {
                let Ok(index) = u32::try_from(self.names.len()) else { return Atom::OVERFLOW };
                self.names.push(Some(name.clone()));
                Atom(index)
            }
        };
        self.map.insert(name, atom);
        atom
    }

    pub fn get(&self, text: &str) -> Option<Atom> {
        self.map.get(text).copied()
    }

    pub fn name(&self, atom: Atom) -> Option<&str> {
        self.names.get(atom.0 as usize).and_then(|n| n.as_deref())
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn needs_sweep(&self) -> bool {
        self.map.len() >= self.swept_at.max(limits::ATOM_SWEEP_FLOOR).saturating_mul(2)
    }

    pub fn sweep(&mut self, live: &HashSet<Atom>) {
        let dead: Vec<Atom> = self.map.values().copied().filter(|a| !live.contains(a)).collect();
        for atom in dead {
            if let Some(slot) = self.names.get_mut(atom.0 as usize)
                && let Some(name) = slot.take()
            {
                self.map.remove(&name);
                self.free.push(atom.0);
            }
        }
        self.swept_at = self.map.len();
        self.overflow_logged = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_text_same_atom() {
        let mut atoms = Atoms::default();
        let a = atoms.intern("card");
        let b = atoms.intern("title");
        assert_ne!(a, b);
        assert_eq!(atoms.intern("card"), a);
        assert_eq!(atoms.get("title"), Some(b));
        assert_eq!(atoms.name(a), Some("card"));
        assert_eq!(atoms.get("missing"), None);
    }

    #[test]
    fn sweep_drops_dead_and_reuses_slots() {
        let mut atoms = Atoms::default();
        let keep = atoms.intern("keep");
        let gone = atoms.intern("gone");
        atoms.sweep(&HashSet::from([keep]));
        assert_eq!(atoms.len(), 1);
        assert_eq!(atoms.get("gone"), None);
        assert_eq!(atoms.name(gone), None);
        let again = atoms.intern("new");
        assert_eq!(again, gone);
        assert_eq!(atoms.name(again), Some("new"));
        assert_eq!(atoms.name(keep), Some("keep"));
    }

    #[test]
    fn sweep_is_due_when_the_table_doubles() {
        let mut atoms = Atoms::default();
        for i in 0..limits::ATOM_SWEEP_FLOOR * 2 - 1 {
            atoms.intern(&format!("c{i}"));
        }
        assert!(!atoms.needs_sweep());
        atoms.intern("one-more");
        assert!(atoms.needs_sweep());
        atoms.sweep(&HashSet::new());
        assert!(!atoms.needs_sweep());
        assert_eq!(atoms.len(), 0);
    }
}
