mod style;

use std::borrow::Cow;

use style::Queried;

use crate::cascade::Surroundings;
use crate::engine::Host;
use crate::limits;
use crate::properties::substitute::Scope;
use crate::scroll_state::Asked;
use crate::selectors::Ctx;
use crate::style::ComputedStyle;
use crate::stylesheets::container::{ContainerChain, ContainerCondition};
use crate::stylesheets::media::{Facts, Kleene, Value, numeric};
use crate::stylesheets::style_query::StyleQuery;
use crate::tree::{CHILD_SIBLING_USES, NodeId, Tree};
use crate::values::Context;
use crate::values::font::FontFace;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoxOf {
    Element,
    InElement,
    BesideElement,
}

impl BoxOf {
    pub(crate) fn of(tree: &Tree, node: NodeId, pseudo: Option<crate::Pseudo>) -> BoxOf {
        match pseudo {
            None => BoxOf::Element,
            Some(pseudo) if pseudo.is_beside_element() && tree.document_element != Some(node) => BoxOf::BesideElement,
            Some(_) => BoxOf::InElement,
        }
    }
}

type UnitsAsked = std::cell::RefCell<Vec<(NodeId, Option<(f32, f32)>)>>;

#[derive(Default)]
pub(crate) struct UnitSizes {
    width: std::cell::OnceCell<Option<f32>>,
    height: std::cell::OnceCell<Option<f32>>,
    pub queried: UnitsAsked,
}

impl UnitSizes {
    pub(crate) fn get(&self, tree: &Tree, host: &impl Host, node: NodeId, of: BoxOf, width: bool) -> Option<f32> {
        let cell = if width { &self.width } else { &self.height };
        *cell.get_or_init(|| unit_size(tree, host, node, of, width, &self.queried))
    }
}

fn unit_size(tree: &Tree, host: &impl Host, node: NodeId, of: BoxOf, width: bool, queried: &UnitsAsked) -> Option<f32> {
    let mut current = if of == BoxOf::InElement { Some(node) } else { tree.flat_parent(node) };
    let mut steps = 0usize;
    while let Some(id) = current {
        steps += 1;
        if steps > tree.len() {
            return None;
        }
        let element = tree.get(id)?;
        if let Some(style) = element.style.as_deref()
            && let Some(inline_only) = style.groups.container_type().size
            && (!inline_only || width != style.axes.vertical)
            && has_contained_size(style)
        {
            let size = host.container_size(id);
            if let Ok(mut list) = queried.try_borrow_mut() {
                list.push((id, size));
            }
            return measured(style, size).map(|(w, h)| if width { w } else { h });
        }
        current = tree.flat_parent(id);
    }
    None
}

pub(crate) fn chain_holds<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId, of: BoxOf, chain: &ContainerChain) -> bool {
    let mut link = Some(chain);
    let mut depth = 0;
    while let Some(c) = link {
        depth += 1;
        if depth > limits::PARSE_NESTING as usize || !ctx.charge(c.rule.conditions.len()) {
            return false;
        }
        if !c.rule.conditions.iter().any(|condition| holds(ctx, node, of, condition) == Kleene::True) {
            return false;
        }
        link = c.outer.as_deref();
    }
    true
}

fn has_contained_size(style: &ComputedStyle) -> bool {
    use crate::values::display::{Display, Inside, Internal, Outside};
    match *style.groups.display() {
        Display::Pair { inside: Inside::Table | Inside::Ruby, .. } => false,
        Display::Pair { outside: Outside::Inline | Outside::RunIn, inside: Inside::Flow, .. } => false,
        Display::Pair { .. } | Display::Internal(Internal::TableCaption) => true,
        Display::Internal(_) | Display::Contents | Display::None => false,
    }
}

fn measured(style: &ComputedStyle, size: Option<(f32, f32)>) -> Option<(f32, f32)> {
    let zoom = style.effective_zoom();
    if !has_contained_size(style) || !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    size.map(|(width, height)| (width / zoom, height / zoom))
}

fn eligible(style: &ComputedStyle, condition: &ContainerCondition) -> bool {
    if condition.scroll_state && !style.groups.container_type().scroll_state {
        return false;
    }
    let names = &condition.features;
    let Some(inline_only) = style.groups.container_type().size else { return names.is_empty() };
    if !inline_only {
        return true;
    }
    let vertical = style.axes.vertical;
    names.iter().all(|name| match *name {
        "inline-size" => true,
        "width" => !vertical,
        "height" => vertical,
        _ => false,
    })
}

fn named(style: &ComputedStyle, name: Option<&str>) -> bool {
    name.is_none_or(|n| style.groups.container_name().0.iter().any(|own| &**own == n))
}

fn find<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId, of: BoxOf, condition: &ContainerCondition) -> Option<NodeId> {
    let tree = ctx.tree;
    let inside = match of {
        BoxOf::Element => false,
        BoxOf::InElement => true,
        BoxOf::BesideElement => condition.features.is_empty(),
    };
    let mut current = if inside { Some(node) } else { tree.flat_parent(node) };
    let mut steps = 0usize;
    while let Some(id) = current {
        steps += 1;
        if steps > tree.len() || !ctx.charge(1) {
            return None;
        }
        let style = tree.get(id)?.style.as_deref();
        if style.is_some_and(|style| named(style, condition.name.as_deref()) && eligible(style, condition)) {
            return Some(id);
        }
        current = tree.flat_parent(id);
    }
    None
}

fn holds<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId, of: BoxOf, condition: &ContainerCondition) -> Kleene {
    let Some(id) = find(ctx, node, of, condition) else { return Kleene::Unknown };
    let sized = !condition.features.is_empty();
    let size = if sized { ctx.host.container_size(id) } else { None };
    let scroll = condition.scroll_state.then(|| ctx.host.scroll_state(id));
    if sized || scroll.is_some() {
        ctx.containers.entry(id).or_default().merge(Asked { size: sized.then_some(size), scroll, counted: false });
    }
    let Some(query) = &condition.query else { return Kleene::True };
    let (tree, host, environment) = (ctx.tree, ctx.host, ctx.environment);
    let (Some(style), Some(device), false) = (tree.get(id).and_then(|e| e.style.as_deref()), ctx.device, condition.unknown) else {
        return Kleene::Unknown;
    };
    let measured = if sized { measured(style, size) } else { None };
    let style_of = |id: Option<NodeId>| id.and_then(|id| tree.get(id)).and_then(|e| e.style.as_deref());
    let parent = style_of(tree.flat_parent(id));
    let position = if condition.counts_siblings { ctx.sibling_position(id) } else { (1, 1) };
    let counted = std::cell::Cell::new(false);
    let siblings = || {
        counted.set(true);
        position
    };
    let units = UnitSizes::default();
    let container = |width: bool| units.get(tree, host, id, BoxOf::Element, width);
    let metrics = |face: &FontFace, size: f32| host.font_metrics(face, size);
    let attr = |namespace: &str, name: &str| {
        let name = tree.get(id)?.attribute_name(namespace, name);
        host.attr(id, Some(namespace), &name).map(str::to_owned)
    };
    let env = |name: &str| environment.and_then(|e| e.get(name));
    let element = Queried {
        style,
        scroll,
        scope: Scope {
            parent: parent.map(|p| &*p.custom),
            parent_own: parent.and_then(|p| p.custom_own.as_deref()),
            parent_taint: parent.and_then(|p| p.custom_taint.as_deref()),
            registry: style.registry.as_deref(),
            attr: &attr,
            env: &env,
            calls: None,
        },
        around: Surroundings {
            device,
            parent,
            root: style_of(tree.document_element),
            initial: None,
            is_root: tree.document_element == Some(id),
            quirks: ctx.atoms.quirks(),
            metrics: &metrics,
            siblings: Some(&siblings),
            random: None,
            container: Some(&container),
            anchors: None,
        },
        budget: std::cell::Cell::new(limits::STYLE_QUERY),
    };
    let result = match measured {
        Some((width, height)) => element.settled(|cx| query.evaluate_with(&Measured { element: &element, cx, width, height })),
        None => query.evaluate_with(&element),
    };
    let spent = (limits::STYLE_QUERY - element.budget.get()) / limits::STYLE_QUERY_STEP;
    for (id, size) in units.queried.take() {
        ctx.containers.entry(id).or_default().merge(Asked::size(size));
    }
    if counted.get()
        && let Some(above) = ctx.tree.get(id).and_then(|e| e.parent)
    {
        ctx.containers.entry(id).or_default().counted = true;
        ctx.child_flags.push((above, CHILD_SIBLING_USES));
    }
    if ctx.charge(spent) { result } else { Kleene::Unknown }
}

struct Measured<'m, 'q, 'c> {
    element: &'m Queried<'q>,
    cx: &'m Context<'c>,
    width: f32,
    height: f32,
}

impl Facts for Measured<'_, '_, '_> {
    fn actual(&self, name: &str) -> Option<Value> {
        let style = self.element.style;
        let inline_only = style.groups.container_type().size == Some(true);
        let vertical = style.axes.vertical;
        let (width, height) = (self.width, self.height);
        let (inline, block) = if vertical { (height, width) } else { (width, height) };
        let axis = |along_the_line: bool, v: f32| if inline_only && !along_the_line { None } else { Some(Value::Number(f64::from(v))) };
        match name {
            "width" => axis(!vertical, width),
            "height" => axis(vertical, height),
            "inline-size" => Some(Value::Number(f64::from(inline))),
            "block-size" => axis(false, block),
            "aspect-ratio" if !inline_only => Some(Value::Ratio(Box::new(Value::Number(f64::from(width))), Box::new(Value::Number(f64::from(height))))),
            "orientation" if !inline_only => Some(Value::Ident(if height >= width { "portrait" } else { "landscape" }.into())),
            _ => None,
        }
    }

    fn number(&self, value: &Value) -> Option<f64> {
        numeric(value, self.cx)
    }

    fn settled<'v>(&self, value: &'v Value) -> Option<Cow<'v, Value>> {
        self.element.settled_value(value)
    }

    fn style(&self, query: &StyleQuery) -> Kleene {
        self.element.answer(query)
    }

    fn scroll_state(&self, feature: &str, asked: Option<&str>) -> Kleene {
        self.element.scroll_state(feature, asked)
    }
}
