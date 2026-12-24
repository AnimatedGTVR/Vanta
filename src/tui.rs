//! `vanta tui`: an optional interactive view of a project.
//!
//! It shows the package, its dependencies and profiles, and lets you run
//! check, build, test and fmt with one key; their output and diagnostics
//! appear in the log pane. Everything shown comes from the real commands.
//! The TUI refuses to start when stdout is not a terminal or when `CI` is set.

use crate::term::Term;

#[cfg(not(feature = "tui"))]
pub fn command(_args: &[String], term: &Term) -> i32 {
    term.error("this vanta was built without the `tui` feature");
    1
}

#[cfg(feature = "tui")]
pub fn command(args: &[String], term: &Term) -> i32 {
    use std::io::IsTerminal;
    if let Some(a) = args.first() {
        term.error(&format!("unknown argument `{a}`"));
        return 2;
    }
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() || std::env::var_os("CI").is_some() {
        term.error("`vanta tui` needs an interactive terminal");
        eprintln!("  = help: use `vanta build`, `vanta test` or `vanta check` in scripts and CI");
        return 2;
    }
    let manifest = match crate::pkg::manifest::Manifest::find(std::path::Path::new(".")) {
        Ok(m) => m,
        Err(e) => {
            e.report(term);
            return 2;
        }
    };
    match app::run(manifest) {
        Ok(()) => 0,
        Err(e) => {
            term.error(&format!("terminal error: {e}"));
            1
        }
    }
}

#[cfg(feature = "tui")]
mod app {
    use std::io;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
    use ratatui::layout::{Constraint, Direction, Layout};
    use ratatui::style::{Color, Modifier, Style};
    use ratatui::text::{Line, Span};
    use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};

    use crate::pkg::manifest::Manifest;

    const ACTIONS: &[(&str, &str, &[&str])] = &[
        ("c", "check", &["check"]),
        ("b", "build", &["build"]),
        ("r", "build --release", &["build", "--release"]),
        ("t", "test", &["test"]),
        ("f", "fmt --check", &["fmt", "--check"]),
    ];

    struct State {
        log: Vec<String>,
        scroll: u16,
        running: Option<(String, Instant)>,
        last: Option<(String, i32, Duration)>,
    }

    pub fn run(manifest: Manifest) -> io::Result<()> {
        let mut terminal = ratatui::init();
        let result = event_loop(&mut terminal, &manifest);
        ratatui::restore();
        result
    }

    fn event_loop(terminal: &mut ratatui::DefaultTerminal, m: &Manifest) -> io::Result<()> {
        let exe = std::env::current_exe()?;
        let mut st = State { log: vec!["Press a key to run a command.".into()], scroll: 0, running: None, last: None };
        let (tx, rx) = mpsc::channel::<Result<(Vec<String>, i32), String>>();
        loop {
            if let Ok(msg) = rx.try_recv() {
                let (name, started) = st.running.take().unwrap_or_default_pair();
                match msg {
                    Ok((lines, code)) => {
                        st.log = lines;
                        st.last = Some((name, code, started.elapsed()));
                    }
                    Err(e) => st.log = vec![e],
                }
                st.scroll = 0;
            }
            terminal.draw(|f| draw(f, m, &st))?;
            if !event::poll(Duration::from_millis(100))? {
                continue;
            }
            let Event::Key(key) = event::read()? else { continue };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
                KeyCode::Up | KeyCode::Char('k') => st.scroll = st.scroll.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => st.scroll = st.scroll.saturating_add(1),
                KeyCode::PageUp => st.scroll = st.scroll.saturating_sub(20),
                KeyCode::PageDown => st.scroll = st.scroll.saturating_add(20),
                KeyCode::Char(ch) if st.running.is_none() => {
                    if let Some((_, name, args)) = ACTIONS.iter().find(|a| a.0.starts_with(ch)) {
                        st.running = Some((name.to_string(), Instant::now()));
                        let tx = tx.clone();
                        let exe = exe.clone();
                        let dir = m.dir.clone();
                        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
                        std::thread::spawn(move || {
                            let out = Command::new(exe).args(&args).arg("--plain").current_dir(dir).stdin(Stdio::null()).output();
                            let msg = match out {
                                Ok(o) => {
                                    let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                                    text.push_str(&String::from_utf8_lossy(&o.stderr));
                                    Ok((text.lines().map(str::to_string).collect(), o.status.code().unwrap_or(1)))
                                }
                                Err(e) => Err(format!("cannot run vanta: {e}")),
                            };
                            let _ = tx.send(msg);
                        });
                    }
                }
                _ => {}
            }
        }
    }

    trait PairDefault {
        fn unwrap_or_default_pair(self) -> (String, Instant);
    }
    impl PairDefault for Option<(String, Instant)> {
        fn unwrap_or_default_pair(self) -> (String, Instant) {
            self.unwrap_or_else(|| (String::new(), Instant::now()))
        }
    }

    fn draw(f: &mut ratatui::Frame, m: &Manifest, st: &State) {
        let accent = Style::default().fg(Color::Black).bg(Color::Magenta).add_modifier(Modifier::BOLD);
        let rows =
            Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(1), Constraint::Min(5), Constraint::Length(1)]).split(f.area());
        let title =
            Line::from(vec![Span::styled(" VANTA ", accent), Span::raw(format!("  v{}   {} {}", crate::cli::VERSION, m.package.name, m.package.version))]);
        f.render_widget(Paragraph::new(title), rows[0]);

        let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(34), Constraint::Min(20)]).split(rows[1]);
        let mut info: Vec<ListItem> = vec![
            ListItem::new(Line::from(vec![Span::styled("Package  ", Style::default().add_modifier(Modifier::BOLD)), Span::raw(m.package.name.clone())])),
            ListItem::new(format!("Kind     {}", if m.is_lib() { "library" } else { "application" })),
            ListItem::new(format!("Entry    {}", crate::pkg::display_path(&m.entry_path()))),
            ListItem::new(""),
            ListItem::new(Span::styled("Dependencies", Style::default().add_modifier(Modifier::BOLD))),
        ];
        if m.dependencies.is_empty() {
            info.push(ListItem::new("  none"));
        }
        for d in &m.dependencies {
            info.push(ListItem::new(format!("  {}", d.name)));
        }
        info.push(ListItem::new(""));
        info.push(ListItem::new(Span::styled("Commands", Style::default().add_modifier(Modifier::BOLD))));
        for (k, name, _) in ACTIONS {
            info.push(ListItem::new(Line::from(vec![
                Span::styled(format!("  {k} "), Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)),
                Span::raw(*name),
            ])));
        }
        info.push(ListItem::new(Line::from(vec![Span::styled("  q ", Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)), Span::raw("quit")])));
        f.render_widget(List::new(info).block(Block::default().borders(Borders::ALL).title(" Project ")), cols[0]);

        let lines: Vec<Line> = st
            .log
            .iter()
            .map(|l| {
                let style = if l.starts_with("error") {
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
                } else if l.starts_with("warning") {
                    Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
                } else if l.contains(" PASS ") {
                    Style::default().fg(Color::Green)
                } else if l.contains(" FAIL ") {
                    Style::default().fg(Color::Red)
                } else {
                    Style::default()
                };
                Line::styled(l.clone(), style)
            })
            .collect();
        f.render_widget(
            Paragraph::new(lines).wrap(Wrap { trim: false }).scroll((st.scroll, 0)).block(Block::default().borders(Borders::ALL).title(" Output ")),
            cols[1],
        );

        let status = match (&st.running, &st.last) {
            (Some((name, t)), _) => format!(" running vanta {name}… {:.1}s", t.elapsed().as_secs_f64()),
            (None, Some((name, code, d))) => format!(
                " vanta {name}: {} in {}   ↑/↓ scroll",
                if *code == 0 { "ok".to_string() } else { format!("exit {code}") },
                crate::term::format_duration(*d)
            ),
            _ => " ready   ↑/↓ scroll".into(),
        };
        f.render_widget(Paragraph::new(status).style(Style::default().add_modifier(Modifier::DIM)), rows[2]);
    }
}
