//! The dependency-free scanner behind `prism nav`: definitions, includes and call sites found by
//! reading lines, for C, C++, C#, Python, Rust and TypeScript/JavaScript. It is what `prism nav`
//! uses when universal-ctags is not installed, and what it uses to look inside one file. It is
//! approximate on purpose: no types, no macro expansion, no multi-line signatures.

/// The language families the scanner reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    C,
    Cpp,
    CSharp,
    Python,
    Rust,
    Script,
}

/// One definition found in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSym {
    pub name: String,
    /// `fn`, `type`, `macro`, `module` or `var`.
    pub kind: &'static str,
    /// 1-based line.
    pub line: usize,
}

/// File extensions (lower case, no dot) worth indexing: everything universal-ctags can name that
/// matters to code projects.
pub const CODE_EXTS: &[&str] = &[
    "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "hxx", "inl", "cs", "py", "pyi", "rs", "ts", "tsx",
    "js", "jsx", "mjs", "cjs", "go", "java", "kt", "swift", "rb", "php", "v", "sv", "svh",
];

fn ext_of(path: &str) -> String {
    path.rsplit('.')
        .next()
        .filter(|e| !e.contains('/') && !e.contains('\\') && *e != path)
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Is this file worth indexing (by extension)?
pub fn is_code_file(path: &str) -> bool {
    CODE_EXTS.contains(&ext_of(path).as_str())
}

/// The language the built-in scanner reads for `path`, if any.
pub fn lang_of(path: &str) -> Option<Lang> {
    Some(match ext_of(path).as_str() {
        "c" | "h" => Lang::C,
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "inl" => Lang::Cpp,
        "cs" => Lang::CSharp,
        "py" | "pyi" => Lang::Python,
        "rs" => Lang::Rust,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => Lang::Script,
        _ => return None,
    })
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The identifier at the start of `s` (empty when there is none).
fn ident_at(s: &str) -> &str {
    let mut chars = s.char_indices();
    match chars.next() {
        Some((_, c)) if is_ident_start(c) || c == '$' => {}
        _ => return "",
    }
    let end = s
        .char_indices()
        .find(|(_, c)| !(is_ident_char(*c) || *c == '$'))
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    &s[..end]
}

/// `rest` with the word `word` and the whitespace after it removed, when it starts with it.
fn after_word<'a>(rest: &'a str, word: &str) -> Option<&'a str> {
    let r = rest.strip_prefix(word)?;
    match r.chars().next() {
        Some(c) if c.is_whitespace() => Some(r.trim_start()),
        _ => None,
    }
}

const C_NOT_FUNCTIONS: &[&str] = &[
    "if",
    "else",
    "for",
    "while",
    "switch",
    "return",
    "sizeof",
    "do",
    "case",
    "goto",
    "new",
    "throw",
    "delete",
    "using",
    "lock",
    "catch",
    "foreach",
    "typedef",
    "defined",
    "assert",
    "static_assert",
    "alignof",
    "typeof",
    "__attribute__",
    "fixed",
    "checked",
    "unchecked",
    "nameof",
    "typeid",
    "decltype",
    "else if",
    "await",
    "yield",
    "when",
    "where",
    "in",
    "is",
    "as",
    "try",
];

const MODIFIERS: &[&str] = &[
    "public",
    "private",
    "protected",
    "internal",
    "static",
    "abstract",
    "sealed",
    "partial",
    "final",
    "export",
    "default",
    "declare",
    "async",
    "readonly",
    "override",
    "virtual",
    "unsafe",
    "const",
    "pub",
    "extern",
    "inline",
    "constexpr",
    "friend",
    "explicit",
    "new",
    "get",
    "set",
    "typedef",
];

fn indent_width(line: &str) -> usize {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// Strip leading modifier words (`public static`, `export default`).
fn strip_modifiers(mut t: &str) -> &str {
    loop {
        let word = t
            .split(|c: char| c.is_whitespace() || c == '(')
            .next()
            .unwrap_or("");
        if MODIFIERS.contains(&word) && t.len() > word.len() {
            let r = t[word.len()..].trim_start();
            if r.starts_with('(') && word != "pub" {
                return t;
            }
            t = if word == "pub" && r.starts_with('(') {
                // pub(crate) ...
                match r.find(')') {
                    Some(i) => r[i + 1..].trim_start(),
                    None => r,
                }
            } else {
                r
            };
        } else {
            return t;
        }
    }
}

/// Definitions in `text` as the built-in scanner sees them.
pub fn scan_text(lang: Lang, text: &str) -> Vec<RawSym> {
    let mut out = Vec::new();
    let mut prev_nonblank: &str = "";
    let mut in_block_comment = false;
    for (i, line) in text.lines().enumerate() {
        let ln = i + 1;
        let t = line.trim_start();
        if t.is_empty() {
            continue;
        }
        if in_block_comment {
            if t.contains("*/") {
                in_block_comment = false;
            }
            continue;
        }
        if matches!(
            lang,
            Lang::C | Lang::Cpp | Lang::CSharp | Lang::Rust | Lang::Script
        ) {
            if t.starts_with("/*") {
                if !t.contains("*/") {
                    in_block_comment = true;
                }
                continue;
            }
            if t.starts_with("//") || t.starts_with('*') {
                continue;
            }
        }
        let indent = indent_width(line);
        match lang {
            Lang::Python => scan_python(t, ln, &mut out),
            Lang::Rust => scan_rust(t, indent, ln, &mut out),
            Lang::Script => scan_script(t, indent, ln, &mut out),
            Lang::C | Lang::Cpp | Lang::CSharp => {
                scan_clike(lang, t, indent, ln, prev_nonblank, &mut out)
            }
        }
        prev_nonblank = t;
    }
    out
}

fn push(out: &mut Vec<RawSym>, name: &str, kind: &'static str, line: usize) {
    if !name.is_empty() {
        out.push(RawSym {
            name: name.to_string(),
            kind,
            line,
        });
    }
}

fn scan_python(t: &str, ln: usize, out: &mut Vec<RawSym>) {
    let t = t.strip_prefix("async ").map(str::trim_start).unwrap_or(t);
    if let Some(r) = after_word(t, "def") {
        push(out, ident_at(r), "fn", ln);
    } else if let Some(r) = after_word(t, "class") {
        push(out, ident_at(r), "type", ln);
    }
}

fn scan_rust(t: &str, indent: usize, ln: usize, out: &mut Vec<RawSym>) {
    if t.starts_with('#') || t.starts_with('}') {
        return;
    }
    let original = t;
    let mut t = strip_modifiers(t);
    // `extern "C" fn`
    if let Some(r) = t.strip_prefix('"') {
        if let Some(i) = r.find('"') {
            t = r[i + 1..].trim_start();
        }
    }
    let t = strip_modifiers(t);
    if let Some(r) = after_word(t, "fn") {
        push(out, ident_at(r), "fn", ln);
    } else if let Some(r) = ["struct", "enum", "union", "trait"]
        .iter()
        .find_map(|k| after_word(t, k))
        .or_else(|| after_word(t, "type"))
    {
        push(out, ident_at(r), "type", ln);
    } else if let Some(r) = after_word(t, "mod") {
        let name = ident_at(r);
        let rest = r[name.len()..].trim_start();
        if rest.starts_with(';') || rest.starts_with('{') {
            push(out, name, "module", ln);
        }
    } else if let Some(r) = t.strip_prefix("macro_rules!") {
        push(out, ident_at(r.trim_start()), "macro", ln);
    } else if indent == 0 {
        let bare = if original.starts_with("pub") {
            original
                .split_once(')')
                .filter(|_| original.starts_with("pub("))
                .map_or_else(
                    || original.trim_start_matches("pub").trim_start(),
                    |(_, r)| r.trim_start(),
                )
        } else {
            original
        };
        if let Some(r) = after_word(bare, "static").or_else(|| after_word(bare, "const")) {
            let r = after_word(r, "mut").unwrap_or(r);
            push(out, ident_at(r), "var", ln);
        }
    }
}

fn scan_script(t: &str, indent: usize, ln: usize, out: &mut Vec<RawSym>) {
    let original = t
        .strip_prefix("export ")
        .map(str::trim_start)
        .map(|r| r.strip_prefix("default ").map(str::trim_start).unwrap_or(r))
        .unwrap_or(t);
    let t = strip_modifiers(t);
    let t = t
        .strip_prefix("function*")
        .map(str::trim_start)
        .unwrap_or(t);
    if let Some(r) = after_word(t, "function") {
        let r = r.strip_prefix('*').map(str::trim_start).unwrap_or(r);
        push(out, ident_at(r), "fn", ln);
        return;
    }
    if let Some(r) = after_word(t, "class") {
        push(out, ident_at(r), "type", ln);
        return;
    }
    if let Some(r) = after_word(t, "interface") {
        push(out, ident_at(r), "type", ln);
        return;
    }
    if let Some(r) = after_word(t, "enum") {
        push(out, ident_at(r), "type", ln);
        return;
    }
    if let Some(r) = after_word(t, "type") {
        let name = ident_at(r);
        let rest = r[name.len()..].trim_start();
        if rest.starts_with('=') || rest.starts_with('<') {
            push(out, name, "type", ln);
        }
        return;
    }
    if let Some(r) = after_word(t, "namespace").or_else(|| after_word(t, "module")) {
        push(out, ident_at(r), "module", ln);
        return;
    }
    if let Some(r) = after_word(original, "const")
        .or_else(|| after_word(original, "let"))
        .or_else(|| after_word(original, "var"))
    {
        if indent > 4 {
            return;
        }
        let name = ident_at(r);
        let rest = r[name.len()..].trim_start();
        let rest = rest
            .strip_prefix(':')
            .and_then(|r| r.find('=').map(|i| &r[i..]))
            .unwrap_or(rest);
        if let Some(rhs) = rest.strip_prefix('=') {
            let rhs = rhs.trim_start();
            let rhs = rhs
                .strip_prefix("async")
                .map(str::trim_start)
                .unwrap_or(rhs);
            let is_fn = rhs.starts_with("function") || rhs.contains("=>");
            push(out, name, if is_fn { "fn" } else { "var" }, ln);
        }
        return;
    }
    // Methods inside a class body.
    if (1..=8).contains(&indent) {
        let name = ident_at(t);
        if name.is_empty() || C_NOT_FUNCTIONS.contains(&name) || name == "function" {
            return;
        }
        let rest = t[name.len()..].trim_start();
        if rest.starts_with('(') && (t.ends_with('{') || t.ends_with(") {") || t.contains("): ")) {
            push(out, name, "fn", ln);
        }
    }
}

fn scan_clike(lang: Lang, t: &str, indent: usize, ln: usize, prev: &str, out: &mut Vec<RawSym>) {
    let max_indent = match lang {
        Lang::C => 0,
        Lang::Cpp => 8,
        _ => 12,
    };
    if let Some(d) = t.strip_prefix('#') {
        if lang != Lang::CSharp {
            if let Some(r) = after_word(d.trim_start(), "define") {
                push(out, ident_at(r), "macro", ln);
            }
        }
        return;
    }
    if t.starts_with('[') || t.starts_with('}') && lang == Lang::CSharp {
        return;
    }
    // `} name;` closing a typedef'd struct (C).
    if lang == Lang::C && indent == 0 {
        if let Some(r) = t.strip_prefix('}') {
            let r = r.trim().trim_end_matches(';').trim();
            let name = ident_at(r);
            if !name.is_empty() && name.len() == r.len() {
                push(out, name, "type", ln);
            }
            return;
        }
    }
    let body = strip_modifiers(t);
    for (kw, kind) in [
        ("struct", "type"),
        ("union", "type"),
        ("enum", "type"),
        ("class", "type"),
        ("interface", "type"),
        ("record", "type"),
        ("namespace", "module"),
    ] {
        if let Some(r) = after_word(body, kw) {
            let r = after_word(r, "class")
                .or_else(|| after_word(r, "struct"))
                .unwrap_or(r);
            let name = ident_at(r);
            if name.is_empty() {
                return;
            }
            let rest = r[name.len()..].trim_start();
            // `struct foo {`, `class Foo : Base`, `struct foo` + newline brace; not `struct foo *p;`
            // or `struct foo bar(...)`.
            let ok = rest.is_empty()
                || rest.starts_with('{')
                || rest.starts_with(':')
                || rest.starts_with('<')
                || rest.starts_with("where")
                || (kw == "namespace" && rest.starts_with('.'))
                || (lang == Lang::CSharp && (rest.starts_with('(') || rest.starts_with("extends")));
            if ok || (kw == "namespace") {
                push(out, name, kind, ln);
            }
            if ok {
                return;
            }
            break;
        }
    }
    if indent > max_indent {
        return;
    }
    let Some(p) = t.find('(') else { return };
    let prefix = t[..p].trim_end();
    if prefix.is_empty() || prefix.contains('=') || prefix.contains("->") || prefix.contains('"') {
        return;
    }
    if prefix.contains('.') {
        return;
    }
    let first = ident_at(prefix);
    if C_NOT_FUNCTIONS.contains(&first) {
        return;
    }
    // The name is the last token before `(`, without pointer or reference marks.
    let name_tok = prefix
        .rsplit(|c: char| c.is_whitespace() || c == '*' || c == '&')
        .next()
        .unwrap_or("");
    let name = name_tok.rsplit("::").next().unwrap_or(name_tok);
    let name = name.strip_prefix('~').unwrap_or(name);
    if name.is_empty() || ident_at(name).len() != name.len() || C_NOT_FUNCTIONS.contains(&name) {
        return;
    }
    let before = prefix[..prefix.len() - name_tok.len()].trim();
    let has_return_type = !before.is_empty() && !before.chars().all(|c| c == '*' || c == '&');
    let qualified = name_tok.contains("::");
    let header_like = lang != Lang::CSharp && t.ends_with(';');
    if t.ends_with(';') && !header_like {
        return;
    }
    if t.ends_with(';') && lang == Lang::C && indent == 0 && !has_return_type {
        return;
    }
    if has_return_type || qualified || (lang == Lang::CSharp && indent > 0) {
        if before
            .split_whitespace()
            .any(|w| C_NOT_FUNCTIONS.contains(&w) && w != "static" && w != "typedef")
        {
            return;
        }
        push(out, name, "fn", ln);
        return;
    }
    // GNU style: the return type is on the previous line, the name starts this one.
    if matches!(lang, Lang::C | Lang::Cpp)
        && indent == 0
        && !prev.is_empty()
        && !prev.starts_with('#')
        && !prev.ends_with(';')
        && !prev.ends_with('}')
        && !prev.ends_with('{')
        && !prev.ends_with(')')
        && !prev.ends_with(',')
        && !prev.starts_with("//")
        && !prev.ends_with("*/")
        && !t.ends_with(';')
    {
        push(out, name, "fn", ln);
    }
}

/// The target of an include-like statement on `line` (`#include <x.h>`, `import x`, `use a::b;`,
/// `mod m;`, `using N;`), as written. `path` selects the language.
pub fn include_target(path: &str, line: &str) -> Option<String> {
    let t = line.trim();
    match lang_of(path)? {
        Lang::C | Lang::Cpp => {
            let d = t.strip_prefix('#')?.trim_start();
            let r = d
                .strip_prefix("include_next")
                .or_else(|| d.strip_prefix("include"))
                .or_else(|| d.strip_prefix("import"))?
                .trim();
            let (open, close) = match r.chars().next()? {
                '<' => ('<', '>'),
                '"' => ('"', '"'),
                _ => return None,
            };
            let inner = &r[1..];
            let end = inner.find(close)?;
            Some(format!("{open}{}{close}", &inner[..end]))
        }
        Lang::CSharp => {
            let t = t.strip_prefix("global ").map(str::trim_start).unwrap_or(t);
            let r = after_word(t, "using")?;
            let r = after_word(r, "static").unwrap_or(r);
            if r.starts_with('(') {
                return None;
            }
            let r = r.split(';').next()?.trim();
            // `using Alias = N.T`
            let r = r.rsplit('=').next()?.trim();
            (!r.is_empty()).then(|| r.to_string())
        }
        Lang::Python => {
            if let Some(r) = after_word(t, "from") {
                let module = r.split_whitespace().next()?;
                return Some(module.to_string());
            }
            let r = after_word(t, "import")?;
            let names: Vec<&str> = r
                .split(',')
                .map(|p| p.split_whitespace().next().unwrap_or(""))
                .filter(|p| !p.is_empty())
                .collect();
            (!names.is_empty()).then(|| names.join(", "))
        }
        Lang::Rust => {
            let t = strip_modifiers(t);
            if let Some(r) = after_word(t, "mod") {
                let name = ident_at(r);
                if r[name.len()..].trim_start().starts_with(';') {
                    return Some(format!("mod {name}"));
                }
                return None;
            }
            let r = after_word(t, "use")?;
            let r = r.trim_end_matches(';').trim();
            (!r.is_empty()).then(|| r.to_string())
        }
        Lang::Script => {
            let t = strip_modifiers(t);
            if t.starts_with("import") || t.starts_with("export") {
                if let Some(i) = t.find(" from ") {
                    return quoted(&t[i + 6..]);
                }
                if let Some(r) = t.strip_prefix("import") {
                    let r = r.trim_start();
                    if r.starts_with('\'') || r.starts_with('"') {
                        return quoted(r);
                    }
                }
                return None;
            }
            let i = t.find("require(")?;
            quoted(&t[i + 8..])
        }
    }
}

fn quoted(s: &str) -> Option<String> {
    let s = s.trim_start();
    let q = s
        .chars()
        .next()
        .filter(|c| *c == '\'' || *c == '"' || *c == '`')?;
    let inner = &s[1..];
    let end = inner.find(q)?;
    Some(inner[..end].to_string())
}

/// Names that look like calls (`name(`) in one line of `lang`, left to right, without keywords.
/// Text in string literals and after a line comment is skipped.
pub fn call_names(lang: Lang, line: &str) -> Vec<String> {
    let comment = if lang == Lang::Python { "#" } else { "//" };
    let mut code = String::with_capacity(line.len());
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    let mut prev = ' ';
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == '\\' {
                chars.next();
            } else if c == q {
                quote = None;
            }
            code.push(' ');
            continue;
        }
        if c == '"' || (c == '\'' && lang != Lang::Rust) || (c == '`' && lang == Lang::Script) {
            quote = Some(c);
            code.push(' ');
            continue;
        }
        let rest_starts_comment = if comment == "#" {
            c == '#'
        } else {
            c == '/' && chars.peek() == Some(&'/')
        };
        if rest_starts_comment {
            break;
        }
        code.push(c);
        prev = c;
    }
    let _ = prev;
    let mut out = Vec::new();
    let bytes: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_start(bytes[i]) && (i == 0 || !is_ident_char(bytes[i - 1])) {
            let start = i;
            while i < bytes.len() && is_ident_char(bytes[i]) {
                i += 1;
            }
            let word: String = bytes[start..i].iter().collect();
            let mut j = i;
            while j < bytes.len() && bytes[j] == ' ' {
                j += 1;
            }
            let after_def = {
                let before: String = bytes[..start].iter().collect();
                let b = before.trim_end();
                b.ends_with("fn")
                    || b.ends_with("def")
                    || b.ends_with("function")
                    || b.ends_with("class")
            };
            if j < bytes.len()
                && bytes[j] == '('
                && !C_NOT_FUNCTIONS.contains(&word.as_str())
                && !after_def
                && !matches!(
                    word.as_str(),
                    "fn" | "def" | "function" | "match" | "self" | "super" | "print"
                )
            {
                out.push(word);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// The word `word` occurs in `line` as a whole word and is followed by `(`.
pub fn is_call_of(line: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(i) = line[from..].find(word) {
        let s = from + i;
        let e = s + word.len();
        let before_ok = line[..s]
            .chars()
            .next_back()
            .is_none_or(|c| !is_ident_char(c));
        let rest = line[e..].trim_start();
        if before_ok && rest.starts_with('(') && !line[e..].starts_with(|c: char| is_ident_char(c))
        {
            return true;
        }
        from = e;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(lang: Lang, text: &str) -> Vec<(String, &'static str, usize)> {
        scan_text(lang, text)
            .into_iter()
            .map(|s| (s.name, s.kind, s.line))
            .collect()
    }

    #[test]
    fn c_functions_types_and_macros() {
        let src = "#define MAX_LEN 10\nstruct point {\n    int x;\n};\nstatic int add(int a, int b)\n{\n    return helper(a) + b;\n}\ntypedef struct {\n int q;\n} pair_t;\nint\nlong_name (int x)\n{\n}\n";
        let got = names(Lang::C, src);
        assert!(got.contains(&("MAX_LEN".into(), "macro", 1)));
        assert!(got.contains(&("point".into(), "type", 2)));
        assert!(got.contains(&("add".into(), "fn", 5)));
        assert!(got.contains(&("pair_t".into(), "type", 11)));
        assert!(got.contains(&("long_name".into(), "fn", 13)));
        assert!(!got.iter().any(|(n, _, _)| n == "helper" || n == "return"));
    }

    #[test]
    fn python_rust_and_script() {
        let py = names(
            Lang::Python,
            "class A:\n    def m(self):\n        pass\nasync def go():\n    pass\n",
        );
        assert_eq!(
            py,
            vec![
                ("A".into(), "type", 1),
                ("m".into(), "fn", 2),
                ("go".into(), "fn", 4)
            ]
        );
        let rs = names(
            Lang::Rust,
            "pub mod util;\npub(crate) struct S;\nimpl S {\n    pub async fn run(&self) {}\n}\nmacro_rules! m { () => {} }\npub const LIMIT: usize = 3;\n",
        );
        assert!(rs.contains(&("util".into(), "module", 1)));
        assert!(rs.contains(&("S".into(), "type", 2)));
        assert!(rs.contains(&("run".into(), "fn", 4)));
        assert!(rs.contains(&("m".into(), "macro", 6)));
        assert!(rs.contains(&("LIMIT".into(), "var", 7)));
        let ts = names(
            Lang::Script,
            "export interface Opts { a: number }\nexport async function load(x: string) {}\nexport const make = (a: number) => a;\nclass K {\n  run(a: number) {\n    if (a) {\n    }\n  }\n}\n",
        );
        assert!(ts.contains(&("Opts".into(), "type", 1)));
        assert!(ts.contains(&("load".into(), "fn", 2)));
        assert!(ts.contains(&("make".into(), "fn", 3)));
        assert!(ts.contains(&("K".into(), "type", 4)));
        assert!(ts.contains(&("run".into(), "fn", 5)));
        assert!(!ts.iter().any(|(n, _, _)| n == "if"));
    }

    #[test]
    fn csharp_members() {
        let src = "namespace Demo\n{\n    public class Greeter\n    {\n        public static string Hello(string who)\n        {\n            return Format(who);\n        }\n    }\n}\n";
        let got = names(Lang::CSharp, src);
        assert!(got.contains(&("Demo".into(), "module", 1)));
        assert!(got.contains(&("Greeter".into(), "type", 3)));
        assert!(got.contains(&("Hello".into(), "fn", 5)));
        assert!(!got.iter().any(|(n, _, _)| n == "Format"));
    }

    #[test]
    fn includes_per_language() {
        assert_eq!(
            include_target("a.c", "#include <stdio.h>"),
            Some("<stdio.h>".into())
        );
        assert_eq!(
            include_target("a.h", "  # include \"util.h\""),
            Some("\"util.h\"".into())
        );
        assert_eq!(
            include_target("a.py", "import os, sys as s"),
            Some("os, sys".into())
        );
        assert_eq!(
            include_target("a.py", "from pkg.mod import thing"),
            Some("pkg.mod".into())
        );
        assert_eq!(
            include_target("a.rs", "use std::fs::File;"),
            Some("std::fs::File".into())
        );
        assert_eq!(
            include_target("a.rs", "pub mod util;"),
            Some("mod util".into())
        );
        assert_eq!(
            include_target("a.ts", "import { a } from './util';"),
            Some("./util".into())
        );
        assert_eq!(
            include_target("a.js", "const x = require('fs');"),
            Some("fs".into())
        );
        assert_eq!(
            include_target("a.cs", "using System.Linq;"),
            Some("System.Linq".into())
        );
        assert_eq!(include_target("a.c", "int x;"), None);
    }

    #[test]
    fn call_names_skip_keywords_strings_and_comments() {
        assert_eq!(
            call_names(Lang::C, "if (x) { foo(a); bar (b); } // baz(1)"),
            vec!["foo".to_string(), "bar".to_string()]
        );
        assert_eq!(
            call_names(Lang::C, "puts(\"nope(1)\"); qux();"),
            vec!["puts", "qux"]
        );
        assert!(is_call_of("x = helper(1);", "helper"));
        assert!(!is_call_of("x = helper_two(1);", "helper"));
        assert!(!is_call_of("int helper;", "helper"));
    }
}
