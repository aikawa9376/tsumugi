//! Code coloured by what its words are, from a lexer that knows the shape of
//! a language family rather than each language's grammar: comments, strings,
//! numbers and keywords.

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TokenKind {
    Plain,
    Comment,
    String,
    Number,
    Keyword,
    /// A name that begins in upper case.
    Type,
    /// A line a diff adds.
    Added,
    /// A line a diff removes.
    Removed,
}

/// A piece of code. Taken in order, the pieces make the code again.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
}

/// The longest text, in bytes, that is coloured by its words. A longer one is
/// left plain: the pieces cross to the app and are drawn there.
const MAX_TEXT: usize = 64 * 1024;
/// The longest a diff may be, in bytes, to be coloured by its lines.
const MAX_DIFF: usize = 256 * 1024;
/// The longest a line may be, in bytes, to be coloured by its words; minified
/// code is one line of tens of thousands.
const MAX_LINE: usize = 2_000;
/// The most pieces a text is made into before the rest is left plain.
const MAX_PIECES: usize = 8_192;

/// What a family of languages writes alike.
struct Family {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: &'static [&'static str],
    /// Names that begin in upper case are types.
    types: bool,
    /// Keywords are matched without regard to case.
    insensitive: bool,
}

const C_LIKE: &[&str] = &[
    "abstract",
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "crate",
    "data",
    "default",
    "defer",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "extern",
    "false",
    "final",
    "finally",
    "fn",
    "for",
    "from",
    "fun",
    "func",
    "function",
    "go",
    "if",
    "impl",
    "implements",
    "import",
    "in",
    "interface",
    "is",
    "let",
    "loop",
    "match",
    "mod",
    "module",
    "mut",
    "namespace",
    "new",
    "null",
    "nil",
    "object",
    "of",
    "override",
    "package",
    "private",
    "protected",
    "pub",
    "public",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "throws",
    "trait",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "unsafe",
    "use",
    "val",
    "var",
    "void",
    "when",
    "where",
    "while",
    "with",
    "yield",
    "int",
    "i32",
    "i64",
    "u8",
    "u32",
    "u64",
    "usize",
    "bool",
    "str",
    "string",
    "char",
    "float",
    "double",
    "long",
    "short",
];

const SCRIPT: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del",
    "do", "done", "elif", "else", "end", "esac", "except", "export", "false", "fi", "finally",
    "for", "from", "function", "global", "if", "import", "in", "is", "lambda", "let", "local",
    "None", "nonlocal", "not", "or", "pass", "raise", "return", "self", "then", "true", "True",
    "False", "try", "until", "while", "with", "yield", "nil", "module", "require", "puts", "begin",
    "rescue", "unless", "when",
];

const SQL: &[&str] = &[
    "select",
    "from",
    "where",
    "insert",
    "into",
    "values",
    "update",
    "set",
    "delete",
    "create",
    "table",
    "drop",
    "alter",
    "join",
    "left",
    "right",
    "inner",
    "outer",
    "on",
    "group",
    "by",
    "order",
    "having",
    "limit",
    "offset",
    "and",
    "or",
    "not",
    "null",
    "as",
    "distinct",
    "union",
    "index",
    "primary",
    "key",
    "foreign",
    "references",
    "default",
    "in",
    "is",
    "like",
    "between",
    "exists",
    "case",
    "when",
    "then",
    "else",
    "end",
    "true",
    "false",
    "with",
];

const DATA: &[&str] = &["true", "false", "null", "yes", "no", "on", "off"];

const CSS: &[&str] = &[
    "important",
    "inherit",
    "initial",
    "none",
    "auto",
    "var",
    "calc",
];

const NONE: &[&str] = &[];

const HCL: &[&str] = &[
    "data",
    "dynamic",
    "false",
    "for",
    "for_each",
    "if",
    "in",
    "locals",
    "module",
    "null",
    "output",
    "provider",
    "resource",
    "terraform",
    "true",
    "variable",
];

fn family(language: &str) -> Option<Family> {
    let c_like = |keywords| Family {
        line_comments: &["//"],
        block_comment: Some(("/*", "*/")),
        quotes: &['"', '\'', '`'],
        keywords,
        types: true,
        insensitive: false,
    };
    let hash = |keywords| Family {
        line_comments: &["#"],
        block_comment: None,
        quotes: &['"', '\''],
        keywords,
        types: false,
        insensitive: false,
    };
    Some(match language {
        "rust" | "rs" | "typescript" | "ts" | "tsx" | "javascript" | "js" | "jsx" | "mjs"
        | "cjs" | "mts" | "cts" | "go" | "golang" | "java" | "kotlin" | "kt" | "kts" | "swift"
        | "c" | "h" | "cpp" | "c++" | "cc" | "hpp" | "cs" | "csharp" | "php" | "scala" | "dart"
        | "gradle" | "groovy" | "protobuf" | "proto" | "graphql" | "zig" | "objc" => c_like(C_LIKE),
        "python" | "py" | "ruby" | "rb" | "bash" | "sh" | "shell" | "zsh" | "fish" | "console"
        | "perl" | "r" | "elixir" | "ex" | "exs" | "nix" | "makefile" | "make" | "dockerfile"
        | "docker" | "containerfile" | "powershell" | "ps1" => hash(SCRIPT),
        "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "properties" | "env" => hash(DATA),
        "json" | "jsonc" | "json5" => Family {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"'],
            keywords: DATA,
            types: false,
            insensitive: false,
        },
        "sql" => Family {
            line_comments: &["--"],
            block_comment: Some(("/*", "*/")),
            quotes: &['\'', '"'],
            keywords: SQL,
            types: false,
            insensitive: true,
        },
        "lua" => Family {
            line_comments: &["--"],
            block_comment: Some(("--[[", "]]")),
            quotes: &['"', '\''],
            keywords: SCRIPT,
            types: false,
            insensitive: false,
        },
        "vim" | "vimscript" => Family {
            line_comments: &["\""],
            block_comment: None,
            quotes: &['\''],
            keywords: SCRIPT,
            types: false,
            insensitive: false,
        },
        "css" | "scss" | "less" => Family {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"', '\''],
            keywords: CSS,
            types: false,
            insensitive: false,
        },
        "hcl" | "tf" | "terraform" | "tfvars" => Family {
            line_comments: &["#", "//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"'],
            keywords: HCL,
            types: false,
            insensitive: false,
        },
        "html" | "xml" | "svg" | "vue" | "svelte" | "astro" | "plist" => Family {
            line_comments: &[],
            block_comment: Some(("<!--", "-->")),
            quotes: &['"', '\''],
            keywords: NONE,
            types: false,
            insensitive: false,
        },
        _ => return None,
    })
}

/// `text` as the pieces a language colours; a language not known, and any
/// text it cannot tell, is left as one plain piece.
#[uniffi::export]
pub fn highlight(text: String, language: Option<String>) -> Vec<Token> {
    let language = language.map(|l| l.to_ascii_lowercase());
    let tokens = match language.as_deref() {
        Some("diff" | "patch") if text.len() <= MAX_DIFF => diff(&text),
        Some(language) if text.len() <= MAX_TEXT => match family(language) {
            Some(family) => lex(&text, &family, matches!(language, "rust" | "rs")),
            None => vec![piece(TokenKind::Plain, &text)],
        },
        _ => vec![piece(TokenKind::Plain, &text)],
    };
    merged(tokens)
}

fn piece(kind: TokenKind, text: &str) -> Token {
    Token {
        kind,
        text: text.into(),
    }
}

fn diff(text: &str) -> Vec<Token> {
    text.split_inclusive('\n')
        .map(|line| {
            let kind = if line.starts_with("+++") || line.starts_with("---") {
                TokenKind::Comment
            } else if line.starts_with('+') {
                TokenKind::Added
            } else if line.starts_with('-') {
                TokenKind::Removed
            } else if line.starts_with("@@") {
                TokenKind::Keyword
            } else {
                TokenKind::Plain
            };
            piece(kind, line)
        })
        .collect()
}

fn lex(text: &str, family: &Family, rust: bool) -> Vec<Token> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut plain = 0;
    let bytes = text;
    // Puts down the plain text since the last piece, then the piece.
    macro_rules! put {
        ($from:expr, $to:expr, $kind:expr) => {{
            if plain < $from {
                out.push(piece(TokenKind::Plain, &bytes[plain..$from]));
            }
            out.push(piece($kind, &bytes[$from..$to]));
            plain = $to;
        }};
    }
    // Where the line `at` is on ends; a line too long is skipped, so it stays
    // plain.
    let mut line_end = 0;
    while at < text.len() && out.len() < MAX_PIECES {
        if at >= line_end {
            line_end = text[at..].find('\n').map_or(text.len(), |n| at + n);
            if line_end - at > MAX_LINE {
                at = line_end;
                continue;
            }
        }
        let rest = &text[at..];
        let Some(c) = rest.chars().next() else { break };
        if family.line_comments.iter().any(|m| rest.starts_with(m)) {
            let end = rest.find('\n').map_or(text.len(), |n| at + n);
            put!(at, end, TokenKind::Comment);
            at = end;
        } else if let Some((open, close)) = family
            .block_comment
            .filter(|(open, _)| rest.starts_with(open))
        {
            let end = rest[open.len()..]
                .find(close)
                .map_or(text.len(), |n| at + open.len() + n + close.len());
            put!(at, end, TokenKind::Comment);
            at = end;
        } else if rust && c == '\'' && lifetime(rest) {
            at += 1;
        } else if family.quotes.contains(&c) {
            let end = string_end(rest, c).map_or(text.len(), |n| at + n);
            put!(at, end, TokenKind::String);
            at = end;
        } else if c.is_ascii_digit() {
            let word = rest
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '_'))
                .unwrap_or(rest.len());
            // A number ends before a dot that is not followed by a digit.
            let word = rest[..word].trim_end_matches('.').len();
            put!(at, at + word, TokenKind::Number);
            at += word;
        } else if c.is_alphabetic() || c == '_' {
            let word = rest
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .unwrap_or(rest.len());
            let name = &rest[..word];
            let keyword = family.keywords.iter().any(|k| {
                if family.insensitive {
                    k.eq_ignore_ascii_case(name)
                } else {
                    *k == name
                }
            });
            if keyword {
                put!(at, at + word, TokenKind::Keyword);
            } else if family.types && c.is_uppercase() {
                put!(at, at + word, TokenKind::Type);
            }
            at += word;
        } else {
            at += c.len_utf8();
        }
    }
    if plain < text.len() {
        out.push(piece(TokenKind::Plain, &text[plain..]));
    }
    out
}

/// Whether the quote `rest` begins with marks a lifetime, as Rust's `'a`
/// does, rather than opens a character.
fn lifetime(rest: &str) -> bool {
    let name = &rest[1..];
    let word = name
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(name.len());
    word > 0 && !name.starts_with(|c: char| c.is_ascii_digit()) && !name[word..].starts_with('\'')
}

/// Where the string `rest` opens with `quote` ends, backslashes escaping;
/// a string left open ends with its line, except one in backquotes.
fn string_end(rest: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (n, c) in rest.char_indices().skip(1) {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return Some(n + c.len_utf8());
        } else if c == '\n' && quote != '`' {
            return Some(n);
        }
    }
    None
}

/// Neighbouring pieces of one kind as one.
fn merged(tokens: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    for token in tokens {
        match out.last_mut() {
            Some(last) if last.kind == token.kind => last.text.push_str(&token.text),
            _ => out.push(token),
        }
    }
    out
}

#[cfg(test)]
mod tests;
