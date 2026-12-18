use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

fn codemap(args: &[&str], stdin: Option<&str>) -> (bool, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_codemap"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(s) = stdin {
        child.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into(), String::from_utf8_lossy(&out.stderr).into())
}

fn copy_fixture(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("codemap-test-{}-{}", name, std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let dst = dir.join(name);
    fs::copy(format!("tests/fixtures/{name}"), &dst).unwrap();
    dst.to_string_lossy().into()
}

#[test]
fn map_typescript() {
    let (ok, out, _) = codemap(&["map", "tests/fixtures/sample.ts"], None);
    assert!(ok);
    assert!(out.contains("imports: zod"));
    assert!(out.contains("export type Hex = `#${string}`;  // L3-3"));
    assert!(out.contains("const clamp = (v: number, lo: number, hi: number): number =>  // L5-5"));
    assert!(out.contains("export function contrast(a: Hex, b: Hex): number  // L7-9"));
    assert!(out.contains("export const RULES = [ 3 items ]  // L11-11"));
    assert!(out.contains("  add(c: Hex): void  // L15-17"));
}

#[test]
fn map_rust() {
    let (ok, out, _) = codemap(&["map", "tests/fixtures/sample.rs"], None);
    assert!(ok);
    assert!(out.contains("uses: std::collections::BTreeMap"));
    assert!(out.contains("impl Graph  // L7-15"));
    assert!(out.contains("  pub fn connect(&mut self, a: usize, b: usize)  // L12-14"));
    assert!(out.contains("pub fn count(m: &BTreeMap<String, i64>) -> usize  // L17-19"));
}

#[test]
fn show_member() {
    let (ok, out, _) = codemap(&["show", "tests/fixtures/sample.rs", "Graph.connect"], None);
    assert!(ok);
    assert_eq!(out.lines().next().unwrap(), "12\t    pub fn connect(&mut self, a: usize, b: usize) {");
    let (ok, out, _) = codemap(&["show", "tests/fixtures/sample.ts", "Palette.add"], None);
    assert!(ok && out.contains("this.colors.push(c);"));
}

#[test]
fn add_and_replace_keep_syntax() {
    let f = copy_fixture("sample.ts");
    let (ok, _, _) = codemap(&["add", &f, "--after", "contrast"], Some("export const double = (n: number): number => n * 2;"));
    assert!(ok);
    let (ok, out, _) = codemap(&["show", &f, "double"], None);
    assert!(ok && out.contains("n * 2"));
    let (ok, _, _) = codemap(&["replace", &f, "double"], Some("export const double = (n: number): number => n + n;"));
    assert!(ok);
    assert!(fs::read_to_string(&f).unwrap().contains("n + n"));
    let before = fs::read_to_string(&f).unwrap();
    let (ok, _, err) = codemap(&["replace", &f, "double"], Some("export const double = ("));
    assert!(!ok && err.contains("syntax error"));
    assert_eq!(fs::read_to_string(&f).unwrap(), before, "a broken edit must leave the file unchanged");
}

#[test]
fn add_inside_impl_keeps_indentation() {
    let f = copy_fixture("sample.rs");
    let (ok, _, _) = codemap(&["add", &f, "--after", "Graph.connect"], Some("pub fn size(&self) -> usize {\n    self.edges.len()\n}"));
    assert!(ok);
    let (ok, out, _) = codemap(&["show", &f, "Graph.size"], None);
    assert!(ok);
    assert!(out.contains("\t    pub fn size(&self) -> usize {"));
    assert!(out.contains("\t        self.edges.len()"));
}

#[test]
fn find_declaration_and_refs() {
    let (ok, out, _) = codemap(&["find", "clamp", "tests/fixtures"], None);
    assert!(ok);
    assert!(out.contains("sample.ts [declared L5-5] refs: 5"));
}

#[test]
fn unknown_symbol_lists_names() {
    let (ok, _, err) = codemap(&["show", "tests/fixtures/sample.ts", "nope"], None);
    assert!(!ok && err.contains("Top-level: Hex, clamp, contrast, RULES, Palette"));
}

#[test]
fn map_shows_wrapped_components_and_stores() {
    let (ok, out, _) = codemap(&["map", "tests/fixtures/Card.tsx"], None);
    assert!(ok);
    assert!(out.contains("export const Card = memo(function Card({ title }: CardProps) …)  // L6-8"));
    assert!(out.contains("export const Input = forwardRef<View, CardProps>((props, ref) =>"));
    assert!(out.contains("export const Named = memo(CardImpl)"));
    assert!(out.contains("export const useStore = create<{ n: number }>()((set) => …)"));
}

#[test]
fn map_shows_reexports_and_tests() {
    let (ok, out, _) = codemap(&["map", "tests/fixtures/index.ts", "tests/fixtures/math.spec.ts"], None);
    assert!(ok);
    assert!(out.contains("export * from './Card';  // L1-1"));
    assert!(out.contains("export { helper as util } from './util';  // L2-2"));
    assert!(out.contains("describe('math')  // L3-10"));
    assert!(out.contains("  it('adds')  // L4-6"));
    assert!(out.contains("  describe.each('table %i')  // L7-9"));
    assert!(out.contains("    it('works')  // L8-8"));
}

#[test]
fn map_reads_javascript_and_brief() {
    let (ok, out, _) = codemap(&["map", "tests/fixtures/legacy.js"], None);
    assert!(ok && out.contains("export function legacy(a)  // L1-3"));
    let (ok, out, _) = codemap(&["map", "--brief", "tests/fixtures"], None);
    assert!(ok);
    assert!(out.contains("tests/fixtures/sample.ts (18): Hex, clamp, contrast, RULES, Palette"));
    assert!(out.contains("tests/fixtures/index.ts (2):  +2 re-exports"));
}

#[test]
fn edits_keep_crlf_line_endings() {
    let dir = std::env::temp_dir().join(format!("codemap-crlf-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("win.ts");
    fs::write(&f, "export const a = 1;\r\nexport const b = 2;\r\n").unwrap();
    let f = f.to_string_lossy().to_string();
    let (ok, _, _) = codemap(&["add", &f, "--after", "a"], Some("export const c = (n: number) => {\n  return n;\n};"));
    assert!(ok);
    let text = fs::read_to_string(&f).unwrap();
    assert!(!text.replace("\r\n", "").contains('\n'), "every line ending must stay CRLF");
    assert!(text.contains("export const a = 1;\r\n\r\nexport const c"));
}

#[test]
fn brief_lists_each_name_once() {
    let (ok, out, _) = codemap(&["map", "--brief", "tests/fixtures/sample.rs"], None);
    assert!(ok && out.contains("sample.rs (19): Graph, count"));
}
