mod atom;
mod engine;
mod limits;
pub mod properties;
mod selectors;
mod tree;
pub mod values;

pub use engine::{Audit, ElementFacts, Engine, Error, Field, HTML_NAMESPACE, Host, InvalidSelector, Mismatch};
pub use tree::{NodeId, State};

#[cfg(test)]
mod tests;
