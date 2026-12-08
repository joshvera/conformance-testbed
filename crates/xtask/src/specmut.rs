//! Spec mutants for the evidence program's wrong-model arm (eval/RULE.md v3, item 5): small
//! textual changes inside the body of every `action` of a `.spock` file except `init`, with
//! comments skipped. Each mutant is the whole changed text and a name saying what changed.

/// One mutant: what changed, and the spec's text with the change.
pub struct SpecMutant {
    pub name: String,
    pub text: String,
}

/// Byte ranges of `text` that are code: everything but `//` comments and string literals.
fn code_mask(text: &str) -> Vec<bool> {
    let b = text.as_bytes();
    let mut mask = vec![true; b.len()];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                mask[i] = false;
                i += 1;
            }
        } else if b[i] == b'"' {
            mask[i] = false;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    mask[i] = false;
                    i += 1;
                }
                if i < b.len() {
                    mask[i] = false;
                }
                i += 1;
            }
            if i < b.len() {
                mask[i] = false;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    mask
}

/// The index of the bracket closing the one at `open`, counting only code.
fn closing(b: &[u8], mask: &[bool], open: usize) -> Option<usize> {
    let (o, c) = match b[open] {
        b'{' => (b'{', b'}'),
        b'(' => (b'(', b')'),
        b'[' => (b'[', b']'),
        _ => return None,
    };
    let mut depth = 0usize;
    for i in open..b.len() {
        if !mask[i] {
            continue;
        }
        if b[i] == o {
            depth += 1;
        } else if b[i] == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Each action but `init`: its name and the byte range of its body, braces excluded.
fn action_bodies(text: &str, mask: &[bool]) -> Vec<(String, usize, usize)> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(at) = text[from..].find("action ") {
        let start = from + at;
        from = start + 7;
        if !mask[start] || (start > 0 && is_word(b[start - 1])) {
            continue;
        }
        let rest = &text[from..];
        let name: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if name.is_empty() || name == "init" {
            continue;
        }
        let Some(open) = (from..b.len()).find(|&i| mask[i] && b[i] == b'{') else {
            break;
        };
        let Some(close) = closing(b, mask, open) else {
            break;
        };
        out.push((name, open + 1, close));
        from = close;
    }
    out
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// Every mutant of `text`, in the order of their places in the file.
pub fn mutants(text: &str) -> Vec<SpecMutant> {
    let mask = code_mask(text);
    let b = text.as_bytes();
    // (start, end, replacement, what)
    let mut sites: Vec<(usize, usize, String, String)> = vec![];
    for (action, lo, hi) in action_bodies(text, &mask) {
        let mut i = lo;
        while i < hi {
            if !mask[i] {
                i += 1;
                continue;
            }
            let two = &text[i..(i + 2).min(hi)];
            let three = &text[i..(i + 3).min(hi)];
            if three == "==>" || three == "..=" {
                i += 3;
                continue;
            }
            if matches!(two, "->" | "=>" | "..") {
                i += 2;
                continue;
            }
            let swap = match two {
                "==" => Some("!="),
                "!=" => Some("=="),
                "<=" => Some("<"),
                ">=" => Some(">"),
                "&&" => Some("||"),
                "||" => Some("&&"),
                _ => None,
            };
            if let Some(to) = swap {
                sites.push((
                    i,
                    i + 2,
                    to.into(),
                    format!("`{two}` to `{to}` in {action}"),
                ));
                i += 2;
                continue;
            }
            let prev = text[lo..i].trim_end().bytes().last();
            let binary = prev.is_some_and(|p| is_word(p) || matches!(p, b')' | b']' | b'}'));
            match b[i] {
                b'<' if binary => {
                    sites.push((i, i + 1, "<=".into(), format!("`<` to `<=` in {action}")))
                }
                b'>' if binary => {
                    sites.push((i, i + 1, ">=".into(), format!("`>` to `>=` in {action}")))
                }
                b'+' if binary => {
                    sites.push((i, i + 1, "-".into(), format!("`+` to `-` in {action}")))
                }
                b'-' if binary => {
                    sites.push((i, i + 1, "+".into(), format!("`-` to `+` in {action}")))
                }
                _ => {}
            }
            for (word, to) in [("true", "false"), ("false", "true")] {
                if text[i..hi].starts_with(word)
                    && !(i > 0 && is_word(b[i - 1]))
                    && !b.get(i + word.len()).is_some_and(|c| is_word(*c))
                {
                    sites.push((
                        i,
                        i + word.len(),
                        to.into(),
                        format!("`{word}` to `{to}` in {action}"),
                    ));
                }
            }
            if text[i..hi].starts_with("require") && !(i > 0 && is_word(b[i - 1])) {
                let expr_start = i + "require".len();
                if let Some(semi) = (expr_start..hi).find(|&j| mask[j] && b[j] == b';') {
                    let expr = text[expr_start..semi].trim();
                    sites.push((
                        expr_start,
                        semi,
                        format!(" !({expr})"),
                        format!("require negated in {action}"),
                    ));
                    // Delete the statement and the rest of its line, if only blanks follow.
                    let mut end = semi + 1;
                    let line_start = text[..i].rfind('\n').map_or(0, |n| n + 1);
                    let own_line = text[line_start..i].trim().is_empty();
                    if own_line && let Some(nl) = text[end..].find('\n') {
                        if text[end..end + nl].trim().is_empty() {
                            end += nl + 1;
                        }
                    }
                    let from = if own_line { line_start } else { i };
                    sites.push((
                        from,
                        end,
                        String::new(),
                        format!("require deleted in {action}"),
                    ));
                }
            }
            if text[i..hi].starts_with("Self") && !(i > 0 && is_word(b[i - 1])) {
                let after = i + 4;
                if let Some(open) = (after..hi).find(|&j| !b[j].is_ascii_whitespace())
                    && b[open] == b'{'
                    && let Some(close) = closing(b, &mask, open)
                    && text[open + 1..close].trim_start().starts_with("..self")
                {
                    sites.extend(field_deletions(text, &mask, open, close, &action));
                }
            }
            i += 1;
        }
    }
    sites
        .into_iter()
        .map(|(s, e, to, what)| {
            // A deletion names the line of what it deletes, which starts after any blanks.
            let at = s + text[s..e].len() - text[s..e].trim_start_matches([',', ' ', '\n']).len();
            let mut t = String::with_capacity(text.len());
            t.push_str(&text[..s]);
            t.push_str(&to);
            t.push_str(&text[e..]);
            SpecMutant {
                name: format!("line {}: {what}", line_of(text, at.min(e))),
                text: t,
            }
        })
        .collect()
}

/// For a `Self { ..self, f: e, ... }` between `open` and `close`, one deletion per field
/// entry (with its comma), so the step keeps that field's old value.
fn field_deletions(
    text: &str,
    mask: &[bool],
    open: usize,
    close: usize,
    action: &str,
) -> Vec<(usize, usize, String, String)> {
    let b = text.as_bytes();
    // Top-level commas split the entries.
    let mut cuts = vec![open + 1];
    let mut j = open + 1;
    while j < close {
        if mask[j] && matches!(b[j], b'{' | b'(' | b'[') {
            j = closing(b, mask, j).unwrap_or(close) + 1;
            continue;
        }
        if mask[j] && b[j] == b',' {
            cuts.push(j + 1);
        }
        j += 1;
    }
    cuts.push(close);
    let mut out = vec![];
    for w in cuts.windows(2) {
        let (s, e) = (w[0], w[1]);
        let entry = text[s..e].trim();
        let entry = entry.trim_end_matches(',').trim();
        if entry.is_empty() || entry.starts_with("..") {
            continue;
        }
        let Some(colon) = entry.find(':') else {
            continue;
        };
        let field = entry[..colon].trim();
        if !field.bytes().all(is_word) {
            continue;
        }
        // With its comma, the entry's text from just after the previous comma goes (its own
        // line, if it has one); the last entry, without a comma, takes the comma before it.
        let (from, to) = if text[s..e].trim_end().ends_with(',') {
            (s, e)
        } else {
            let entry_end = s + text[s..e].find(entry).unwrap() + entry.len();
            (s - 1, entry_end)
        };
        out.push((
            from,
            to,
            String::new(),
            format!("`{field}` keeps its old value in {action}"),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::mutants;

    const SPEC: &str = "impl State {
    action init() -> State {
        State { n: 0, ok: true }
    }

    // a < b in a comment
    action step(self, x: Int) -> State {
        require self.n < 3 && x != 0;
        Self {
            ..self,
            n: self.n + 1,
            ok: false,
        }
    }

    action flat(self) -> State {
        Self { ..self, n: 0, ok: self.n >= 2 }
    }
}
";

    fn names() -> Vec<String> {
        mutants(SPEC).into_iter().map(|m| m.name).collect()
    }

    #[test]
    fn init_and_comments_are_left_alone() {
        assert!(names().iter().all(|n| !n.contains("init")));
        assert!(names().iter().all(|n| !n.starts_with("line 6")));
    }

    #[test]
    fn every_operator_has_its_mutants() {
        let n = names();
        for want in [
            "line 8: `<` to `<=` in step",
            "line 8: `&&` to `||` in step",
            "line 8: `!=` to `==` in step",
            "line 8: require negated in step",
            "line 8: require deleted in step",
            "line 11: `+` to `-` in step",
            "line 12: `false` to `true` in step",
            "line 11: `n` keeps its old value in step",
            "line 12: `ok` keeps its old value in step",
            "line 17: `>=` to `>` in flat",
            "line 17: `n` keeps its old value in flat",
            "line 17: `ok` keeps its old value in flat",
        ] {
            assert!(n.iter().any(|x| x == want), "missing {want} in {n:#?}");
        }
    }

    #[test]
    fn deletions_leave_well_formed_text() {
        let m = mutants(SPEC);
        let keep_n = m
            .iter()
            .find(|m| m.name == "line 11: `n` keeps its old value in step")
            .unwrap();
        assert!(keep_n.text.contains("..self,\n            ok: false,"));
        let flat_ok = m
            .iter()
            .find(|m| m.name == "line 17: `ok` keeps its old value in flat")
            .unwrap();
        assert!(
            flat_ok.text.contains("Self { ..self, n: 0 }"),
            "{}",
            flat_ok.text
        );
        let flat_n = m
            .iter()
            .find(|m| m.name == "line 17: `n` keeps its old value in flat")
            .unwrap();
        assert!(
            flat_n.text.contains("Self { ..self, ok: self.n >= 2 }"),
            "{}",
            flat_n.text
        );
        let gone = m
            .iter()
            .find(|m| m.name == "line 8: require deleted in step")
            .unwrap();
        assert!(!gone.text.contains("require"));
        assert!(gone.text.contains("-> State {\n        Self {"));
    }
}
