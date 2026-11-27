use std::collections::HashMap;

use cssparser::Parser;

use crate::limits;
use crate::properties::custom::{Scan, scan_property_value, trim_css};

#[derive(Default)]
pub(crate) struct Environment(HashMap<Box<str>, Box<str>>);

impl Environment {
    pub(crate) fn get(&self, name: &str) -> Option<String> {
        self.0.get(name).map(|value| value.to_string())
    }

    pub(crate) fn set(&mut self, name: &str, value: Option<&str>) -> bool {
        match value {
            None => self.0.remove(name).is_some(),
            Some(value) if self.0.get(name).is_some_and(|old| **old == *value) => false,
            Some(value) if !is_name(name) || !is_plain_value(value) => false,
            Some(_) if self.0.len() >= limits::ENVIRONMENT_VARIABLES && !self.0.contains_key(name) => false,
            Some(value) => {
                self.0.insert(name.into(), value.into());
                true
            }
        }
    }
}

fn is_name(name: &str) -> bool {
    let mut parser = Parser::new(name);
    parser.expect_ident().is_ok() && parser.is_exhausted() && !name.starts_with("--")
}

fn is_plain_value(value: &str) -> bool {
    if value.len() > limits::VAR_VALUE || trim_css(value).is_empty() {
        return false;
    }
    let mut scan = Scan::default();
    scan_property_value(&mut Parser::new(value), &mut scan).is_ok() && !scan.references && !scan.random
}
