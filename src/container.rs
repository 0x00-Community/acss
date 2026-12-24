use crate::engine::Host;
use crate::limits;
use crate::selectors::Ctx;
use crate::style::ComputedStyle;
use crate::stylesheets::container::{ContainerChain, ContainerCondition};
use crate::stylesheets::media::{Kleene, Value, media_context};
use crate::tree::{NodeId, Tree};

pub(crate) type Queried = std::cell::RefCell<Vec<(NodeId, Option<(f32, f32)>)>>;

#[derive(Default)]
pub(crate) struct UnitSizes {
    width: std::cell::OnceCell<Option<f32>>,
    height: std::cell::OnceCell<Option<f32>>,
    pub queried: Queried,
}

impl UnitSizes {
    pub(crate) fn get(&self, tree: &Tree, host: &impl Host, node: NodeId, pseudo: bool, width: bool) -> Option<f32> {
        let cell = if width { &self.width } else { &self.height };
        *cell.get_or_init(|| unit_size(tree, host, node, pseudo, width, &self.queried))
    }
}

fn unit_size(tree: &Tree, host: &impl Host, node: NodeId, pseudo: bool, width: bool, queried: &Queried) -> Option<f32> {
    let mut current = if pseudo { Some(node) } else { tree.get(node).and_then(|e| e.parent) };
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
        {
            let size = host.container_size(id);
            if let Ok(mut list) = queried.try_borrow_mut() {
                list.push((id, size));
            }
            return measured(style, size).map(|(w, h)| if width { w } else { h });
        }
        current = element.parent;
    }
    None
}

pub(crate) fn chain_holds<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId, pseudo: bool, chain: &ContainerChain) -> bool {
    let mut link = Some(chain);
    let mut depth = 0;
    while let Some(c) = link {
        depth += 1;
        if depth > limits::PARSE_NESTING as usize || !ctx.charge(c.rule.conditions.len()) {
            return false;
        }
        if !c.rule.conditions.iter().any(|condition| holds(ctx, node, pseudo, condition) == Kleene::True) {
            return false;
        }
        link = c.outer.as_deref();
    }
    true
}

fn measured(style: &ComputedStyle, size: Option<(f32, f32)>) -> Option<(f32, f32)> {
    use crate::values::display::{Display, Inside, Internal, Outside};
    let contained = match *style.groups.display() {
        Display::Pair { inside: Inside::Table | Inside::Ruby, .. } => false,
        Display::Pair { outside: Outside::Inline | Outside::RunIn, inside: Inside::Flow, .. } => false,
        Display::Pair { .. } | Display::Internal(Internal::TableCaption) => true,
        Display::Internal(_) | Display::Contents | Display::None => false,
    };
    let zoom = style.effective_zoom();
    if !contained || !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    size.map(|(width, height)| (width / zoom, height / zoom))
}

fn eligible(style: &ComputedStyle, names: &[&str]) -> bool {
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

fn holds<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId, pseudo: bool, condition: &ContainerCondition) -> Kleene {
    let mut names = Vec::new();
    if let Some(query) = &condition.query {
        query.feature_names(&mut names);
    }
    let tree = ctx.tree;
    let mut current = if pseudo { Some(node) } else { tree.get(node).and_then(|e| e.parent) };
    let mut steps = 0usize;
    while let Some(id) = current {
        steps += 1;
        if steps > tree.len() || !ctx.charge(1) {
            return Kleene::Unknown;
        }
        let Some(element) = tree.get(id) else { return Kleene::Unknown };
        if let Some(style) = element.style.as_deref()
            && named(style, condition.name.as_deref())
            && eligible(style, &names)
        {
            let size = ctx.host.container_size(id);
            ctx.containers.insert(id, size);
            let Some(query) = &condition.query else { return Kleene::True };
            if query.has_unknown() {
                return Kleene::Unknown;
            }
            let (Some((width, height)), Some(device)) = (measured(style, size), ctx.device) else { return Kleene::Unknown };
            let inline_only = style.groups.container_type().size == Some(true);
            let vertical = style.axes.vertical;
            let (inline, block) = if vertical { (height, width) } else { (width, height) };
            let axis = |physical_inline: bool, v: f32| if inline_only && !physical_inline { None } else { Some(Value::Number(f64::from(v))) };
            let actual = |name: &str| match name {
                "width" => axis(!vertical, width),
                "height" => axis(vertical, height),
                "inline-size" => Some(Value::Number(f64::from(inline))),
                "block-size" => axis(false, block),
                "aspect-ratio" if !inline_only => Some(Value::Ratio(Box::new(Value::Number(f64::from(width))), Box::new(Value::Number(f64::from(height))))),
                "orientation" if !inline_only => Some(Value::Ident(if height >= width { "portrait" } else { "landscape" }.into())),
                _ => None,
            };
            let position = ctx.sibling_position(id);
            let siblings = move || position;
            let mut cx = media_context(device);
            cx.font_size = style.font_size();
            cx.em = style.groups.font_size().specified;
            cx.line_height = *style.groups.line_height();
            cx.siblings = Some(&siblings);
            return query.evaluate_with(&actual, &cx);
        }
        current = element.parent;
    }
    Kleene::Unknown
}
