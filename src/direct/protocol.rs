//! The text protocol of Direct's agent loop. Model backends without native
//! tools (CLI pipes) and those with them (HTTP) all get the same one: a tool
//! call is an XML-like tag in the reply, and koyori answers with <result>
//! blocks in the next user message.
//!
//! Accepted calls, in any number per reply, between any prose:
//! - `<tool name="read">src/main.rs</tool>`: the body is the tool's main
//!   argument; `<tool name="read" path="a.rs" start="3"/>` takes attributes;
//! - a JSON object body, bare or fenced: `<tool name="grep">{"pattern":"x"}</tool>`;
//! - child tags named after arguments: `<tool name="edit" path="a.rs"><old>…</old><new>…</new></tool>`,
//!   or `<param name="old">…</param>` (also `parameter`, `arg`);
//! - `<invoke name="read"><parameter name="path">a.rs</parameter></invoke>`,
//!   inside `<function_calls>` or not;
//! - `<tool_call>{"name":"read","arguments":{"path":"a.rs"}}</tool_call>`.
//!
//! A fence around a call is dropped with it. Anything from a `<result n=…`
//! the model wrote itself on is cut: results only come from koyori.
use serde_json::{Map, Value as V};

/// The tools and their arguments, main argument first.
pub const TOOLS: &[(&str, &[&str])] = &[
    ("read", &["path", "start", "end"]),
    ("list", &["path", "glob"]),
    (
        "grep",
        &["pattern", "path", "glob", "ignore_case", "literal"],
    ),
    ("write", &["content", "path"]),
    ("edit", &["path", "old", "new", "all"]),
    ("bash", &["command", "timeout"]),
    ("agents", &[]),
    ("delegate", &["task", "agent", "tasks", "wait"]),
    ("check", &["threads"]),
];
/// Other names models use for the same tools.
fn tool_name(name: &str) -> Option<&'static str> {
    let n = name.trim().to_ascii_lowercase().replace('-', "_");
    let n = n.strip_prefix("koyori_").unwrap_or(&n);
    Some(match n {
        "read" | "read_file" | "view" | "cat" | "open" => "read",
        "list" | "ls" | "glob" | "list_files" | "list_dir" | "find" => "list",
        "grep" | "search" | "rg" | "search_files" => "grep",
        "write" | "write_file" | "create" | "create_file" => "write",
        "edit" | "edit_file" | "str_replace" | "replace" | "str_replace_editor" => "edit",
        "bash" | "shell" | "run" | "exec" | "sh" | "command" | "run_command" => "bash",
        "agents" => "agents",
        "delegate" => "delegate",
        "check" => "check",
        _ => return None,
    })
}
/// Other names for arguments, per tool.
fn arg_name(tool: &str, key: &str) -> String {
    let k = key.trim().to_ascii_lowercase().replace('-', "_");
    let alias = match (tool, k.as_str()) {
        (_, "file" | "file_path" | "filepath" | "filename") => "path",
        ("list", "dir" | "directory") => "path",
        ("list", "pattern") => "glob",
        ("read", "offset" | "from" | "start_line" | "line" | "first") => "start",
        ("read", "to" | "end_line" | "last") => "end",
        ("grep", "query" | "regex" | "search") => "pattern",
        ("grep", "include" | "files") => "glob",
        ("grep", "i" | "case_insensitive" | "ignorecase") => "ignore_case",
        ("grep", "fixed" | "fixed_strings") => "literal",
        ("write", "text" | "contents" | "body" | "data") => "content",
        ("edit", "old_string" | "oldstring" | "old_text" | "search" | "find" | "from") => "old",
        ("edit", "new_string" | "newstring" | "new_text" | "replace" | "replacement" | "to") => {
            "new"
        }
        ("edit", "replace_all" | "replaceall" | "global") => "all",
        ("bash", "cmd" | "script" | "shell") => "command",
        ("bash", "timeout_secs" | "timeout_seconds") => "timeout",
        ("delegate", "prompt" | "instructions") => "task",
        ("check", "thread" | "ids" | "id") => "threads",
        _ => k.as_str(),
    };
    alias.to_owned()
}
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// The tool's canonical name, or what the model wrote when unknown.
    pub name: String,
    pub args: Map<String, V>,
    /// Why the call can't run as written, to tell the model.
    pub error: Option<String>,
}
#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    pub calls: Vec<Call>,
    /// The reply as kept in the conversation: cut before a result the model
    /// wrote itself.
    pub kept: String,
    /// Something was cut.
    pub cut: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Tool,
    ToolCall,
    Invoke,
    /// `<function_calls>` and `</function_calls>`: dropped, no call.
    Wrapper,
}
enum Tag {
    Open(Kind),
    /// Could still become a tag once more text arrives.
    Partial,
    /// `<result n=…`: the model is making results up.
    Result,
    No,
}
fn boundary(rest: &str) -> Option<bool> {
    rest.chars()
        .next()
        .map(|c| c.is_whitespace() || c == '>' || c == '/')
}
/// What starts at `s`, which begins with '<'.
fn classify(s: &str) -> Tag {
    for (open, kind) in [
        ("<tool_call", Kind::ToolCall),
        ("<tool", Kind::Tool),
        ("<invoke", Kind::Invoke),
        ("<function_calls", Kind::Wrapper),
        ("</function_calls", Kind::Wrapper),
    ] {
        if s.len() < open.len() {
            if open.starts_with(s) {
                return Tag::Partial;
            }
            continue;
        }
        if let Some(rest) = s.strip_prefix(open) {
            match boundary(rest) {
                None => return Tag::Partial,
                Some(true) => return Tag::Open(kind),
                // `<tool_call` is checked first; `<toolbox>` is no tag.
                Some(false) => continue,
            }
        }
    }
    let head = "<result";
    if s.len() < head.len() {
        return if head.starts_with(s) {
            Tag::Partial
        } else {
            Tag::No
        };
    }
    if let Some(rest) = s.strip_prefix(head) {
        let rest = rest.trim_start();
        if rest.is_empty() {
            return Tag::Partial;
        }
        for attr in ["n=", "tool=", "status="] {
            if rest.starts_with(attr) {
                return Tag::Result;
            }
            if attr.starts_with(rest) {
                return Tag::Partial;
            }
        }
    }
    Tag::No
}
/// The end of the opening tag at `s` (just past its '>'), honoring quotes.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => (),
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(i + 1),
            (None, '\n') if i > 4000 => return None,
            _ => (),
        }
    }
    None
}
/// The length of the block starting at `s`, if it is complete.
fn block_len(s: &str, kind: Kind) -> Option<usize> {
    let open = tag_end(s)?;
    if kind == Kind::Wrapper {
        return Some(open);
    }
    if s[..open].trim_end_matches('>').trim_end().ends_with('/') {
        return Some(open);
    }
    let close = match kind {
        Kind::Tool => "</tool>",
        Kind::ToolCall => "</tool_call>",
        _ => "</invoke>",
    };
    s[open..].find(close).map(|i| open + i + close.len())
}
enum Piece {
    Text(usize, usize),
    Call(usize, usize, Kind),
}
/// Split a reply into text and calls. With `done` unset, an undecided tail
/// (a tag still arriving) is left out. Returns the pieces and where a
/// made-up result begins.
fn scan(text: &str, done: bool) -> (Vec<Piece>, Option<usize>) {
    let mut pieces = vec![];
    let mut start = 0;
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        match classify(&text[i..]) {
            Tag::No => i += 1,
            Tag::Partial if done => i += 1,
            Tag::Partial => {
                pieces.push(Piece::Text(start, i));
                return (pieces, None);
            }
            Tag::Result => {
                pieces.push(Piece::Text(start, i));
                return (pieces, Some(i));
            }
            // In inline code it is an example, not a call.
            Tag::Open(_) if i > 0 && bytes[i - 1] == b'`' => i += 1,
            Tag::Open(kind) => match block_len(&text[i..], kind) {
                Some(n) => {
                    pieces.push(Piece::Text(start, i));
                    pieces.push(Piece::Call(i, i + n, kind));
                    i += n;
                    start = i;
                }
                None if done => {
                    pieces.push(Piece::Text(start, i));
                    pieces.push(Piece::Call(i, text.len(), kind));
                    return (pieces, None);
                }
                None => {
                    pieces.push(Piece::Text(start, i));
                    return (pieces, None);
                }
            },
        }
    }
    pieces.push(Piece::Text(start, text.len()));
    (pieces, None)
}
/// A fence line: "```" with an optional language.
fn fence(line: &str) -> bool {
    line.trim_end()
        .strip_prefix("```")
        .is_some_and(|lang| lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}
/// Text before a call, without a fence that opens around the call.
fn before_call(t: &str) -> &str {
    let trimmed = t.trim_end();
    let line_start = trimmed.rfind('\n').map_or(0, |i| i + 1);
    if fence(&trimmed[line_start..]) {
        &t[..line_start]
    } else {
        t
    }
}
/// Text after a call, without the fence that closes around it.
fn after_call(t: &str) -> &str {
    let lead = t.len() - t.trim_start().len();
    let rest = &t[lead..];
    let end = rest.find('\n').map_or(rest.len(), |i| i + 1);
    if rest[..end].trim_end() == "```" {
        &rest[end..]
    } else {
        t
    }
}
/// What the user sees of a reply so far: its prose without tool calls. Only
/// decided text is returned, so a longer reply's display extends a shorter
/// one's.
pub fn display(text: &str, done: bool) -> String {
    let (pieces, _) = scan(text, done);
    let mut out = String::new();
    let n = pieces.len();
    for (k, p) in pieces.iter().enumerate() {
        let Piece::Text(a, b) = *p else { continue };
        let mut t = &text[a..b];
        let after = k > 0 && matches!(pieces[k - 1], Piece::Call(..));
        let before = k + 1 < n;
        if after {
            // A closing fence may still be arriving.
            if !done && k + 1 == n {
                let lead = t.trim_start();
                if !lead.contains('\n') && "```".starts_with(lead.trim_end()) {
                    continue;
                }
            }
            t = after_call(t);
            if out.ends_with('\n') || out.is_empty() {
                t = t.trim_start_matches(['\n', ' ', '\t']);
            }
        }
        if before {
            t = before_call(t);
        } else if !done {
            t = undecided_tail(t);
        }
        out.push_str(t);
    }
    out
}
/// Leave out the end of streaming text that may still turn out to be a
/// fence around a call: a line starting with '`', or a complete fence line
/// followed by nothing but blanks.
fn undecided_tail(t: &str) -> &str {
    let line_start = t.rfind('\n').map_or(0, |i| i + 1);
    let last = &t[line_start..];
    if last.starts_with('`') {
        held_fence(&t[..line_start])
    } else if last.trim().is_empty() {
        held_fence(t)
    } else {
        t
    }
}
/// A complete fence line at the end of `t`, followed only by blanks, held back.
fn held_fence(t: &str) -> &str {
    let trimmed = t.trim_end();
    let line_start = trimmed.rfind('\n').map_or(0, |i| i + 1);
    if !trimmed.is_empty() && fence(&trimmed[line_start..]) {
        &t[..line_start]
    } else {
        t
    }
}
/// The calls in a finished reply, and the reply as kept.
pub fn parse(text: &str) -> Parsed {
    let (pieces, cut) = scan(text, true);
    let kept = match cut {
        Some(i) => text[..i].trim_end().to_owned(),
        None => text.to_owned(),
    };
    let mut calls = vec![];
    for p in pieces {
        if let Piece::Call(a, b, kind) = p {
            if kind == Kind::Wrapper {
                continue;
            }
            calls.push(call(&text[a..b], kind));
        }
    }
    Parsed {
        calls,
        kept,
        cut: cut.is_some(),
    }
}
/// `key="v"`, `key='v'` and `key=v` pairs of an opening tag.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let inner = tag
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim_end()
        .trim_end_matches('/');
    let mut out = vec![];
    let mut rest = inner
        .split_once(|c: char| c.is_whitespace())
        .map_or("", |x| x.1);
    loop {
        rest = rest.trim_start();
        let Some(eq) = rest.find('=') else { break };
        let key = rest[..eq].trim();
        if key.is_empty() || key.contains(char::is_whitespace) {
            // A bare word: skip it.
            let skip = rest.find(char::is_whitespace).unwrap_or(rest.len());
            rest = &rest[skip..];
            if skip == 0 {
                break;
            }
            continue;
        }
        let after = rest[eq + 1..].trim_start();
        let (value, next) = match after.chars().next() {
            Some(q @ ('"' | '\'')) => match after[1..].find(q) {
                Some(end) => (&after[1..1 + end], &after[end + 2..]),
                None => (&after[1..], ""),
            },
            _ => {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
        };
        out.push((key.to_owned(), entities(value)));
        rest = next;
    }
    out
}
/// XML entities in attribute values (bodies stay as written).
fn entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
/// One leading and one trailing line break, as around a block's content.
fn unwrap_lines(s: &str) -> &str {
    let s = s
        .strip_prefix("\r\n")
        .or_else(|| s.strip_prefix('\n'))
        .unwrap_or(s);
    s.strip_suffix("\r\n")
        .or_else(|| s.strip_suffix('\n'))
        .unwrap_or(s)
}
/// A JSON object body, bare or in a fence.
fn json_body(body: &str) -> Option<Map<String, V>> {
    let t = body.trim();
    let t = match t.strip_prefix("```") {
        Some(rest) => {
            let rest = rest.split_once('\n')?.1;
            rest.trim_end().strip_suffix("```")?.trim()
        }
        None => t,
    };
    if !t.starts_with('{') {
        return None;
    }
    match serde_json::from_str::<V>(t) {
        Ok(V::Object(m)) => Some(m),
        _ => None,
    }
}
/// `<key>v</key>` and `<param name="key">v</param>` children whose keys are
/// arguments of `tool` (all keys for an unknown tool), when nothing else but
/// blanks is in the body.
fn children(body: &str, tool: &str) -> Option<Map<String, V>> {
    let known: Vec<&str> = TOOLS
        .iter()
        .find(|t| t.0 == tool)
        .map(|t| t.1.to_vec())
        .unwrap_or_default();
    let mut out = Map::new();
    let mut rest = body;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if !rest.starts_with('<') {
            return None;
        }
        let end = tag_end(rest)?;
        let open = &rest[..end];
        let element = open
            .trim_start_matches('<')
            .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let (key, close) = if matches!(element.as_str(), "param" | "parameter" | "arg") {
            let name = attributes(open)
                .into_iter()
                .find(|(k, _)| k == "name")
                .map(|(_, v)| v)?;
            (arg_name(tool, &name), format!("</{element}>"))
        } else {
            let key = arg_name(tool, &element);
            if !known.is_empty() && !known.contains(&key.as_str()) {
                return None;
            }
            (key, format!("</{element}>"))
        };
        if open.trim_end_matches('>').trim_end().ends_with('/') {
            out.insert(key, V::String(String::new()));
            rest = &rest[end..];
            continue;
        }
        let value_end = rest[end..].find(&close)?;
        let raw = &rest[end..end + value_end];
        let value = if key == "content" {
            raw.strip_prefix('\n').unwrap_or(raw)
        } else {
            unwrap_lines(raw)
        };
        out.insert(key, V::String(value.to_owned()));
        rest = &rest[end + value_end + close.len()..];
    }
    (!out.is_empty()).then_some(out)
}
fn call(block: &str, kind: Kind) -> Call {
    let open_end = tag_end(block).unwrap_or(block.len());
    let open = &block[..open_end];
    let self_closing = open.ends_with('>') && open.trim_end_matches('>').trim_end().ends_with('/');
    let closer = match kind {
        Kind::ToolCall => "</tool_call>",
        Kind::Invoke => "</invoke>",
        _ => "</tool>",
    };
    let closed = self_closing || (block.len() > open_end && block.ends_with(closer));
    let body = if self_closing {
        ""
    } else if closed {
        &block[open_end..block.len() - closer.len()]
    } else {
        &block[open_end..]
    };
    let mut error = (!closed && !self_closing).then(|| {
        "the call isn't closed: end it with </tool> (or write it as <tool … />)".to_owned()
    });
    let attrs = attributes(open);
    let mut name = attrs
        .iter()
        .find(|(k, _)| k == "name")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let mut args = Map::new();
    let mut raw_body = body;
    if kind == Kind::ToolCall {
        match json_body(body) {
            Some(mut m) => {
                if let Some(V::String(n)) = m.remove("name") {
                    name = n;
                }
                let inner = m
                    .remove("arguments")
                    .or_else(|| m.remove("parameters"))
                    .or_else(|| m.remove("args"))
                    .or_else(|| m.remove("input"));
                match inner {
                    Some(V::Object(a)) => args = a,
                    Some(V::String(s)) => match serde_json::from_str::<V>(&s) {
                        Ok(V::Object(a)) => args = a,
                        _ => error = Some("arguments must be a JSON object".into()),
                    },
                    Some(_) => error = Some("arguments must be a JSON object".into()),
                    None => (),
                }
            }
            None => {
                error.get_or_insert_with(|| {
                    "a <tool_call> needs a JSON body like {\"name\": \"read\", \"arguments\": {…}}"
                        .into()
                });
            }
        }
        raw_body = "";
    }
    let tool = tool_name(&name);
    let canonical = tool.unwrap_or(name.as_str()).to_owned();
    args = args
        .into_iter()
        .map(|(k, v)| (arg_name(&canonical, &k), v))
        .collect();
    for (k, v) in attrs.into_iter().filter(|(k, _)| k != "name") {
        args.insert(arg_name(&canonical, &k), V::String(v));
    }
    // A file's content keeps its last line break; other values lose both.
    let content = if canonical == "write" {
        raw_body
            .strip_prefix("\r\n")
            .or_else(|| raw_body.strip_prefix('\n'))
            .unwrap_or(raw_body)
    } else {
        unwrap_lines(raw_body)
    };
    if !content.trim().is_empty() {
        if let Some(m) = json_body(content) {
            for (k, v) in m {
                args.insert(arg_name(&canonical, &k), v);
            }
        } else if let Some(m) = children(content, &canonical) {
            for (k, v) in m {
                args.insert(k, v);
            }
        } else if let Some(main) = TOOLS
            .iter()
            .find(|t| t.0 == canonical)
            .and_then(|t| t.1.first())
        {
            let value = if canonical == "write" {
                content.to_owned()
            } else {
                content.trim().to_owned()
            };
            args.insert((*main).to_owned(), V::String(value));
        }
    }
    if name.trim().is_empty() {
        error.get_or_insert_with(|| "the call has no tool name: <tool name=\"…\">".into());
    } else if tool.is_none() {
        error.get_or_insert_with(|| {
            format!(
                "unknown tool {:?}; the tools are {}",
                name.trim(),
                TOOLS.iter().map(|t| t.0).collect::<Vec<_>>().join(", ")
            )
        });
    }
    Call {
        name: canonical,
        args,
        error,
    }
}
/// A string argument, also given as a number or a boolean.
pub fn text(args: &Map<String, V>, key: &str) -> Option<String> {
    match args.get(key)? {
        V::String(s) => Some(s.clone()),
        V::Number(n) => Some(n.to_string()),
        V::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
pub fn number(args: &Map<String, V>, key: &str) -> Option<u64> {
    match args.get(key)? {
        V::Number(n) => n.as_u64(),
        V::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}
pub fn flag(args: &Map<String, V>, key: &str) -> bool {
    match args.get(key) {
        Some(V::Bool(b)) => *b,
        Some(V::String(s)) => matches!(s.trim(), "true" | "yes" | "1"),
        Some(V::Number(n)) => n.as_u64() == Some(1),
        _ => false,
    }
}
/// How one call went, for the next message to the model.
pub struct Outcome {
    pub ok: bool,
    pub text: String,
}
/// The user message that answers a reply's calls.
pub fn results(calls: &[Call], outcomes: &[Outcome], cut: bool) -> String {
    let mut out = String::new();
    if cut {
        out.push_str("(Your reply went on after the tool calls as if results had arrived; that part was ignored. The real results follow.)\n\n");
    }
    for (i, (c, o)) in calls.iter().zip(outcomes).enumerate() {
        let status = if o.ok { "ok" } else { "error" };
        out.push_str(&format!(
            "<result n=\"{}\" tool=\"{}\" status=\"{status}\">\n{}\n</result>\n",
            i + 1,
            attr(&c.name),
            o.text.trim_end_matches('\n')
        ));
    }
    out
}
fn attr(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "_-.".contains(*c))
        .take(40)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn one(reply: &str) -> Call {
        let p = parse(reply);
        assert_eq!(p.calls.len(), 1, "{reply}: {:?}", p.calls);
        p.calls.into_iter().next().unwrap()
    }
    fn arg(c: &Call, k: &str) -> String {
        text(&c.args, k).unwrap_or_else(|| panic!("{k} missing in {:?}", c.args))
    }
    #[test]
    fn plain_bodies_are_the_main_argument() {
        let c = one("Let me look.\n<tool name=\"read\">src/main.rs</tool>");
        assert_eq!(
            (c.name.as_str(), arg(&c, "path")),
            ("read", "src/main.rs".into())
        );
        assert!(c.error.is_none());
        let c = one("<tool name=\"bash\">\ncargo test --locked\n</tool>");
        assert_eq!(arg(&c, "command"), "cargo test --locked");
        let c = one("<tool name='list' />");
        assert_eq!((c.name.as_str(), c.args.len()), ("list", 0));
        let c = one("<tool name=read path=src/a.rs start=3 end=9/>");
        assert_eq!(
            (
                arg(&c, "path"),
                number(&c.args, "start"),
                number(&c.args, "end")
            ),
            ("src/a.rs".into(), Some(3), Some(9))
        );
    }
    #[test]
    fn json_bodies_bare_or_fenced() {
        let c = one(
            r#"<tool name="grep">{"pattern": "fn main", "path": "src", "ignore_case": true}</tool>"#,
        );
        assert_eq!(arg(&c, "pattern"), "fn main");
        assert!(flag(&c.args, "ignore_case"));
        let c = one(
            "<tool name=\"read\">\n```json\n{\"file_path\": \"a.rs\", \"offset\": 10}\n```\n</tool>",
        );
        assert_eq!(
            (arg(&c, "path"), number(&c.args, "start")),
            ("a.rs".into(), Some(10))
        );
        // Not JSON after all: the main argument.
        let c = one("<tool name=\"bash\">{ echo hi; } | cat</tool>");
        assert_eq!(arg(&c, "command"), "{ echo hi; } | cat");
    }
    #[test]
    fn write_keeps_content_exactly() {
        let c = one("<tool name=\"write\" path=\"notes.md\">\n# Title\n\n  indented\n</tool>");
        assert_eq!(arg(&c, "path"), "notes.md");
        assert_eq!(arg(&c, "content"), "# Title\n\n  indented\n");
        let c = one("<tool name=\"write\" path=\"one\">no newline</tool>");
        assert_eq!(arg(&c, "content"), "no newline");
        let c = one("<tool name=\"write\"><path>x</path><content>\nline\n</content></tool>");
        assert_eq!(
            (arg(&c, "path"), arg(&c, "content")),
            ("x".into(), "line\n".into())
        );
        // HTML content is content, not arguments.
        let c = one("<tool name=\"write\" path=\"a.html\"><div>hi</div></tool>");
        assert_eq!(arg(&c, "content"), "<div>hi</div>");
    }
    #[test]
    fn child_tags_and_params() {
        let c = one(
            "<tool name=\"edit\" path=\"src/lib.rs\">\n<old>\nfn a() {}\n</old>\n<new>\nfn a() -> u8 { 1 }\n</new>\n</tool>",
        );
        assert_eq!(
            (arg(&c, "old"), arg(&c, "new")),
            ("fn a() {}".into(), "fn a() -> u8 { 1 }".into())
        );
        let c = one(
            "<tool name=\"edit\"><param name=\"file_path\">x.rs</param><param name=\"old_string\">a</param><param name=\"new_string\">b</param><param name=\"replace_all\">true</param></tool>",
        );
        assert_eq!(
            (arg(&c, "path"), arg(&c, "old"), arg(&c, "new")),
            ("x.rs".into(), "a".into(), "b".into())
        );
        assert!(flag(&c.args, "all"));
        // An empty <new/> deletes.
        let c = one("<tool name=\"edit\" path=\"a\"><old>x</old><new/></tool>");
        assert_eq!(arg(&c, "new"), "");
    }
    #[test]
    fn other_formats_models_use() {
        let p = parse(
            "<function_calls>\n<invoke name=\"read_file\">\n<parameter name=\"path\">a.rs</parameter>\n</invoke>\n<invoke name=\"bash\">\n<parameter name=\"command\">ls</parameter>\n</invoke>\n</function_calls>",
        );
        assert_eq!(
            p.calls.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["read", "bash"]
        );
        assert_eq!(arg(&p.calls[1], "command"), "ls");
        let c = one(
            "<tool_call>\n{\"name\": \"list_files\", \"arguments\": {\"directory\": \"src\"}}\n</tool_call>",
        );
        assert_eq!((c.name.as_str(), arg(&c, "path")), ("list", "src".into()));
        let c = one(
            "<tool_call>{\"name\":\"grep\",\"arguments\":\"{\\\"pattern\\\":\\\"x\\\"}\"}</tool_call>",
        );
        assert_eq!(arg(&c, "pattern"), "x");
    }
    #[test]
    fn several_calls_stray_text_and_fences() {
        let reply = "I'll check two files.\n\n```xml\n<tool name=\"read\">a.rs</tool>\n```\n\nand\n<tool name=\"read\">b.rs</tool>\nThen I'll decide.";
        let p = parse(reply);
        assert_eq!(p.calls.len(), 2);
        assert!(!p.cut && p.kept == reply);
        assert_eq!(
            display(reply, true),
            "I'll check two files.\n\nand\nThen I'll decide."
        );
    }
    #[test]
    fn unknown_tools_and_broken_calls_are_errors() {
        let c = one("<tool name=\"deploy\">now</tool>");
        assert!(
            c.error
                .as_deref()
                .unwrap()
                .starts_with("unknown tool \"deploy\""),
            "{c:?}"
        );
        let c = one("<tool>ls</tool>");
        assert!(c.error.is_some());
        let c = one("<tool name=\"read\">a.rs");
        assert!(c.error.as_deref().unwrap().contains("isn't closed"));
        assert_eq!(arg(&c, "path"), "a.rs");
        let c = one("<tool_call>not json</tool_call>");
        assert!(c.error.is_some());
        // Prose that only looks like a tag is prose, and so is an example in inline code.
        let p = parse("Use <toolbox> or <tools> here; a < b and <result> stays.");
        assert!(p.calls.is_empty() && !p.cut);
        let example = "Call it as `<tool name=\"read\">path</tool>` in a reply.";
        assert!(parse(example).calls.is_empty());
        assert_eq!(display(example, true), example);
    }
    #[test]
    fn made_up_results_are_cut() {
        let reply = "<tool name=\"bash\">ls</tool>\n<result n=\"1\" tool=\"bash\" status=\"ok\">\nsrc\n</result>\nSo src exists. <tool name=\"read\">src/x</tool>";
        let p = parse(reply);
        assert_eq!(p.calls.len(), 1);
        assert!(p.cut && p.kept == "<tool name=\"bash\">ls</tool>");
        assert_eq!(display(reply, true), "");
    }
    #[test]
    fn streaming_display_only_grows() {
        let reply = "Looking.\n```xml\n<tool name=\"read\">\na.rs\n</tool>\n```\nDone `x` here.\n```rust\nfn main() {}\n```\nEnd <tool name=\"bash\">ls</tool>";
        let mut shown = String::new();
        for end in 0..=reply.len() {
            if !reply.is_char_boundary(end) {
                continue;
            }
            let now = display(&reply[..end], false);
            assert!(now.starts_with(&shown), "{end}: {shown:?} -> {now:?}");
            shown = now;
        }
        let last = display(reply, true);
        assert!(last.starts_with(&shown));
        assert_eq!(
            last,
            "Looking.\nDone `x` here.\n```rust\nfn main() {}\n```\nEnd "
        );
        // A tag still arriving is held back, then shown when it is no tag.
        assert_eq!(display("a <to", false), "a ");
        assert_eq!(display("a <tom", false), "a <tom");
        assert_eq!(display("x <res", false), "x ");
    }
    #[test]
    fn results_message() {
        let calls = parse("<tool name=\"read\">a</tool><tool name=\"bash\">false</tool>").calls;
        let text = results(
            &calls,
            &[
                Outcome {
                    ok: true,
                    text: "1\tfn a() {}\n".into(),
                },
                Outcome {
                    ok: false,
                    text: "exit status 1".into(),
                },
            ],
            false,
        );
        assert_eq!(
            text,
            "<result n=\"1\" tool=\"read\" status=\"ok\">\n1\tfn a() {}\n</result>\n<result n=\"2\" tool=\"bash\" status=\"error\">\nexit status 1\n</result>\n"
        );
        // What koyori writes is never taken for a call, and cuts a reply that copies it.
        assert!(parse(&text).calls.is_empty() && parse(&text).cut);
    }
    #[test]
    fn attributes_with_quotes_and_entities() {
        let a = attributes("<tool name=\"grep\" pattern='a \"b\"' glob=*.rs path=\"x&amp;y\">");
        assert_eq!(
            a,
            [
                ("name".to_owned(), "grep".to_owned()),
                ("pattern".into(), "a \"b\"".into()),
                ("glob".into(), "*.rs".into()),
                ("path".into(), "x&y".into())
            ]
        );
        // A '>' inside quotes doesn't end the tag.
        let c = one("<tool name=\"bash\" command=\"echo a > b\"/>");
        assert_eq!(arg(&c, "command"), "echo a > b");
    }
    #[test]
    fn delegate_shapes() {
        let c = one(
            "<tool name=\"delegate\" agent=\"codex\">Write tests for parser.rs and report.</tool>",
        );
        assert_eq!(
            (arg(&c, "task"), arg(&c, "agent")),
            (
                "Write tests for parser.rs and report.".into(),
                "codex".into()
            )
        );
        let c = one(
            "<tool name=\"delegate\">{\"tasks\":[{\"task\":\"a\"},{\"task\":\"b\",\"agent\":\"claude\"}],\"wait\":false}</tool>",
        );
        assert_eq!(c.args["tasks"].as_array().unwrap().len(), 2);
        let c = one("<tool name=\"check\">0f6f1c2e-5b1d-4c2e-9f7a-0123456789ab</tool>");
        assert_eq!(arg(&c, "threads"), "0f6f1c2e-5b1d-4c2e-9f7a-0123456789ab");
    }
}
