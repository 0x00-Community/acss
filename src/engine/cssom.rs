use std::sync::Arc;

use super::{Engine, SheetRules};
use crate::cssom::{CssRuleInfo, CssomError, ImportRequest};
use crate::properties::block::{parse_position_try, position_try_accepts};
use crate::properties::{Animation, DeclarationBlock};
use crate::stylesheets::Renest;
use crate::stylesheets::cssom::{
    ListKind, ListMut, ListRef, NodeRef, insert_context, keyframe_block_css, keyframe_css, node_css_text, owner_mut, resolve, resolve_list, resolve_list_mut,
    resolve_rule_mut, rule_css_text, rule_info, rule_summary, sheet_css_text,
};
use crate::stylesheets::font_face::{self, FontFaceRule};
use crate::stylesheets::function::{FunctionDeclarations, parse_declarations};
use crate::stylesheets::keyframes::{KeyframeBlock, KeyframesRule, parse_keyframe, parse_keyframe_declarations};
use crate::stylesheets::media::MediaList;
use crate::stylesheets::{
    Descriptor, DescriptorBody, Descriptors, FontFaceBody, ImportState, ImportedSheet, InsertError, OtherKind, Rule, SourceChange, Stylesheet, add_stats,
    descriptor_name, descriptor_value, imported_bytes, page, parse_descriptors, parse_margin_rule, parse_rule_for_insert, parse_selector_in,
    starts_with_at_rule,
};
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

    pub fn rule_summary(&self, sheet: SheetId, path: &[usize]) -> Option<CssRuleInfo> {
        resolve(self.stylist.sheet(sheet)?, path).map(|node| rule_summary(&node))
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

    fn keyframes_edited<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        let names: crate::hash::FastSet<Box<str>> = names.into_iter().map(Box::from).collect();
        self.restyle_keyframes_users(&names);
    }

    fn after_edit(&mut self, sheet: SheetId, path: &[usize], index: usize, change: SourceChange, appended_from: Option<usize>) {
        if let Some(s) = self.stylist.sheet_mut(sheet) {
            s.mark_edited(top_index(path, index), if path.is_empty() { change } else { SourceChange::Changed });
        }
        self.stylist.rules_edited(sheet, appended_from);
    }

    pub fn insert_rule(&mut self, sheet: SheetId, path: &[usize], text: &str, index: usize) -> Result<usize, CssomError> {
        let origin = self.stylist.sheet_origin(sheet).ok_or(CssomError::NotFound)?;
        let held = self.stylist.sheet_bytes(sheet).ok_or(CssomError::NotFound)?;
        if !self.stylist.fits(held.saturating_add(text.len()), Some(sheet)) {
            return Err(CssomError::Limit);
        }
        let current = self.stylist.sheet(sheet).ok_or(CssomError::NotFound)?;
        let (ctx, kind) = insert_context(current, path).ok_or(CssomError::NotFound)?;
        let len = resolve_list(current, path).ok_or(CssomError::NotFound)?.len();
        let mode = self.parse_mode(origin);
        if kind == ListKind::Keyframes {
            let block = parse_keyframe(text, mode, &ctx.namespaces).ok_or(CssomError::Syntax)?;
            let Some(ListRef::Keyframes(rule)) = resolve_list(current, path) else { return Err(CssomError::NotFound) };
            let frames = rule.blocks.iter().map(|b| b.offsets.len()).sum::<usize>().saturating_add(block.offsets.len());
            if frames > crate::limits::KEYFRAMES {
                return Err(CssomError::Limit);
            }
            let bytes = held.saturating_add(keyframe_css(&block).len());
            if !self.stylist.fits(bytes, Some(sheet)) {
                return Err(CssomError::Limit);
            }
            let mut blocks = rule.blocks.clone();
            blocks.push(block);
            let name = rule.name.clone();
            let replaced = Arc::new(KeyframesRule::new(name.clone(), blocks));
            let Some(ListMut::Keyframes(slot)) = self.stylist.sheet_mut(sheet).and_then(|s| resolve_list_mut(s, path)) else {
                return Err(CssomError::NotFound);
            };
            *slot = replaced;
            self.stylist.set_sheet_bytes(sheet, bytes);
            self.after_edit(sheet, path, len, SourceChange::Changed, None);
            self.keyframes_edited([&*name]);
            return Ok(len);
        }
        if index > len {
            return Err(CssomError::IndexSize);
        }
        let (new, metadata) = match kind {
            ListKind::Page => (parse_margin_rule(text).ok_or(CssomError::Syntax)?, None),
            _ => {
                if !ctx.top_level && starts_with_at_rule(text, &["import", "namespace"]) {
                    return Err(CssomError::HierarchyRequest);
                }
                let (rule, namespaces, stats) = parse_rule_for_insert(text, &ctx, &mut self.atoms, mode).map_err(|e| match e {
                    InsertError::Syntax => CssomError::Syntax,
                    InsertError::Limit => CssomError::Limit,
                })?;
                let current = self.stylist.sheet(sheet).ok_or(CssomError::NotFound)?;
                if kind == ListKind::TopLevel
                    && let Some(ListRef::Rules(list)) = resolve_list(current, path)
                {
                    check_top_level_insert(list, index, &rule)?;
                }
                (rule, Some((stats, namespaces)))
            }
        };
        let bytes = held.saturating_add(rule_bytes(&new));
        if !self.stylist.fits(bytes, Some(sheet)) {
            return Err(CssomError::Limit);
        }
        let Some(ListMut::Rules(rules)) = self.stylist.sheet_mut(sheet).and_then(|s| resolve_list_mut(s, path)) else {
            return Err(CssomError::NotFound);
        };
        rules.insert(index, new);
        if let Some((stats, namespaces)) = metadata
            && let Some(s) = self.stylist.sheet_mut(sheet).and_then(|s| owner_mut(s, path))
        {
            add_stats(&mut s.stats, stats);
            if let Some(namespaces) = namespaces {
                s.namespaces = namespaces;
            }
        }
        self.stylist.set_sheet_bytes(sheet, bytes);
        let appended = (path.is_empty() && index == len).then_some(index);
        self.after_edit(sheet, path, index, SourceChange::Inserted, appended);
        let mut full = path.to_vec();
        full.push(index);
        let targets = match self.stylist.sheet(sheet).and_then(|s| resolve(s, &full)) {
            Some(NodeRef::Rule(rule)) => self.edited_rule_targets(sheet, rule),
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
                let freed = if index < blocks.len() { keyframe_css(&blocks.remove(index)).len() } else { 0 };
                let name = slot.name.clone();
                *slot = Arc::new(KeyframesRule::new(name.clone(), blocks));
                self.release_bytes(sheet, freed);
                self.after_edit(sheet, path, index, SourceChange::Changed, None);
                self.keyframes_edited([&*name]);
            }
            Some(ListMut::Rules(rules)) if index < rules.len() => {
                let removed = rules.remove(index);
                self.release_bytes(sheet, rule_bytes(&removed));
                let targets = self.edited_rule_targets(sheet, &removed);
                self.after_edit(sheet, path, index, SourceChange::Removed, None);
                if let (Rule::Namespace { .. }, Some(s)) = (&removed, self.stylist.sheet_mut(sheet).and_then(|s| owner_mut(s, path))) {
                    s.namespaces = namespaces_of(&s.rules, &mut self.atoms);
                }
                self.invalidate_targets(targets, SheetRules::Old);
            }
            _ => return Err(CssomError::NotFound),
        }
        Ok(())
    }
}

fn rule_bytes(rule: &Rule) -> usize {
    rule_css_text(rule).len().saturating_add(imported_bytes(std::slice::from_ref(rule)))
}

impl Engine {
    fn node_bytes(&self, sheet: SheetId, path: &[usize]) -> usize {
        self.stylist.sheet(sheet).and_then(|s| resolve(s, path)).map(|node| node_css_text(&node).len()).unwrap_or_default()
    }

    fn charged_edit<R>(
        &mut self,
        sheet: SheetId,
        path: &[usize],
        input: usize,
        edit: impl FnOnce(&mut Self) -> Result<R, CssomError>,
    ) -> Result<R, CssomError> {
        let held = self.stylist.sheet_bytes(sheet).ok_or(CssomError::NotFound)?;
        if !self.stylist.fits(held.saturating_add(input), Some(sheet)) {
            return Err(CssomError::Limit);
        }
        let before = self.node_bytes(sheet, path);
        let result = edit(self)?;
        let after = self.node_bytes(sheet, path);
        let held = self.stylist.sheet_bytes(sheet).unwrap_or_default();
        self.stylist.set_sheet_bytes(sheet, held.saturating_sub(before).saturating_add(after));
        Ok(result)
    }

    fn release_bytes(&mut self, sheet: SheetId, freed: usize) {
        let held = self.stylist.sheet_bytes(sheet).unwrap_or_default();
        self.stylist.set_sheet_bytes(sheet, held.saturating_sub(freed));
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum DescriptorRules {
    Page,
    FontFace,
    Any,
}

enum StyleView {
    Block(DeclarationBlock),
    Descriptors(Descriptors),
    Page(Descriptors),
    Function(Arc<FunctionDeclarations>),
}

impl StyleView {
    fn css_text(&self) -> String {
        match self {
            StyleView::Block(b) => b.css_text(),
            StyleView::Descriptors(d) => d.css_text(),
            StyleView::Page(d) => page::css_text(d),
            StyleView::Function(d) => d.css_text(),
        }
    }

    fn names(&self) -> Vec<String> {
        match self {
            StyleView::Block(b) => (0..b.len()).filter_map(|i| b.item(i)).collect(),
            StyleView::Descriptors(d) | StyleView::Page(d) => d.0.iter().map(|d| d.name.to_string()).collect(),
            StyleView::Function(d) => d.names(),
        }
    }

    fn get(&self, property: &str) -> (String, bool) {
        match self {
            StyleView::Block(b) => (b.property_value(property), b.property_priority(property) == "important"),
            StyleView::Descriptors(d) => d.get(property).map(|d| (d.value.to_string(), d.important)).unwrap_or_default(),
            StyleView::Page(d) => page::value(d, property),
            StyleView::Function(d) => (d.get(property).unwrap_or_default(), false),
        }
    }
}

fn style_view(node: &NodeRef) -> Option<StyleView> {
    Some(match node {
        NodeRef::Keyframe(block) => StyleView::Block(keyframe_block_css(block)),
        NodeRef::Rule(rule) => match rule {
            Rule::Style(style) => StyleView::Block((*style.block).clone()),
            Rule::PositionTry { block, .. } => StyleView::Block((**block).clone()),
            Rule::FontFace(face) => StyleView::Descriptors(face.descriptors.clone()),
            Rule::FunctionDeclarations(declarations) => StyleView::Function(declarations.clone()),
            Rule::Margin { descriptors, .. } => StyleView::Descriptors(descriptors.clone()),
            Rule::Other(other) if other.kind == OtherKind::Page => StyleView::Page(other.descriptors.clone()),
            _ => return None,
        },
    })
}

enum StyleEdit<'a> {
    Set(&'a str, &'a str, bool),
    Remove(&'a str),
    Text(&'a str),
}

enum Touched {
    Nothing,
    Rule,
    Keyframes(Box<str>),
    Function,
    Elsewhere,
}

fn edit_block(block: &mut Arc<DeclarationBlock>, edit: &StyleEdit, mode: crate::properties::ParseMode) -> bool {
    let mut next = (**block).clone();
    let changed = match edit {
        StyleEdit::Set(name, value, important) => next.set_property_in(name, value, if *important { "important" } else { "" }, mode.for_edit()),
        StyleEdit::Remove(name) => {
            let before = next.len();
            next.remove_property(name);
            next.len() != before
        }
        StyleEdit::Text(text) => {
            let parsed = DeclarationBlock::parse_in(text, mode);
            let changed = parsed != next;
            next = parsed;
            changed
        }
    };
    if changed {
        *block = Arc::new(next);
    }
    changed
}

fn edit_position_try(block: &mut Arc<DeclarationBlock>, edit: &StyleEdit, mode: crate::properties::ParseMode) -> bool {
    match edit {
        StyleEdit::Set(name, value, important) => {
            let mut probe = DeclarationBlock::default();
            let accepted = probe.set_property_in(name, value, "", mode.for_edit()) && probe.entries().iter().all(|e| position_try_accepts(&e.decl, *important));
            accepted && edit_block(block, edit, mode)
        }
        StyleEdit::Remove(_) => edit_block(block, edit, mode),
        StyleEdit::Text(text) => {
            let parsed = parse_position_try(&mut cssparser::Parser::new(text), mode);
            let changed = parsed != **block;
            *block = Arc::new(parsed);
            changed
        }
    }
}

fn remove_descriptor(descriptors: &mut Descriptors, name: &str, rules: DescriptorRules) -> bool {
    match rules {
        DescriptorRules::Page => page::remove(descriptors, name),
        DescriptorRules::FontFace => descriptors.remove(font_face::canonical_name(name).unwrap_or_default()).is_some(),
        DescriptorRules::Any => descriptors.remove(name).is_some(),
    }
}

fn edit_descriptors(descriptors: &mut Descriptors, edit: &StyleEdit, rules: DescriptorRules) -> bool {
    match edit {
        StyleEdit::Set(name, value, important) => {
            let name = descriptor_name(name);
            if value.is_empty() {
                return remove_descriptor(descriptors, &name, rules);
            }
            let Some((value, written_important)) = descriptor_value(value) else { return false };
            if written_important {
                return false;
            }
            let (name, value) = match rules {
                DescriptorRules::Page => return page::set(descriptors, &name, &value, *important),
                DescriptorRules::FontFace => match font_face::normalize(&name, &value) {
                    Some((name, value)) if !*important => (Box::from(name), Box::from(value)),
                    _ => return false,
                },
                _ => (name, value),
            };
            descriptors.set(Descriptor { name, value, important: *important })
        }
        StyleEdit::Remove(name) => remove_descriptor(descriptors, name, rules),
        StyleEdit::Text(text) => {
            let body = match rules {
                DescriptorRules::Page => DescriptorBody::Page,
                DescriptorRules::FontFace => DescriptorBody::FontFace,
                DescriptorRules::Any => DescriptorBody::Plain,
            };
            let parsed = parse_descriptors(text, body);
            let changed = parsed != *descriptors;
            *descriptors = parsed;
            changed
        }
    }
}

fn edit_function(declarations: &mut Arc<FunctionDeclarations>, edit: &StyleEdit, namespaces: &Arc<crate::selectors::Namespaces>) -> bool {
    let mut next = (**declarations).clone();
    let changed = match edit {
        StyleEdit::Set(_, _, true) => false,
        StyleEdit::Set(name, value, false) => next.set(name, value, namespaces),
        StyleEdit::Remove(name) => next.remove(name),
        StyleEdit::Text(text) => {
            let parsed = parse_declarations(text, namespaces);
            let changed = parsed != next;
            next = parsed;
            changed
        }
    };
    if changed {
        *declarations = Arc::new(next);
    }
    changed
}

fn edit_keyframe(block: &mut KeyframeBlock, edit: &StyleEdit, mode: crate::properties::ParseMode, namespaces: &Arc<crate::selectors::Namespaces>) -> bool {
    let timing = |name: &str| name.eq_ignore_ascii_case("animation-timing-function");
    let composition = |name: &str| name.eq_ignore_ascii_case("animation-composition");
    match edit {
        StyleEdit::Set(_, _, true) => false,
        StyleEdit::Set(name, value, false) if timing(name) || composition(name) => {
            let (_, t, c) = parse_keyframe_declarations(&format!("{name}: {}", crate::properties::custom::trim_css(value)), mode, namespaces);
            let before = (block.timing.clone(), block.composition);
            if timing(name) && t.is_some() {
                block.timing = t;
            }
            if composition(name) && c.is_some() {
                block.composition = c;
            }
            before != (block.timing.clone(), block.composition)
        }
        StyleEdit::Set(name, value, false) => {
            let mut probe = DeclarationBlock::default();
            if !probe.set_property_in(name, value, "", mode.for_edit())
                || probe.entries().iter().any(|e| e.decl.longhand().is_some_and(|l| l.animation() == Animation::None))
            {
                return false;
            }
            edit_block(&mut block.block, edit, mode)
        }
        StyleEdit::Remove(name) if timing(name) => block.timing.take().is_some(),
        StyleEdit::Remove(name) if composition(name) => block.composition.take().is_some(),
        StyleEdit::Remove(_) => edit_block(&mut block.block, edit, mode),
        StyleEdit::Text(text) => {
            let (parsed, t, c) = parse_keyframe_declarations(text, mode, namespaces);
            let changed = *block.block != parsed || block.timing != t || block.composition != c;
            block.block = Arc::new(parsed);
            block.timing = t;
            block.composition = c;
            changed
        }
    }
}

impl Engine {
    fn style_view_at(&self, sheet: SheetId, path: &[usize]) -> Option<StyleView> {
        style_view(&resolve(self.stylist.sheet(sheet)?, path)?)
    }

    pub fn rule_style_css_text(&self, sheet: SheetId, path: &[usize]) -> Option<String> {
        self.style_view_at(sheet, path).map(|v| v.css_text())
    }

    pub fn rule_style_property_names(&self, sheet: SheetId, path: &[usize]) -> Option<Vec<String>> {
        self.style_view_at(sheet, path).map(|v| v.names())
    }

    pub fn rule_style_get_property(&self, sheet: SheetId, path: &[usize], property: &str) -> Option<(String, bool)> {
        self.style_view_at(sheet, path).map(|v| v.get(property))
    }

    fn edit_style(&mut self, sheet: SheetId, path: &[usize], edit: StyleEdit) -> Result<(), CssomError> {
        let origin = self.stylist.sheet_origin(sheet).ok_or(CssomError::NotFound)?;
        let mode = self.parse_mode(origin);
        let (index, parent) = path.split_last().ok_or(CssomError::NotFound)?;
        let current = self.stylist.sheet(sheet).ok_or(CssomError::NotFound)?;
        let node = resolve(current, path).ok_or(CssomError::NotFound)?;
        if style_view(&node).is_none() {
            return Err(CssomError::NotSupported);
        }
        let namespaces = current.namespaces.clone();
        let before = match node {
            NodeRef::Rule(rule @ Rule::Style(_)) => self.edited_rule_targets(sheet, rule),
            _ => None,
        };
        let touched = match self.stylist.sheet_mut(sheet).and_then(|s| resolve_list_mut(s, parent)) {
            Some(ListMut::Keyframes(slot)) => {
                let mut blocks = slot.blocks.clone();
                let changed = blocks.get_mut(*index).is_some_and(|b| edit_keyframe(b, &edit, mode, &namespaces));
                if changed {
                    *slot = Arc::new(KeyframesRule::new(slot.name.clone(), blocks));
                    Touched::Keyframes(slot.name.clone())
                } else {
                    Touched::Nothing
                }
            }
            Some(ListMut::Rules(rules)) => {
                let changed = match rules.get_mut(*index) {
                    Some(Rule::Style(style)) => edit_block(&mut style.block, &edit, mode).then_some(Touched::Rule),
                    Some(Rule::PositionTry { block, .. }) => edit_position_try(block, &edit, mode).then_some(Touched::Elsewhere),
                    Some(Rule::FontFace(face)) => {
                        let mut next = face.descriptors.clone();
                        let changed = edit_descriptors(&mut next, &edit, DescriptorRules::FontFace);
                        if changed {
                            *face = Arc::new(FontFaceBody { descriptors: next });
                        }
                        changed.then_some(Touched::Elsewhere)
                    }
                    Some(Rule::FunctionDeclarations(declarations)) => edit_function(declarations, &edit, &namespaces).then_some(Touched::Function),
                    Some(Rule::Margin { descriptors, .. }) => edit_descriptors(descriptors, &edit, DescriptorRules::Any).then_some(Touched::Elsewhere),
                    Some(Rule::Other(other)) if other.kind == OtherKind::Page => {
                        edit_descriptors(&mut other.descriptors, &edit, DescriptorRules::Page).then_some(Touched::Elsewhere)
                    }
                    _ => return Err(CssomError::NotSupported),
                };
                changed.unwrap_or(Touched::Nothing)
            }
            None => return Err(CssomError::NotFound),
        };
        match touched {
            Touched::Nothing => {}
            Touched::Elsewhere => self.after_edit(sheet, path, *index, SourceChange::Changed, None),
            Touched::Keyframes(name) => {
                self.after_edit(sheet, path, *index, SourceChange::Changed, None);
                self.keyframes_edited([&*name]);
            }
            Touched::Function => {
                self.after_edit(sheet, path, *index, SourceChange::Changed, None);
                self.invalidate_targets(None, SheetRules::New);
            }
            Touched::Rule => {
                self.after_edit(sheet, path, *index, SourceChange::Changed, None);
                self.invalidate_targets(before, SheetRules::New);
            }
        }
        Ok(())
    }

    pub fn rule_style_set_property(&mut self, sheet: SheetId, path: &[usize], property: &str, value: &str, important: bool) -> Result<(), CssomError> {
        if value.is_empty() {
            return self.rule_style_remove_property(sheet, path, property).map(drop);
        }
        let input = property.len().saturating_add(value.len());
        self.charged_edit(sheet, path, input, |engine| engine.edit_style(sheet, path, StyleEdit::Set(property, value, important)))
    }

    pub fn rule_style_remove_property(&mut self, sheet: SheetId, path: &[usize], property: &str) -> Result<String, CssomError> {
        let old = self.rule_style_get_property(sheet, path, property).ok_or(CssomError::NotFound)?.0;
        self.charged_edit(sheet, path, 0, |engine| engine.edit_style(sheet, path, StyleEdit::Remove(property)))?;
        Ok(old)
    }

    pub fn rule_style_set_css_text(&mut self, sheet: SheetId, path: &[usize], css: &str) -> Result<(), CssomError> {
        self.charged_edit(sheet, path, css.len(), |engine| engine.edit_style(sheet, path, StyleEdit::Text(css)))
    }

    pub fn rule_set_selector_text(&mut self, sheet: SheetId, path: &[usize], selectors: &str) -> Result<(), CssomError> {
        self.charged_edit(sheet, path, selectors.len(), |engine| engine.set_selector_text(sheet, path, selectors))
    }

    fn set_selector_text(&mut self, sheet: SheetId, path: &[usize], selectors: &str) -> Result<(), CssomError> {
        let parent = path.split_last().map(|(_, parent)| parent).ok_or(CssomError::NotFound)?;
        let current = self.stylist.sheet(sheet).ok_or(CssomError::NotFound)?;
        let Some(NodeRef::Rule(rule)) = resolve(current, path) else { return Err(CssomError::NotFound) };
        if matches!(rule, Rule::Other(other) if other.kind == OtherKind::Page) {
            return self.set_page_selectors(sheet, path, selectors);
        }
        let Rule::Style(style) = rule else { return Err(CssomError::NotSupported) };
        if style.declarations_only {
            return Err(CssomError::NotSupported);
        }
        let (ctx, _) = insert_context(current, parent).ok_or(CssomError::NotFound)?;
        let before = self.edited_rule_targets(sheet, rule);
        let Some(list) = parse_selector_in(selectors, &ctx, &mut self.atoms) else { return Ok(()) };
        let Engine { stylist, atoms, .. } = self;
        let Some(Rule::Style(style)) = stylist.sheet_mut(sheet).and_then(|s| resolve_rule_mut(s, path)) else {
            return Err(CssomError::NotFound);
        };
        Renest { atoms, namespaces: &ctx.namespaces }.style_rule(style, list);
        let index = path.last().copied().unwrap_or_default();
        self.after_edit(sheet, path, index, SourceChange::Changed, None);
        self.invalidate_targets(before, SheetRules::Old);
        let after = match self.stylist.sheet(sheet).and_then(|s| resolve(s, path)) {
            Some(NodeRef::Rule(rule)) => self.edited_rule_targets(sheet, rule),
            _ => None,
        };
        self.invalidate_targets(after, SheetRules::New);
        Ok(())
    }

    fn set_page_selectors(&mut self, sheet: SheetId, path: &[usize], selectors: &str) -> Result<(), CssomError> {
        let mut parser = cssparser::Parser::new(selectors);
        let Ok(parsed) = crate::stylesheets::page_selector::page_selectors(&mut parser) else { return Ok(()) };
        let Some(Rule::Other(other)) = self.stylist.sheet_mut(sheet).and_then(|s| resolve_rule_mut(s, path)) else {
            return Err(CssomError::NotFound);
        };
        other.prelude = parsed;
        self.after_edit(sheet, path, path.last().copied().unwrap_or_default(), SourceChange::Changed, None);
        Ok(())
    }

    pub fn rule_set_media_text(&mut self, sheet: SheetId, path: &[usize], text: &str) -> Result<(), CssomError> {
        self.charged_edit(sheet, path, text.len(), |engine| engine.set_media_text(sheet, path, text))
    }

    fn set_media_text(&mut self, sheet: SheetId, path: &[usize], text: &str) -> Result<(), CssomError> {
        let current = self.stylist.sheet(sheet).ok_or(CssomError::NotFound)?;
        let Some(NodeRef::Rule(rule)) = resolve(current, path) else { return Err(CssomError::NotFound) };
        let before = self.edited_rule_targets(sheet, rule);
        let list = MediaList::parse_text(text);
        match self.stylist.sheet_mut(sheet).and_then(|s| resolve_rule_mut(s, path)) {
            Some(Rule::Media { media, .. }) => *media = Arc::new(list),
            Some(Rule::Import(import)) => import.media = Arc::new(list),
            Some(_) => return Err(CssomError::NotSupported),
            None => return Err(CssomError::NotFound),
        }
        self.after_edit(sheet, path, path.last().copied().unwrap_or_default(), SourceChange::Changed, None);
        self.invalidate_targets(before, SheetRules::Old);
        let after = match self.stylist.sheet(sheet).and_then(|s| resolve(s, path)) {
            Some(NodeRef::Rule(rule)) => self.edited_rule_targets(sheet, rule),
            _ => None,
        };
        self.invalidate_targets(after, SheetRules::New);
        Ok(())
    }

    pub fn keyframe_set_key_text(&mut self, sheet: SheetId, path: &[usize], key: &str) -> Result<(), CssomError> {
        self.charged_edit(sheet, path, key.len(), |engine| engine.set_key_text(sheet, path, key))
    }

    fn set_key_text(&mut self, sheet: SheetId, path: &[usize], key: &str) -> Result<(), CssomError> {
        let (index, parent) = path.split_last().ok_or(CssomError::NotFound)?;
        let offsets = crate::stylesheets::keyframes::parse_key_text(key).ok_or(CssomError::Syntax)?;
        let Some(ListMut::Keyframes(slot)) = self.stylist.sheet_mut(sheet).and_then(|s| resolve_list_mut(s, parent)) else {
            return Err(CssomError::NotFound);
        };
        let mut blocks = slot.blocks.clone();
        let block = blocks.get_mut(*index).ok_or(CssomError::NotFound)?;
        block.offsets = offsets;
        let name = slot.name.clone();
        *slot = Arc::new(KeyframesRule::new(name.clone(), blocks));
        self.after_edit(sheet, path, *index, SourceChange::Changed, None);
        self.keyframes_edited([&*name]);
        Ok(())
    }

    pub fn keyframes_set_name(&mut self, sheet: SheetId, path: &[usize], name: &str) -> Result<(), CssomError> {
        self.charged_edit(sheet, path, name.len(), |engine| engine.set_keyframes_name(sheet, path, name))
    }

    fn set_keyframes_name(&mut self, sheet: SheetId, path: &[usize], name: &str) -> Result<(), CssomError> {
        let index = path.last().copied().ok_or(CssomError::NotFound)?;
        let Some(ListMut::Keyframes(slot)) = self.stylist.sheet_mut(sheet).and_then(|s| resolve_list_mut(s, path)) else {
            return Err(CssomError::NotSupported);
        };
        if *slot.name != *name {
            let old = slot.name.clone();
            *slot = Arc::new(KeyframesRule::new(Box::from(name), slot.blocks.clone()));
            self.after_edit(sheet, path, index, SourceChange::Changed, None);
            self.keyframes_edited([&*old, name]);
        }
        Ok(())
    }
}

fn resolve_url(base: Option<&url::Url>, written: &str) -> Option<url::Url> {
    match base {
        Some(base) => base.join(written).ok(),
        None => url::Url::parse(written).ok(),
    }
}

fn same_document(a: &url::Url, b: &url::Url) -> bool {
    a.as_str().split('#').next() == b.as_str().split('#').next()
}

struct ImportWalk<'a> {
    path: Vec<usize>,
    chain: Vec<url::Url>,
    out: &'a mut Vec<ImportRequest>,
}

impl ImportWalk<'_> {
    fn collect(&mut self, rules: &[Rule], base: Option<&url::Url>) {
        if self.path.len() >= crate::limits::IMPORT_DEPTH {
            return;
        }
        for (index, rule) in rules.iter().enumerate() {
            let Rule::Import(import) = rule else { continue };
            if !import.enabled() {
                continue;
            }
            let resolved = resolve_url(base, &import.url);
            self.path.push(index);
            match &import.state {
                ImportState::Pending => {
                    if resolved.as_ref().is_none_or(|url| !self.chain.iter().any(|open| same_document(open, url))) {
                        let url = resolved.map_or_else(|| import.url.to_string(), |u| u.to_string());
                        self.out.push(ImportRequest { path: self.path.clone(), url });
                    }
                }
                ImportState::Loaded(loaded) => {
                    let url = loaded.url.as_deref().cloned().or(resolved);
                    let pushed = url.clone().map(|u| self.chain.push(u)).is_some();
                    self.collect(&loaded.sheet.rules, url.as_ref());
                    if pushed {
                        self.chain.pop();
                    }
                }
                ImportState::Failed => {}
            }
            self.path.pop();
        }
    }
}

impl Engine {
    fn sheet_url(&self, sheet: SheetId) -> Option<Arc<url::Url>> {
        self.stylist.sheet_base(sheet).flatten().or_else(|| self.base.clone())
    }

    pub fn pending_imports(&self, sheet: SheetId) -> Vec<ImportRequest> {
        let mut out = Vec::new();
        let Some(s) = self.stylist.sheet(sheet) else { return out };
        let base = self.sheet_url(sheet);
        let mut walk = ImportWalk { path: Vec::new(), chain: base.iter().map(|b| (**b).clone()).collect(), out: &mut out };
        walk.collect(&s.rules, base.as_deref());
        out
    }

    pub fn rule_path_readable(&self, sheet: SheetId, path: &[usize]) -> bool {
        let Some(mut current) = self.stylist.sheet(sheet) else { return false };
        for &index in path {
            let Some(Rule::Import(import)) = current.rules.get(index) else { return true };
            match import.loaded() {
                Some(loaded) if !loaded.origin_clean => return false,
                Some(loaded) => current = &loaded.sheet,
                None => return true,
            }
        }
        true
    }

    pub fn set_import_sheet(&mut self, sheet: SheetId, path: &[usize], url: &str, text: Option<&str>, base_url: Option<&str>, origin_clean: bool) -> bool {
        if !self.pending_imports(sheet).iter().any(|r| r.path == path && r.url == url) {
            return false;
        }
        let Some(origin) = self.stylist.sheet_origin(sheet) else { return false };
        let mode = self.parse_mode(origin);
        let state = match text {
            None => ImportState::Failed,
            Some(text) => {
                let bytes = self.stylist.sheet_bytes(sheet).unwrap_or_default().saturating_add(text.len());
                let nesting =
                    usize::from(crate::limits::PARSE_NESTING).checked_sub(path.len()).and_then(|left| u8::try_from(left).ok()).filter(|left| *left > 0);
                if !self.stylist.fits(bytes, Some(sheet)) {
                    log::warn!("acss: an imported style sheet was refused: the document is at its source size limit");
                    ImportState::Failed
                } else if let Some(nesting) = nesting {
                    self.stylist.set_sheet_bytes(sheet, bytes);
                    let parsed = Stylesheet::parse_within(text, &mut self.atoms, mode, nesting);
                    let url = base_url.and_then(|b| url::Url::parse(b).ok()).or_else(|| url::Url::parse(url).ok()).map(Arc::new);
                    ImportState::Loaded(Box::new(ImportedSheet { sheet: parsed, url, bytes: text.len(), origin_clean }))
                } else {
                    ImportState::Failed
                }
            }
        };
        let loaded = matches!(state, ImportState::Loaded(_));
        let Some(Rule::Import(import)) = self.stylist.sheet_mut(sheet).and_then(|s| resolve_rule_mut(s, path)) else { return false };
        import.state = state;
        let index = path.last().copied().unwrap_or_default();
        self.after_edit(sheet, path.get(..path.len().saturating_sub(1)).unwrap_or_default(), index, SourceChange::Changed, None);
        if loaded {
            let targets = match self.stylist.sheet(sheet).and_then(|s| resolve(s, path)) {
                Some(NodeRef::Rule(rule)) => self.edited_rule_targets(sheet, rule),
                _ => None,
            };
            self.invalidate_targets(targets, SheetRules::New);
        }
        true
    }
}

struct FaceWalk<'a> {
    device: &'a crate::values::Device,
    path: Vec<usize>,
    out: Vec<FontFaceRule>,
}

impl FaceWalk<'_> {
    fn collect(&mut self, rules: &[Rule], base: Option<&url::Url>, imports: usize) {
        if self.path.len() > usize::from(crate::limits::PARSE_NESTING) {
            return;
        }
        for (index, rule) in rules.iter().enumerate() {
            self.path.push(index);
            match rule {
                Rule::FontFace(face) => self.out.push(font_face::typed(&face.descriptors, self.path.clone(), base)),
                Rule::Media { media, rules } if media.matches(self.device) => self.collect(rules, base, imports),
                Rule::Supports { enabled: true, rules, .. }
                | Rule::LayerBlock { rules, .. }
                | Rule::Container { rules, .. }
                | Rule::Scope { rules, .. }
                | Rule::StartingStyle { rules } => self.collect(rules, base, imports),
                Rule::Import(import) if import.enabled() && import.media.matches(self.device) && imports < crate::limits::IMPORT_DEPTH => {
                    if let Some(loaded) = import.loaded() {
                        self.collect(&loaded.sheet.rules, loaded.url.as_deref().or(base), imports + 1);
                    }
                }
                _ => {}
            }
            self.path.pop();
        }
    }
}

impl Engine {
    pub fn font_faces(&self, sheet: SheetId) -> Vec<FontFaceRule> {
        let Some(s) = self.stylist.applied_sheet(sheet, &self.device) else { return Vec::new() };
        let base = self.sheet_url(sheet);
        let mut walk = FaceWalk { device: &self.device, path: Vec::new(), out: Vec::new() };
        walk.collect(&s.rules, base.as_deref(), 0);
        walk.out
    }
}

#[cfg(test)]
impl Engine {
    pub(crate) fn sheet_bytes(&self, sheet: SheetId) -> Option<usize> {
        self.stylist.sheet_bytes(sheet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Origin;

    #[test]
    fn inserting_a_rule_that_serializes_over_the_byte_limit_is_atomic() {
        let mut engine = Engine::new();
        let sheet = engine.add_sheet("@namespace kept 'urn:kept';", Origin::Author, "", None).unwrap();
        let original_bytes = engine.sheet_bytes(sheet).unwrap();
        let original_css = engine.sheet_css_text(sheet);
        let original_stats = engine.sheet_stats(sheet);
        for rejected in ["@namespace ghost 'urn:ghost';", "p::before{content:'x'}"] {
            let held = crate::limits::SHEET_BYTES - rejected.len();
            engine.stylist.set_sheet_bytes(sheet, held);
            assert_eq!(engine.insert_rule(sheet, &[], rejected, 1), Err(CssomError::Limit), "{rejected}");
            assert_eq!(engine.rule_count(sheet, &[]), Some(1));
            assert_eq!(engine.sheet_css_text(sheet), original_css);
            assert_eq!(engine.sheet_bytes(sheet), Some(held));
            assert_eq!(engine.sheet_stats(sheet), original_stats);
        }
        engine.stylist.set_sheet_bytes(sheet, original_bytes);
        assert_eq!(engine.insert_rule(sheet, &[], "ghost|p { color: red }", 1), Err(CssomError::Syntax));
        assert_eq!(engine.insert_rule(sheet, &[], "kept|p { color: green }", 1), Ok(1));
    }
}
