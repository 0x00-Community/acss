use std::sync::Arc;

use super::running::Key;
use super::{Around, Engine, Host, StyleChange, only_reset_values_differ};

use crate::hash::FastSet;
use crate::limits;
use crate::selectors::Pseudo;
use crate::style::{ComputedStyle, CustomMap};
use crate::stylesheets::style_query::Needs;
use crate::tree::{NodeId, PseudoStyles, RESTYLE_ANIMATIONS, RESTYLE_APPENDED, RESTYLE_DECLARATIONS, RESTYLE_DESCENDANTS, RESTYLE_SELF, RESTYLE_SUBTREE};
use crate::values::{Display, Uses};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Force {
    None,
    Animations,
    ParentReset,
    Cascade,
    Led,
    Subtree,
}

fn container_changed(old: &ComputedStyle, new: &ComputedStyle) -> bool {
    let container = |s: &ComputedStyle| {
        let kind = s.groups.container_type();
        kind.size.is_some() || kind.scroll_state || !s.groups.container_name().0.is_empty()
    };
    old.groups.container_type() != new.groups.container_type()
        || old.groups.container_name() != new.groups.container_name()
        || ((container(old) || container(new))
            && (old.axes != new.axes
                || old.groups.font_size() != new.groups.font_size()
                || old.groups.line_height() != new.groups.line_height()
                || old.groups.display() != new.groups.display()
                || old.effective_zoom() != new.effective_zoom()))
}

fn asked_of_containers_changed<'n>(asked: impl Iterator<Item = &'n Needs>, old: &ComputedStyle, new: &ComputedStyle) -> bool {
    let same_customs = Arc::ptr_eq(&old.custom, &new.custom)
        && match (&old.custom_own, &new.custom_own) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
    let (a, b) = (&old.groups, &new.groups);
    let fonts = || a.font_size() != b.font_size() || a.line_height() != b.line_height() || a.font_family() != b.font_family();
    asked.into_iter().any(|needs| {
        needs.anything
            || (!same_customs && needs.customs.iter().any(|name| old.custom_value(name) != new.custom_value(name)))
            || (needs.font && fonts())
            || (needs.viewport && old.axes != new.axes)
            || (needs.color && (a.color() != b.color() || old.dark != new.dark))
    })
}

type Compared = (Arc<CustomMap>, Arc<CustomMap>, bool);

#[derive(Default)]
pub(super) struct CustomMemo(crate::hash::FastMap<(usize, usize), Compared>);

impl CustomMemo {
    pub(super) fn same(&mut self, a: &Arc<CustomMap>, b: &Arc<CustomMap>) -> bool {
        if Arc::ptr_eq(a, b) {
            return true;
        }
        let key = (Arc::as_ptr(a) as usize, Arc::as_ptr(b) as usize);
        if let Some((_, _, same)) = self.0.get(&key) {
            return *same;
        }
        let same = **a == **b;
        if self.0.len() < limits::CUSTOM_MAP_MEMO {
            self.0.insert(key, (a.clone(), b.clone(), same));
        }
        same
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

pub(super) fn keep_unchanged_custom(old: Option<&Arc<ComputedStyle>>, new: Arc<ComputedStyle>, memo: &mut CustomMemo) -> Arc<ComputedStyle> {
    match old {
        Some(o) if !Arc::ptr_eq(&o.custom, &new.custom) && memo.same(&o.custom, &new.custom) => {
            let mut kept = (*new).clone();
            kept.custom = o.custom.clone();
            Arc::new(kept)
        }
        _ => new,
    }
}

pub(super) fn keep_unchanged_pseudos(old: Option<&PseudoStyles>, new: &mut Option<Box<PseudoStyles>>, memo: &mut CustomMemo) {
    let (Some(old), Some(new)) = (old, new.as_deref_mut()) else { return };
    for (slot, previous) in new.iter_mut().zip(old.iter()) {
        if let (Some(n), Some(o)) = (slot.as_ref(), previous)
            && !Arc::ptr_eq(n, o)
            && !n.asks_anchors()
            && n.same_with(o, &mut |a, b| memo.same(a, b))
        {
            *slot = Some(o.clone());
        }
    }
}

pub(super) fn impact_of(old: Option<&Arc<ComputedStyle>>, new: Option<&Arc<ComputedStyle>>, memo: &mut CustomMemo) -> Option<crate::properties::Affects> {
    use crate::properties::Affects;
    match (old, new) {
        (None, None) => None,
        (Some(o), Some(n)) if Arc::ptr_eq(o, n) => None,
        (Some(o), Some(n)) => {
            let affects = o.groups.change_affects(&n.groups);
            let affects = if o.asks_anchors() || n.asks_anchors() { affects.max(Some(Affects::Layout)) } else { affects };
            if affects.is_none() && o.same_metadata_with(n, &mut |a, b| memo.same(a, b)) {
                return None;
            }
            let affects = affects.unwrap_or(Affects::Nothing);
            let laid_out_again = o.effective_zoom() != n.effective_zoom()
                || o.establishes_fixed_containing_block() != n.establishes_fixed_containing_block()
                || o.establishes_absolute_containing_block() != n.establishes_absolute_containing_block()
                || o.author.margins != n.author.margins;
            let affects = if laid_out_again { affects.max(Affects::Layout) } else { affects };
            let affects = if o.author != n.author || o.dark != n.dark { affects.max(Affects::Repaint) } else { affects };
            let affects = if o.animates != n.animates { affects.max(Affects::Stacking) } else { affects };
            Some(if o.original_display != n.original_display { Affects::Rebuild } else { affects })
        }
        _ => Some(Affects::Rebuild),
    }
}
impl Engine {
    pub fn restyle(&mut self, host: &impl Host) {
        self.maintain(host);
        self.generation += 1;
        if !self.settling {
            self.fresh.clear();
        }
        if self.dirty || self.pending {
            let registry = self.stylist.registry(&self.device);
            self.dirty |= !crate::style::same_shared(&registry, &self.registry);
            self.registry = registry;
        }
        if self.dirty {
            self.recompute(host);
            self.dirty = false;
            self.pending = false;
        } else if self.pending {
            self.mark_queued();
            self.pending = false;
            self.apply_pending_sheets(host);
            if self.dirty {
                self.recompute(host);
                self.dirty = false;
            } else {
                self.restyle_marked(host);
            }
        }
        self.pending_sheets.clear();
        self.before_change.clear();
        self.after_change.clear();
        self.settling = false;
        self.forget_unstyled_animations();
    }

    pub fn take_changes(&mut self) -> (Vec<StyleChange>, bool) {
        let complete = std::mem::replace(&mut self.changes_complete, true);
        (std::mem::take(&mut self.changes), complete)
    }

    pub(super) fn note_changes(
        &mut self,
        node: NodeId,
        old: (Option<&Arc<ComputedStyle>>, Option<&PseudoStyles>),
        new: (Option<&Arc<ComputedStyle>>, Option<&PseudoStyles>),
        own: Option<Option<crate::properties::Affects>>,
    ) {
        fn pseudo(styles: Option<&PseudoStyles>, p: Pseudo) -> Option<&Arc<ComputedStyle>> {
            styles.and_then(|s| s.get(p.index())).and_then(|s| s.as_ref())
        }
        let element = own.unwrap_or_else(|| impact_of(old.0, new.0, &mut self.custom_memo));
        let stored = Pseudo::ALL.into_iter().filter(|p| p.index() < Pseudo::STORED && (old.1.is_some() || new.1.is_some()));
        for asked in std::iter::once(None).chain(stored.map(Some)) {
            let impact = match asked {
                None => element,
                Some(p) => impact_of(pseudo(old.1, p), pseudo(new.1, p), &mut self.custom_memo),
            };
            let (pseudo, Some(impact)) = (asked, impact) else { continue };
            if self.changes.len() >= limits::STYLE_CHANGES {
                self.changes_complete = false;
                return;
            }
            self.changes.push(StyleChange { node, pseudo, impact });
        }
    }

    pub fn containers_changed(&mut self, host: &impl Host) -> bool {
        let mut changed = Vec::new();
        self.containers.retain(|node, last| {
            if self.tree.get(*node).is_none_or(|e| !e.in_document || e.style.is_none()) {
                return false;
            }
            let now = last.again(host, *node);
            if now != *last {
                *last = now;
                changed.push(*node);
            }
            true
        });
        for node in &changed {
            self.mark(*node, RESTYLE_SUBTREE);
        }
        self.settling = !changed.is_empty();
        if !self.settling {
            self.fresh.clear();
        }
        self.settling
    }

    fn restyle_marked(&mut self, host: &impl Host) {
        self.stats.marked += 1;
        if self.stylist.shortcuts {
            self.cache.begin(&self.device);
        }
        self.stylist.begin_pass();
        self.restyle_marked_walk(host);
        self.stylist.end_pass();
        self.cache.end();
        self.custom_memo.clear();
    }

    fn restyle_marked_walk(&mut self, host: &impl Host) {
        self.nth_cache.clear();
        let Some(root) = self.tree.document_element else { return };
        for start in self.restyle_starts(root) {
            if start == root || self.tree.get(start).is_some_and(|e| e.restyle & !RESTYLE_DESCENDANTS != 0) {
                self.restyle_from(host, start, root);
            }
        }
    }

    fn restyle_starts(&mut self, root: NodeId) -> Vec<NodeId> {
        let marked = std::mem::take(&mut self.marked);
        if std::mem::take(&mut self.marked_all) {
            return vec![root];
        }
        let tree = &self.tree;
        let mut live = marked.into_iter().filter(|n| tree.get(*n).is_some_and(|e| e.in_document && e.restyle & !RESTYLE_DESCENDANTS != 0));
        match (live.next(), live.next()) {
            (Some(only), None) => vec![only],
            (None, _) => Vec::new(),
            (Some(_), Some(_)) => vec![root],
        }
    }

    fn restyle_from(&mut self, host: &impl Host, start: NodeId, root: NodeId) {
        let mut root_style = self.tree.get(root).and_then(|e| e.style.clone());
        let mut stack: Vec<(NodeId, Force)> = vec![(start, Force::None)];
        while let Some((node, force)) = stack.pop() {
            let Some(element) = self.tree.get_mut(node) else { continue };
            let force = match force {
                Force::ParentReset if element.style.as_deref().is_some_and(|s| !s.uses.contains(Uses::PARENT_RESET)) => Force::None,
                Force::ParentReset => Force::Cascade,
                other => other,
            };
            let flags = std::mem::take(&mut element.restyle);
            let reuse = force != Force::Subtree && flags & (RESTYLE_SELF | RESTYLE_SUBTREE) == 0;
            let own = if flags & RESTYLE_SUBTREE != 0 {
                Force::Subtree
            } else if flags & (RESTYLE_SELF | RESTYLE_APPENDED | RESTYLE_DECLARATIONS) != 0 {
                Force::Cascade
            } else if flags & RESTYLE_ANIMATIONS != 0 {
                Force::Animations
            } else {
                Force::None
            };
            let need = force.max(own);
            let mut children = if need == Force::Subtree { Force::Subtree } else { Force::None };
            if need != Force::None {
                let old = element.style.clone();
                self.leads = false;
                let parent = self.tree.flat_parent(node);
                let parent_style = parent.and_then(|p| self.tree.get(p)).and_then(|p| p.style.clone());
                if node != root && parent_style.as_deref().is_none_or(ComputedStyle::is_display_none) {
                    self.clear_styles(node, true);
                    continue;
                }
                let parent_box = self.parent_box(parent);
                let around = Around { parent: parent_style.as_ref(), root: root_style.as_ref(), parent_box, device: None };
                self.count_restyled(node);
                let tick = need == Force::Animations && self.stylist.shortcuts;
                let kept = if tick { self.animation_base(Key::element(node)) } else { None };
                let idle = tick && kept.is_none() && old.as_deref().is_some_and(|o| !o.is_display_none());
                let computed = match (idle, kept, old.clone()) {
                    (true, _, Some(old)) => old,
                    (_, Some(base), _) => self.animate_style(host, Key::element(node), around, base, true),
                    _ => {
                        let reuse = reuse && old.is_some();
                        let Some(computed) = self.compute_inner(host, node, around, (None, None), (None, None), reuse) else { continue };
                        self.animate_style(host, Key::element(node), around, computed, false)
                    }
                };
                if self.leads || (need == Force::Led && self.derived.contains_key(&node)) {
                    children = children.max(Force::Led);
                }
                let computed = keep_unchanged_custom(old.as_ref(), computed, &mut self.custom_memo);
                let impact = impact_of(old.as_ref(), Some(&computed), &mut self.custom_memo);
                let changed = impact.is_some();
                let style = match old.clone() {
                    Some(o) if !changed => o,
                    _ => computed,
                };
                if node == root {
                    root_style = Some(style.clone());
                    if changed {
                        children = Force::Subtree;
                    }
                }
                if *style.groups.display() == Display::Contents {
                    children = children.max(Force::Cascade);
                } else if changed {
                    let parent = self.stylist.shortcuts && self.tree.get(node).is_some_and(|e| e.first_child.is_some());
                    let reset_only = parent && old.as_deref().is_some_and(|o| only_reset_values_differ(o, &style, &mut self.custom_memo));
                    children = children.max(if reset_only { Force::ParentReset } else { Force::Cascade });
                }
                if old.as_deref().is_none_or(ComputedStyle::is_display_none)
                    || (changed
                        && old
                            .as_deref()
                            .is_some_and(|o| container_changed(o, &style) || asked_of_containers_changed(self.stylist.container_needs(), o, &style)))
                {
                    children = Force::Subtree;
                }
                if let Some(e) = self.tree.get_mut(node) {
                    e.style = Some(style.clone());
                }
                let mut pseudo_styles = self.compute_pseudos(host, node, (&style, root_style.as_ref()), if tick { old.as_ref() } else { None });
                let none = style.is_display_none();
                let old_pseudos = self.tree.get_mut(node).and_then(|e| e.pseudo_styles.take());
                keep_unchanged_pseudos(old_pseudos.as_deref(), &mut pseudo_styles, &mut self.custom_memo);
                self.note_changes(node, (old.as_ref(), old_pseudos.as_deref()), (Some(&style), pseudo_styles.as_deref()), Some(impact));
                if let Some(e) = self.tree.get_mut(node) {
                    e.pseudo_styles = pseudo_styles;
                }
                if none {
                    self.clear_styles(node, false);
                    continue;
                }
            } else {
                match &element.style {
                    None => {
                        self.clear_styles(node, true);
                        continue;
                    }
                    Some(style) if style.is_display_none() => {
                        self.clear_styles(node, false);
                        continue;
                    }
                    Some(_) => {}
                }
            }
            if children == Force::None && flags & RESTYLE_DESCENDANTS == 0 {
                continue;
            }
            let hosts = self.tree.is_shadow_host(node);
            let mut child = self.tree.get(node).and_then(|e| e.last_child);
            while let Some(e) = child.and_then(|c| self.tree.get(c)) {
                let force = if hosts && !self.tree.is_overlay_host(node) { Force::None } else { children };
                if force != Force::None || e.restyle != 0 {
                    stack.push((e.id, force));
                }
                child = e.prev;
            }
            if children != Force::None {
                stack.extend(self.tree.assigned(node).unwrap_or_default().iter().map(|n| (*n, children)));
            }
            let mut child = self.tree.chain(node, hosts).last.filter(|_| hosts);
            while let Some(e) = child.and_then(|c| self.tree.get(c)) {
                if children != Force::None || e.restyle != 0 {
                    stack.push((e.id, children));
                }
                child = e.prev;
            }
        }
    }

    pub(super) fn clear_styles(&mut self, node: NodeId, including: bool) {
        let mut found = self.tree.collect_subtree(node);
        let mut seen: FastSet<NodeId> = if self.tree.has_shadow() { found.iter().copied().collect() } else { FastSet::default() };
        let mut next = 0;
        while let Some(current) = found.get(next).copied() {
            next += 1;
            for &assigned in self.tree.assigned(current).unwrap_or_default() {
                if !seen.contains(&assigned) {
                    let more: Vec<NodeId> = self.tree.subtree(assigned).filter(|n| seen.insert(*n)).collect();
                    found.extend(more);
                }
            }
            if current == node && !including {
                continue;
            }
            if let Some(e) = self.tree.get_mut(current) {
                e.style = None;
                e.pseudo_styles = None;
                e.restyle = 0;
            }
            self.matched.forget(current);
        }
    }
}
