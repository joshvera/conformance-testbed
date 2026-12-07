//! Assignment deletion, run 3c's added operator (eval/RULE.md v4, item 3): in a target's
//! implementation file, outside `#[cfg(test)]` modules and `fn main`, each mutant deletes one
//! statement that is
//! - an assignment or compound assignment to a place (`x = e;`, `self.f = e;`, `v[i] = e;`,
//!   `*x = e;`, `x += e;` and the other compound operators), or
//! - a call statement to exactly `push`, `insert`, `remove`, `clear`, `extend`, `retain`,
//!   `truncate` or `pop` (`x.push(e);`).
//!
//! `let` bindings are never deleted. The scan is lexical: comments, string and character
//! literals are skipped, and a statement is the code between one `;`, `{` or `}` and the next
//! `;`, with brackets balanced.

/// One deletion: where the statement is, its text, and a name saying what it deletes.
pub struct Deletion {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub name: String,
}

const METHODS: [&str; 8] = [
    "push", "insert", "remove", "clear", "extend", "retain", "truncate", "pop",
];

const COMPOUND: [&str; 10] = ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];

/// Which bytes of Rust source `text` are code: not comments, strings or character literals.
pub fn code_mask(text: &str) -> Vec<bool> {
    let b = text.as_bytes();
    let mut mask = vec![true; b.len()];
    let mut i = 0;
    let off = |mask: &mut Vec<bool>, from: usize, to: usize| {
        for m in mask.iter_mut().take(to.min(b.len())).skip(from) {
            *m = false;
        }
    };
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = text[i..].find('\n').map_or(b.len(), |n| i + n);
                off(&mut mask, i, end);
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let (mut depth, mut j) = (1, i + 2);
                while j < b.len() && depth > 0 {
                    if b[j] == b'/' && b.get(j + 1) == Some(&b'*') {
                        depth += 1;
                        j += 2;
                    } else if b[j] == b'*' && b.get(j + 1) == Some(&b'/') {
                        depth -= 1;
                        j += 2;
                    } else {
                        j += 1;
                    }
                }
                off(&mut mask, i, j);
                i = j;
            }
            b'r' if (b.get(i + 1) == Some(&b'"') || b.get(i + 1) == Some(&b'#'))
                && (i == 0 || !is_word(b[i - 1])) =>
            {
                // A raw string: r"..." or r#"..."#.
                let mut j = i + 1;
                let mut hashes = 0;
                while b.get(j) == Some(&b'#') {
                    hashes += 1;
                    j += 1;
                }
                if b.get(j) != Some(&b'"') {
                    i += 1;
                    continue;
                }
                let close = format!("\"{}", "#".repeat(hashes));
                let end = text[j + 1..]
                    .find(&close)
                    .map_or(b.len(), |n| j + 1 + n + close.len());
                off(&mut mask, i, end);
                i = end;
            }
            b'"' => {
                let mut j = i + 1;
                while j < b.len() && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                off(&mut mask, i, j + 1);
                i = j + 1;
            }
            b'\'' => {
                // A character literal ('a', '\n', '\u{..}'), not a lifetime ('a).
                let end = if b.get(i + 1) == Some(&b'\\') {
                    text[i + 2..].find('\'').map(|n| i + 2 + n + 1)
                } else {
                    let c = text[i + 1..].chars().next().map_or(1, char::len_utf8);
                    (b.get(i + 1 + c) == Some(&b'\'')).then_some(i + 2 + c)
                };
                match end {
                    Some(end) => {
                        off(&mut mask, i, end);
                        i = end;
                    }
                    None => i += 1,
                }
            }
            _ => i += 1,
        }
    }
    mask
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The index past the bracket closing the one at `open`, counting only code.
fn closing(b: &[u8], mask: &[bool], open: usize) -> usize {
    let mut depth = 0i32;
    for j in open..b.len() {
        if !mask[j] {
            continue;
        }
        match b[j] {
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
    }
    b.len()
}

/// Byte ranges left out: `#[cfg(test)]` items and `fn main`'s body.
fn excluded(text: &str, mask: &[bool]) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(n) = text[from..].find("#[cfg(test)]") {
        let at = from + n;
        if mask[at] {
            if let Some(open) = (at..b.len()).find(|&j| mask[j] && (b[j] == b'{' || b[j] == b';')) {
                if b[open] == b'{' {
                    out.push((at, closing(b, mask, open)));
                }
            }
        }
        from = at + 1;
    }
    let mut from = 0;
    while let Some(n) = text[from..].find("fn main") {
        let at = from + n;
        let word_end = at + "fn main".len();
        if mask[at]
            && (at == 0 || !is_word(b[at - 1]))
            && !b.get(word_end).is_some_and(|&c| is_word(c))
        {
            if let Some(open) = (at..b.len()).find(|&j| mask[j] && b[j] == b'{') {
                out.push((at, closing(b, mask, open)));
            }
        }
        from = at + 1;
    }
    out
}

/// The statement candidates: code from a statement's start to its `;`, with brackets
/// balanced. A statement starts after a `;`, after a block's `{`, or after a block's `}`
/// unless that block was part of an expression (one opened inside brackets, or after an
/// assignment or `let` in the same statement), which the statement then continues past.
fn statements(text: &str, mask: &[bool]) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0i32; // ( and [ only
    // Per open `{`: the enclosing statement's start and bracket depth, when the block is part
    // of an expression of it.
    let mut blocks: Vec<Option<(usize, i32)>> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !mask[i] {
            i += 1;
            continue;
        }
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'{' => {
                let so_far = &text[start..i];
                let lead = so_far.trim_start();
                let in_expr = depth > 0
                    || lead.starts_with("let ")
                    || lead.starts_with("return")
                    || assignment(so_far, &mask[start..i]).is_some();
                blocks.push(in_expr.then_some((start, depth)));
                start = i + 1;
                depth = 0;
            }
            b'}' => match blocks.pop().flatten() {
                Some((s, d)) => {
                    start = s;
                    depth = d;
                }
                None => {
                    start = i + 1;
                    depth = 0;
                }
            },
            b';' if depth == 0 => {
                out.push((start, i + 1));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The top-level (bracket depth 0) byte offset of an assignment operator in `code`, and the
/// operator: `=` that isn't part of `==`, `!=`, `<=`, `>=`, `=>`, or a compound assignment.
fn assignment(code: &str, mask: &[bool]) -> Option<(usize, &'static str)> {
    let b = code.as_bytes();
    let mut depth = 0;
    for i in 0..b.len() {
        if !mask[i] {
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ if depth == 0 => {
                for op in COMPOUND {
                    if code[i..].starts_with(op) && !code[i + op.len()..].starts_with('=') {
                        // `<<=` before `<=`: a `<=` here is a comparison.
                        let before = i.checked_sub(1).map(|j| b[j]);
                        if op == "<<=" || op == ">>=" || !matches!(before, Some(b'<' | b'>')) {
                            return Some((i, op));
                        }
                    }
                }
                if b[i] == b'='
                    && !matches!(b.get(i + 1), Some(b'=' | b'>'))
                    && !matches!(
                        i.checked_sub(1).map(|j| b[j]),
                        Some(
                            b'=' | b'!'
                                | b'<'
                                | b'>'
                                | b'+'
                                | b'-'
                                | b'*'
                                | b'/'
                                | b'%'
                                | b'&'
                                | b'|'
                                | b'^'
                        )
                    )
                {
                    return Some((i, "="));
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether `lhs` is a place: `*`? a path of identifiers, fields and indexes.
fn is_place(lhs: &str) -> bool {
    let s = lhs.trim();
    let s = s.strip_prefix('*').unwrap_or(s).trim_start();
    let b = s.as_bytes();
    if b.is_empty() || !(b[0].is_ascii_alphabetic() || b[0] == b'_') {
        return false;
    }
    let mut i = 0;
    let mut expect_name = true;
    while i < b.len() {
        let c = b[i];
        if expect_name {
            if !(c.is_ascii_alphanumeric() || c == b'_') {
                return false;
            }
            while i < b.len() && is_word(b[i]) {
                i += 1;
            }
            expect_name = false;
        } else if c == b'.' {
            i += 1;
            expect_name = true;
        } else if c == b'[' {
            let mut d = 0;
            while i < b.len() {
                if b[i] == b'[' {
                    d += 1;
                } else if b[i] == b']' {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                i += 1;
            }
            i += 1;
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else {
            return false;
        }
    }
    !expect_name
}

/// The deletions of Rust source `text`, in source order.
pub fn deletions(text: &str) -> Vec<Deletion> {
    let mask = code_mask(text);
    let skip = excluded(text, &mask);
    let mut out = Vec::new();
    for (start, end) in statements(text, &mask) {
        if skip.iter().any(|&(a, b)| start >= a && end <= b) {
            continue;
        }
        // Trim to the statement's code: leading whitespace and comments go.
        let Some(s) = (start..end).find(|&j| mask[j] && !text.as_bytes()[j].is_ascii_whitespace())
        else {
            continue;
        };
        let code = &text[s..end];
        let cmask = &mask[s..end];
        let first = code
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()
            .unwrap_or("");
        if matches!(
            first,
            "let"
                | "const"
                | "static"
                | "use"
                | "type"
                | "pub"
                | "mod"
                | "fn"
                | "return"
                | "break"
                | "continue"
                | "extern"
                | "impl"
                | "struct"
                | "enum"
                | "trait"
                | "where"
        ) || code.starts_with('#')
        {
            continue;
        }
        let body = code[..code.len() - 1].trim_end();
        let line = text[..s].matches('\n').count() + 1;
        let name = if let Some((at, op)) = assignment(body, cmask) {
            if !is_place(&body[..at]) {
                continue;
            }
            format!("line {line}: delete assignment `{}` ({op})", one_line(body))
        } else if let Some(m) = method_call(body, cmask) {
            format!("line {line}: delete call `{}` (.{m})", one_line(body))
        } else {
            continue;
        };
        out.push(Deletion {
            start: s,
            end,
            text: code.to_string(),
            name,
        });
    }
    out
}

/// The method, when `body` is `RECEIVER.METHOD(ARGS)` for one of [`METHODS`], with the call's
/// closing parenthesis ending `body`.
fn method_call(body: &str, mask: &[bool]) -> Option<&'static str> {
    if !body.ends_with(')') {
        return None;
    }
    let b = body.as_bytes();
    // The parenthesis opening the last call.
    let mut depth = 0;
    let mut open = None;
    for i in (0..b.len()).rev() {
        if !mask[i] {
            continue;
        }
        match b[i] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let open = open?;
    let before = body[..open].trim_end();
    METHODS.into_iter().find(|m| {
        before.ends_with(m)
            && before[..before.len() - m.len()].trim_end().ends_with('.')
            && !before[..before.len() - m.len()]
                .trim_end()
                .trim_end_matches('.')
                .is_empty()
    })
}

fn one_line(s: &str) -> String {
    let mut t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.len() > 80 {
        let mut cut = 77;
        while !t.is_char_boundary(cut) {
            cut -= 1;
        }
        t.truncate(cut);
        t.push_str("...");
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(src: &str) -> Vec<String> {
        deletions(src)
            .into_iter()
            .map(|d| one_line(&d.text))
            .collect()
    }

    #[test]
    fn finds_assignments_and_calls_not_lets() {
        let src = r#"
impl S {
    fn step(&mut self, x: u32) {
        let y = x + 1;
        self.a = y;
        self.v[2] += 3;
        *self.p = 1;
        self.q.push(x);
        self.m.insert(x, "a;b = c");
        if x == 2 { self.b = 3; }
        let f = |z: u32| { self.c = z; };
        self.n.len();
        foo(x);
        assert!(x <= 3);
        // self.d = 4;
        self.e = if x >= 1 { 1 } else { 2 };
    }
}
fn main() { let mut a = 1; a = 2; }
#[cfg(test)]
mod tests { fn t() { let mut a = 1; a = 2; } }
"#;
        assert_eq!(
            names(src),
            vec![
                "self.a = y;",
                "self.v[2] += 3;",
                "*self.p = 1;",
                "self.q.push(x);",
                "self.m.insert(x, \"a;b = c\");",
                "self.b = 3;",
                "self.c = z;",
                "self.e = if x >= 1 { 1 } else { 2 };",
            ]
        );
    }
}

#[cfg(test)]
mod survey {
    /// `DELMUT_SURVEY=FILE cargo test -p xtask survey -- --nocapture` lists FILE's deletions.
    #[test]
    fn survey() {
        let Some(file) = std::env::var_os("DELMUT_SURVEY") else {
            return;
        };
        let text = std::fs::read_to_string(file).unwrap();
        for d in super::deletions(&text) {
            println!("{}", d.name);
        }
    }
}
