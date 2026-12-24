use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::limits;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Atom(NonZeroU32);

impl Atom {
    pub const OVERFLOW: Atom = Atom(NonZeroU32::MAX);

    fn from_slot(slot: u32) -> Option<Self> {
        let value = NonZeroU32::new(slot.checked_add(1)?)?;
        (value != NonZeroU32::MAX).then_some(Self(value))
    }

    const fn slot(self) -> u32 {
        self.0.get() - 1
    }

    pub(crate) const fn raw(self) -> u32 {
        self.0.get()
    }
}

#[derive(Debug)]
pub struct AtomBase {
    map: HashMap<Arc<str>, Atom>,
    names: Vec<Option<Arc<str>>>,
}

impl AtomBase {
    fn len(&self) -> u32 {
        u32::try_from(self.names.len()).unwrap_or(u32::MAX)
    }
}

#[derive(Default)]
pub struct Atoms {
    base: Option<Arc<AtomBase>>,
    offset: u32,
    map: HashMap<Arc<str>, Atom>,
    names: Vec<Option<Arc<str>>>,
    free: Vec<Atom>,
    swept_at: usize,
    overflow_logged: bool,
    quirks: bool,
}

impl Atoms {
    pub fn with_base(base: Arc<AtomBase>) -> Atoms {
        Atoms { offset: base.len(), base: Some(base), ..Atoms::default() }
    }

    pub fn freeze(self) -> Option<Arc<AtomBase>> {
        if self.base.is_some() || !self.free.is_empty() {
            return None;
        }
        Some(Arc::new(AtomBase { map: self.map, names: self.names }))
    }

    pub fn quirks(&self) -> bool {
        self.quirks
    }

    pub fn set_quirks(&mut self, on: bool) {
        self.quirks = on;
    }

    pub fn fold<'t>(&self, name: &'t str) -> Cow<'t, str> {
        if self.quirks && name.bytes().any(|b| b.is_ascii_uppercase()) { Cow::Owned(name.to_ascii_lowercase()) } else { Cow::Borrowed(name) }
    }

    pub fn intern_folded(&mut self, name: &str) -> Atom {
        let name = self.fold(name);
        self.intern(&name)
    }

    pub fn intern(&mut self, text: &str) -> Atom {
        if let Some(atom) = self.base.as_ref().and_then(|base| base.map.get(text)) {
            return *atom;
        }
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
            Some(atom) => {
                if let Some(slot) = atom.slot().checked_sub(self.offset).and_then(|own| self.names.get_mut(own as usize)) {
                    *slot = Some(name.clone());
                }
                atom
            }
            None => {
                let Some(atom) = u32::try_from(self.names.len()).ok().and_then(|n| n.checked_add(self.offset)).and_then(Atom::from_slot) else {
                    return Atom::OVERFLOW;
                };
                self.names.push(Some(name.clone()));
                atom
            }
        };
        self.map.insert(name, atom);
        atom
    }

    pub fn get(&self, text: &str) -> Option<Atom> {
        self.base.as_ref().and_then(|base| base.map.get(text)).or_else(|| self.map.get(text)).copied()
    }

    pub fn name(&self, atom: Atom) -> Option<&str> {
        match atom.slot().checked_sub(self.offset) {
            Some(own) => self.names.get(own as usize).and_then(|n| n.as_deref()),
            None => self.base.as_ref().and_then(|base| base.names.get(atom.slot() as usize)).and_then(|n| n.as_deref()),
        }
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
            let Some(own) = atom.slot().checked_sub(self.offset) else { continue };
            if let Some(slot) = self.names.get_mut(own as usize)
                && let Some(name) = slot.take()
            {
                self.map.remove(&name);
                self.free.push(atom);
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
    fn optional_atoms_keep_slot_zero_and_overflow_distinct() {
        assert_eq!(std::mem::size_of::<Option<Atom>>(), std::mem::size_of::<u32>());
        let mut atoms = Atoms::default();
        let zero = atoms.intern("");
        assert_eq!(zero.slot(), 0);
        assert_eq!(atoms.name(zero), Some(""));
        assert_ne!(zero, Atom::OVERFLOW);
        assert_eq!(Atom::OVERFLOW.raw(), u32::MAX);
        assert_eq!(atoms.name(Atom::OVERFLOW), None);
    }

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

    #[test]
    fn base_atoms_are_shared_and_never_swept() {
        let mut first = Atoms::default();
        let div = first.intern("div");
        let link = first.intern("link");
        let base = first.freeze().unwrap();
        let mut a = Atoms::with_base(base.clone());
        let mut b = Atoms::with_base(base);
        assert_eq!(a.intern("div"), div);
        assert_eq!(b.get("link"), Some(link));
        assert_eq!(a.len(), 0);
        let card = a.intern("card");
        assert!(card.raw() > link.raw());
        assert_eq!(a.name(card), Some("card"));
        assert_eq!(a.name(div), Some("div"));
        assert_eq!(b.get("card"), None);
        assert_eq!(b.intern("other"), card);
        a.sweep(&HashSet::new());
        assert_eq!(a.get("div"), Some(div));
        assert_eq!(a.get("card"), None);
        assert_eq!(a.intern("again"), card);
        assert_eq!(a.name(card), Some("again"));
    }
}
