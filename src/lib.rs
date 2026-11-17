mod atom;
mod engine;
mod limits;
mod selectors;
mod tree;

pub use engine::{Audit, ElementFacts, Engine, Error, Field, HTML_NAMESPACE, Host, InvalidSelector, Mismatch};
pub use tree::{NodeId, State};

#[cfg(test)]
mod tests;
