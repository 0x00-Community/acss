use std::collections::BTreeMap;
use std::sync::Arc;

use crate::properties::custom::Name;
use crate::properties::registry::Registry;
use crate::properties::{Groups, LonghandId, PropertyId, ShorthandId, WritingAxes, build_initial, keywords, parse_longhand_value, write_computed};
use crate::values::font::{MEDIUM, NORMAL_LINE_HEIGHT};
use crate::values::{AbsoluteColor, Context, Device, ResolveContext, Uses};

pub type CustomMap = BTreeMap<Name, Option<Arc<str>>>;

pub fn custom_lookup(inherited: &CustomMap, own: Option<&CustomMap>, registry: Option<&Registry>, name: &Name) -> Option<Arc<str>> {
    let registration = registry.and_then(|r| r.get(name));
    let found = match registration {
        Some(r) if !r.inherits => own.and_then(|m| m.get(name)),
        _ => inherited.get(name),
    };
    match found {
        Some(slot) => slot.clone(),
        None => registration.and_then(|r| r.initial.clone()),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ComputedStyle {
    pub groups: Groups,
    pub custom: Arc<CustomMap>,
    pub custom_own: Option<Arc<CustomMap>>,
    pub custom_taint: Option<Arc<crate::properties::substitute::Taint>>,
    pub registry: Option<Arc<Registry>>,
    pub axes: WritingAxes,
    pub uses: Uses,
}

pub(crate) fn root_context(device: &Device) -> Context<'_> {
    Context {
        device,
        font_size: MEDIUM,
        parent_font_size: MEDIUM,
        root_font_size: MEDIUM,
        line_height: MEDIUM * NORMAL_LINE_HEIGHT,
        parent_line_height: MEDIUM * NORMAL_LINE_HEIGHT,
        root_line_height: MEDIUM * NORMAL_LINE_HEIGHT,
        for_font_size: false,
        for_line_height: false,
        dark: crate::values::ColorScheme::Normal.is_dark(device.dark),
        parent_color: AbsoluteColor::BLACK,
        font: Default::default(),
        uses: Default::default(),
        base: std::cell::Cell::new(None),
        metrics: None,
        siblings: None,
    }
}

impl ComputedStyle {
    pub fn initial(device: &Device) -> Option<ComputedStyle> {
        let cx = root_context(device);
        let mut values = |id: LonghandId| {
            let mut parser = cssparser::Parser::new(id.initial_css());
            parser.parse_entirely(|p| parse_longhand_value(id, p)).ok()
        };
        let groups = build_initial(&mut values, &cx)?;
        let axes = WritingAxes::new(*groups.writing_mode(), *groups.direction());
        Some(ComputedStyle { groups, custom: Arc::new(CustomMap::new()), custom_own: None, custom_taint: None, registry: None, axes, uses: Uses::default() })
    }

    pub fn custom_value(&self, name: &Name) -> Option<Arc<str>> {
        custom_lookup(&self.custom, self.custom_own.as_deref(), self.registry.as_deref(), name)
    }

    pub fn font_size(&self) -> f32 {
        self.groups.font_size().px
    }

    pub fn line_height_px(&self) -> f32 {
        self.groups.line_height().px(self.font_size())
    }

    pub fn color(&self) -> &AbsoluteColor {
        self.groups.color()
    }

    pub fn writing_axes(&self) -> WritingAxes {
        WritingAxes::new(*self.groups.writing_mode(), *self.groups.direction())
    }

    fn line_is_absent(&self, physical: LonghandId) -> bool {
        use crate::properties::keywords::{BorderStyle, OutlineStyle};
        let hidden = |s: &BorderStyle| matches!(s, BorderStyle::None | BorderStyle::Hidden);
        match physical {
            LonghandId::BorderTopWidth => hidden(self.groups.border_top_style()),
            LonghandId::BorderRightWidth => hidden(self.groups.border_right_style()),
            LonghandId::BorderBottomWidth => hidden(self.groups.border_bottom_style()),
            LonghandId::BorderLeftWidth => hidden(self.groups.border_left_style()),
            LonghandId::OutlineWidth => *self.groups.outline_style() == OutlineStyle::None,
            _ => false,
        }
    }

    pub fn longhand_css(&self, id: LonghandId) -> String {
        let physical = self.axes.to_physical(id);
        if self.line_is_absent(physical) {
            return "0px".to_owned();
        }
        let cx = ResolveContext { color: self.color(), font_size: self.font_size() };
        let mut out = String::new();
        write_computed(&self.groups, physical, &cx, &mut out);
        out
    }

    pub fn value(&self, name: &str) -> Option<String> {
        match PropertyId::parse(name)? {
            PropertyId::Longhand(id) => Some(self.longhand_css(id)),
            PropertyId::Custom(n) => Some(self.custom_value(&n).map(|v| v.to_string()).unwrap_or_default()),
            PropertyId::Shorthand(s) => Some(self.shorthand_css(s)),
        }
    }

    fn shorthand_css(&self, id: ShorthandId) -> String {
        let texts: Vec<String> = id.longhands().iter().map(|l| self.longhand_css(*l)).collect();
        if id.form() == crate::properties::Form::TextDecoration {
            let current = crate::values::ToCss::css(self.color());
            return crate::properties::decoration::join_text_decoration(&texts, Some(&current));
        }
        if id.form() == crate::properties::Form::Animation {
            return crate::properties::animation::join_animation(&texts, true);
        }
        crate::properties::shorthand::join(id, &texts)
    }

    pub fn is_display_none(&self) -> bool {
        self.groups.display().is_none()
    }

    pub fn position(&self) -> keywords::Position {
        *self.groups.position()
    }
}
