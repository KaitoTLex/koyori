use super::*;
use ratatui::{
    Terminal,
    backend::TestBackend,
    style::{Color, Modifier},
};
fn turn(s: &str) -> engine::Turn {
    engine::Turn {
        id: "one".into(),
        prompt: "Show the change".into(),
        answer: s.into(),
        state: "running".into(),
    }
}
fn paint(
    term: &mut Terminal<TestBackend>,
    a: &mut App,
    h: &[engine::Turn],
    mono: bool,
) -> Vec<String> {
    let cfg = config::Config {
        palette: Some(std::array::from_fn(|i| Color::Indexed(i as u8))),
        mono,
        ..Default::default()
    };
    term.draw(|f| ui::draw(f, a, &cfg, "demo", h)).unwrap();
    let b = term.backend().buffer();
    b.content
        .chunks(b.area.width as usize)
        .map(|row| {
            row.iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}
#[test]
fn anchored_stream() {
    let mut term = Terminal::new(TestBackend::new(45, 24)).unwrap();
    let mut app = App::default();
    let mut h = [turn(
        &(0..100).map(|i| format!("line {i}\n")).collect::<String>(),
    )];
    paint(&mut term, &mut app, &h, false);
    app.scroll = 5;
    let first = paint(&mut term, &mut app, &h, false)[3].clone();
    h[0].answer.push_str("```rust\nlet a = 1;\n");
    assert_eq!(paint(&mut term, &mut app, &h, true)[3], first);
    app.scroll -= 1;
    assert_ne!(paint(&mut term, &mut app, &h, true)[3], first);
    app.scroll = 0;
    assert!(
        paint(&mut term, &mut app, &h, true)
            .join("")
            .contains("let a")
    );
}
#[test]
fn long_history() {
    let mut term = Terminal::new(TestBackend::new(45, 24)).unwrap();
    let mut app = App::default();
    let mut h = [turn(
        &"# heading\n- a long piece of text here\n".repeat(10000),
    )];
    paint(&mut term, &mut app, &h, false);
    let now = Instant::now();
    for i in 0..20 {
        h[0].answer.push_str(&format!("\nitem {i}"));
        assert!(
            paint(&mut term, &mut app, &h, false)
                .join("")
                .contains(&format!("item {i}"))
        );
    }
    println!("20 redraws after 20000 lines: {:?}", now.elapsed());
    assert!(now.elapsed() < Duration::from_millis(500));
}
#[test]
fn transcript_cells() {
    let t = turn(
        "## Preview\n- Keep `draft` when changes arrive during streaming\n1. Check output\n```rust\n\tlet count = 42; // retained\n    let msg = \"safe\";\n```\n```diff\n@@ -1 +1 @@\n-old\n+new\n```\n\x1b]8;;file:///bad\x07text\u{9b}2J",
    );
    let mut errors = vec![];
    for w in [45, 160] {
        let mut term = Terminal::new(TestBackend::new(w, 48)).unwrap();
        let mut app = App::default();
        for mono in [false, true] {
            let rows = paint(&mut term, &mut app, std::slice::from_ref(&t), mono);
            println!("--- {w} mono={mono}\n{}", rows.join("\n"));
            for (needle, role, attr) in [
                ("Preview", 13, Modifier::BOLD),
                ("- Keep", 12, Modifier::BOLD),
                ("1.", 12, Modifier::BOLD),
                ("draft", 10, Modifier::UNDERLINED),
                ("let", 14, Modifier::BOLD),
                ("42", 9, Modifier::empty()),
                ("// retained", 4, Modifier::ITALIC),
                ("\"safe\"", 11, Modifier::empty()),
                ("@@", 13, Modifier::BOLD),
                ("-old", 8, Modifier::empty()),
                ("+new", 11, Modifier::empty()),
            ] {
                let (y, x) = rows
                    .iter()
                    .enumerate()
                    .find_map(|(y, s)| s.find(needle).map(|i| (y, s[..i].chars().count())))
                    .unwrap();
                let c = &term.backend().buffer()[(x as u16, y as u16)];
                println!("{needle} @ {x},{y}: {:?} {:?}", c.fg, c.modifier);
                if !c.modifier.contains(attr)
                    || c.fg
                        != if mono {
                            Color::Reset
                        } else {
                            Color::Indexed(role)
                        }
                {
                    errors.push(needle)
                }
            }
            if !rows.iter().any(|s| s.contains("        let count")) {
                errors.push("tab")
            }
            if w == 45
                && !rows
                    .iter()
                    .any(|s| s.starts_with("       during streaming"))
            {
                errors.push("wrap")
            }
            assert!(!rows.join("").chars().any(char::is_control));
        }
    }
    assert!(errors.is_empty(), "{errors:?}");
}
#[test]
fn reasoning_tools_and_text_apart() {
    let t = turn(
        "claude · opus · manual\n\n\u{2234} check the parser\n\n\u{2234} then the tests\n\nTool Read src/parser.rs t1\n\nTool t1 done\n\n\u{2234} looks fine\nThe parser is fine.",
    );
    let mut term = Terminal::new(TestBackend::new(80, 30)).unwrap();
    let mut app = App::default();
    let rows = paint(&mut term, &mut app, std::slice::from_ref(&t), false);
    println!("{}", rows.join("\n"));
    let at = |needle: &str| {
        rows.iter()
            .enumerate()
            .find_map(|(y, s)| {
                s.find(needle)
                    .map(|i| (s[..i].chars().count() as u16, y as u16))
            })
            .unwrap_or_else(|| panic!("{needle} missing"))
    };
    let cell = |needle: &str| term.backend().buffer()[at(needle)].clone();
    // One reasoning block per run of lines, as opencode's: a header, done
    // once something follows it, a blank row, then the text behind a bar.
    assert_eq!(
        rows.iter().filter(|r| r.ends_with("┃ Thought")).count(),
        2,
        "{rows:?}"
    );
    let (_, header) = at("┃ Thought");
    assert!(rows[header as usize + 1].is_empty(), "{rows:?}");
    assert!(
        rows[header as usize + 2].ends_with("┃ check the parser"),
        "{rows:?}"
    );
    assert!(
        rows[header as usize + 3].ends_with("┃ then the tests"),
        "{rows:?}"
    );
    assert!(!cell("check the parser").modifier.contains(Modifier::ITALIC));
    for (needle, role, attr) in [
        ("┃ Thought", 1, Modifier::empty()),
        ("Thought", 10, Modifier::empty()),
        ("check the parser", 4, Modifier::empty()),
        ("✓", 11, Modifier::empty()),
        ("Read", 14, Modifier::BOLD),
        ("src/parser.rs", 6, Modifier::empty()),
        ("The parser is fine", 5, Modifier::empty()),
    ] {
        let c = cell(needle);
        assert!(
            c.fg == Color::Indexed(role) && c.modifier.contains(attr),
            "{needle}: {:?} {:?}",
            c.fg,
            c.modifier
        );
    }
    // Text after reasoning starts its own paragraph.
    let (_, text) = at("The parser is fine");
    assert!(rows[text as usize - 1].is_empty(), "{rows:?}");
}
#[test]
fn message_boxes() {
    // The prompt is a box as opencode's user message; answered questions a
    // block as its BlockTool.
    let mut t = turn("Asked.\n\nAnswered q1 · Color: Pink · Key: (hidden)\n\nDone.");
    t.prompt = "- a prompt long enough to wrap inside its panel at forty-five columns".into();
    t.state = "completed".into();
    let mut term = Terminal::new(TestBackend::new(45, 30)).unwrap();
    for mono in [false, true] {
        let mut app = App::default();
        let rows = paint(&mut term, &mut app, std::slice::from_ref(&t), mono);
        println!("{}", rows.join("\n"));
        let b = term.backend().buffer();
        let color = |i: u8| {
            if mono {
                Color::Reset
            } else {
                Color::Indexed(i)
            }
        };
        let find = |s: &str| rows.iter().position(|r| r.contains(s)).unwrap();
        // The conversation's column is 2..43; the message's bar is in the
        // Build lane's color on the raised surface, padded a row above and
        // below, its text two cells in and wrapped two cells short.
        let (top, end) = (1u16, find("Asked.") as u16 - 2);
        for y in top..=end {
            let bar = &b[(2, y)];
            assert_eq!((bar.symbol(), bar.fg, bar.bg), ("┃", color(11), color(1)));
            for x in [3, 4, 41, 42] {
                assert_eq!(b[(x, y)].bg, color(1), "{x},{y}");
                assert!(x < 41 || b[(x, y)].symbol() == " ", "{x},{y}");
            }
        }
        assert!(rows[top as usize].trim() == "┃" && rows[end as usize].trim() == "┃");
        assert!(rows[2].starts_with("  ┃  - a prompt"), "{rows:?}");
        // The bullet's hanging indent survives the bar.
        assert!(rows[3].starts_with("  ┃    "), "{rows:?}");
        assert!(rows[end as usize + 1].is_empty());
        // The block: a notch in the canvas's color (a cell of it here, a
        // plain bar without colors), a muted title, each question's name
        // above its answer, a blank row between.
        let title = find("# Questions");
        let notch = if mono { "┃" } else { " " };
        for y in title - 1..=title + 7 {
            let c = &b[(2, y as u16)];
            assert_eq!((c.symbol(), c.bg), (notch, color(0)), "{y}");
            assert_eq!(b[(3, y as u16)].bg, color(1));
            assert_eq!(b[(42, y as u16)].bg, color(1));
        }
        let at = |y: usize| rows[y].trim_start_matches([' ', '┃']).to_owned();
        assert_eq!(
            (title - 1..title + 8).map(at).collect::<Vec<_>>(),
            [
                "",
                "# Questions",
                "",
                "Color",
                "Pink",
                "",
                "Key",
                "(hidden)",
                ""
            ]
        );
        assert_eq!(b[(5, title as u16)].fg, color(4));
        assert_eq!(b[(5, title as u16 + 2)].fg, color(4));
        assert_eq!(b[(5, title as u16 + 3)].fg, color(5));
        assert!(rows[title + 8].is_empty() && rows[title + 9].contains("Done."));
    }
}
#[test]
fn thinking_spins_then_says_how_long() {
    let mut term = Terminal::new(TestBackend::new(80, 30)).unwrap();
    let mut app = App::default();
    // Followed from before its reasoning began, so its block is timed.
    let mut h = [turn("claude · opus · manual\n")];
    paint(&mut term, &mut app, &h, false);
    h[0].answer.push_str("\u{2234} weigh the options\n");
    let rows = paint(&mut term, &mut app, &h, false);
    let header = rows
        .iter()
        .find(|r| r.ends_with(" Thinking"))
        .unwrap_or_else(|| panic!("{rows:?}"));
    let glyph = header.trim_end_matches(" Thinking").chars().last().unwrap();
    assert!(
        anim::SPINNER.iter().any(|s| s.starts_with(glyph)),
        "{header}"
    );
    assert!(header.trim_start().starts_with("┃ "), "{header}");
    std::thread::sleep(std::time::Duration::from_millis(170));
    let later = paint(&mut term, &mut app, &h, false);
    let turned = later.iter().find(|r| r.ends_with(" Thinking")).unwrap();
    assert_ne!(turned, header, "the spinner turns");
    // Text ends the block: it reports how long it took.
    h[0].answer.push_str("Pick the second.\n");
    let rows = paint(&mut term, &mut app, &h, false);
    let done = rows
        .iter()
        .find(|r| r.contains("┃ Thought · "))
        .unwrap_or_else(|| panic!("{rows:?}"));
    assert!(
        done.ends_with("ms") && !rows.iter().any(|r| r.contains("Thinking")),
        "{rows:?}"
    );
    // Never timed when first seen already thinking: no duration.
    let mut other = App::default();
    let rows = paint(&mut term, &mut other, &h, false);
    assert!(rows.iter().any(|r| r.ends_with("┃ Thought")), "{rows:?}");
}
