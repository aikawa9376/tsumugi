//! What a word of code is, and the names queries give it.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) enum Role {
    #[default]
    Plain,
    Comment,
    Keyword,
    Function,
    Type,
    String,
    Number,
    Attribute,
    Punctuation,
    Heading,
    /// A line a diff adds.
    Added,
    /// A line a diff removes.
    Removed,
}

impl Role {
    pub const COUNT: usize = Self::Removed as usize + 1;

    /// The role of a capture by the longest part of its name that has one. A
    /// capture without one colours nothing and lets what it lies on through.
    pub fn of_capture(mut name: &str) -> Option<Self> {
        loop {
            if let Some(role) = Self::named(name) {
                return Some(role);
            }
            name = name.rsplit_once('.')?.0;
        }
    }

    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "variable" => Self::Plain,
            "comment" => Self::Comment,
            "keyword" | "conditional" | "repeat" | "exception" | "include" => Self::Keyword,
            "function" => Self::Function,
            "type" | "constructor" => Self::Type,
            "string" | "character" | "tag" => Self::String,
            "number" | "boolean" | "constant" | "string.escape" | "string.regexp" => Self::Number,
            "attribute" | "function.macro" | "variable.builtin" | "variable.member"
            | "property" | "field" | "tag.attribute" => Self::Attribute,
            "module" | "namespace" | "operator" | "punctuation" | "tag.delimiter" => {
                Self::Punctuation
            }
            "markup.heading" | "markup.link.label" => Self::Heading,
            "markup.raw" => Self::String,
            "markup.raw.block" => Self::Plain,
            "markup.link" => Self::Punctuation,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_takes_the_role_of_the_longest_part_of_its_name() {
        for (name, role) in [
            ("keyword.conditional.ternary", Some(Role::Keyword)),
            ("variable", Some(Role::Plain)),
            ("variable.parameter.builtin", Some(Role::Plain)),
            ("variable.member", Some(Role::Attribute)),
            ("function.macro", Some(Role::Attribute)),
            ("function.method.call", Some(Role::Function)),
            ("string.escape", Some(Role::Number)),
            ("string.special.url", Some(Role::String)),
            ("tag.delimiter", Some(Role::Punctuation)),
            ("markup.heading.1", Some(Role::Heading)),
            ("markup.strong", None),
            ("markup.raw", Some(Role::String)),
            ("markup.raw.block", Some(Role::Plain)),
            ("markup.link.url", Some(Role::Punctuation)),
            ("spell", None),
            ("nospell", None),
            ("_import", None),
        ] {
            assert_eq!(Role::of_capture(name), role, "{name}");
        }
    }
}
