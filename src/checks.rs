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
    for (width, inner, x) in [(45, 37, 4), (160, 100, 30)] {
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
    assert!(config::parse("harness='opencode'").is_err());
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
            // The prompt's bar takes the lane's color: Build is green.
            let stripe = b.content.iter().find(|c| c.symbol() == "▍").unwrap();
            assert_eq!(
                stripe.fg,
                if explicit {
                    Color::Rgb(80, 90, 100)
                } else {
                    Color::Indexed(2)
                }
            );
            assert_ne!(stripe.bg, Color::Reset);
        }
    }
}
