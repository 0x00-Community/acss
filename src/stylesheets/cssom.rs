use cssparser::serialize_string;

use super::keyframes::{KeyframeBlock, KeyframeOffset, KeyframesRule};
use super::{Descriptors, ImportRule, LayerName, OtherKind, OtherRule, Rule, StyleRule, Stylesheet};
use crate::properties::{CssWide, DeclarationBlock};
use crate::values::{write_ident, write_number};

pub(crate) const STYLE_RULE: u16 = 1;
pub(crate) const IMPORT_RULE: u16 = 3;
pub(crate) const MEDIA_RULE: u16 = 4;
pub(crate) const FONT_FACE_RULE: u16 = 5;
pub(crate) const PAGE_RULE: u16 = 6;
pub(crate) const KEYFRAMES_RULE: u16 = 7;
pub(crate) const KEYFRAME_RULE: u16 = 8;
pub(crate) const MARGIN_RULE: u16 = 9;
pub(crate) const NAMESPACE_RULE: u16 = 10;
pub(crate) const COUNTER_STYLE_RULE: u16 = 11;
pub(crate) const SUPPORTS_RULE: u16 = 12;
pub(crate) const FONT_FEATURE_VALUES_RULE: u16 = 14;

pub(crate) enum ListRef<'a> {
    Rules(&'a [Rule]),
    Keyframes(&'a KeyframesRule),
}

impl ListRef<'_> {
    pub fn len(&self) -> usize {
        match self {
            ListRef::Rules(rules) => rules.len(),
            ListRef::Keyframes(k) => k.blocks.len(),
        }
    }
}

pub(crate) enum NodeRef<'a> {
    Rule(&'a Rule),
    Keyframe(&'a KeyframeBlock),
}

pub(crate) fn children(rule: &Rule) -> Option<ListRef<'_>> {
    match rule {
        Rule::Style(style) if !style.declarations_only => Some(ListRef::Rules(&style.nested)),
        Rule::Media { rules, .. }
        | Rule::Supports { rules, .. }
        | Rule::LayerBlock { rules, .. }
        | Rule::Scope { rules, .. }
        | Rule::Container { rules, .. }
        | Rule::StartingStyle { rules }
        | Rule::Function { rules, .. } => Some(ListRef::Rules(rules)),
        Rule::Other(other) if other.kind == OtherKind::Page => Some(ListRef::Rules(&other.rules)),
        Rule::Keyframes(k) => Some(ListRef::Keyframes(k)),
        Rule::Import(import) => import.readable().map(|loaded| ListRef::Rules(&loaded.sheet.rules)),
        _ => None,
    }
}

pub(crate) fn resolve_list<'a>(sheet: &'a Stylesheet, path: &[usize]) -> Option<ListRef<'a>> {
    let mut list = ListRef::Rules(&sheet.rules);
    for &index in path {
        let ListRef::Rules(rules) = list else { return None };
        list = children(rules.get(index)?)?;
    }
    Some(list)
}

pub(crate) fn resolve<'a>(sheet: &'a Stylesheet, path: &[usize]) -> Option<NodeRef<'a>> {
    let (index, parent) = path.split_last()?;
    match resolve_list(sheet, parent)? {
        ListRef::Rules(rules) => rules.get(*index).map(NodeRef::Rule),
        ListRef::Keyframes(k) => k.blocks.get(*index).map(NodeRef::Keyframe),
    }
}

pub(crate) fn layer_name(name: &LayerName) -> String {
    let mut out = String::new();
    for (i, segment) in name.iter().enumerate() {
        if i > 0 {
            out.push('.');
        }
        write_ident(&mut out, segment);
    }
    out
}

fn string(text: &str) -> String {
    let mut out = String::new();
    let _ = serialize_string(text, &mut out);
    out
}

fn url(text: &str) -> String {
    format!("url({})", string(text))
}

pub(crate) fn keyframes_name(name: &str) -> String {
    let mut out = String::new();
    let plain = !name.is_empty() && !name.eq_ignore_ascii_case("none") && !name.eq_ignore_ascii_case("default") && CssWide::from_ident(name).is_none();
    if plain {
        write_ident(&mut out, name)
    } else {
        out = string(name)
    }
    out
}

pub(crate) fn key_text(offsets: &[KeyframeOffset]) -> String {
    let mut out = String::new();
    for (i, offset) in offsets.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if let Some(range) = offset.range {
            out.push_str(range);
            out.push(' ');
        }
        write_number(&mut out, (offset.at * 100.0) as f32);
        out.push('%');
    }
    out
}

pub(crate) fn keyframe_block_css(block: &KeyframeBlock) -> DeclarationBlock {
    let mut all = (*block.block).clone();
    if let Some(timing) = &block.timing {
        let mut value = String::new();
        crate::values::ToCss::to_css(timing, &mut value);
        all.set_property("animation-timing-function", &value, "");
    }
    if let Some(composition) = &block.composition {
        let mut value = String::new();
        crate::values::ToCss::to_css(composition, &mut value);
        all.set_property("animation-composition", &value, "");
    }
    all
}

fn braces(head: &str, body: &str) -> String {
    if body.is_empty() { format!("{head} {{ }}") } else { format!("{head} {{ {body} }}") }
}

fn group(head: &str, rules: &[Rule]) -> String {
    let mut out = String::from(head);
    out.push_str(" {");
    for rule in rules {
        out.push_str("\n  ");
        out.push_str(&rule_css_text(rule));
    }
    out.push_str("\n}");
    out
}

pub(crate) fn selector_text(style: &StyleRule) -> String {
    style.selectors.to_css()
}

fn style_rule_css(style: &StyleRule) -> String {
    let declarations = style.block.css_text();
    if style.declarations_only {
        return declarations;
    }
    let selectors = selector_text(style);
    if style.nested.is_empty() {
        return braces(&selectors, &declarations);
    }
    let mut out = selectors;
    out.push_str(" {");
    if !declarations.is_empty() {
        out.push_str("\n  ");
        out.push_str(&declarations);
    }
    for rule in &style.nested {
        out.push_str("\n  ");
        out.push_str(&rule_css_text(rule));
    }
    out.push_str("\n}");
    out
}

pub(crate) fn import_layer_text(import: &ImportRule) -> Option<String> {
    import.layer.as_ref().map(|layer| layer.as_ref().map(layer_name).unwrap_or_default())
}

fn import_css(import: &ImportRule) -> String {
    let mut out = format!("@import {}", url(&import.url));
    match &import.layer {
        Some(Some(name)) => {
            out.push_str(" layer(");
            out.push_str(&layer_name(name));
            out.push(')');
        }
        Some(None) => out.push_str(" layer"),
        None => {}
    }
    if let Some((_, text)) = &import.supports {
        out.push_str(" supports(");
        out.push_str(text);
        out.push(')');
    }
    let media = import.media.to_css();
    if !media.is_empty() {
        out.push(' ');
        out.push_str(&media);
    }
    out.push(';');
    out
}

pub(crate) fn scope_prelude(rule: &Rule) -> (Option<String>, Option<String>) {
    match rule {
        Rule::Scope { scope, implicit_start, .. } => {
            let start = if *implicit_start { None } else { scope.start.as_ref().map(|s| s.to_css()) };
            (start, scope.end.as_ref().map(|s| s.to_css()))
        }
        _ => (None, None),
    }
}

fn other_css(other: &OtherRule) -> String {
    let mut head = String::new();
    match other.kind {
        OtherKind::CounterStyle => {
            head.push_str("@counter-style ");
            write_ident(&mut head, &other.prelude);
        }
        OtherKind::Page => {
            head.push_str("@page");
            if !other.prelude.is_empty() {
                head.push(' ');
                head.push_str(&other.prelude);
            }
        }
        OtherKind::FontFeatureValues => {
            head.push_str("@font-feature-values ");
            head.push_str(&other.prelude);
        }
        OtherKind::FontPaletteValues => {
            head.push_str("@font-palette-values ");
            write_ident(&mut head, &other.prelude);
        }
        OtherKind::ViewTransition => head.push_str("@view-transition"),
    }
    let mut body: Vec<String> = Vec::new();
    let declarations = if other.kind == OtherKind::Page { super::page::css_text(&other.descriptors) } else { other.descriptors.css_text() };
    if !declarations.is_empty() {
        body.push(declarations);
    }
    for (name, descriptors) in &other.feature_values {
        body.push(braces(&format!("@{name}"), &descriptors.css_text()));
    }
    for rule in &other.rules {
        body.push(rule_css_text(rule));
    }
    braces(&head, &body.join(" "))
}

pub(crate) fn font_face_css(descriptors: &Descriptors) -> String {
    descriptors.css_text()
}

pub(crate) fn keyframe_css(block: &KeyframeBlock) -> String {
    braces(&key_text(&block.offsets), &keyframe_block_css(block).css_text())
}

pub(crate) fn keyframes_css(rule: &KeyframesRule) -> String {
    let mut out = format!("@keyframes {} {{", keyframes_name(&rule.name));
    for block in &rule.blocks {
        out.push_str("\n  ");
        out.push_str(&keyframe_css(block));
    }
    out.push_str("\n}");
    out
}

pub(crate) fn property_css(name: &str, registration: &crate::properties::registry::Registration, initial: Option<&str>) -> String {
    let mut out = String::from("@property ");
    write_ident(&mut out, name);
    out.push_str(" { syntax: ");
    out.push_str(&string(&registration.syntax_text));
    out.push_str("; inherits: ");
    out.push_str(if registration.inherits { "true" } else { "false" });
    out.push(';');
    if let Some(initial) = initial {
        out.push_str(" initial-value: ");
        out.push_str(initial);
        out.push(';');
    }
    out.push_str(" }");
    out
}

pub(crate) fn rule_css_text(rule: &Rule) -> String {
    match rule {
        Rule::Style(style) => style_rule_css(style),
        Rule::Media { media, rules } => group(&format!("@media {}", media.to_css()), rules),
        Rule::Supports { text, rules, .. } => group(&format!("@supports {text}"), rules),
        Rule::LayerBlock { name, rules } => match name {
            Some(name) => group(&format!("@layer {}", layer_name(name)), rules),
            None => group("@layer", rules),
        },
        Rule::Scope { rules, .. } => {
            let mut head = String::from("@scope");
            let (start, end) = scope_prelude(rule);
            if let Some(start) = start {
                head.push_str(&format!(" ({start})"));
            }
            if let Some(end) = end {
                head.push_str(&format!(" to ({end})"));
            }
            group(&head, rules)
        }
        Rule::Container { rule, rules } => group(&format!("@container {}", rule.text), rules),
        Rule::StartingStyle { rules } => group("@starting-style", rules),
        Rule::LayerStatement(names) => format!("@layer {};", names.iter().map(layer_name).collect::<Vec<_>>().join(", ")),
        Rule::Import(import) => import_css(import),
        Rule::Namespace { prefix, url: namespace } => {
            let mut out = String::from("@namespace ");
            if let Some(prefix) = prefix {
                write_ident(&mut out, prefix);
                out.push(' ');
            }
            out.push_str(&url(namespace));
            out.push(';');
            out
        }
        Rule::Property { name, registration, initial } => property_css(name.as_str(), registration, initial.as_deref()),
        Rule::Keyframes(k) => keyframes_css(k),
        Rule::FontFace(face) => braces("@font-face", &font_face_css(&face.descriptors)),
        Rule::PositionTry { name, block } => {
            let mut head = String::from("@position-try ");
            write_ident(&mut head, name);
            braces(&head, &block.css_text())
        }
        Rule::Function { signature, rules } => braces(&signature.css_text(), &rules.iter().map(rule_css_text).collect::<Vec<_>>().join(" ")),
        Rule::FunctionDeclarations(declarations) => declarations.css_text(),
        Rule::Margin { name, descriptors } => braces(&format!("@{name}"), &descriptors.css_text()),
        Rule::Other(other) => other_css(other),
    }
}

pub(crate) fn sheet_css_text(sheet: &Stylesheet) -> String {
    sheet.rules.iter().map(rule_css_text).collect::<Vec<_>>().join("\n")
}

pub(crate) fn node_css_text(node: &NodeRef) -> String {
    match node {
        NodeRef::Rule(rule) => rule_css_text(rule),
        NodeRef::Keyframe(block) => keyframe_css(block),
    }
}

const FEATURE_ATTRIBUTES: [(&str, &str); 7] = [
    ("annotation", "annotation"),
    ("ornaments", "ornaments"),
    ("stylistic", "stylistic"),
    ("swash", "swash"),
    ("character-variant", "characterVariant"),
    ("styleset", "styleset"),
    ("historical-forms", "historicalForms"),
];

fn unescaped(ident: &str) -> String {
    cssparser::Parser::new(ident).expect_ident_cloned().map_or_else(|_| ident.to_owned(), |ident| ident.to_string())
}

fn descriptor_attributes(descriptors: &Descriptors, names: &[(&'static str, &'static str)]) -> Vec<(&'static str, String)> {
    names.iter().filter_map(|(attribute, name)| descriptors.get(name).map(|d| (*attribute, d.value.to_string()))).collect()
}

const COUNTER_STYLE_ATTRIBUTES: &[(&str, &str)] = &[
    ("system", "system"),
    ("symbols", "symbols"),
    ("additiveSymbols", "additive-symbols"),
    ("negative", "negative"),
    ("prefix", "prefix"),
    ("suffix", "suffix"),
    ("range", "range"),
    ("pad", "pad"),
    ("speakAs", "speak-as"),
    ("fallback", "fallback"),
];

const PALETTE_ATTRIBUTES: &[(&str, &str)] = &[("fontFamily", "font-family"), ("basePalette", "base-palette"), ("overrideColors", "override-colors")];

const VIEW_TRANSITION_ATTRIBUTES: &[(&str, &str)] = &[("navigation", "navigation"), ("types", "types")];

pub(crate) fn rule_info(node: &NodeRef) -> crate::cssom::CssRuleInfo {
    crate::cssom::CssRuleInfo { css_text: node_css_text(node), ..rule_summary(node) }
}

pub(crate) fn rule_summary(node: &NodeRef) -> crate::cssom::CssRuleInfo {
    let rule = match node {
        NodeRef::Keyframe(block) => {
            return crate::cssom::CssRuleInfo {
                interface: "CSSKeyframeRule",
                rule_type: KEYFRAME_RULE,
                css_text: String::new(),
                has_child_rules: false,
                has_style: true,
                has_style_sheet: false,
                attributes: vec![("keyText", key_text(&block.offsets))],
            };
        }
        NodeRef::Rule(rule) => *rule,
    };
    let (interface, rule_type, attributes): (&'static str, u16, Vec<(&'static str, String)>) = match rule {
        Rule::Style(style) if style.declarations_only => ("CSSNestedDeclarations", 0, Vec::new()),
        Rule::Style(style) => ("CSSStyleRule", STYLE_RULE, vec![("selectorText", selector_text(style))]),
        Rule::Media { media, .. } => ("CSSMediaRule", MEDIA_RULE, vec![("conditionText", media.to_css())]),
        Rule::Supports { text, .. } => ("CSSSupportsRule", SUPPORTS_RULE, vec![("conditionText", text.to_string())]),
        Rule::LayerBlock { name, .. } => ("CSSLayerBlockRule", 0, vec![("name", name.as_ref().map(layer_name).unwrap_or_default())]),
        Rule::Scope { .. } => {
            let (start, end) = scope_prelude(rule);
            let mut attributes = Vec::new();
            if let Some(start) = start {
                attributes.push(("start", start));
            }
            if let Some(end) = end {
                attributes.push(("end", end));
            }
            ("CSSScopeRule", 0, attributes)
        }
        Rule::Container { rule, .. } => {
            let mut attributes = vec![("conditionText", rule.text.to_string())];
            if let [only] = rule.conditions.as_slice() {
                let (name, query) = only.parts();
                let mut ident = String::new();
                if !name.is_empty() {
                    write_ident(&mut ident, &name);
                }
                attributes.push(("containerName", ident));
                attributes.push(("containerQuery", query));
            }
            ("CSSContainerRule", 0, attributes)
        }
        Rule::StartingStyle { .. } => ("CSSStartingStyleRule", 0, Vec::new()),
        Rule::LayerStatement(names) => ("CSSLayerStatementRule", 0, vec![("nameList", names.iter().map(layer_name).collect::<Vec<_>>().join(", "))]),
        Rule::Import(import) => {
            let mut attributes = vec![("href", import.url.to_string()), ("media", import.media.to_css())];
            if let Some(layer) = import_layer_text(import) {
                attributes.push(("layerName", layer));
            }
            if let Some((_, text)) = &import.supports {
                attributes.push(("supportsText", text.to_string()));
            }
            ("CSSImportRule", IMPORT_RULE, attributes)
        }
        Rule::Namespace { prefix, url } => {
            ("CSSNamespaceRule", NAMESPACE_RULE, vec![("namespaceURI", url.to_string()), ("prefix", prefix.as_deref().unwrap_or_default().to_owned())])
        }
        Rule::Property { name, registration, initial } => {
            let mut attributes = vec![
                ("name", name.as_str().to_owned()),
                ("syntax", registration.syntax_text.to_string()),
                ("inherits", if registration.inherits { "true" } else { "false" }.to_owned()),
            ];
            if let Some(initial) = initial {
                attributes.push(("initialValue", initial.to_string()));
            }
            ("CSSPropertyRule", 0, attributes)
        }
        Rule::Keyframes(k) => ("CSSKeyframesRule", KEYFRAMES_RULE, vec![("name", k.name.to_string())]),
        Rule::FontFace(_) => ("CSSFontFaceRule", FONT_FACE_RULE, Vec::new()),
        Rule::PositionTry { name, .. } => ("CSSPositionTryRule", 0, vec![("name", name.to_string())]),
        Rule::Function { signature, .. } => {
            let mut attributes = vec![("name", signature.name.as_str().to_owned()), ("returnType", super::function::type_text(signature.returns.as_ref()))];
            for parameter in &signature.parameters {
                attributes.push(("parameterName", parameter.name.as_str().to_owned()));
                attributes.push(("parameterType", super::function::type_text(parameter.kind.as_ref())));
                if let Some(default) = &parameter.default {
                    let mut text = String::new();
                    default.to_css(&mut text);
                    attributes.push(("parameterDefault", text));
                }
            }
            ("CSSFunctionRule", 0, attributes)
        }
        Rule::FunctionDeclarations(_) => ("CSSFunctionDeclarations", 0, Vec::new()),
        Rule::Margin { name, .. } => ("CSSMarginRule", MARGIN_RULE, vec![("name", name.to_string())]),
        Rule::Other(other) => match other.kind {
            OtherKind::CounterStyle => {
                let mut attributes = vec![("name", other.prelude.to_string())];
                attributes.extend(descriptor_attributes(&other.descriptors, COUNTER_STYLE_ATTRIBUTES));
                ("CSSCounterStyleRule", COUNTER_STYLE_RULE, attributes)
            }
            OtherKind::Page => ("CSSPageRule", PAGE_RULE, vec![("selectorText", other.prelude.to_string())]),
            OtherKind::FontFeatureValues => {
                let mut attributes = vec![("fontFamily", other.prelude.to_string())];
                for (block, values) in &other.feature_values {
                    let Some((_, attribute)) = FEATURE_ATTRIBUTES.iter().find(|(name, _)| **name == **block) else { continue };
                    attributes.extend(values.0.iter().map(|d| (*attribute, format!("{}: {}", d.value, unescaped(&d.name)))));
                }
                ("CSSFontFeatureValuesRule", FONT_FEATURE_VALUES_RULE, attributes)
            }
            OtherKind::FontPaletteValues => {
                let mut attributes = vec![("name", other.prelude.to_string())];
                attributes.extend(descriptor_attributes(&other.descriptors, PALETTE_ATTRIBUTES));
                ("CSSFontPaletteValuesRule", 0, attributes)
            }
            OtherKind::ViewTransition => ("CSSViewTransitionRule", 0, descriptor_attributes(&other.descriptors, VIEW_TRANSITION_ATTRIBUTES)),
        },
    };
    let has_style = matches!(rule, Rule::Style(_) | Rule::FontFace(_) | Rule::PositionTry { .. } | Rule::FunctionDeclarations(_) | Rule::Margin { .. })
        || matches!(rule, Rule::Other(other) if other.kind == OtherKind::Page);
    let is_import = matches!(rule, Rule::Import(_));
    crate::cssom::CssRuleInfo {
        interface,
        rule_type,
        css_text: String::new(),
        has_child_rules: !is_import && children(rule).is_some(),
        has_style,
        has_style_sheet: matches!(rule, Rule::Import(import) if import.loaded().is_some()),
        attributes,
    }
}

pub(crate) enum ListMut<'a> {
    Rules(&'a mut Vec<Rule>),
    Keyframes(&'a mut std::sync::Arc<KeyframesRule>),
}

fn children_mut(rule: &mut Rule) -> Option<ListMut<'_>> {
    match rule {
        Rule::Style(style) if !style.declarations_only => Some(ListMut::Rules(&mut style.nested)),
        Rule::Media { rules, .. }
        | Rule::Supports { rules, .. }
        | Rule::LayerBlock { rules, .. }
        | Rule::Scope { rules, .. }
        | Rule::Container { rules, .. }
        | Rule::StartingStyle { rules }
        | Rule::Function { rules, .. } => Some(ListMut::Rules(rules)),
        Rule::Other(other) if other.kind == OtherKind::Page => Some(ListMut::Rules(&mut other.rules)),
        Rule::Keyframes(k) => Some(ListMut::Keyframes(k)),
        Rule::Import(import) => import.readable_mut().map(|loaded| ListMut::Rules(&mut loaded.sheet.rules)),
        _ => None,
    }
}

pub(crate) fn resolve_list_mut<'a>(sheet: &'a mut Stylesheet, path: &[usize]) -> Option<ListMut<'a>> {
    let mut list = ListMut::Rules(&mut sheet.rules);
    for &index in path {
        let ListMut::Rules(rules) = list else { return None };
        list = children_mut(rules.get_mut(index)?)?;
    }
    Some(list)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListKind {
    TopLevel,
    Nested,
    Keyframes,
    Page,
}

pub(crate) fn insert_context(sheet: &Stylesheet, path: &[usize]) -> Option<(super::InsertContext, ListKind)> {
    let mut ctx = super::InsertContext {
        namespaces: sheet.namespaces.clone(),
        nest: None,
        in_style_rule: false,
        in_function: false,
        scope: None,
        top_level: true,
        depth: path.len(),
    };
    let mut kind = ListKind::TopLevel;
    let mut rules: &[Rule] = &sheet.rules;
    for &index in path {
        let rule = rules.get(index)?;
        ctx.top_level = false;
        kind = ListKind::Nested;
        match rule {
            Rule::Style(style) if !style.declarations_only => {
                let nest = crate::selectors::Nest::new(style.selectors.clone(), style.nest.clone());
                ctx.nest = Some((std::sync::Arc::new(nest), false));
                ctx.in_style_rule = true;
                ctx.scope = style.scope.clone();
            }
            Rule::Scope { scope, .. } => {
                ctx.nest = Some((scope.root_nest.clone(), true));
                ctx.scope = Some(scope.clone());
            }
            Rule::Keyframes(_) => kind = ListKind::Keyframes,
            Rule::Function { .. } => ctx.in_function = true,
            Rule::Other(other) if other.kind == OtherKind::Page => kind = ListKind::Page,
            Rule::Import(import) => {
                let loaded = import.readable()?;
                ctx.namespaces = loaded.sheet.namespaces.clone();
                ctx.nest = None;
                ctx.in_style_rule = false;
                ctx.in_function = false;
                ctx.scope = None;
                ctx.top_level = true;
                kind = ListKind::TopLevel;
            }
            _ => {}
        }
        match children(rule)? {
            ListRef::Rules(list) => rules = list,
            ListRef::Keyframes(_) => rules = &[],
        }
    }
    Some((ctx, kind))
}

pub(crate) fn import_prefix(sheet: &Stylesheet, path: &[usize]) -> usize {
    let mut current = sheet;
    let mut depth = 0;
    for &index in path {
        match current.rules.get(index) {
            Some(Rule::Import(import)) => match import.loaded() {
                Some(loaded) => {
                    current = &loaded.sheet;
                    depth += 1;
                }
                None => break,
            },
            _ => break,
        }
    }
    depth
}

pub(crate) fn owner_mut<'a>(sheet: &'a mut Stylesheet, path: &[usize]) -> Option<&'a mut Stylesheet> {
    let depth = import_prefix(sheet, path);
    let mut current = sheet;
    for &index in path.get(..depth)? {
        let Some(Rule::Import(import)) = current.rules.get_mut(index) else { return None };
        current = &mut import.loaded_mut()?.sheet;
    }
    Some(current)
}

pub(crate) fn resolve_rule_mut<'a>(sheet: &'a mut Stylesheet, path: &[usize]) -> Option<&'a mut Rule> {
    let (index, parent) = path.split_last()?;
    match resolve_list_mut(sheet, parent)? {
        ListMut::Rules(rules) => rules.get_mut(*index),
        ListMut::Keyframes(_) => None,
    }
}
