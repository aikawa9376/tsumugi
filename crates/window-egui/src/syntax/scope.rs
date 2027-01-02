//! What of a program a line is in: functions, types and headings, by name.

use std::ops::Range;
use tree_sitter::{Language, Node, Tree};

/// A named part of a file, from its first line to after its last, counted
/// from zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scope {
    pub lines: Range<usize>,
    /// As `fn run`, `impl Split` or `Installing`.
    pub label: String,
}

/// The longest a label is, in characters.
const MAX_LABEL: usize = 80;

/// The nodes that are such a part, whatever the language.
const KINDS: &[&str] = &[
    // Rust
    "function_item",
    "impl_item",
    "trait_item",
    "struct_item",
    "enum_item",
    "union_item",
    "mod_item",
    "macro_definition",
    // JavaScript and TypeScript, and others that call theirs the same
    "function_declaration",
    "generator_function_declaration",
    "method_definition",
    "class_declaration",
    "abstract_class_declaration",
    "interface_declaration",
    "enum_declaration",
    "type_alias_declaration",
    "internal_module",
    "module",
    "variable_declarator",
    // Python, C and C++, shells, PHP
    "function_definition",
    "class_definition",
    "struct_specifier",
    "union_specifier",
    "enum_specifier",
    "class_specifier",
    "namespace_definition",
    "trait_declaration",
    // Kotlin, Java, C#, Go
    "object_declaration",
    "companion_object",
    "method_declaration",
    "constructor_declaration",
    "struct_declaration",
    "record_declaration",
    "namespace_declaration",
    "type_spec",
    // Ruby
    "method",
    "singleton_method",
    "class",
    // Style sheets, TOML, Markdown
    "rule_set",
    "media_statement",
    "table",
    "table_array_element",
    "section",
];

/// Which nodes of a language are a part, by the number of their kind.
pub(crate) fn kinds(language: &Language) -> Vec<bool> {
    (0..language.node_kind_count())
        .map(|id| {
            language.node_kind_is_named(id as u16)
                && language
                    .node_kind_for_id(id as u16)
                    .is_some_and(|kind| KINDS.contains(&kind))
        })
        .collect()
}

/// The parts of the file `tree` is of, each before those inside it.
pub(crate) fn scopes(tree: &Tree, code: &str, kinds: &[bool]) -> Vec<Scope> {
    let mut out = vec![];
    if !kinds.contains(&true) {
        return out;
    }
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if kinds.get(node.kind_id() as usize) == Some(&true)
            && let Some(label) = label(node, code)
        {
            let (start, end) = (node.start_position(), node.end_position());
            // One that takes its line's end with it ends before the next line.
            let last = end.row + usize::from(end.column > 0);
            out.push(Scope {
                lines: start.row..last.max(start.row + 1),
                label,
            });
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return out;
            }
        }
    }
}

fn label(node: Node, code: &str) -> Option<String> {
    let text = |node: Node| code.get(node.byte_range()).unwrap_or_default();
    let field = |name| node.child_by_field_name(name);
    let has_body = || field("body").is_some();
    let label = match node.kind() {
        "impl_item" => {
            let of = text(field("type")?);
            match field("trait") {
                Some(what) => format!("impl {} for {of}", text(what)),
                None => format!("impl {of}"),
            }
        }
        // A mention of the type, as in `struct list *next`.
        "struct_specifier" | "union_specifier" | "enum_specifier" | "class_specifier"
            if !has_body() =>
        {
            return None;
        }
        "variable_declarator" => {
            let value = field("value")?.kind();
            if !matches!(
                value,
                "arrow_function" | "function_expression" | "generator_function"
            ) {
                return None;
            }
            format!("{}()", text(field("name")?))
        }
        "section" => heading(text(node.named_child(0)?))?,
        "rule_set" | "media_statement" | "table" | "table_array_element" => {
            text(node).split(['{', '\n']).next()?.trim_end().to_owned()
        }
        "type_spec" => format!("type {}", text(field("name")?)),
        kind => {
            let (word, name) = named(node, code)?;
            match word {
                Some(word) => format!("{word} {}", text(name)),
                // C and Java name a function by no word.
                None if kind.contains("function")
                    || kind.contains("method")
                    || kind.contains("constructor") =>
                {
                    format!("{}()", text(name))
                }
                None => text(name).to_owned(),
            }
        }
    };
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let short = label.chars().count() <= MAX_LABEL;
    (!label.is_empty()).then(|| match short {
        true => label,
        false => label.chars().take(MAX_LABEL - 1).chain(['…']).collect(),
    })
}

/// The text of a Markdown heading without its marks.
fn heading(line: &str) -> Option<String> {
    let line = line.lines().next()?.trim();
    line.starts_with('#')
        .then(|| line.trim_matches('#').trim().to_owned())
}

/// The word that says what `node` is, as `fn` or `class`, and its name.
fn named<'t>(node: Node<'t>, code: &str) -> Option<(Option<String>, Node<'t>)> {
    let name = node.child_by_field_name("name").or_else(|| {
        // C has the name inside what it declares: `*(*f)(int)`.
        let mut at = node.child_by_field_name("declarator")?;
        while let Some(inner) = at.child_by_field_name("declarator") {
            at = inner;
        }
        Some(at)
    });
    let mut cursor = node.walk();
    let name = name.or_else(|| {
        node.named_children(&mut cursor)
            .find(|child| child.kind().ends_with("identifier"))
    });
    let end = match name {
        Some(name) => name.start_byte(),
        None => node.child_by_field_name("body")?.start_byte(),
    };
    let mut cursor = node.walk();
    let word = node
        .children(&mut cursor)
        .take_while(|child| child.start_byte() < end)
        .filter(|child| !child.is_named())
        .filter_map(|child| code.get(child.byte_range()))
        .filter(|word| {
            let word = word.strip_suffix('!').unwrap_or(word);
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| matches!(c, 'a'..='z' | 'A'..='Z' | '_'))
        })
        .last()
        .map(str::to_owned);
    Some((word, name?))
}
