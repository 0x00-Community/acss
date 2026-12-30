use crate::engine::Host;
use crate::properties::{LogicalSide, PhysicalSide, WritingAxes};
use crate::tree::NodeId;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Edges {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ScrollState {
    pub scrollable: Edges,
    pub scrolled: Edges,
    pub stuck: Edges,
    pub snapped: [bool; 2],
}

impl Edges {
    fn holds(self, asked: Option<&str>, axes: WritingAxes) -> Option<bool> {
        let any = self.top || self.right || self.bottom || self.left;
        let side = |side| match axes.physical(side) {
            PhysicalSide::Top => self.top,
            PhysicalSide::Right => self.right,
            PhysicalSide::Bottom => self.bottom,
            PhysicalSide::Left => self.left,
            _ => false,
        };
        let (x, y) = (self.left || self.right, self.top || self.bottom);
        Some(match asked {
            None => any,
            Some("none") => !any,
            Some("top") => self.top,
            Some("right") => self.right,
            Some("bottom") => self.bottom,
            Some("left") => self.left,
            Some("block-start") => side(LogicalSide::BlockStart),
            Some("block-end") => side(LogicalSide::BlockEnd),
            Some("inline-start") => side(LogicalSide::InlineStart),
            Some("inline-end") => side(LogicalSide::InlineEnd),
            Some("x") => x,
            Some("y") => y,
            Some("inline") => {
                if axes.vertical {
                    y
                } else {
                    x
                }
            }
            Some("block") => {
                if axes.vertical {
                    x
                } else {
                    y
                }
            }
            Some(_) => return None,
        })
    }
}

impl ScrollState {
    pub(crate) fn answer(&self, feature: &str, asked: Option<&str>, axes: WritingAxes) -> Option<bool> {
        let [x, y] = self.snapped;
        match feature {
            "scrollable" => self.scrollable.holds(asked, axes),
            "scrolled" => self.scrolled.holds(asked, axes),
            "stuck" => self.stuck.holds(asked, axes),
            "snapped" => Some(match asked {
                None => x || y,
                Some("none") => !(x || y),
                Some("both") => x && y,
                Some("x") => x,
                Some("y") => y,
                Some("inline") => {
                    if axes.vertical {
                        y
                    } else {
                        x
                    }
                }
                Some("block") => {
                    if axes.vertical {
                        x
                    } else {
                        y
                    }
                }
                Some(_) => return None,
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Asked {
    pub size: Option<Option<(f32, f32)>>,
    pub scroll: Option<ScrollState>,
    pub counted: bool,
}

impl Asked {
    pub fn size(size: Option<(f32, f32)>) -> Asked {
        Asked { size: Some(size), ..Default::default() }
    }

    pub fn merge(&mut self, other: Asked) {
        self.size = other.size.or(self.size);
        self.scroll = other.scroll.or(self.scroll);
        self.counted |= other.counted;
    }

    pub fn again(&self, host: &impl Host, node: NodeId) -> Asked {
        Asked { size: self.size.map(|_| host.container_size(node)), scroll: self.scroll.map(|_| host.scroll_state(node)), counted: self.counted }
    }
}
