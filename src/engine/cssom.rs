use std::sync::Arc;

use super::{Engine, SheetRules, parse_mode};
use crate::cssom::{CssRuleInfo, CssomError};
use crate::stylesheets::cssom::{
    ListKind, ListMut, ListRef, insert_context, node_css_text, resolve, resolve_list, resolve_list_mut, rule_info, sheet_css_text,
};
use crate::stylesheets::keyframes::{KeyframesRule, parse_keyframe};
use crate::stylesheets::{InsertError, Rule, SourceChange, add_stats, parse_margin_rule, parse_rule_for_insert, starts_with_at_rule};
use crate::stylist::{RuleSet, SheetId};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Placement {
    Import,
    Namespace,
    LayerStatement,
    Other,
}

fn placement(rule: &Rule) -> Placement {
    match rule {
        Rule::Import(_) => Placement::Import,
        Rule::Namespace { .. } => Placement::Namespace,
        Rule::LayerStatement(_) => Placement::LayerStatement,
        _ => Placement::Other,
    }
}

fn check_top_level_insert(rules: &[Rule], index: usize, new: &Rule) -> Result<(), CssomError> {
    let (before, after) = rules.split_at(index.min(rules.len()));
    let kinds = |list: &[Rule]| list.iter().map(placement).collect::<Vec<_>>();
    let (before, after) = (kinds(before), kinds(after));
    match placement(new) {
        Placement::Import => {
            if before.iter().any(|k| !matches!(k, Placement::Import | Placement::LayerStatement)) {
                return Err(CssomError::HierarchyRequest);
            }
        }
        Placement::Namespace => {
            if before.iter().any(|k| !matches!(k, Placement::Import | Placement::Namespace)) || after.contains(&Placement::Import) {
                return Err(CssomError::HierarchyRequest);
            }
            if after.iter().any(|k| !matches!(k, Placement::Import | Placement::Namespace)) {
                return Err(CssomError::InvalidState);
            }
        }
        Placement::LayerStatement | Placement::Other => {
            let only_layers_after = matches!(placement(new), Placement::LayerStatement) && !after.contains(&Placement::Namespace);
            if !only_layers_after && after.iter().any(|k| matches!(k, Placement::Import | Placement::Namespace)) {
                return Err(CssomError::HierarchyRequest);
            }
        }
    }
    Ok(())
}

fn top_index(path: &[usize], index: usize) -> usize {
    path.first().copied().unwrap_or(index)
}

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

    fn edited_rule_targets(&self, sheet: SheetId, rule: &Rule) -> Option<crate::stylist::Targets> {
        self.stylist.rules_targets(sheet, &self.device, RuleSet::These(std::slice::from_ref(rule)))
    }

    fn after_edit(&mut self, sheet: SheetId, path: &[usize], index: usize, change: SourceChange, appended_from: Option<usize>) {
        if let Some(s) = self.stylist.sheet_mut(sheet) {
            s.mark_edited(top_index(path, index), if path.is_empty() { change } else { SourceChange::Changed });
        }
        self.stylist.rules_edited(sheet, appended_from);
    }

    pub fn insert_rule(&mut self, sheet: SheetId, path: &[usize], text: &str, index: usize) -> Result<usize, CssomError> {
        let origin = self.stylist.sheet_origin(sheet).ok_or(CssomError::NotFound)?;
        let bytes = self.stylist.sheet_bytes(sheet).ok_or(CssomError::NotFound)?.saturating_add(text.len());
        if !self.stylist.fits(bytes, Some(sheet)) {
            return Err(CssomError::Limit);
        }
        let current = self.stylist.sheet(sheet).ok_or(CssomError::NotFound)?;
        let (ctx, kind) = insert_context(current, path).ok_or(CssomError::NotFound)?;
        let len = resolve_list(current, path).ok_or(CssomError::NotFound)?.len();
        let mode = parse_mode(origin);
        if kind == ListKind::Keyframes {
            let block = parse_keyframe(text, mode, &ctx.namespaces).ok_or(CssomError::Syntax)?;
            let Some(ListRef::Keyframes(rule)) = resolve_list(current, path) else { return Err(CssomError::NotFound) };
            let frames = rule.blocks.iter().map(|b| b.offsets.len()).sum::<usize>().saturating_add(block.offsets.len());
            if frames > crate::limits::KEYFRAMES {
                return Err(CssomError::Limit);
            }
            let mut blocks = rule.blocks.clone();
            blocks.push(block);
            let replaced = Arc::new(KeyframesRule::new(rule.name.clone(), blocks));
            let Some(ListMut::Keyframes(slot)) = self.stylist.sheet_mut(sheet).and_then(|s| resolve_list_mut(s, path)) else {
                return Err(CssomError::NotFound);
            };
            *slot = replaced;
            self.stylist.set_sheet_bytes(sheet, bytes);
            self.after_edit(sheet, path, len, SourceChange::Changed, None);
            self.dirty = true;
            return Ok(len);
        }
        if index > len {
            return Err(CssomError::IndexSize);
        }
        let new = match kind {
            ListKind::Page => parse_margin_rule(text).ok_or(CssomError::Syntax)?,
            _ => {
                if !ctx.top_level && starts_with_at_rule(text, &["import", "namespace"]) {
                    return Err(CssomError::HierarchyRequest);
                }
                let (rule, namespaces, stats) = parse_rule_for_insert(text, &ctx, &mut self.atoms, mode).map_err(|e| match e {
                    InsertError::Syntax => CssomError::Syntax,
                    InsertError::Limit => CssomError::Limit,
                })?;
                let current = self.stylist.sheet(sheet).ok_or(CssomError::NotFound)?;
                if kind == ListKind::TopLevel {
                    check_top_level_insert(&current.rules, index, &rule)?;
                }
                if let Some(s) = self.stylist.sheet_mut(sheet) {
                    add_stats(&mut s.stats, stats);
                    if let Some(namespaces) = namespaces {
                        s.namespaces = namespaces;
                    }
                }
                rule
            }
        };
        let Some(ListMut::Rules(rules)) = self.stylist.sheet_mut(sheet).and_then(|s| resolve_list_mut(s, path)) else {
            return Err(CssomError::NotFound);
        };
        rules.insert(index, new);
        self.stylist.set_sheet_bytes(sheet, bytes);
        let appended = (path.is_empty() && index == len).then_some(index);
        self.after_edit(sheet, path, index, SourceChange::Inserted, appended);
        let mut full = path.to_vec();
        full.push(index);
        let targets = match self.stylist.sheet(sheet).and_then(|s| crate::stylesheets::cssom::resolve(s, &full)) {
            Some(crate::stylesheets::cssom::NodeRef::Rule(rule)) => self.edited_rule_targets(sheet, rule),
            _ => None,
        };
        self.invalidate_targets(targets, SheetRules::New);
        Ok(index)
    }

    pub fn delete_rule(&mut self, sheet: SheetId, path: &[usize], index: usize) -> Result<(), CssomError> {
        let current = self.stylist.sheet(sheet).ok_or(CssomError::NotFound)?;
        let (_, kind) = insert_context(current, path).ok_or(CssomError::NotFound)?;
        let list = resolve_list(current, path).ok_or(CssomError::NotFound)?;
        if index >= list.len() {
            return Err(CssomError::IndexSize);
        }
        if let ListRef::Rules(rules) = list
            && kind == ListKind::TopLevel
            && matches!(rules.get(index), Some(Rule::Namespace { .. }))
            && rules.iter().any(|r| !matches!(r, Rule::Import(_) | Rule::Namespace { .. }))
        {
            return Err(CssomError::InvalidState);
        }
        match self.stylist.sheet_mut(sheet).and_then(|s| resolve_list_mut(s, path)) {
            Some(ListMut::Keyframes(slot)) => {
                let mut blocks = slot.blocks.clone();
                if index < blocks.len() {
                    blocks.remove(index);
                }
                *slot = Arc::new(KeyframesRule::new(slot.name.clone(), blocks));
                self.after_edit(sheet, path, index, SourceChange::Changed, None);
                self.dirty = true;
            }
            Some(ListMut::Rules(rules)) if index < rules.len() => {
                let removed = rules.remove(index);
                let targets = self.edited_rule_targets(sheet, &removed);
                self.after_edit(sheet, path, index, SourceChange::Removed, None);
                if let (Rule::Namespace { .. }, Some(s)) = (&removed, self.stylist.sheet_mut(sheet)) {
                    s.namespaces = namespaces_of(&s.rules, &mut self.atoms);
                }
                self.invalidate_targets(targets, SheetRules::Old);
            }
            _ => return Err(CssomError::NotFound),
        }
        Ok(())
    }
}

fn namespaces_of(rules: &[Rule], atoms: &mut crate::atom::Atoms) -> Arc<crate::selectors::Namespaces> {
    let mut namespaces = crate::selectors::Namespaces::default();
    for rule in rules {
        if let Rule::Namespace { prefix, url } = rule {
            let entry = (atoms.intern(url), url.clone());
            match prefix {
                Some(p) => {
                    namespaces.prefixes.insert(p.clone(), entry);
                }
                None => namespaces.default = Some(entry),
            }
        }
    }
    Arc::new(namespaces)
}
