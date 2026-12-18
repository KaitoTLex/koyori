mod transcript;
use super::*;
#[test]
fn docs_contract() {
    for bad in [
        "harness='claude'\ntokens=100",
        "harness='fixture'\nroute='online'\ntokens=100",
        "harness='fixture'\ntokens=0",
    ] {
        assert!(config::parse(&format!("[docs]\n{bad}")).is_err());
    }
    for width in [45, 160] {
        let mut term =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 24)).unwrap();
        let mut a = App {
            mode: Mode::Draft,
            lane: input::Lane::Docs,
            ..Default::default()
        };
        term.draw(|f| ui::draw(f, &mut a, &config::Config::default(), "demo", &[]))
            .unwrap();
        let screen = term
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(!screen.contains("Inbox"));
        for item in [
            "Docs · Now",
            "evidence only",
            "1-4 page",
            "Docs  Fake",
            "Worker idle",
        ] {
            assert!(screen.contains(item));
        }
    }
}
#[test]
fn wrapped_selection() {
    use ratatui::{
        Terminal,
        backend::TestBackend,
        style::{Color, Modifier},
    };
    // The prompt's text sits after its bar and two cells of padding.
    for (width, inner, x) in [(45, 36, 5), (160, 99, 31)] {
        let mut term = Terminal::new(TestBackend::new(width, 24)).unwrap();
        let text = format!("{}界e\u{301}x", "z".repeat(inner - 1));
        let mut app = App {
            mode: Mode::Draft,
            draft: vim::Vim::new(&text).unwrap(),
            ..Default::default()
        };
        for c in "f界vl".chars() {
            app.draft.key(c);
        }
        for mono in [false, true] {
            let cfg = config::Config {
                palette: Some(theme::indexed(false, true)),
                mono,
                ..Default::default()
            };
            term.draw(|f| ui::draw(f, &mut app, &cfg, "demo", &[]))
                .unwrap();
            let b = term.backend().buffer();
            // The wrapped half of the prompt starts with the wide glyph.
            let y = (0..24).find(|y| b[(x, *y)].symbol() == "界").unwrap();
            assert_eq!(b[(x + 2, y)].symbol(), "e\u{301}");
            for col in [x, x + 2] {
                let cell = &b[(col, y)];
                assert!(cell.modifier.contains(Modifier::UNDERLINED));
                if !mono {
                    assert_eq!(cell.bg, Color::Indexed(238));
                }
            }
            assert!(!b[(x + 3, y)].modifier.contains(Modifier::UNDERLINED));
        }
    }
}
#[test]
fn unique() {
    for a in ACTIONS {
        assert_eq!(ACTIONS.iter().filter(|x| *x == a).count(), 1);
        assert_eq!(lookup(a).unwrap().name(), *a);
    }
}
#[test]
fn theme_and_binding_reject() {
    assert!(config::parse("[base16]\nbase00='bad'").is_err());
    assert!(config::parse("[keys]\n'<leader>z'='compose'\n'<Space>z'='send'").is_err());
    assert!(config::parse("[keys]\n'<leader>sl'='send'").is_err());
    assert!(config::parse("[keys]\n'<leader>'='send'").is_err());
    assert!(config::parse("[keys]\n'<leader>q'='quit'\n'<leader>qq'='quit'").is_err());
    // A user chord replaces the default it would shadow; "none" unbinds.
    let c = config::parse("[keys]\n'<leader>ff'='compose'\nj='none'").unwrap();
    assert_eq!(c.keys.get(" ff"), Some(&Action::Compose));
    assert!(!c.keys.contains_key(" f") && !c.keys.contains_key("j"));
    assert!(config::parse("vim=true").unwrap().keys.contains_key(" v"));
    assert!(!config::defaults().unwrap().keys.contains_key(" v"));
    // The sessions chord leaves Vim's leader send and newline alone.
    let vim = config::parse("vim=true").unwrap();
    assert_eq!(vim.keys.get(" S"), Some(&Action::Sessions));
    assert!(vim.keys.contains_key(" ss") && vim.keys.contains_key(" sn"));
    assert!(config::parse("harness='fake'").unwrap().harness == Some(Provider::Fake));
    assert!(config::parse("harness='codex'").unwrap().harness == Some(Provider::Codex));
    assert!(config::parse("harness='opencode'").unwrap().harness == Some(Provider::OpenCode));
    assert!(config::parse("harness='auto'").unwrap().harness.is_none());
    assert!(config::parse("harness='gemini'").is_err());
    // The default boot order: koyori's own agent, then the CLIs, each by
    // the CLI's own spelling.
    assert_eq!(
        Provider::BOOT.map(Provider::name),
        ["direct", "opencode", "dsh", "claude", "codex", "agy"]
    );
    assert_eq!(
        harness::KNOWN.map(|k| k.name),
        Provider::CLIS.map(Provider::name)
    );
    assert!(config::parse("harness='direct'").unwrap().harness == Some(Provider::Direct));
    for p in Provider::BOOT.into_iter().chain([Provider::Fake]) {
        assert_eq!(Provider::named(p.name()), Some(p));
        assert_eq!(
            <Provider as clap::ValueEnum>::from_str(p.name(), true).ok(),
            Some(p)
        );
    }
}
#[test]
fn prompt_first() {
    // Fresh threads take typing right away; slash words offer commands.
    let mut app = App::default();
    app.focus_composer();
    assert_eq!(app.label(), "Insert");
    assert!(menu::slash("mo").iter().any(|c| c.1 == "model"));
    assert!(menu::slash("").len() > 10);
    for (_, name, _) in menu::COMMANDS {
        if !name.is_empty() {
            assert!(lookup(name).is_ok(), "{name}");
        }
    }
    assert!(lookup("models").is_ok() && lookup("exit").is_ok());
}
#[test]
fn question_card() {
    use ratatui::{Terminal, backend::TestBackend, style::Color};
    let mut s = question::Sheet::from_codex(&serde_json::json!({"questions":[
        {"id":"color","header":"Color","question":"Which color should the button be?","isOther":true,"isSecret":false,
         "options":[{"label":"Pink","description":"warm and loud"},{"label":"Purple","description":"cool"}]},
        {"id":"key","header":"Key","question":"Your API key?","isOther":false,"isSecret":true,"options":null}]}))
    .unwrap();
    let palette = [Color::Reset; 16];
    let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
    let mut card = review::Card::default();
    let mut screen = |s: &question::Sheet, card: &review::Card| {
        term.draw(|f| ui::question_card(f, s, card, "Codex", "", f.area(), &palette))
            .unwrap();
        let b = term.backend().buffer();
        (0..20u16)
            .map(|y| (0..60u16).map(|x| b[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let text = screen(&s, &card);
    for want in [
        "Codex asks · 1/2",
        "Color",
        "Which color should the button be?",
        "› ○ 1. Pink",
        "warm and loud",
        "○ 2. Purple",
        "○ Other: type your own answer",
        "0 of 2 answered",
        "enter pick",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    // A phone-sized card keeps every key in view.
    let mut narrow = Terminal::new(TestBackend::new(41, 14)).unwrap();
    narrow
        .draw(|f| ui::question_card(f, &s, &card, "Codex", "", f.area(), &palette))
        .unwrap();
    let b = narrow.backend().buffer();
    let text: String = (0..14u16)
        .map(|y| (0..41u16).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n")
        .collect();
    for want in [
        "enter pick  1-9 pick  X decline",
        "↑↓ choose  ←→ question  esc back",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    // A secret answer shows as dots while it is typed and when confirmed.
    s.pick();
    s.show(1);
    s.type_str("sk-123");
    card.typing = true;
    let text = screen(&s, &card);
    assert!(
        text.contains("› ● Other: ••••••") && text.contains("enter keep"),
        "{text}"
    );
    card.typing = false;
    card.confirm = Some(true);
    let text = screen(&s, &card);
    for want in [
        "Send these answers?",
        "Color",
        "  Pink",
        "Key",
        "  ••••••••",
        "y send  n back",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    card.confirm = Some(false);
    let text = screen(&s, &card);
    assert!(
        text.contains("Decline to answer?") && text.contains("Codex is told you declined"),
        "{text}"
    );
    assert!(!text.contains("sk-123"));
}
#[test]
fn cells() {
    use ratatui::{Terminal, backend::TestBackend, style::Color};
    for width in [45, 160] {
        let mut term = Terminal::new(TestBackend::new(width, 24)).unwrap();
        let mut app = App {
            width,
            draft: vim::Vim::new("test").unwrap(),
            ..Default::default()
        };
        let mut cfg = config::Config::default();
        app.editor.snapshot = Some(theme::indexed(false, true));
        for explicit in [false, true] {
            if explicit {
                cfg.palette = Some([Color::Rgb(80, 90, 100); 16]);
            }
            term.draw(|f| ui::draw(f, &mut app, &cfg, "demo", &[]))
                .unwrap();
            let b = term.backend().buffer();
            let text = b.content.iter().map(|c| c.symbol()).collect::<String>();
            for name in ["koyori", "Fake", "NORMAL", "test", "space menu", "offline"] {
                assert!(text.contains(name), "{text}");
            }
            // Only what is needed: no permanent inbox or gate chrome.
            for name in ["Inbox", "Gates", "supervised"] {
                assert!(!text.contains(name), "{text}");
            }
            // The prompt's box, as opencode's: its bar in the lane's color
            // (Build is green) on the canvas, ending in `╹` over the footer.
            let (_, p) = theme::resolve(&cfg, &app.editor);
            let lane = if explicit {
                Color::Rgb(80, 90, 100)
            } else {
                Color::Indexed(2)
            };
            let at = |s: &str| {
                let i = b.content.iter().position(|c| c.symbol() == s).unwrap();
                (i as u16 % width, i as u16 / width)
            };
            let (x, edge) = at("╹");
            assert_eq!(b[(x, edge)].fg, lane);
            let panel = theme::prompt(&p);
            assert_ne!(panel, p[0], "the panel shows against the canvas");
            // Bar rows: a padding row, the draft, a gap, the info row.
            for y in edge - 4..edge {
                assert_eq!(b[(x, y)].symbol(), "┃");
                assert_eq!((b[(x, y)].fg, b[(x, y)].bg), (lane, p[0]));
                for col in [x + 1, x + width.min(108) / 2, x + 40] {
                    assert_eq!(b[(col, y)].bg, panel, "{col},{y}");
                }
            }
            assert_eq!(
                b[(x + 3, edge - 3)].symbol(),
                "t",
                "the draft after the padding"
            );
            assert_eq!(b[(x + 3, edge - 1)].symbol(), "B", "Build on the info row");
            assert!((x + 1..x + 40).all(|c| b[(c, edge - 2)].symbol() == " "));
            // Under the panel a half cell of it: upper half blocks on the canvas.
            for col in x + 1..x + 40 {
                let c = &b[(col, edge)];
                assert_eq!((c.symbol(), c.fg, c.bg), ("▀", panel, p[0]));
            }
        }
    }
}
#[test]
fn boxes_show_everywhere() {
    use ratatui::{Terminal, backend::TestBackend, style::Color};
    let flat = |c: Color| {
        let mut p = [c; 16];
        p[5] = Color::Rgb(192, 200, 245);
        p
    };
    // Sixteen colors: bright black panels, selections in the canvas.
    for p in [
        theme::koyori(false, theme::Depth::Ansi),
        theme::koyori(true, theme::Depth::Ansi),
        theme::indexed(false, false),
    ] {
        let s = theme::surfaces(p);
        assert_eq!((s[1], s[2]), (Color::Indexed(8), Color::Reset));
        assert_eq!(theme::prompt(&s), Color::Indexed(8));
    }
    // Lightness (CIE L*) and its steps.
    let l = |c: Color| theme::lightness(anim::rgb(c).unwrap());
    let near = |step: f64, want: f64| (step - want).abs() < 0.6;
    // A colorscheme without a float or Visual background: placed from the
    // canvas toward the text, 9 and 24 lighter, the prompt 7 above the
    // raised surface, as opencode's sits above its messages'.
    let canvas = Color::Rgb(26, 27, 38);
    let s = theme::surfaces(flat(canvas));
    assert!(near(l(s[1]) - l(canvas), 9.0), "{s:?}");
    assert!(near(l(s[2]) - l(canvas), 24.0), "{s:?}");
    assert!(near(l(theme::prompt(&s)) - l(s[1]), 7.0));
    // A float's own surface stays; a selection the float's color gets its own.
    let mut p = flat(canvas);
    p[1] = Color::Rgb(40, 42, 54);
    p[2] = p[1];
    let s = theme::surfaces(p);
    assert_eq!(s[1], p[1]);
    assert!(near(l(s[2]) - l(canvas), 24.0), "{s:?}");
    // A float darker than the text area (Kanagawa: NormalFloat #16161D,
    // Normal #1F1F28, Visual #223249 too near) is raised above it instead.
    let mut p = flat(Color::Rgb(0x1f, 0x1f, 0x28));
    p[1] = Color::Rgb(0x16, 0x16, 0x1d);
    p[2] = Color::Rgb(0x22, 0x32, 0x49);
    p[4] = Color::Rgb(0x54, 0x54, 0x6d);
    p[5] = Color::Rgb(0xdc, 0xd7, 0xba);
    let s = theme::surfaces(p);
    assert!(near(l(s[1]) - l(p[0]), 9.0), "{s:?}");
    let prompt = theme::prompt(&s);
    assert!(l(prompt) > l(s[1]) + 6.0 && l(s[2]) > l(s[1]) + 5.0);
    // Its line numbers' color, base04 for hints and the placeholder, is
    // lifted to read on the prompt.
    assert!(l(s[4]) - l(prompt) >= 24.5, "{s:?}");
    // Light, and a text too near the canvas to blend toward: black or white.
    let s = theme::surfaces(flat(Color::Rgb(250, 250, 250)));
    assert!(near(l(Color::Rgb(250, 250, 250)) - l(s[1]), 9.0), "{s:?}");
    assert!(l(theme::prompt(&s)) < l(s[1]) - 6.0);
    let s = theme::surfaces([Color::Rgb(80, 90, 100); 16]);
    assert!(matches!(s[1], Color::Rgb(r, ..) if r > 85));
    // On the terminal's own background koyori's surfaces stay unless it says
    // otherwise (probe.rs): Shigure's #1D1A1B is too near them, and they are
    // placed from it toward its text; suisei's navy keeps them.
    let own = theme::koyori(false, theme::Depth::Rgb);
    assert_eq!(theme::surfaces(own), own);
    // Its prompt sits between its plum surfaces, apart from both.
    let prompt = theme::prompt(&own);
    assert!(l(prompt) > l(own[1]) + 4.0 && l(prompt) < l(own[2]) - 2.9);
    let rgb = |c: u32| anim::rgb(Color::from_u32(c));
    let shigure = rgb(0x1d1a1b);
    let c = theme::lightness(shigure.unwrap());
    let s = theme::surfaces_on(own, shigure, rgb(0xdbd1ca));
    assert!(near(l(s[1]) - c, 9.0), "{s:?}");
    assert_eq!(s[2], own[2]);
    let prompt = theme::prompt_on(&s, shigure);
    assert!(l(prompt) > l(s[1]) + 6.0 && (l(prompt) - l(s[2])).abs() >= 2.9);
    assert_eq!(theme::surfaces_on(own, rgb(0x020a1c), rgb(0x6086b2)), own);
    // At 256 colors the prompt keeps a step of its own between 236 and the
    // selection's 238, and placed surfaces keep their steps when rounded.
    let s = theme::surfaces(theme::indexed(false, true));
    assert_eq!(
        (s[1], theme::prompt(&s), s[2]),
        (
            Color::Indexed(236),
            Color::Indexed(237),
            Color::Indexed(238)
        )
    );
    let mut p = theme::indexed(false, true);
    p[1] = Color::Indexed(234);
    let s = theme::surfaces_on(p, shigure, None);
    assert!(l(s[1]) - c >= 4.5 && l(s[2]) - l(s[1]) >= 5.0, "{s:?}");
    assert!(matches!(s[1], Color::Indexed(16..)));
    // In 16 colors the boxes are bright black; without colors only
    // characters, and no half-block edge in the terminal's own color.
    let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
    for (mono, panel) in [(false, Color::Indexed(8)), (true, Color::Reset)] {
        let cfg = config::Config {
            palette: Some(theme::koyori(false, theme::Depth::Ansi)),
            mono,
            ..Default::default()
        };
        let mut app = App::default();
        term.draw(|f| ui::draw(f, &mut app, &cfg, "demo", &[]))
            .unwrap();
        let b = term.backend().buffer();
        let bar = b.content.iter().position(|c| c.symbol() == "┃").unwrap() as u16;
        let (x, y) = (bar % 80, bar / 80);
        assert_eq!(b[(x + 1, y)].bg, panel);
        assert_eq!(b.content.iter().any(|c| c.symbol() == "▀"), !mono);
        assert_eq!(b[(x, y + 4)].symbol(), if mono { " " } else { "╹" });
    }
    // Under 24 rows the box drops the gap above its info row.
    let mut term = Terminal::new(TestBackend::new(45, 20)).unwrap();
    let mut app = App {
        draft: vim::Vim::new("test").unwrap(),
        ..Default::default()
    };
    let cfg = config::Config {
        palette: Some(theme::indexed(false, true)),
        ..Default::default()
    };
    term.draw(|f| ui::draw(f, &mut app, &cfg, "demo", &[]))
        .unwrap();
    let b = term.backend().buffer();
    let edge = b.content.iter().position(|c| c.symbol() == "╹").unwrap() as u16;
    let (x, y) = (edge % 45, edge / 45);
    let row = |y: u16| (x..45).map(|c| b[(c, y)].symbol()).collect::<String>();
    assert!(row(y - 1).starts_with("┃  Build"), "{}", row(y - 1));
    assert!(row(y - 2).starts_with("┃  test"), "{}", row(y - 2));
    assert_eq!(row(y - 3).trim(), "┃");
}
