use std::collections::BTreeMap;
use std::sync::Arc;

use crate::properties::custom::Name;
use crate::properties::registry::Registry;
use crate::properties::{Groups, LonghandId, PropertyId, ShorthandId, WritingAxes, build_initial, keywords, parse_longhand_value, write_computed};
use crate::values::{AbsoluteColor, Context, Device, PositionAnchor, ResolveContext, Uses};

#[derive(Clone, Default)]
pub struct CustomMap {
    own: BTreeMap<Name, Option<Option<Arc<str>>>>,
    parent: Option<Arc<CustomMap>>,
    depth: usize,
}

impl CustomMap {
    pub fn new() -> CustomMap {
        CustomMap::default()
    }

    pub fn over(parent: &Arc<CustomMap>) -> CustomMap {
        if parent.own.is_empty() && parent.parent.is_none() {
            return CustomMap::new();
        }
        CustomMap { own: BTreeMap::new(), parent: Some(parent.clone()), depth: parent.depth + 1 }
    }

    pub fn adds_nothing_to(&self, parent: &Arc<CustomMap>) -> bool {
        self.own.is_empty()
            && match &self.parent {
                Some(p) => Arc::ptr_eq(p, parent),
                None => parent.own.is_empty() && parent.parent.is_none(),
            }
    }

    pub fn get(&self, name: &Name) -> Option<&Option<Arc<str>>> {
        let mut layer = self;
        loop {
            if let Some(slot) = layer.own.get(name) {
                return slot.as_ref();
            }
            layer = layer.parent.as_deref()?;
        }
    }

    pub fn is_empty(&self) -> bool {
        match self.parent {
            None => self.own.is_empty(),
            Some(_) => self.to_map().is_empty(),
        }
    }

    pub fn contains_key(&self, name: &Name) -> bool {
        self.get(name).is_some()
    }

    fn inherited(&self, name: &Name) -> Option<&Option<Arc<str>>> {
        self.parent.as_deref().and_then(|p| p.get(name))
    }

    fn settle_depth(&mut self) {
        if self.depth > crate::limits::CUSTOM_LAYERS {
            let own = self.to_map().into_iter().map(|(k, v)| (k, Some(v))).collect();
            *self = CustomMap { own, parent: None, depth: 0 };
        }
    }

    pub fn insert(&mut self, name: Name, value: Option<Arc<str>>) {
        self.settle_depth();
        if self.inherited(&name) == Some(&value) {
            self.own.remove(&name);
        } else {
            self.own.insert(name, Some(value));
        }
    }

    pub fn remove(&mut self, name: &Name) -> Option<Option<Arc<str>>> {
        let previous = self.get(name).cloned();
        previous.as_ref()?;
        self.settle_depth();
        if self.inherited(name).is_some() {
            self.own.insert(name.clone(), None);
        } else {
            self.own.remove(name);
        }
        previous
    }

    pub fn to_map(&self) -> BTreeMap<Name, Option<Arc<str>>> {
        let mut layers = Vec::new();
        let mut layer = Some(self);
        while let Some(l) = layer {
            layers.push(l);
            layer = l.parent.as_deref();
        }
        let mut map = BTreeMap::new();
        for l in layers.into_iter().rev() {
            for (name, slot) in &l.own {
                match slot {
                    Some(value) => {
                        map.insert(name.clone(), value.clone());
                    }
                    None => {
                        map.remove(name);
                    }
                }
            }
        }
        map
    }
}

impl PartialEq for CustomMap {
    fn eq(&self, other: &CustomMap) -> bool {
        let same_parent = match (&self.parent, &other.parent) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        (same_parent && self.own == other.own) || self.to_map() == other.to_map()
    }
}

impl Eq for CustomMap {}

impl std::fmt::Debug for CustomMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.to_map()).finish()
    }
}

impl FromIterator<(Name, Option<Arc<str>>)> for CustomMap {
    fn from_iter<I: IntoIterator<Item = (Name, Option<Arc<str>>)>>(iter: I) -> CustomMap {
        CustomMap { own: iter.into_iter().map(|(k, v)| (k, Some(v))).collect(), parent: None, depth: 0 }
    }
}

pub fn custom_lookup(inherited: &CustomMap, own: Option<&CustomMap>, registry: Option<&Registry>, name: &Name) -> Option<Arc<str>> {
    custom_lookup_ref(inherited, own, registry, name).cloned()
}

pub(crate) fn custom_lookup_ref<'m>(inherited: &'m CustomMap, own: Option<&'m CustomMap>, registry: Option<&'m Registry>, name: &Name) -> Option<&'m Arc<str>> {
    let registration = registry.and_then(|r| r.get(name));
    let found = match registration {
        Some(r) if !r.inherits => own.and_then(|m| m.get(name)),
        _ => inherited.get(name),
    };
    match found {
        Some(slot) => slot.as_ref(),
        None => registration.and_then(|r| r.initial.as_ref()),
    }
}

#[derive(Clone, Debug)]
pub struct ComputedStyle {
    pub groups: Groups,
    pub custom: Arc<CustomMap>,
    pub custom_own: Option<Arc<CustomMap>>,
    pub custom_taint: Option<Arc<crate::properties::substitute::Taint>>,
    pub registry: Option<Arc<Registry>>,
    pub axes: WritingAxes,
    pub uses: Uses,
    pub parent_zoom: f32,
    pub original_display: crate::values::display::Display,
    pub(crate) author: AuthorBox,
    pub(crate) dark: bool,
    pub(crate) base_select: bool,
    pub(crate) in_ruby: bool,
    pub(crate) is_root: bool,
    pub animates: Animates,
    pub(crate) animation_tree: Option<crate::tree::NodeId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Animates {
    pub stacking_context: bool,
    pub fixed_containing_block: bool,
    pub filters: bool,
}

impl Animates {
    pub(crate) fn union(self, other: Animates) -> Animates {
        Animates {
            stacking_context: self.stacking_context || other.stacking_context,
            fixed_containing_block: self.fixed_containing_block || other.fixed_containing_block,
            filters: self.filters || other.filters,
        }
    }

    pub(crate) fn note(&mut self, id: LonghandId) {
        self.stacking_context |= matches!(
            id,
            LonghandId::Opacity
                | LonghandId::Transform
                | LonghandId::Translate
                | LonghandId::Rotate
                | LonghandId::Scale
                | LonghandId::Perspective
                | LonghandId::TransformStyle
                | LonghandId::Filter
                | LonghandId::BackdropFilter
                | LonghandId::ClipPath
                | LonghandId::MaskImage
                | LonghandId::Isolation
                | LonghandId::MixBlendMode
                | LonghandId::OffsetPath
        );
        self.fixed_containing_block |= holds_fixed(id);
        self.filters |= is_filter(id);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct AuthorBox {
    pub background: bool,
    pub border: bool,
    pub margins: [bool; 4],
}

#[derive(Clone, Copy)]
enum BoxPart {
    Background,
    Border,
    Margin(u8),
}

impl AuthorBox {
    fn part(id: LonghandId) -> Option<BoxPart> {
        use LonghandId as L;
        match id {
            L::BackgroundColor
            | L::BackgroundImage
            | L::BackgroundPositionX
            | L::BackgroundPositionY
            | L::BackgroundSize
            | L::BackgroundAttachment
            | L::BackgroundOrigin
            | L::BackgroundClip => Some(BoxPart::Background),
            L::BorderTopWidth
            | L::BorderRightWidth
            | L::BorderBottomWidth
            | L::BorderLeftWidth
            | L::BorderTopStyle
            | L::BorderRightStyle
            | L::BorderBottomStyle
            | L::BorderLeftStyle
            | L::BorderTopColor
            | L::BorderRightColor
            | L::BorderBottomColor
            | L::BorderLeftColor
            | L::BorderTopLeftRadius
            | L::BorderTopRightRadius
            | L::BorderBottomRightRadius
            | L::BorderBottomLeftRadius
            | L::BorderImageSource
            | L::BorderImageSlice
            | L::BorderImageWidth
            | L::BorderImageOutset
            | L::BorderImageRepeat => Some(BoxPart::Border),
            L::MarginTop => Some(BoxPart::Margin(0)),
            L::MarginRight => Some(BoxPart::Margin(1)),
            L::MarginBottom => Some(BoxPart::Margin(2)),
            L::MarginLeft => Some(BoxPart::Margin(3)),
            _ => None,
        }
    }

    pub fn tracks(id: LonghandId) -> bool {
        AuthorBox::part(id).is_some()
    }

    pub fn note(&mut self, id: LonghandId) {
        match AuthorBox::part(id) {
            Some(BoxPart::Background) => self.background = true,
            Some(BoxPart::Border) => self.border = true,
            Some(BoxPart::Margin(side)) => {
                if let Some(margin) = self.margins.get_mut(usize::from(side)) {
                    *margin = true;
                }
            }
            None => {}
        }
    }
}

pub(crate) fn same_shared<T: PartialEq + ?Sized>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || **a == **b,
        (None, None) => true,
        _ => false,
    }
}

impl ComputedStyle {
    pub fn same_with(&self, other: &ComputedStyle, custom_eq: &mut impl FnMut(&Arc<CustomMap>, &Arc<CustomMap>) -> bool) -> bool {
        self.same_metadata_with(other, custom_eq) && self.groups == other.groups
    }

    pub(crate) fn same_metadata_with(&self, other: &ComputedStyle, custom_eq: &mut impl FnMut(&Arc<CustomMap>, &Arc<CustomMap>) -> bool) -> bool {
        let ComputedStyle {
            custom,
            custom_own,
            custom_taint,
            registry,
            axes,
            uses,
            parent_zoom,
            original_display,
            author,
            dark,
            base_select,
            in_ruby,
            is_root,
            animates,
            animation_tree,
            groups: _,
        } = self;
        let own = match (custom_own, &other.custom_own) {
            (Some(a), Some(b)) => custom_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        *axes == other.axes
            && *uses == other.uses
            && *parent_zoom == other.parent_zoom
            && *is_root == other.is_root
            && *original_display == other.original_display
            && *author == other.author
            && *dark == other.dark
            && *base_select == other.base_select
            && *in_ruby == other.in_ruby
            && *animates == other.animates
            && *animation_tree == other.animation_tree
            && same_shared(registry, &other.registry)
            && custom_eq(custom, &other.custom)
            && own
            && same_shared(custom_taint, &other.custom_taint)
    }
}

impl PartialEq for ComputedStyle {
    fn eq(&self, other: &ComputedStyle) -> bool {
        self.same_with(other, &mut |a, b| Arc::ptr_eq(a, b) || **a == **b)
    }
}

pub(crate) fn effective_zoom(parent_zoom: f32, groups: &Groups) -> f32 {
    (parent_zoom * groups.zoom().0).clamp(crate::limits::ZOOM_LEAST, crate::limits::ZOOM_MOST)
}

pub(crate) fn root_context(device: &Device) -> Context<'_> {
    let font = crate::values::font::FontContext::initial(&device.fonts);
    let medium = font.parent_size.px;
    Context {
        device,
        font_size: medium,
        parent_font_size: medium,
        root_font_size: medium,
        em: medium,
        parent_em: medium,
        rem: medium,
        line_height: crate::values::font::ComputedLineHeight::Normal,
        parent_line_height: crate::values::font::ComputedLineHeight::Normal,
        root_line_height: crate::values::font::ComputedLineHeight::Normal,
        for_font_size: false,
        for_line_height: false,
        is_root: false,
        dark: device.is_dark(&crate::values::ColorScheme::Normal),
        parent_color: AbsoluteColor::BLACK,
        font,
        uses: Default::default(),
        base: std::cell::Cell::new(None),
        metrics: None,
        siblings: None,
        random: None,
        axes: Default::default(),
        container: None,
        anchors: None,
    }
}

impl ComputedStyle {
    pub fn initial(device: &Device) -> Option<ComputedStyle> {
        let cx = root_context(device);
        let parsed = initial_declarations();
        let mut values = |id: LonghandId| parsed.get(id.index()).cloned().flatten();
        let groups = build_initial(&mut values, &cx)?;
        let axes = WritingAxes::new(*groups.writing_mode(), *groups.direction());
        let original_display = *groups.display();
        Some(ComputedStyle {
            groups,
            custom: Arc::new(CustomMap::new()),
            custom_own: None,
            custom_taint: None,
            registry: None,
            axes,
            uses: Uses::default(),
            parent_zoom: 1.0,
            is_root: false,
            original_display,
            author: AuthorBox::default(),
            dark: cx.dark,
            base_select: false,
            in_ruby: false,
            animates: Animates::default(),
            animation_tree: None,
        })
    }

    pub fn custom_value(&self, name: &Name) -> Option<Arc<str>> {
        custom_lookup(&self.custom, self.custom_own.as_deref(), self.registry.as_deref(), name)
    }

    pub fn custom_names(&self) -> Vec<String> {
        let mut names: std::collections::BTreeSet<Name> = self.custom.to_map().into_keys().collect();
        names.extend(self.custom_own.iter().flat_map(|own| own.to_map().into_keys()));
        names.extend(self.registry.iter().flat_map(|registry| registry.keys().cloned()));
        names.into_iter().filter(|name| self.custom_value(name).is_some()).map(|name| name.as_str().to_owned()).collect()
    }

    pub fn font_size(&self) -> f32 {
        self.groups.font_size().px
    }

    pub fn color(&self) -> &AbsoluteColor {
        self.groups.color()
    }

    pub fn accent_color(&self) -> Option<AbsoluteColor> {
        match self.groups.accent_color() {
            crate::values::outline::AutoOr::Auto => None,
            crate::values::outline::AutoOr::Color(color) => Some(color.resolve(self.color())),
        }
    }

    pub fn uses_dark_scheme(&self) -> bool {
        self.dark
    }

    pub fn has_author_background(&self) -> bool {
        self.author.background
    }

    pub fn has_author_border(&self) -> bool {
        self.author.border
    }

    pub fn author_margins(&self) -> [bool; 4] {
        self.author.margins
    }

    pub fn writing_axes(&self) -> WritingAxes {
        WritingAxes::new(*self.groups.writing_mode(), *self.groups.direction())
    }

    fn line_is_absent(&self, physical: LonghandId) -> bool {
        use crate::properties::keywords::BorderStyle;
        let hidden = |s: &BorderStyle| matches!(s, BorderStyle::None | BorderStyle::Hidden);
        match physical {
            LonghandId::BorderTopWidth => hidden(self.groups.border_top_style()),
            LonghandId::BorderRightWidth => hidden(self.groups.border_right_style()),
            LonghandId::BorderBottomWidth => hidden(self.groups.border_bottom_style()),
            LonghandId::BorderLeftWidth => hidden(self.groups.border_left_style()),
            _ => false,
        }
    }

    pub fn longhand_css(&self, id: LonghandId) -> String {
        let physical = self.axes.to_physical(id);
        if self.line_is_absent(physical) {
            return "0px".to_owned();
        }
        if physical == LonghandId::AnimationDuration && matches!(self.groups.animation_timeline().0.as_slice(), [crate::values::animation::TimelineOf::Auto]) {
            return self.document_timeline_durations();
        }
        self.written(physical)
    }

    fn written(&self, physical: LonghandId) -> String {
        let cx = ResolveContext { color: self.color(), font_size: self.font_size() };
        let mut out = String::new();
        write_computed(&self.groups, physical, &cx, &mut out);
        out
    }

    fn document_timeline_durations(&self) -> String {
        use crate::values::ToCss;
        use crate::values::animation::{ComputedAnimationDuration, Seconds};
        let items: Vec<String> = self
            .groups
            .animation_duration()
            .0
            .iter()
            .map(|d| match d {
                ComputedAnimationDuration::Auto => Seconds(0.0).css(),
                ComputedAnimationDuration::Time(s) => s.css(),
            })
            .collect();
        items.join(", ")
    }

    pub fn value(&self, name: &str) -> Option<String> {
        match PropertyId::parse(name)? {
            PropertyId::Longhand(id) => Some(self.longhand_css(id)),
            PropertyId::Custom(n) => Some(self.custom_value(&n).map(|v| v.to_string()).unwrap_or_default()),
            PropertyId::Shorthand(s) => Some(crate::properties::decoration::read_as(name, self.shorthand_css(s))),
        }
    }

    pub fn computed_text(&self, name: &str) -> Option<String> {
        use crate::values::ToCss;
        use crate::values::font::ComputedLineHeight;
        let longhand = |id: LonghandId| match (self.axes.to_physical(id), self.groups.line_height()) {
            (LonghandId::LineHeight, ComputedLineHeight::Number(n)) => n.css(),
            (physical, _) => self.written(physical),
        };
        match PropertyId::parse(name)? {
            PropertyId::Longhand(id) => Some(longhand(id)),
            PropertyId::Custom(_) => self.value(name),
            PropertyId::Shorthand(s) => Some(crate::properties::decoration::read_as(name, self.shorthand_of(s, longhand))),
        }
    }

    fn shorthand_css(&self, id: ShorthandId) -> String {
        self.shorthand_of(id, |longhand| self.longhand_css(longhand))
    }

    fn shorthand_of(&self, id: ShorthandId, longhand: impl Fn(LonghandId) -> String) -> String {
        let texts: Vec<String> = id.longhands().iter().map(|l| longhand(*l)).collect();
        let current = crate::values::ToCss::css(self.color());
        crate::properties::shorthand::join_computed(id, &texts, &current)
    }

    pub fn has_base_select_appearance(&self) -> bool {
        self.base_select
    }

    pub fn is_display_none(&self) -> bool {
        self.groups.display().is_none()
    }

    pub fn position(&self) -> keywords::Position {
        *self.groups.position()
    }

    pub(crate) fn asks_anchors(&self) -> bool {
        self.uses.contains(Uses::ANCHORS)
    }

    pub fn is_anchored(&self) -> bool {
        let g = &self.groups;
        self.asks_anchors()
            || g.position_area().area().is_some()
            || !g.position_try_fallbacks().0.is_empty()
            || g.align_self().value == "anchor-center"
            || g.justify_self().value == "anchor-center"
            || g.position_visibility().no_overflow
            || matches!(g.position_anchor(), PositionAnchor::Named(_) | PositionAnchor::Auto)
    }

    pub fn effective_zoom(&self) -> f32 {
        effective_zoom(self.parent_zoom, &self.groups)
    }

    pub fn containment(&self) -> crate::values::effects::ContainFlags {
        use crate::properties::keywords::ContentVisibility;
        let mut flags = self.groups.contain().flags();
        let skipping = *self.groups.content_visibility();
        if skipping != ContentVisibility::Visible {
            (flags.layout, flags.style, flags.paint) = (true, true, true);
        }
        if skipping == ContentVisibility::Hidden {
            (flags.size, flags.inline_size) = (true, false);
        }
        let display = *self.groups.display();
        flags.style &= !matches!(display, crate::values::display::Display::Contents);
        if !display.has_containment() {
            (flags.layout, flags.paint, flags.size, flags.inline_size) = (false, false, false, false);
        }
        flags
    }

    pub fn establishes_fixed_containing_block(&self) -> bool {
        use crate::values::transform::{ComputedPerspective, ComputedRotate, ComputedScale, ComputedTranslate};
        let g = &self.groups;
        let transformed = !g.transform().0.is_empty()
            || !matches!(g.translate(), ComputedTranslate::None)
            || !matches!(g.rotate(), ComputedRotate::None)
            || !matches!(g.scale(), ComputedScale::None)
            || !matches!(g.perspective(), ComputedPerspective::None)
            || !matches!(g.offset_path(), crate::values::shape::ClipPathOf::None)
            || *g.transform_style() == crate::properties::keywords::TransformStyle::Preserve3d;
        let containment = self.containment();
        let contained = containment.layout || containment.paint;
        transformed
            || self.animates.fixed_containing_block
            || will_change_claims(g.will_change(), self.is_root).0
            || contained
            || (!self.is_root && (self.animates.filters || !g.filter().0.is_empty() || !g.backdrop_filter().0.is_empty()))
    }

    pub fn establishes_absolute_containing_block(&self) -> bool {
        will_change_claims(self.groups.will_change(), self.is_root).1
    }
}

fn is_filter(id: LonghandId) -> bool {
    matches!(id, LonghandId::Filter | LonghandId::BackdropFilter)
}

fn holds_fixed(id: LonghandId) -> bool {
    matches!(
        id,
        LonghandId::Transform
            | LonghandId::Translate
            | LonghandId::Rotate
            | LonghandId::Scale
            | LonghandId::Perspective
            | LonghandId::TransformStyle
            | LonghandId::OffsetPath
            | LonghandId::Contain
            | LonghandId::ContentVisibility
            | LonghandId::ContainerType
    )
}

fn will_change_claims(will_change: &crate::values::ui::WillChange, is_root: bool) -> (bool, bool) {
    let crate::values::ui::WillChange::Features(names) = will_change else {
        return (false, false);
    };
    let mut fixed = false;
    let mut absolute = false;
    let mut note = |id: LonghandId| {
        fixed |= holds_fixed(id) || (!is_root && is_filter(id));
        absolute |= id == LonghandId::Position;
    };
    for name in names {
        match PropertyId::parse(name) {
            Some(PropertyId::Longhand(id)) => note(id),
            Some(PropertyId::Shorthand(id)) => id.longhands().iter().copied().for_each(&mut note),
            _ => {}
        }
    }
    (fixed, absolute)
}

fn initial_declarations() -> &'static [Option<crate::properties::Declaration>] {
    static PARSED: std::sync::LazyLock<Vec<Option<crate::properties::Declaration>>> = std::sync::LazyLock::new(|| {
        LonghandId::ALL
            .iter()
            .map(|&id| {
                let mut parser = cssparser::Parser::new(id.initial_css());
                parser.parse_entirely(|p| parse_longhand_value(id, p)).ok()
            })
            .collect()
    });
    &PARSED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_values_parsed_once_compute_like_a_fresh_parse() {
        for device in [Device::default(), Device { dark: true, width: 1280.0, ..Device::default() }] {
            let cx = root_context(&device);
            let mut fresh = |id: LonghandId| {
                let mut parser = cssparser::Parser::new(id.initial_css());
                parser.parse_entirely(|p| parse_longhand_value(id, p)).ok()
            };
            let groups = build_initial(&mut fresh, &cx).expect("every initial value parses");
            let cached = ComputedStyle::initial(&device).expect("cached initial values");
            assert!(cached.groups == groups, "{device:?}");
        }
        assert_eq!(initial_declarations().len(), LonghandId::COUNT);
        assert!(initial_declarations().iter().all(Option::is_some));
    }

    fn value(map: &CustomMap, name: &str) -> Option<String> {
        map.get(&Name::new(name)).cloned().flatten().map(|v| v.to_string())
    }

    #[test]
    fn layers_shadow_and_remove_parent_entries() {
        let root: CustomMap = [(Name::new("--a"), Some(Arc::from("1"))), (Name::new("--b"), Some(Arc::from("2")))].into_iter().collect();
        let root = Arc::new(root);
        let mut child = CustomMap::over(&root);
        child.insert(Name::new("--a"), Some(Arc::from("1")));
        assert!(child.adds_nothing_to(&root));
        child.insert(Name::new("--a"), Some(Arc::from("3")));
        assert_eq!(child.remove(&Name::new("--b")), Some(Some(Arc::from("2"))));
        assert_eq!(child.remove(&Name::new("--missing")), None);
        child.insert(Name::new("--c"), None);
        assert_eq!(value(&child, "--a").as_deref(), Some("3"));
        assert!(!child.contains_key(&Name::new("--b")));
        assert!(child.contains_key(&Name::new("--c")));
        assert_eq!(value(&root, "--b").as_deref(), Some("2"));
        let flat: CustomMap = child.to_map().into_iter().collect();
        assert_eq!(flat, child);
        assert_ne!(*root, child);
        child.insert(Name::new("--b"), Some(Arc::from("2")));
        child.insert(Name::new("--a"), Some(Arc::from("1")));
        assert_eq!(child.remove(&Name::new("--c")), Some(None));
        assert!(child.adds_nothing_to(&root));
        assert_eq!(*root, child);
    }

    #[test]
    fn a_flattened_layer_emptied_by_removals_is_not_its_parent() {
        let mut map = Arc::new(CustomMap::new());
        for depth in 0..=crate::limits::CUSTOM_LAYERS {
            let mut next = CustomMap::over(&map);
            next.insert(Name::new("--a"), Some(Arc::from(depth.to_string().as_str())));
            map = Arc::new(next);
        }
        let mut last = CustomMap::over(&map);
        assert_eq!(last.remove(&Name::new("--a")).flatten().as_deref(), Some(crate::limits::CUSTOM_LAYERS.to_string().as_str()));
        assert!(last.parent.is_none(), "the removal flattened the chain");
        assert!(!last.adds_nothing_to(&map));
        assert!(last.is_empty());
        assert_ne!(last, *map);
        let empty = Arc::new(CustomMap::new());
        assert!(CustomMap::over(&empty).adds_nothing_to(&empty));
    }

    #[test]
    fn deep_chains_stay_shallow() {
        let mut map = Arc::new(CustomMap::new());
        for depth in 0..10_000 {
            let mut next = CustomMap::over(&map);
            next.insert(Name::new(&format!("--d{}", depth % 50)), Some(Arc::from(depth.to_string().as_str())));
            if depth % 7 == 0 {
                next.remove(&Name::new("--d3"));
            }
            assert!(next.depth <= crate::limits::CUSTOM_LAYERS + 1);
            map = Arc::new(next);
        }
        assert_eq!(value(&map, "--d49").as_deref(), Some("9999"));
        assert_eq!(value(&map, "--d0").as_deref(), Some("9950"));
        assert!(!map.contains_key(&Name::new("--d3")));
        assert_eq!(map.to_map().len(), 49);
    }
}
