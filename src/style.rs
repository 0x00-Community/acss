use std::collections::BTreeMap;
use std::sync::Arc;

use crate::properties::custom::Name;
use crate::properties::{Groups, LonghandId, PropertyId, ShorthandId, WritingAxes, build_initial, keywords, parse_longhand_value, write_computed};
use crate::values::font::{MEDIUM, NORMAL_LINE_HEIGHT};
use crate::values::{AbsoluteColor, Context, Device, ResolveContext, Uses};

pub type CustomMap = BTreeMap<Name, Arc<str>>;

#[derive(Clone, PartialEq, Debug)]
pub struct ComputedStyle {
    pub groups: Groups,
    pub custom: Arc<CustomMap>,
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
        dark: device.dark,
        parent_color: AbsoluteColor::BLACK,
        font: Default::default(),
        uses: Default::default(),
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
        Some(ComputedStyle { groups, custom: Arc::new(CustomMap::new()), axes, uses: Uses::default() })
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

    pub fn longhand_css(&self, id: LonghandId) -> String {
        let physical = self.axes.to_physical(id);
        let cx = ResolveContext { color: self.color(), font_size: self.font_size() };
        let mut out = String::new();
        write_computed(&self.groups, physical, &cx, &mut out);
        out
    }

    pub fn value(&self, name: &str) -> Option<String> {
        match PropertyId::parse(name)? {
            PropertyId::Longhand(id) => Some(self.longhand_css(id)),
            PropertyId::Custom(n) => Some(self.custom.get(&n).map(|v| v.to_string()).unwrap_or_default()),
            PropertyId::Shorthand(s) => Some(self.shorthand_css(s)),
        }
    }

    fn shorthand_css(&self, id: ShorthandId) -> String {
        let texts: Vec<String> = id.longhands().iter().map(|l| self.longhand_css(*l)).collect();
        crate::properties::shorthand::join(id.form(), &texts)
    }

    pub fn is_display_none(&self) -> bool {
        self.groups.display().is_none()
    }

    pub fn position(&self) -> keywords::Position {
        *self.groups.position()
    }
}
