//! What a file's name says about its language: the colouring, and the sign that starts a comment.

use std::path::Path;

/// The languages to pick from: the highlighter's name, and the one shown.
pub const ALL: [(&str, &str); 19] = [
    ("text", "Teks biasa"),
    ("bash", "Bash / Shell"),
    ("c", "C"),
    ("cpp", "C++"),
    ("css", "CSS"),
    ("go", "Go"),
    ("html", "HTML"),
    ("java", "Java"),
    ("javascript", "JavaScript"),
    ("json", "JSON"),
    ("markdown", "Markdown"),
    ("php", "PHP"),
    ("python", "Python"),
    ("rust", "Rust"),
    ("sql", "SQL"),
    ("toml", "TOML"),
    ("tsx", "TSX"),
    ("typescript", "TypeScript"),
    ("yaml", "YAML"),
];

/// The highlighter's name for the file's language; "text" for prose and everything unknown.
pub fn of(path: Option<&Path>) -> &'static str {
    let Some(path) = path else { return "text" };
    let lower = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    match lower(path.extension()).as_str() {
        "rs" => "rust",
        "py" | "pyw" => "python",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "html" | "htm" | "vue" | "svelte" => "html",
        "css" | "scss" | "less" => "css",
        "json" | "jsonc" | "map" => "json",
        "md" | "markdown" => "markdown",
        "toml" => "toml",
        "yml" | "yaml" => "yaml",
        "sh" | "bash" | "zsh" => "bash",
        "sql" => "sql",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => "cpp",
        "go" => "go",
        "java" => "java",
        "php" => "php",
        _ => match lower(path.file_name()).as_str() {
            "cargo.lock" => "toml",
            ".bashrc" | ".bash_profile" | ".profile" => "bash",
            _ => "text",
        },
    }
}

/// `None`: the language has no comment that runs to the end of the line.
pub fn comment(language: &str, path: Option<&Path>) -> Option<&'static str> {
    Some(match language {
        "python" | "toml" | "yaml" | "bash" => "#",
        "sql" => "--",
        "json" | "html" | "css" => return None,
        "text" => match path.and_then(Path::extension).and_then(|e| e.to_str()).unwrap_or_default().to_lowercase().as_str() {
            "ini" | "reg" | "ahk" | "asm" => ";",
            "bat" | "cmd" => "REM ",
            "lua" | "hs" => "--",
            "ps1" | "psm1" | "rb" | "pl" | "r" | "conf" | "cfg" | "env" | "tf" | "gitignore" => "#",
            _ => "//",
        },
        _ => "//",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(of(Some(Path::new("a/B.RS"))), "rust");
        assert_eq!(of(Some(Path::new("catatan.txt"))), "text");
        assert_eq!(of(None), "text");
        assert_eq!(comment("python", None), Some("#"));
        assert_eq!(comment("text", Some(Path::new("a.ini"))), Some(";"));
        assert_eq!(comment("text", Some(Path::new("a.txt"))), Some("//"));
        assert_eq!(comment("text", None), Some("//"));
        assert_eq!(comment("json", None), None);
        // every language a file name gives can be picked too
        for ext in ["rs", "py", "js", "ts", "tsx", "html", "css", "json", "md", "toml", "yml", "sh", "sql", "c", "cpp", "go", "java", "php"] {
            let language = of(Some(Path::new(&format!("a.{ext}"))));
            assert!(language != "text" && ALL.iter().any(|(l, _)| *l == language), "{ext}");
        }
    }
}
