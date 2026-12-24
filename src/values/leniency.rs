use std::cell::Cell;

thread_local! {
    static LENIENCY: Cell<Leniency> = const { Cell::new(Leniency::None) };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Leniency {
    None,
    SvgNumbers,
    QuirkyLengths,
    QuirkyColors,
}

pub(crate) struct Restore(Leniency);

impl Leniency {
    pub(crate) fn current() -> Leniency {
        LENIENCY.try_with(Cell::get).unwrap_or(Leniency::None)
    }

    pub(crate) fn enter(self) -> Restore {
        Restore(LENIENCY.try_with(|l| l.replace(self)).unwrap_or(Leniency::None))
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = LENIENCY.try_with(|l| l.set(self.0));
    }
}
