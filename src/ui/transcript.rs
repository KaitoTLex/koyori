use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Fence {
    marker: u8,
    len: usize,
    diff: bool,
}

// Literal source markers double as monochrome cues. No terminal markup parser.
fn clean(s: &str) -> String {
    let mut text = String::new();
    let mut col = 0;
    for c in s.chars() {
        match c {
            '\t' => {
                let n = 8 - col % 8;
                text.push_str(&"        "[..n]);
                col += n;
            }
            c if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') => {
                text.push('�');
                col += 1;
            }
            _ => {
                col += c.width().unwrap_or(0);
                text.push(c)
            }
        }
    }
    text
}

fn syntax(mut s: &str, colors: &theme::Palette) -> Vec<(usize, Style)> {
    let role = |i| Style::default().fg(colors[i]);
    let mut spans = vec![];
    let mut end = 0;
    while !s.is_empty() {
        let first = s.chars().next().unwrap();
        let (len, style) = if s.starts_with("//") || s.starts_with('#') {
            (s.len(), role(4).italic())
        } else if matches!(first, '\'' | '"') {
            let mut escape = false;
            let mut n = s.len();
            for (i, c) in s.char_indices().skip(1) {
                if !escape && c == first {
                    n = i + 1;
                    break;
                }
                escape = !escape && c == '\\';
            }
            (n, role(11))
        } else if first.is_alphanumeric() || first == '_' {
            let n = s
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(s.len());
            let style = match &s[..n] {
                "fn" | "let" | "pub" | "mut" | "if" | "else" | "for" | "in" | "while" | "match"
                | "use" | "return" | "def" | "class" | "import" | "from" | "async" | "await"
                | "struct" | "enum" | "const" | "var" | "function" | "impl" | "type" | "export" => {
                    role(14).bold()
                }
                "true" | "false" | "null" | "None" => role(9),
                _ if first.is_ascii_digit() => role(9),
                _ if s[n..].starts_with('(') => role(13),
                _ => role(5),
            };
            (n, style)
        } else {
            (first.len_utf8(), role(5))
        };
        end += len;
        spans.push((end, style));
        s = &s[len..];
    }
    spans
}

fn classify(s: &str, f: &mut Fence, p: &theme::Palette) -> (Vec<(usize, Style)>, usize, bool) {
    let role = |i| Style::default().fg(p[i]);
    let body = s.trim_start_matches(' ');
    let indent = s.len() - body.len();
    let marker = body.as_bytes().first().copied().unwrap_or(0);
    let len = body.bytes().take_while(|&b| b == marker).count();
    if matches!(marker, b'`' | b'~')
        && len >= 3
        && (f.len == 0 || (f.marker == marker && len >= f.len && body[len..].trim().is_empty()))
    {
        let lang = body[len..].split_whitespace().next().unwrap_or("");
        *f = if f.len == 0 {
            Fence {
                marker,
                len,
                diff: matches!(lang, "diff" | "patch"),
            }
        } else {
            Fence::default()
        };
        return (vec![(s.len(), role(12).bold())], 0, true);
    }
    if f.len > 0 {
        let spans = if f.diff {
            vec![(
                s.len(),
                match s.as_bytes().first() {
                    Some(b'+') => role(11),
                    Some(b'-') => role(8),
                    Some(b'@') => role(13).bold(),
                    _ => role(5),
                },
            )]
        } else {
            syntax(s, p)
        };
        return (spans, 0, true);
    }
    let heading = marker == b'#' && len <= 6 && body[len..].starts_with(' ');
    let plain = if heading { role(13).bold() } else { role(5) };
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    let bullet = if matches!(marker, b'-' | b'*' | b'+') && body[1..].starts_with(' ') {
        1
    } else if digits > 0 && (body[digits..].starts_with(". ") || body[digits..].starts_with(") ")) {
        digits + 1
    } else {
        0
    };
    let mut spans = vec![];
    let mut hang = 0;
    if bullet > 0 {
        hang = indent + bullet + 1;
        spans.push((hang - 1, role(12).bold()));
    }
    let mut code = false;
    for (i, _) in s.match_indices('`') {
        if code {
            spans.push((i + 1, role(10).underlined()))
        } else {
            spans.push((i, plain))
        }
        code = !code;
    }
    spans.push((s.len(), if code { role(10).underlined() } else { plain }));
    (spans, hang, false)
}

mod view;
pub use view::View;
#[derive(Default)]
struct Rows {
    lines: Vec<Line<'static>>,
    positions: Vec<(usize, usize)>,
}
impl Rows {
    fn push(&mut self, line: Line<'static>) {
        let n = self.positions.last().map_or(0, |x| x.0 + 1);
        self.positions.push((n, 0));
        self.lines.push(line);
    }
    /// One logical line, wrapped to `width` text columns after `indent`.
    fn message(
        &mut self,
        raw: &str,
        width: usize,
        indent: usize,
        p: &theme::Palette,
        f: &mut Fence,
    ) {
        let number = self.positions.last().map_or(0, |x| x.0 + 1);
        let s = clean(raw);
        let (styles, hang, block) = classify(&s, f, p);
        let width = if block {
            width.saturating_sub(2)
        } else {
            width
        }
        .max(4);
        let hang = if hang < width / 2 { hang } else { 0 };
        let mut start = 0;
        let mut index = 0;
        loop {
            self.positions.push((number, start));
            let pad = if start == 0 { 0 } else { hang };
            let mut used = pad;
            let mut space = None;
            let mut end = s.len();
            for (i, c) in s[start..].char_indices() {
                let n = c.width().unwrap_or(0);
                if used + n > width {
                    end = if block {
                        start + i
                    } else {
                        space.unwrap_or(start + i)
                    };
                    break;
                }
                used += n;
                if c == ' ' && used > hang + 1 {
                    space = Some(start + i + 1)
                }
            }
            let mut line = Line::from(if block {
                format!("{}│ ", " ".repeat(indent))
            } else {
                " ".repeat(indent + pad)
            });
            while start < end {
                let (limit, style) = styles[index];
                let next = end.min(limit);
                if next > start {
                    line.spans.push(Span::styled(
                        s[start..next].to_owned(),
                        if block { style.bg(p[1]) } else { style },
                    ));
                    start = next;
                }
                if limit <= end {
                    index += 1;
                }
            }
            self.lines.push(line);
            if end == s.len() {
                break;
            }
        }
    }
}
