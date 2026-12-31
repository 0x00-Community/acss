use std::sync::Arc;

use crate::hash::{FastMap, FastSet};
use crate::limits;
use crate::properties::CssWide;
use crate::properties::custom::{CustomDeclaration, Name};
use crate::properties::substitute::{may_call, mentions};
use crate::source::AppliedSource;
use crate::stylesheets::Rule;
use crate::stylesheets::container::ContainerChain;
use crate::stylesheets::function::{FunctionDeclarations, Signature};
use crate::tree::NodeId;
use crate::values::Device;

pub(crate) struct Function {
    pub signature: Arc<Signature>,
    pub tree: Option<NodeId>,
    pub body: Vec<Block>,
}

pub(crate) struct Block {
    pub containers: Option<Arc<ContainerChain>>,
    pub declarations: Arc<FunctionDeclarations>,
}

impl Function {
    pub fn new(signature: &Arc<Signature>, rules: &[Rule], tree: Option<NodeId>, device: &Device) -> Function {
        let mut body = Vec::new();
        blocks(rules, device, None, 0, &mut body);
        Function { signature: signature.clone(), tree, body }
    }
}

fn blocks(rules: &[Rule], device: &Device, containers: Option<&Arc<ContainerChain>>, depth: usize, out: &mut Vec<Block>) {
    if depth > usize::from(limits::PARSE_NESTING) {
        return;
    }
    for rule in rules {
        match rule {
            Rule::FunctionDeclarations(declarations) => out.push(Block { containers: containers.cloned(), declarations: declarations.clone() }),
            Rule::Media { media, rules } if media.matches(device) => blocks(rules, device, containers, depth + 1, out),
            Rule::Supports { enabled: true, rules, .. } => blocks(rules, device, containers, depth + 1, out),
            Rule::Container { rule, rules } => {
                let chain = Arc::new(ContainerChain { rule: rule.clone(), outer: containers.cloned() });
                blocks(rules, device, Some(&chain), depth + 1, out);
            }
            _ => {}
        }
    }
}

#[derive(Default)]
pub(crate) struct Functions(FastMap<Option<NodeId>, FastMap<Name, Arc<Function>>>);

impl Functions {
    pub fn add(&mut self, function: Arc<Function>) {
        self.0.entry(function.tree).or_default().insert(function.signature.name.clone(), function);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, tree: Option<NodeId>, name: &Name) -> Option<&Arc<Function>> {
        self.0.get(&tree)?.get(name)
    }
}

pub(crate) trait Calls {
    fn find(&self, tree: Option<NodeId>, name: &Name) -> Option<Arc<Function>>;
    fn tree_of(&self, source: AppliedSource) -> Option<NodeId>;
    fn holds(&self, containers: &ContainerChain) -> bool;
}

impl Function {
    fn bound(&self) -> impl Iterator<Item = &Name> {
        let locals = self.body.iter().flat_map(|block| block.declarations.iter()).map(|(name, _)| name);
        self.signature.parameters.iter().map(|parameter| &parameter.name).chain(locals)
    }

    fn declarations(&self) -> impl Iterator<Item = (&Name, &CustomDeclaration)> {
        let defaults = self.signature.parameters.iter().filter_map(|parameter| Some((&parameter.name, parameter.default.as_ref()?)));
        defaults.chain(self.body.iter().flat_map(|block| block.declarations.iter()).map(|(name, declaration)| (name, declaration)))
    }
}

pub(crate) fn read_by_calls(calls: &dyn Calls, tree: Option<NodeId>, text: &str) -> Vec<Name> {
    let mut read = Vec::new();
    if may_call(text) {
        let called = mentions(text).calls;
        follow(calls, tree, &called, &FastSet::default(), &mut FastSet::default(), 0, &mut read);
    }
    read
}

fn follow(
    calls: &dyn Calls,
    tree: Option<NodeId>,
    called: &[Name],
    bound: &FastSet<Name>,
    seen: &mut FastSet<*const Function>,
    depth: usize,
    read: &mut Vec<Name>,
) {
    if depth > usize::from(limits::PARSE_NESTING) {
        return;
    }
    for function in called.iter().filter_map(|name| calls.find(tree, name)) {
        if !seen.insert(Arc::as_ptr(&function)) {
            continue;
        }
        let mut within = bound.clone();
        within.extend(function.bound().cloned());
        for (name, declaration) in function.declarations() {
            match declaration {
                CustomDeclaration::Wide(CssWide::Inherit) if !bound.contains(name) => read.push(name.clone()),
                CustomDeclaration::Value(value) if value.references => {
                    let found = mentions(&value.css);
                    read.extend(found.names.into_iter().filter(|name| !within.contains(name)));
                    follow(calls, function.tree, &found.calls, &within, seen, depth + 1, read);
                }
                _ => {}
            }
        }
    }
}
