//! What a language is called: by Tree-sitter, by a file's name and in a fence.

use std::{borrow::Cow, path::Path};

/// Tree-sitter's name of a language, then the other words for it: the endings
/// of its files and what fences call it.
const WORDS: &[(&str, &[&str])] = &[
    ("angular", &[]),
    ("astro", &[]),
    ("bash", &["sh", "zsh", "ksh", "shell", "shellscript"]),
    ("blade", &[]),
    ("c", &[]),
    ("c_sharp", &["cs", "csharp", "c#"]),
    ("clojure", &["clj", "cljs", "cljc", "edn"]),
    ("cmake", &[]),
    // As in Neovim, a header is C++, whose grammar reads C too.
    ("cpp", &["c++", "cc", "cxx", "h", "hh", "hpp", "hxx"]),
    ("css", &[]),
    ("d", &[]),
    ("dart", &[]),
    ("desktop", &[]),
    ("diff", &["patch"]),
    ("dockerfile", &["docker", "containerfile"]),
    ("dtd", &[]),
    ("elixir", &["ex", "exs"]),
    ("elm", &[]),
    ("erlang", &["erl", "hrl"]),
    ("fish", &[]),
    ("glimmer", &["hbs", "handlebars"]),
    ("glsl", &["frag", "vert"]),
    ("go", &["golang"]),
    ("graphql", &["gql"]),
    ("groovy", &["gradle"]),
    ("haskell", &["hs"]),
    ("hcl", &[]),
    ("hjson", &[]),
    ("html", &["htm", "xhtml"]),
    ("http", &[]),
    ("ini", &["cfg"]),
    (
        "javascript",
        &["js", "mjs", "cjs", "jsx", "javascriptreact"],
    ),
    // Its grammar reads comments, and Neovim uses it for JSONC too.
    ("json", &["jsonc", "ipynb", "webmanifest"]),
    ("json5", &[]),
    ("julia", &["jl"]),
    ("just", &[]),
    ("kotlin", &["kt", "kts"]),
    ("less", &[]),
    ("lua", &[]),
    ("make", &["makefile", "mk"]),
    ("markdown", &["md", "mdx", "mkd"]),
    ("nix", &[]),
    ("objc", &["m", "mm"]),
    ("ocaml", &["ml"]),
    ("perl", &["pl", "pm"]),
    ("php", &[]),
    ("powershell", &["ps1", "psm1"]),
    ("properties", &[]),
    ("proto", &["protobuf"]),
    ("python", &["py", "pyi", "pyw", "python3"]),
    ("query", &["scm"]),
    ("r", &[]),
    ("rasi", &[]),
    ("ruby", &["rb", "gemspec", "rake"]),
    ("rust", &["rs"]),
    ("scala", &["sbt", "sc"]),
    ("scss", &[]),
    ("sql", &[]),
    ("svelte", &[]),
    ("swift", &[]),
    ("terraform", &["tf", "tfvars"]),
    ("toml", &[]),
    ("tsx", &["typescriptreact"]),
    ("typescript", &["ts", "mts", "cts"]),
    ("vim", &["vimscript"]),
    ("vue", &[]),
    ("xml", &["svg", "plist", "xsd", "xsl", "xslt"]),
    ("xresources", &[]),
    ("yaml", &["yml"]),
    ("zig", &["zon"]),
];

/// Files told by their whole name, in lower case.
const FILES: &[(&str, &[&str])] = &[
    (
        "bash",
        &[
            ".bashrc",
            ".bash_profile",
            ".bash_aliases",
            ".profile",
            ".envrc",
            ".zshrc",
            ".zshenv",
            ".zprofile",
            "pkgbuild",
        ],
    ),
    ("cmake", &["cmakelists.txt"]),
    ("dockerfile", &["dockerfile", "containerfile"]),
    ("editorconfig", &[".editorconfig"]),
    ("git_config", &[".gitconfig", ".gitmodules"]),
    ("git_rebase", &["git-rebase-todo"]),
    ("gitattributes", &[".gitattributes"]),
    ("gitcommit", &["commit_editmsg"]),
    ("gitignore", &[".gitignore", ".dockerignore", ".ignore"]),
    ("groovy", &["jenkinsfile"]),
    ("json", &[".prettierrc", "composer.lock", "flake.lock"]),
    ("just", &["justfile", ".justfile"]),
    ("make", &["makefile", "gnumakefile"]),
    ("nginx", &["nginx.conf"]),
    ("ruby", &["gemfile", "rakefile", "podfile", "vagrantfile"]),
    ("toml", &["cargo.lock", "uv.lock", "poetry.lock", "pipfile"]),
    ("tmux", &["tmux.conf", ".tmux.conf"]),
    ("vim", &[".vimrc"]),
    ("xresources", &[".xresources", ".xdefaults"]),
];

/// The longest a word may be to name a language.
const MAX_NAME: usize = 32;

fn known(word: &str) -> Option<&'static str> {
    WORDS
        .iter()
        .find(|(name, words)| *name == word || words.contains(&word))
        .map(|(name, _)| *name)
}

/// The language of a file by its name, where it is code.
pub(crate) fn of_path(path: &Path) -> Option<&'static str> {
    let file = path.file_name()?.to_str()?.to_ascii_lowercase();
    if let Some((name, _)) = FILES.iter().find(|(_, files)| files.contains(&&*file)) {
        return Some(name);
    }
    if file.ends_with(".blade.php") {
        return Some("blade");
    }
    // `Dockerfile.dev` and `Makefile.am` say it before the dot.
    if let Some((name @ ("dockerfile" | "containerfile" | "makefile"), _)) = file.split_once('.') {
        return known(name);
    }
    known(path.extension()?.to_str()?.to_ascii_lowercase().as_str())
}

/// Tree-sitter's name for what a fence, an ending or Tree-sitter itself calls
/// a language. A word not known here stands for itself, as a parser may be
/// called so. None where it cannot be one: a fence holds anything, and the
/// name becomes part of a path.
pub(crate) fn named(word: &str) -> Option<Cow<'static, str>> {
    let end = |c: char| c.is_whitespace() || matches!(c, ',' | '{' | ':');
    let word = word.trim().split(end).next()?.to_ascii_lowercase();
    if let Some(name) = known(&word) {
        return Some(name.into());
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (!word.is_empty() && word.len() <= MAX_NAME && word.chars().all(plain)).then(|| word.into())
}

/// What the simple lexer calls the nearest language it knows.
pub(crate) fn for_lexer(name: &str) -> &str {
    match name {
        "c_sharp" => "csharp",
        "php_only" | "blade" => "php",
        "hjson" => "json5",
        "glimmer" | "angular" | "dtd" => "html",
        "just" | "cmake" | "gitignore" | "gitattributes" | "tmux" | "nginx" => "make",
        "git_config" | "editorconfig" | "desktop" => "ini",
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_told_by_its_name_then_by_its_ending() {
        for (path, name) in [
            ("src/main.rs", Some("rust")),
            ("a/B.TSX", Some("tsx")),
            ("a.mts", Some("typescript")),
            ("a.cjs", Some("javascript")),
            ("build.gradle.kts", Some("kotlin")),
            ("x.pyi", Some("python")),
            ("x.h", Some("cpp")),
            ("run.zsh", Some("bash")),
            ("ci.yml", Some("yaml")),
            ("README.md", Some("markdown")),
            ("Makefile", Some("make")),
            ("Dockerfile", Some("dockerfile")),
            ("Dockerfile.dev", Some("dockerfile")),
            ("Cargo.toml", Some("toml")),
            ("Cargo.lock", Some("toml")),
            ("CMakeLists.txt", Some("cmake")),
            ("home.blade.php", Some("blade")),
            (".gitignore", Some("gitignore")),
            ("fix.patch", Some("diff")),
            ("notes.txt", None),
            ("table.csv", None),
            ("table.tsv", None),
            ("out.log", None),
            ("x.unheard", None),
            ("LICENSE", None),
            ("", None),
        ] {
            assert_eq!(of_path(Path::new(path)), name, "{path}");
        }
    }

    #[test]
    fn a_fence_names_a_language_by_any_of_its_words() {
        for (word, name) in [
            ("rs", "rust"),
            ("Rust,ignore", "rust"),
            ("ts {1,3}", "typescript"),
            ("c++", "cpp"),
            ("c#", "c_sharp"),
            ("c_sharp", "c_sharp"),
            ("shell", "bash"),
            ("jsx", "javascript"),
            ("console", "console"),
            ("vimdoc", "vimdoc"),
        ] {
            assert_eq!(named(word).as_deref(), Some(name), "{word}");
        }
    }

    #[test]
    fn what_could_leave_the_folder_of_parsers_names_no_language() {
        for word in [
            "",
            "  ",
            "../rust",
            "a/b",
            "a\\b",
            "a.b",
            "a\0",
            "日本",
            &"a".repeat(99),
        ] {
            assert_eq!(named(word), None, "{word:?}");
        }
    }

    #[test]
    fn a_word_stands_for_one_language_only() {
        let mut all: Vec<_> = WORDS
            .iter()
            .flat_map(|(name, words)| words.iter().chain([name]))
            .collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
    }
}
