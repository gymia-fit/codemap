//! codemap — token-cheap code navigation and editing for AI agents.
//! Reads TypeScript (.ts/.tsx) and Rust (.rs) with tree-sitter.
//!
//!   codemap map <file|dir>...             declarations with signatures and line ranges
//!   codemap map --brief <dir>...          one line per file: its declared names
//!   codemap show <file> <Symbol>          full source of one declaration (Type.method works)
//!   codemap find <Name> [dir]             where a name is declared and referenced
//!   codemap add <file> --after <Symbol>   insert stdin after that declaration (syntax-checked)
//!   codemap replace <file> <Symbol>       replace that declaration with stdin (syntax-checked)
//!   codemap check [dir]                   tsc / cargo check, errors only, max 15 lines

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use tree_sitter::{Language, Node, Parser, Tree};

/// println! that exits quietly when the reader goes away (e.g. `| head`).
macro_rules! out {
    ($($t:tt)*) => {{
        let mut o = std::io::stdout().lock();
        if writeln!(o, $($t)*).is_err() { exit(0); }
    }};
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    Ts,
    Tsx,
    Rust,
}

/// Paths are always printed with forward slashes, the same on every OS.
fn shown(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn lang_of(path: &Path) -> Option<Lang> {
    let name = path.to_string_lossy();
    if name.ends_with(".d.ts") {
        return None;
    }
    match path.extension()?.to_str()? {
        "ts" | "mts" | "cts" => Some(Lang::Ts),
        "tsx" | "js" | "jsx" | "mjs" | "cjs" => Some(Lang::Tsx),
        "rs" => Some(Lang::Rust),
        _ => None,
    }
}

fn language(lang: Lang) -> Language {
    match lang {
        Lang::Ts => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
        Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
    }
}

fn parse(lang: Lang, src: &str) -> Tree {
    let mut parser = Parser::new();
    parser.set_language(&language(lang)).expect("grammar");
    parser.parse(src, None).expect("parse")
}

/// One declaration: `node` spans the whole item (for show/replace/add), `sig` is the one-line view.
struct Decl<'t> {
    name: String,
    node: Node<'t>,
    sig: String,
    children: Vec<Decl<'t>>,
}

fn text<'a>(src: &'a str, n: Node) -> &'a str {
    &src[n.start_byte()..n.end_byte()]
}

fn one_line(s: &str, max: usize) -> String {
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > max {
        let cut: String = t.chars().take(max - 1).collect();
        format!("{cut}…")
    } else {
        t
    }
}

/// Text of `n` from its start up to (not including) its body, on one line.
fn head(src: &str, n: Node, body: Option<Node>) -> String {
    let end = body.map(|b| b.start_byte()).unwrap_or(n.end_byte());
    one_line(&src[n.start_byte()..end], 160)
}

fn field_text(src: &str, n: Node, field: &str) -> Option<String> {
    n.child_by_field_name(field).map(|c| text(src, c).to_string())
}

fn named_children<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

fn lines(n: Node) -> String {
    format!("L{}-{}", n.start_position().row + 1, n.end_position().row + 1)
}

// ---------------------------------------------------------------- TypeScript

fn ts_value_summary(src: &str, v: Node) -> String {
    match v.kind() {
        "object" => format!("{{ {} props }}", named_children(v).iter().filter(|c| c.kind() != "comment").count()),
        "array" => format!("[ {} items ]", named_children(v).iter().filter(|c| c.kind() != "comment").count()),
        "call_expression" => {
            // a chain split over lines (`z\n  .object(…)`) reads as `z.object(…)`
            let callee = one_line(&format!("{}{}", field_text(src, v, "function").unwrap_or_default(), field_text(src, v, "type_arguments").unwrap_or_default()), 60).replace(" .", ".").replace(" ?.", "?.");
            // memo(function X(props) {…}), forwardRef((props, ref) => …), create<State>()((set) => …): show the wrapped function's head
            let inner = v.child_by_field_name("arguments").and_then(|a| named_children(a).into_iter().find(|c| matches!(c.kind(), "arrow_function" | "function_expression" | "function")));
            match inner {
                Some(f) => format!("{callee}({} …)", head(src, f, f.child_by_field_name("body"))),
                // short calls are shown whole: memo(SessionRowImpl), z.enum(['a', 'b'])
                None => {
                    let args = field_text(src, v, "arguments").unwrap_or_default();
                    if args.len() <= 60 && !args.contains('\n') { format!("{callee}{args}") } else { format!("{callee}(…)") }
                }
            }
        }
        _ => one_line(text(src, v), 60),
    }
}

fn ts_decl<'t>(src: &str, item: Node<'t>, inner: Node<'t>, export: &str) -> Vec<Decl<'t>> {
    let name = || field_text(src, inner, "name").unwrap_or_default();
    match inner.kind() {
        "function_declaration" | "generator_function_declaration" => {
            vec![Decl { name: name(), node: item, sig: head(src, item, inner.child_by_field_name("body")), children: vec![] }]
        }
        "lexical_declaration" | "variable_declaration" => {
            let keyword = text(src, inner).split_whitespace().next().unwrap_or("const").to_string();
            named_children(inner)
                .into_iter()
                .filter(|d| d.kind() == "variable_declarator")
                .map(|d| {
                    let n = field_text(src, d, "name").unwrap_or_default();
                    let ty = d.child_by_field_name("type").map(|t| one_line(text(src, t), 100));
                    let sig = match d.child_by_field_name("value") {
                        Some(v) if matches!(v.kind(), "arrow_function" | "function_expression" | "function") => {
                            format!("{export}{keyword} {n} = {}", head(src, v, v.child_by_field_name("body")))
                        }
                        _ if ty.is_some() => format!("{export}{keyword} {n}{}", ty.unwrap()),
                        Some(v) => format!("{export}{keyword} {n} = {}", ts_value_summary(src, v)),
                        None => format!("{export}{keyword} {n}"),
                    };
                    Decl { name: n, node: item, sig, children: vec![] }
                })
                .collect()
        }
        "type_alias_declaration" | "interface_declaration" | "enum_declaration" => {
            let full = text(src, item);
            let sig = if full.len() <= 400 { full.to_string() } else { one_line(full, 160) };
            vec![Decl { name: name(), node: item, sig, children: vec![] }]
        }
        "class_declaration" | "abstract_class_declaration" => {
            let body = inner.child_by_field_name("body");
            let mut children = vec![];
            if let Some(b) = body {
                for m in named_children(b) {
                    let mname = field_text(src, m, "name");
                    if let Some(mname) = mname {
                        children.push(Decl { sig: head(src, m, m.child_by_field_name("body")), name: mname, node: m, children: vec![] });
                    }
                }
            }
            vec![Decl { name: name(), node: item, sig: head(src, item, body), children }]
        }
        _ => vec![],
    }
}

const TEST_FNS: [&str; 6] = ["describe", "it", "test", "suite", "beforeEach", "afterEach"];

/// `describe('x', () => { it('y', …) })` → a Decl per block, nested; name = the title.
fn test_block<'t>(src: &str, st: Node<'t>) -> Option<Decl<'t>> {
    let call = named_children(st).into_iter().find(|c| c.kind() == "call_expression")?;
    let callee = text(src, call.child_by_field_name("function")?).to_string();
    // describe.each(table)('title', fn): the outer call's function is itself a call
    let base = callee.split(['.', '(']).next().unwrap_or("");
    if !TEST_FNS.contains(&base) {
        return None;
    }
    let args = named_children(call.child_by_field_name("arguments")?);
    let title = args.first().filter(|a| matches!(a.kind(), "string" | "template_string")).map(|a| text(src, *a).to_string()).unwrap_or_default();
    let label = one_line(callee.split('(').next().unwrap_or(&callee), 40);
    let mut children = vec![];
    if let Some(f) = args.iter().find(|a| matches!(a.kind(), "arrow_function" | "function_expression" | "function")) {
        if let Some(body) = f.child_by_field_name("body").filter(|b| b.kind() == "statement_block") {
            children = named_children(body).into_iter().filter(|c| c.kind() == "expression_statement").filter_map(|c| test_block(src, c)).collect();
        }
    }
    let name = title.trim_matches(|c| c == '\'' || c == '"' || c == '`').to_string();
    Some(Decl { sig: format!("{label}({})", one_line(&title, 100)), name, node: st, children })
}

fn ts_decls<'t>(src: &str, root: Node<'t>) -> Vec<Decl<'t>> {
    let mut out = vec![];
    for st in named_children(root) {
        if st.kind() == "export_statement" {
            if let Some(d) = st.child_by_field_name("declaration") {
                out.extend(ts_decl(src, st, d, "export "));
            } else if text(src, st).starts_with("export default") {
                out.push(Decl { name: "default".into(), node: st, sig: one_line(text(src, st), 120), children: vec![] });
            } else {
                // re-exports: `export * from './x'`, `export { a, b } from './x'`
                out.push(Decl { name: String::new(), node: st, sig: one_line(text(src, st), 160), children: vec![] });
            }
        } else if st.kind() == "expression_statement" {
            out.extend(test_block(src, st));
        } else {
            out.extend(ts_decl(src, st, st, ""));
        }
    }
    out
}

// ---------------------------------------------------------------------- Rust

fn rust_item<'t>(src: &str, n: Node<'t>) -> Option<Decl<'t>> {
    let name = field_text(src, n, "name");
    let body = n.child_by_field_name("body");
    match n.kind() {
        "function_item" | "function_signature_item" => Some(Decl { name: name?, node: n, sig: head(src, n, body), children: vec![] }),
        "struct_item" | "enum_item" | "union_item" => {
            let full = text(src, n);
            let sig = if full.len() <= 400 { full.to_string() } else { head(src, n, body) + " { … }" };
            Some(Decl { name: name?, node: n, sig, children: vec![] })
        }
        "const_item" | "static_item" | "type_item" => Some(Decl { name: name?, node: n, sig: one_line(text(src, n), 160), children: vec![] }),
        "macro_definition" => {
            let name = name?;
            Some(Decl { sig: format!("macro_rules! {name}"), name, node: n, children: vec![] })
        }
        "trait_item" | "impl_item" | "mod_item" => {
            let children = body.map(|b| named_children(b).into_iter().filter_map(|c| rust_item(src, c)).collect()).unwrap_or_default();
            // impl blocks are named after their type: `impl Display for Foo` → Foo
            let name = name.or_else(|| field_text(src, n, "type").map(|t| t.split('<').next().unwrap_or("").trim().to_string()))?;
            Some(Decl { name, node: n, sig: head(src, n, body), children })
        }
        _ => None,
    }
}

fn rust_decls<'t>(src: &str, root: Node<'t>) -> Vec<Decl<'t>> {
    named_children(root).into_iter().filter_map(|n| rust_item(src, n)).collect()
}

// ------------------------------------------------------------------ commands

fn decls<'t>(lang: Lang, src: &str, tree: &'t Tree) -> Vec<Decl<'t>> {
    match lang {
        Lang::Rust => rust_decls(src, tree.root_node()),
        _ => ts_decls(src, tree.root_node()),
    }
}

fn load(path: &Path) -> Result<(Lang, String), String> {
    let lang = lang_of(path).ok_or_else(|| format!("{} is not a .ts/.tsx/.js/.rs file", shown(path)))?;
    let src = fs::read_to_string(path).map_err(|e| format!("{}: {e}", shown(path)))?;
    Ok((lang, src))
}

fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_file() {
        if lang_of(p).is_some() {
            out.push(p.to_path_buf());
        }
        return;
    }
    let Ok(rd) = fs::read_dir(p) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for e in entries {
        let n = e.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if n == "node_modules" || n == "target" || n.starts_with('.') {
            continue;
        }
        walk(&e, out);
    }
}

/// One line per file: its declared names (for finding where things live in a big tree).
fn brief_file(path: &Path) -> Result<String, String> {
    let (lang, src) = load(path)?;
    let tree = parse(lang, &src);
    let mut names: Vec<String> = decls(lang, &src, &tree)
        .iter()
        .filter(|d| !d.name.is_empty())
        .map(|d| if d.sig.starts_with("describe(") || d.sig.starts_with("it(") || d.sig.starts_with("test(") { format!("'{}'", one_line(&d.name, 40)) } else { d.name.clone() })
        .collect();
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| seen.insert(n.clone()));
    let re: usize = decls(lang, &src, &tree).iter().filter(|d| d.name.is_empty()).count();
    let extra = if re > 0 { format!(" +{re} re-exports") } else { String::new() };
    Ok(format!("{} ({}): {}{extra}", shown(path), src.lines().count(), names.join(", ")))
}

fn push_children(children: &[Decl], depth: usize, out: &mut Vec<String>) {
    for c in children {
        out.push(format!("{}{}  // {}", "  ".repeat(depth), c.sig, lines(c.node)));
        push_children(&c.children, depth + 1, out);
    }
}

fn map_file(path: &Path) -> Result<String, String> {
    let (lang, src) = load(path)?;
    let tree = parse(lang, &src);
    let mut out = vec![format!("## {} ({} lines)", shown(path), src.lines().count())];
    let root = tree.root_node();
    let imports: Vec<String> = named_children(root)
        .into_iter()
        .filter_map(|n| match n.kind() {
            "import_statement" => field_text(&src, n, "source").map(|s| s.trim_matches(|c| c == '\'' || c == '"').to_string()),
            "use_declaration" => Some(one_line(text(&src, n).trim_start_matches("pub ").trim_start_matches("use ").trim_end_matches(';'), 80)),
            _ => None,
        })
        .collect();
    if !imports.is_empty() {
        out.push(format!("{}: {}", if lang == Lang::Rust { "uses" } else { "imports" }, imports.join(", ")));
    }
    for d in decls(lang, &src, &tree) {
        out.push(format!("{}  // {}", d.sig, lines(d.node)));
        push_children(&d.children, 1, &mut out);
    }
    Ok(out.join("\n"))
}

/// Find `Name` or `Parent.child`; returns the byte range of the whole declaration.
fn locate(lang: Lang, src: &str, tree: &Tree, symbol: &str) -> Result<(usize, usize, String), String> {
    let all = decls(lang, src, tree);
    let (a, b) = match symbol.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (symbol, None),
    };
    let tops: Vec<&Decl> = all.iter().filter(|d| d.name == a).collect();
    if tops.is_empty() {
        let names: Vec<&str> = all.iter().map(|d| d.name.as_str()).collect();
        return Err(format!("symbol {a} not found. Top-level: {}", names.join(", ")));
    }
    let node = match b {
        None => tops[0].node,
        Some(b) => tops
            .iter()
            .flat_map(|d| d.children.iter())
            .find(|c| c.name == b)
            .map(|c| c.node)
            .ok_or_else(|| format!("member {b} not found in {a}"))?,
    };
    Ok((node.start_byte(), node.end_byte(), lines(node)))
}

fn show(path: &Path, symbol: &str) -> Result<(), String> {
    let (lang, src) = load(path)?;
    let tree = parse(lang, &src);
    let (s, e, _) = locate(lang, &src, &tree, symbol)?;
    let first = src[..s].matches('\n').count() + 1;
    // include the start of the line so indentation is kept
    let line_start = src[..s].rfind('\n').map(|i| i + 1).unwrap_or(0);
    for (i, l) in src[line_start..e].lines().enumerate() {
        out!("{}\t{}", first + i, l);
    }
    Ok(())
}

fn write_checked(path: &Path, lang: Lang, old: &str, next: String) -> Result<(), String> {
    let before = parse(lang, old).root_node().has_error();
    let tree = parse(lang, &next);
    if tree.root_node().has_error() && !before {
        let line = first_error_line(tree.root_node()).unwrap_or(0);
        return Err(format!("syntax error after edit near line {line}; file unchanged"));
    }
    fs::write(path, next).map_err(|e| e.to_string())
}

fn first_error_line(n: Node) -> Option<usize> {
    if n.is_error() || n.is_missing() {
        return Some(n.start_position().row + 1);
    }
    named_children(n).into_iter().chain({
        let mut c = n.walk();
        n.children(&mut c).collect::<Vec<_>>()
    }).filter(|c| c.has_error() || c.is_missing()).find_map(first_error_line)
}

/// Match the file's line endings (CRLF files stay CRLF).
fn eol(src: &str, code: &str) -> String {
    let lf = code.replace("\r\n", "\n");
    if src.contains("\r\n") { lf.replace('\n', "\r\n") } else { lf }
}

fn stdin_code() -> String {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).ok();
    s.trim_end().to_string()
}

fn replace(path: &Path, symbol: &str) -> Result<(), String> {
    let (lang, src) = load(path)?;
    let tree = parse(lang, &src);
    let (s, e, range) = locate(lang, &src, &tree, symbol)?;
    let code = stdin_code();
    let next = format!("{}{}{}", &src[..s], eol(&src, code.trim_start()), &src[e..]);
    write_checked(path, lang, &src, next)?;
    out!("replaced {symbol} ({range}) in {}", shown(path));
    Ok(())
}

fn add(path: &Path, after: &str) -> Result<(), String> {
    let (lang, src) = load(path)?;
    let tree = parse(lang, &src);
    let (_, e, range) = locate(lang, &src, &tree, after)?;
    // keep the indentation of the anchor's line (matters for members of classes and impls)
    let line_start = src[..e].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let indent: String = src[line_start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let code = stdin_code();
    let code = if indent.is_empty() || code.starts_with(&indent) { code } else { code.lines().map(|l| if l.is_empty() { String::new() } else { format!("{indent}{l}") }).collect::<Vec<_>>().join("\n") };
    let code = code.trim_start();
    let next = format!("{}{}{indent}{}{}", &src[..e], eol(&src, "\n\n"), eol(&src, code), &src[e..]);
    write_checked(path, lang, &src, next)?;
    out!("added after {after} ({range}) in {}", shown(path));
    Ok(())
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

fn has_word(line: &str, w: &str) -> bool {
    let (l, wb) = (line.as_bytes(), w.as_bytes());
    let mut i = 0;
    while let Some(p) = line[i..].find(w) {
        let s = i + p;
        let e = s + wb.len();
        if (s == 0 || !is_word(l[s - 1])) && (e >= l.len() || !is_word(l[e])) {
            return true;
        }
        i = s + 1;
    }
    false
}

fn find(name: &str, dir: &Path) -> Result<(), String> {
    let mut files = vec![];
    walk(dir, &mut files);
    for f in files {
        let Ok(src) = fs::read_to_string(&f) else { continue };
        if !src.contains(name) {
            continue;
        }
        let lang = lang_of(&f).unwrap();
        let tree = parse(lang, &src);
        let declared: Vec<String> = decls(lang, &src, &tree)
            .iter()
            .flat_map(|d| std::iter::once(d).chain(d.children.iter()))
            .filter(|d| d.name == name)
            .map(|d| lines(d.node))
            .collect();
        let refs: Vec<String> = src.lines().enumerate().filter(|(_, l)| has_word(l, name)).map(|(i, _)| (i + 1).to_string()).collect();
        if declared.is_empty() && refs.is_empty() {
            continue;
        }
        let more = if refs.len() > 20 { format!(" (+{})", refs.len() - 20) } else { String::new() };
        let decl = if declared.is_empty() { String::new() } else { format!(" [declared {}]", declared.join(",")) };
        out!("{}{decl} refs: {}{more}", shown(&f), refs.iter().take(20).cloned().collect::<Vec<_>>().join(","));
    }
    Ok(())
}

fn check(dir: &Path) -> Result<(), String> {
    if dir.join("Cargo.toml").exists() {
        return run_check(dir, "cargo", &["check", "-q", "--message-format=short"], "error");
    }
    if !dir.join("tsconfig.json").exists() {
        return Err("no Cargo.toml or tsconfig.json in that folder".into());
    }
    // the project's own tsc is faster than npx and works the same on Windows
    let local = dir.join("node_modules").join(".bin").join(if cfg!(windows) { "tsc.cmd" } else { "tsc" });
    if local.exists() {
        return run_check(dir, local.to_string_lossy().as_ref(), &["--noEmit", "--pretty", "false"], " error TS");
    }
    run_check(dir, if cfg!(windows) { "npx.cmd" } else { "npx" }, &["tsc", "--noEmit", "--pretty", "false"], " error TS")
}

fn run_check(dir: &Path, cmd: &str, args: &[&str], pat: &str) -> Result<(), String> {
    let out = Command::new(cmd).args(args).current_dir(dir).output().map_err(|e| format!("{cmd}: {e}"))?;
    let all = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let errs: Vec<&str> = all.lines().filter(|l| l.contains(pat) && !l.starts_with("error: could not compile")).collect();
    if errs.is_empty() && out.status.success() {
        out!("typecheck ok");
    } else if errs.is_empty() {
        out!("check failed:\n{}", all.lines().take(15).collect::<Vec<_>>().join("\n"));
    } else {
        out!("{}", errs.iter().take(15).cloned().collect::<Vec<_>>().join("\n"));
        if errs.len() > 15 {
            out!("(+{} more)", errs.len() - 15);
        }
    }
    Ok(())
}

const USAGE: &str = "usage: codemap map [--brief] <path..> | show <file> <Symbol> | find <Name> [dir] | add <file> --after <Symbol> < code | replace <file> <Symbol> < code | check [dir]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a = |i: usize| args.get(i).map(String::as_str);
    let result = match a(0) {
        Some("map") if args.len() > 1 => {
            let brief = args.iter().any(|a| a == "--brief");
            let mut files = vec![];
            for p in args[1..].iter().filter(|a| *a != "--brief") {
                walk(Path::new(p), &mut files);
            }
            if brief {
                files.iter().map(|f| brief_file(f)).collect::<Result<Vec<_>, _>>().map(|v| out!("{}", v.join("\n")))
            } else {
                files.iter().map(|f| map_file(f)).collect::<Result<Vec<_>, _>>().map(|v| out!("{}", v.join("\n\n")))
            }
        }
        Some("show") if args.len() == 3 => show(Path::new(&args[1]), &args[2]),
        Some("replace") if args.len() == 3 => replace(Path::new(&args[1]), &args[2]),
        Some("add") if args.len() == 4 && args[2] == "--after" => add(Path::new(&args[1]), &args[3]),
        Some("find") if args.len() >= 2 => find(&args[1], Path::new(a(2).unwrap_or("."))),
        Some("check") => check(Path::new(a(1).unwrap_or("."))),
        _ => {
            eprintln!("{USAGE}");
            exit(2)
        }
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        exit(1);
    }
}
