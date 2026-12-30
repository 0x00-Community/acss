use super::Engine;

use crate::limits;
use crate::selectors::{Change, ROLE_NTH, ROLE_OWN, ROLE_SIBLINGS, ROLE_SUBTREE};
use crate::style::ComputedStyle;
use crate::tree::{
    CHILD_ANCHORS, CHILD_EDGE_SELF, CHILD_EDGE_SUBTREE, CHILD_NTH_OF_SELF, CHILD_NTH_OF_SUBTREE, CHILD_POSITION_SELF, CHILD_POSITION_SUBTREE,
    CHILD_SIBLING_USES, CHILD_SIBLINGS_SELF, CHILD_SIBLINGS_SUBTREE, CHILDREN_MOVED, CHILDREN_MOVED_SHADOW, CHILDREN_QUEUED, CHILDREN_QUEUED_SHADOW,
    FROM_HERE_ON_SELF, FROM_HERE_ON_SUBTREE, NodeId, RESTYLE_DESCENDANTS, RESTYLE_SELF, RESTYLE_SUBTREE,
};
use crate::values::Uses;

enum HasCause<'a> {
    Key(&'a Change<'a>),
    Nodes(NodeId),
    Text,
}
impl Engine {
    pub(super) fn mark(&mut self, node: NodeId, flag: u8) {
        if self.dirty || self.undisplayed(node) {
            return;
        }
        let Some(element) = self.tree.get_mut(node).filter(|e| e.in_document) else { return };
        let fresh = element.restyle & !RESTYLE_DESCENDANTS == 0;
        element.restyle |= flag;
        self.pending = true;
        if fresh {
            if self.marked.len() < limits::MARKED_STARTS {
                self.marked.push(node);
            } else {
                self.marked_all = true;
            }
        }
        let mut cursor = element.parent;
        let mut steps = 0usize;
        let limit = self.tree.len();
        while let Some(parent) = cursor {
            let Some(e) = self.tree.get_mut(parent) else { break };
            if e.restyle & RESTYLE_DESCENDANTS != 0 || steps > limit {
                break;
            }
            e.restyle |= RESTYLE_DESCENDANTS;
            steps += 1;
            cursor = e.parent;
        }
    }

    fn undisplayed(&self, node: NodeId) -> bool {
        let Some(element) = self.tree.get(node) else { return false };
        element.style.is_none()
            && self.tree.document_element != Some(node)
            && self.tree.flat_parent(node).and_then(|p| self.tree.get(p)).is_none_or(|p| p.style.as_deref().is_none_or(ComputedStyle::is_display_none))
    }

    pub(super) fn invalidate_around(&mut self, node: NodeId) {
        if self.dirty || !self.tree.get(node).is_some_and(|e| e.in_document) {
            return;
        }
        if self.stylist.reaches_outside_parent(&self.device) {
            self.dirty = true;
            return;
        }
        self.mark(node, RESTYLE_SUBTREE);
        if self.stylist.looks_at_siblings(&self.device) {
            let reach = self.stylist.sibling_reach(&self.device);
            self.mark_later_siblings(node, reach);
        }
        if self.stylist.nth_reads_empty(&self.device) {
            self.mark_nth_siblings(node);
        }
        self.invalidate_has(node, HasCause::Text);
    }

    fn mark_nth_siblings(&mut self, node: NodeId) {
        let Some((shadow, Some(parent))) = self.tree.get(node).map(|e| (e.shadow_child, e.parent.and_then(|p| self.tree.get(p)))) else { return };
        let flags = parent.child_flags;
        if flags & (CHILD_NTH_OF_SELF | CHILD_NTH_OF_SUBTREE) == 0 {
            return;
        }
        let how = if flags & CHILD_NTH_OF_SUBTREE != 0 { RESTYLE_SUBTREE } else { RESTYLE_SELF };
        let mut child = self.tree.chain(parent.id, shadow).first;
        let mut steps = 0usize;
        let limit = self.tree.len();
        while let Some(c) = child {
            steps += 1;
            if steps > limit {
                break;
            }
            self.mark(c, how);
            child = self.tree.get(c).and_then(|e| e.next);
        }
    }

    fn invalidate_has(&mut self, node: NodeId, cause: HasCause) {
        if self.dirty {
            return;
        }
        let (any, sibling) = self.stylist.has_info(&self.device);
        if !any {
            return;
        }
        if let HasCause::Key(change) = &cause {
            let ancestors = self.ancestor_attrs();
            if !self.stylist.has_hit(&self.device, change, &ancestors) {
                return;
            }
        }
        let mut anchors = Vec::new();
        self.anchors_around(node, sibling, &mut anchors);
        if !anchors.is_empty() {
            self.mark_affected_anchors(&anchors, &cause);
        }
    }

    fn anchors_around(&self, node: NodeId, sibling: bool, out: &mut Vec<NodeId>) {
        let mut cursor = Some(node);
        let mut steps = 0usize;
        let limit = self.tree.len();
        while let Some(current) = cursor {
            steps += 1;
            if steps > limit {
                break;
            }
            let siblings_anchored =
                self.tree.get(current).and_then(|e| e.parent).and_then(|p| self.tree.get(p)).is_some_and(|p| p.child_flags & CHILD_ANCHORS != 0);
            if sibling && siblings_anchored {
                let mut previous = self.tree.get(current).and_then(|e| e.prev);
                while let Some(p) = previous {
                    let element = self.tree.get(p);
                    if element.is_some_and(|e| e.has_anchor.is_some()) {
                        out.push(p);
                    }
                    previous = element.and_then(|e| e.prev);
                }
            }
            let parent = self.tree.get(current).and_then(|e| e.parent);
            if let Some(p) = parent
                && self.tree.get(p).is_some_and(|e| e.has_anchor.is_some())
            {
                out.push(p);
            }
            cursor = parent;
        }
    }

    fn mark_affected_anchors(&mut self, anchors: &[NodeId], cause: &HasCause) {
        let ancestors = self.ancestor_attrs();
        let mut subtree_hits: crate::hash::FastMap<usize, bool> = Default::default();
        let mut budget = limits::HAS_INVALIDATION_WORK;
        let mut marks = Vec::new();
        for &anchor in anchors {
            let Some(lists) = self.tree.get(anchor).and_then(|e| e.has_anchor.as_deref()).map(crate::tree::HasAnchors::as_slice) else { continue };
            let mut role = 0;
            for &(key, list_role) in lists {
                if role & list_role == list_role {
                    continue;
                }
                let affected = match self.stylist.has_deps(key) {
                    None => key == 0 || self.stylist.has_unlisted(),
                    Some(deps) => match cause {
                        HasCause::Key(change) => deps.hit(change, &ancestors),
                        HasCause::Text => deps.structural(),
                        HasCause::Nodes(root) => {
                            deps.structural()
                                || *subtree_hits.entry(key).or_insert_with(|| {
                                    self.tree.subtree(*root).any(|n| {
                                        budget = budget.saturating_sub(1);
                                        budget == 0
                                            || self
                                                .tree
                                                .get(n)
                                                .is_some_and(|e| deps.may_match(&crate::selectors::Lookup::new(&e.classes), e.dom_id, e.state.bits()))
                                    })
                                })
                        }
                    },
                };
                if affected {
                    role |= list_role;
                }
            }
            if role != 0 {
                marks.push((anchor, role));
            }
        }
        for (anchor, role) in marks {
            self.mark_anchor(anchor, role);
        }
    }

    fn mark_anchor(&mut self, node: NodeId, role: u8) {
        if role & ROLE_SUBTREE != 0 {
            self.mark(node, RESTYLE_SUBTREE);
        } else if role & ROLE_OWN != 0 {
            self.mark(node, RESTYLE_SELF);
        }
        if role & ROLE_SIBLINGS != 0 {
            let reach = self.stylist.sibling_reach(&self.device);
            self.mark_later_siblings(node, reach);
        }
        if role & ROLE_NTH != 0 {
            self.mark_nth_siblings(node);
        }
    }

    pub(super) fn invalidate_change(&mut self, node: NodeId, change: &Change) {
        if self.dirty || !self.tree.get(node).is_some_and(|e| e.in_document) {
            return;
        }
        if self.stylist.reaches_outside_parent(&self.device) {
            self.dirty = true;
            return;
        }
        if !self.undisplayed(node) {
            self.mark_for_change(node, change);
        }
        self.invalidate_has(node, HasCause::Key(change));
    }

    fn ancestor_attrs(&self) -> crate::selectors::AncestorAttrs {
        self.ancestor_names
    }

    fn mark_for_change(&mut self, node: NodeId, change: &Change) {
        let ancestors = self.ancestor_attrs();
        let Some(e) = self.tree.get(node) else { return };
        let subject = crate::selectors::DepSubject { classes: &e.classes, id: e.dom_id, state: e.state.bits(), local: e.local };
        let reads_attributes = matches!(change, Change::Attr(_))
            && (e.style.as_deref().is_some_and(|s| s.uses.contains(Uses::ATTR))
                || e.pseudo_styles.iter().flat_map(|p| p.iter()).flatten().any(|s| s.uses.contains(Uses::ATTR)));
        let mut role = self.stylist.reach(&self.device, change, &ancestors, &subject);
        if reads_attributes {
            role |= ROLE_OWN;
        }
        if role & ROLE_SUBTREE != 0 {
            self.mark(node, RESTYLE_SUBTREE);
        } else if role & ROLE_OWN != 0 {
            self.mark(node, RESTYLE_SELF);
        }
        if role & ROLE_SIBLINGS != 0 {
            let reach = self.stylist.sibling_reach(&self.device);
            self.mark_later_siblings(node, reach);
        }
        if role & ROLE_NTH != 0 {
            self.mark_nth_siblings(node);
        }
    }

    fn mark_later_siblings(&mut self, node: NodeId, reach: Option<u32>) {
        self.mark_later_siblings_with(node, reach, RESTYLE_SUBTREE);
    }

    fn mark_later_siblings_with(&mut self, node: NodeId, reach: Option<u32>, how: u8) {
        let mut sibling = self.tree.get(node).and_then(|e| e.next);
        let Some(mut left) = reach else {
            if let Some(start) = sibling {
                self.mark_from_here_on(start, how);
            }
            return;
        };
        while let Some(s) = sibling.filter(|_| left > 0) {
            left -= 1;
            self.mark(s, how);
            sibling = self.tree.get(s).and_then(|e| e.next);
        }
    }

    fn mark_from_here_on(&mut self, start: NodeId, how: u8) {
        self.mark(start, how);
        let Some(element) = self.tree.get_mut(start) else { return };
        element.child_flags |= if how == RESTYLE_SUBTREE { FROM_HERE_ON_SUBTREE } else { FROM_HERE_ON_SELF };
        if let (Some(parent), shadow) = (element.parent, element.shadow_child) {
            self.queue_children(parent, shadow, false);
        }
    }

    pub(super) fn invalidate_structure(&mut self, parent: NodeId, moved: NodeId, inserted: Option<NodeId>, next: Option<NodeId>, shadow: bool) {
        if self.dirty || !self.tree.get(parent).is_some_and(|e| e.in_document) {
            return;
        }
        if self.stylist.reaches_outside_parent(&self.device) {
            self.dirty = true;
            return;
        }
        let (has_any, has_sibling) = self.stylist.has_info(&self.device);
        if has_any {
            let mut anchors = vec![parent];
            self.anchors_around(parent, has_sibling, &mut anchors);
            if has_sibling && self.tree.get(parent).is_some_and(|p| p.child_flags & CHILD_ANCHORS != 0) {
                let mut child = self.tree.chain(parent, shadow).first;
                while let Some(c) = child {
                    let element = self.tree.get(c);
                    if element.is_some_and(|e| e.has_anchor.is_some()) {
                        anchors.push(c);
                    }
                    child = element.and_then(|e| e.next);
                }
            }
            self.mark_affected_anchors(&anchors, &HasCause::Nodes(moved));
        }
        let (_, empty) = self.stylist.structure(&self.device);
        let Some(p) = self.tree.get(parent) else { return };
        let flags = p.child_flags;
        let ends = self.tree.chain(parent, shadow);
        let first = ends.first;
        let only_child = first.is_some() && first == ends.last;
        let emptiness_changed = !shadow && p.text_children == 0 && if inserted.is_some() { only_child } else { first.is_none() };
        if empty && emptiness_changed {
            self.invalidate_around(parent);
        }
        if let Some(node) = inserted {
            self.mark(node, RESTYLE_SUBTREE);
        }
        if flags & (CHILD_POSITION_SELF | CHILD_POSITION_SUBTREE | CHILD_SIBLING_USES) != 0 {
            self.queue_children(parent, shadow, true);
        }
        if flags & (CHILD_EDGE_SELF | CHILD_EDGE_SUBTREE) != 0 {
            let how = if flags & CHILD_EDGE_SUBTREE != 0 { RESTYLE_SUBTREE } else { RESTYLE_SELF };
            let (before, after) = match inserted {
                Some(node) => (self.tree.get(node).and_then(|e| e.prev), next),
                None => (next.and_then(|n| self.tree.get(n)).and_then(|e| e.prev).or_else(|| if next.is_none() { ends.last } else { None }), next),
            };
            if before.is_none()
                && let Some(n) = after
            {
                self.mark(n, how);
            }
            if after.is_none()
                && let Some(p) = before
            {
                self.mark(p, how);
            }
        }
        if flags & (CHILD_SIBLINGS_SELF | CHILD_SIBLINGS_SUBTREE) != 0
            && let Some(start) = next
        {
            let how = if flags & CHILD_SIBLINGS_SUBTREE != 0 { RESTYLE_SUBTREE } else { RESTYLE_SELF };
            let reach = self.stylist.sibling_reach(&self.device);
            self.mark(start, how);
            self.mark_later_siblings_with(start, reach, how);
        }
    }

    fn queue_children(&mut self, parent: NodeId, shadow: bool, moved: bool) {
        let (queued, places) = if shadow { (CHILDREN_QUEUED_SHADOW, CHILDREN_MOVED_SHADOW) } else { (CHILDREN_QUEUED, CHILDREN_MOVED) };
        let Some(element) = self.tree.get_mut(parent) else { return };
        if moved {
            element.child_flags |= places;
        }
        if element.child_flags & queued != 0 {
            return;
        }
        element.child_flags |= queued;
        self.queued.push((parent, shadow));
        self.pending = true;
        if self.queued.len() >= limits::QUEUED_PARENTS {
            self.mark_queued();
        }
    }

    pub(super) fn mark_queued(&mut self) {
        for (parent, shadow) in std::mem::take(&mut self.queued) {
            let (queued, places) = if shadow { (CHILDREN_QUEUED_SHADOW, CHILDREN_MOVED_SHADOW) } else { (CHILDREN_QUEUED, CHILDREN_MOVED) };
            let Some(element) = self.tree.get_mut(parent) else { continue };
            let flags = if element.child_flags & places != 0 { element.child_flags } else { 0 };
            element.child_flags &= !(queued | places);
            if element.in_document {
                self.mark_children(parent, shadow, flags);
            }
        }
    }

    fn mark_children(&mut self, parent: NodeId, shadow: bool, flags: u16) {
        let positions = match flags & (CHILD_POSITION_SELF | CHILD_POSITION_SUBTREE) {
            0 => None,
            CHILD_POSITION_SELF => Some(RESTYLE_SELF),
            _ => Some(RESTYLE_SUBTREE),
        };
        let mut from_here_on = 0;
        let mut cursor = self.tree.chain(parent, shadow).first;
        while let Some(child) = cursor {
            if let Some(element) = self.tree.get_mut(child) {
                from_here_on |= element.child_flags & (FROM_HERE_ON_SELF | FROM_HERE_ON_SUBTREE);
                element.child_flags &= !(FROM_HERE_ON_SELF | FROM_HERE_ON_SUBTREE);
            }
            if let Some(how) = positions {
                self.mark(child, how);
            }
            if from_here_on != 0 {
                self.mark(child, if from_here_on & FROM_HERE_ON_SUBTREE != 0 { RESTYLE_SUBTREE } else { RESTYLE_SELF });
            }
            let Some(element) = self.tree.get(child) else { return };
            cursor = element.next;
            if flags & CHILD_SIBLING_USES == 0 {
                continue;
            }
            let mut styles = element.style.iter().chain(element.pseudo_styles.iter().flat_map(|p| p.iter().flatten()));
            if styles.any(|s| s.uses.contains(Uses::SIBLINGS)) {
                self.mark(child, RESTYLE_SELF);
            }
            if self.containers.get(&child).is_some_and(|asked| asked.counted) {
                self.mark(child, RESTYLE_SUBTREE);
            }
        }
    }
}
