use super::Engine;
use crate::cssom::CssRuleInfo;
use crate::stylesheets::cssom::{ListRef, node_css_text, resolve, resolve_list, rule_info, sheet_css_text};
use crate::stylist::SheetId;

impl Engine {
    pub fn sheet_css_text(&self, sheet: SheetId) -> Option<String> {
        self.stylist.sheet(sheet).map(sheet_css_text)
    }

    pub fn rule_count(&self, sheet: SheetId, path: &[usize]) -> Option<usize> {
        resolve_list(self.stylist.sheet(sheet)?, path).map(|list| list.len())
    }

    pub fn rule_info(&self, sheet: SheetId, path: &[usize]) -> Option<CssRuleInfo> {
        resolve(self.stylist.sheet(sheet)?, path).map(|node| rule_info(&node))
    }

    pub fn rule_css_text(&self, sheet: SheetId, path: &[usize]) -> Option<String> {
        resolve(self.stylist.sheet(sheet)?, path).map(|node| node_css_text(&node))
    }

    pub fn keyframes_find_rule(&self, sheet: SheetId, path: &[usize], key: &str) -> Option<usize> {
        let ListRef::Keyframes(rule) = resolve_list(self.stylist.sheet(sheet)?, path)? else { return None };
        let offsets = crate::stylesheets::keyframes::parse_key_text(key)?;
        rule.blocks.iter().rposition(|b| *b.offsets == *offsets)
    }
}
