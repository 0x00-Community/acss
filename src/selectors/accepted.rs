use std::sync::LazyLock;

use super::Pseudo;
use crate::properties::{LonghandId, LonghandSet};

struct Accepted {
    names: &'static [&'static str],
    prefixes: &'static [&'static str],
}

const MARKER: Accepted = Accepted {
    names: &[
        "line-height",
        "white-space-collapse",
        "text-wrap-mode",
        "text-wrap-style",
        "color",
        "text-autospace",
        "text-combine-upright",
        "text-orientation",
        "unicode-bidi",
        "direction",
        "content",
        "quotes",
        "hyphens",
        "letter-spacing",
        "line-break",
        "overflow-wrap",
        "tab-size",
        "text-transform",
        "word-break",
        "word-spacing",
        "text-decoration-skip-ink",
        "text-shadow",
        "cursor",
    ],
    prefixes: &["font-", "animation-", "transition-", "text-emphasis-"],
};

const FIRST_LINE: Accepted = Accepted {
    names: &[
        "line-height",
        "color",
        "opacity",
        "letter-spacing",
        "word-spacing",
        "text-autospace",
        "text-justify",
        "text-shadow",
        "text-transform",
        "alignment-baseline",
        "baseline-shift",
        "baseline-source",
        "dominant-baseline",
        "ruby-position",
        "-webkit-font-smoothing",
        "-webkit-text-fill-color",
        "visibility",
    ],
    prefixes: &["font-", "background-", "animation-", "text-decoration-", "text-underline-", "text-emphasis-", "-webkit-text-stroke-"],
};

const FIRST_LETTER: Accepted = Accepted {
    names: &["float", "box-shadow", "box-decoration-break", "initial-letter", "initial-letter-align", "initial-letter-wrap"],
    prefixes: &["margin-top", "margin-right", "margin-bottom", "margin-left", "margin-block-", "margin-inline-", "padding-", "border-"],
};

const NOT_OF_FIRST_LETTER: &[&str] = &["border-collapse", "border-spacing", "ruby-position"];

const SELECTION: Accepted = Accepted { names: &["color", "background-color", "text-shadow"], prefixes: &["text-decoration-", "text-underline-"] };

const CUE: Accepted = Accepted {
    names: &["color", "opacity", "visibility", "text-shadow", "line-height", "white-space-collapse", "text-wrap-mode", "text-combine-upright", "ruby-position"],
    prefixes: &["font-", "background-", "outline-", "text-decoration-", "transition-", "animation-"],
};

impl Accepted {
    fn has(&self, name: &str) -> bool {
        self.names.contains(&name) || self.prefixes.iter().any(|prefix| name.starts_with(prefix))
    }
}

fn set_of(accepts: impl Fn(&str) -> bool) -> LonghandSet {
    let mut set = LonghandSet::EMPTY;
    for id in LonghandId::ALL {
        if accepts(id.name()) {
            set.insert(id);
        }
    }
    set
}

pub(crate) fn accepted_by_cues() -> &'static LonghandSet {
    static OF_CUE: LazyLock<LonghandSet> = LazyLock::new(|| set_of(|name| CUE.has(name)));
    &OF_CUE
}

impl Pseudo {
    pub(crate) fn accepted(self) -> Option<&'static LonghandSet> {
        static OF_MARKER: LazyLock<LonghandSet> = LazyLock::new(|| set_of(|name| MARKER.has(name)));
        static OF_FIRST_LINE: LazyLock<LonghandSet> = LazyLock::new(|| set_of(|name| FIRST_LINE.has(name)));
        static OF_FIRST_LETTER: LazyLock<LonghandSet> =
            LazyLock::new(|| set_of(|name| (FIRST_LINE.has(name) || FIRST_LETTER.has(name)) && !NOT_OF_FIRST_LETTER.contains(&name)));
        static OF_SELECTION: LazyLock<LonghandSet> = LazyLock::new(|| set_of(|name| SELECTION.has(name)));
        match self {
            Pseudo::Marker => Some(&OF_MARKER),
            Pseudo::FirstLine => Some(&OF_FIRST_LINE),
            Pseudo::FirstLetter => Some(&OF_FIRST_LETTER),
            Pseudo::Selection | Pseudo::Highlight => Some(&OF_SELECTION),
            _ => None,
        }
    }
}
