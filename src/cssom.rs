#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CssomError {
    NotFound,
    Syntax,
    IndexSize,
    HierarchyRequest,
    InvalidState,
    NotSupported,
    Limit,
}

impl CssomError {
    pub fn dom_exception_name(self) -> &'static str {
        match self {
            CssomError::NotFound => "NotFoundError",
            CssomError::Syntax => "SyntaxError",
            CssomError::IndexSize => "IndexSizeError",
            CssomError::HierarchyRequest => "HierarchyRequestError",
            CssomError::InvalidState => "InvalidStateError",
            CssomError::NotSupported => "NotSupportedError",
            CssomError::Limit => "QuotaExceededError",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssRuleInfo {
    pub interface: &'static str,
    pub rule_type: u16,
    pub css_text: String,
    pub has_child_rules: bool,
    pub has_style: bool,
    pub has_style_sheet: bool,
    pub attributes: Vec<(&'static str, String)>,
}

impl CssRuleInfo {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRequest {
    pub path: Vec<usize>,
    pub url: String,
}
