//! Terminal dashboard for a running `lolc-crawl server`.
//!
//!   docker exec -it lolc-crawl lolc-crawl tui      (or Portainer > Console)
//!   lolc-crawl tui --url http://myserver:8787      (from another machine)
//!   lolc-crawl status                              (one-shot, scriptable)
//!   lolc-crawl run-now                             (start a crawl now)
//!
//! It reads GET /status once a second; it never touches the Riot API itself.

use crate::progress::{now, Snapshot};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Gauge, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;
use std::time::Duration;

const FG: Color = Color::Rgb(230, 230, 235);
const SUB: Color = Color::Rgb(160, 160, 170);
const DIM: Color = Color::Rgb(100, 100, 110);
const BORDER: Color = Color::Rgb(60, 60, 68);
const GOOD: Color = Color::Rgb(74, 222, 128);
const BAD: Color = Color::Rgb(248, 113, 113);
const GOLD: Color = Color::Rgb(234, 189, 88);

fn base_url(args: &[String]) -> String {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--url" {
            if let Some(u) = it.next() {
                return u.trim_end_matches('/').to_string();
            }
        }
    }
    if let Some(u) = crate::net::setting("LOLC_STATUS_URL") {
        return u.trim_end_matches('/').to_string();
    }
    let port = crate::net::setting("LOLC_PORT").unwrap_or_else(|| "8787".into());
    format!("http://127.0.0.1:{port}")
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build()
}

fn with_token(r: ureq::Request) -> ureq::Request {
    match crate::net::setting("LOLC_TOKEN") {
        Some(t) => r.set("Authorization", &format!("Bearer {t}")),
        None => r,
    }
}

fn fetch(agent: &ureq::Agent, base: &str) -> Result<Snapshot, String> {
    with_token(agent.get(&format!("{base}/status")))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(401, _) => "server wants a token: set LOLC_TOKEN".to_string(),
            ureq::Error::Status(c, _) => format!("server returned HTTP {c}"),
            ureq::Error::Transport(t) => format!("can't reach {base} ({t}). Is `lolc-crawl server` running?"),
        })?
        .into_json()
        .map_err(|e| format!("bad status JSON: {e}"))
}

fn post_run(agent: &ureq::Agent, base: &str) -> String {
    match with_token(agent.post(&format!("{base}/run"))).call() {
        Ok(_) => "Crawl starting...".into(),
        Err(ureq::Error::Status(409, _)) => "A crawl is already running.".into(),
        Err(e) => format!("run-now failed: {e}"),
    }
}

pub fn run_now(args: &[String]) -> Result<(), String> {
    println!("{}", post_run(&agent(), &base_url(args)));
    Ok(())
}

// ---------------------------------------------------------------- formatting

fn dur(secs: u64) -> String {
    let (d, h, m, s) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60, secs % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

fn ago(t: u64) -> String {
    if t == 0 {
        "never".into()
    } else {
        format!("{} ago", dur(now().saturating_sub(t)))
    }
}

/// HH:MM:SS (UTC) for log lines.
fn clock(t: u64) -> String {
    let s = t % 86400;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// ETA for the current phase from its average speed so far.
fn eta(s: &Snapshot) -> Option<u64> {
    let elapsed = now().saturating_sub(s.phase_started);
    if s.step == 0 || s.total <= s.step || elapsed == 0 {
        return None;
    }
    Some(((s.total - s.step) as f64 * elapsed as f64 / s.step as f64) as u64)
}

pub fn print_status(args: &[String]) -> Result<(), String> {
    let base = base_url(args);
    let s = fetch(&agent(), &base)?;
    let state = if s.crawling { "CRAWLING" } else { "idle" };
    println!("lolc crawler @ {base}   [{state}]   up {}", dur(now().saturating_sub(s.started_at)));
    println!("  platform {}   patch {}   runs {}", s.platform.to_uppercase(), s.patch, s.runs);
    let pct = if s.total > 0 { s.step * 100 / s.total } else { 0 };
    let eta_txt = eta(&s).map(|e| format!(", ETA {}", dur(e))).unwrap_or_default();
    if s.total > 0 {
        println!("  phase    {} {}/{} ({pct}%){eta_txt}", s.phase, s.step, s.total);
    } else {
        println!("  phase    {}", s.phase);
    }
    if !s.crawling && s.next_run > 0 {
        println!("  next run in {}", dur(s.next_run.saturating_sub(now())));
    }
    for w in &s.windows {
        println!("  rate {:>4}s window: {}/{} (Riot limit {})", w.secs, w.used, w.cap, w.riot_limit);
    }
    println!("  builds   {} games, {} champions", s.builds_matches, s.builds_champions);
    println!("  stored   {} games in MongoDB (kept {} days)", s.stored_games, s.ttl_days);
    println!("  this run +{} matches, total +{} since start, {} API requests", s.matches_added_run, s.matches_added_total, s.requests_total);
    println!("  mongodb  {} (last write {})", s.db, ago(s.db_last_write));
    if let Some(ok) = &s.last_ok {
        println!("  last ok  {ok}");
    }
    for (t, e) in s.errors.iter().rev().take(3) {
        println!("  error    [{}] {e}", clock(*t));
    }
    Ok(())
}

// ---------------------------------------------------------------- TUI

pub fn run(args: &[String]) -> Result<(), String> {
    let base = base_url(args);
    let agent = agent();
    let mut terminal = ratatui::init();
    let mut note: Option<(u64, String)> = None;
    let result = loop {
        let snap = fetch(&agent, &base);
        if let Err(e) = terminal.draw(|f| draw(f, &snap, &base, note.as_ref().map(|n| n.1.as_str()))) {
            break Err(e.to_string());
        }
        if note.as_ref().is_some_and(|n| now() - n.0 > 5) {
            note = None;
        }
        match event::poll(Duration::from_millis(1000)) {
            Ok(true) => {
                if let Ok(Event::Key(k)) = event::read() {
                    if k.kind != KeyEventKind::Press {
                        continue;
                    }
                    match k.code {
                        KeyCode::Char('q') | KeyCode::Esc => break Ok(()),
                        KeyCode::Char('c') if k.modifiers.contains(crossterm::event::KeyModifiers::CONTROL) => break Ok(()),
                        KeyCode::Char('r') => note = Some((now(), post_run(&agent, &base))),
                        _ => {}
                    }
                }
            }
            Ok(false) => {}
            Err(e) => break Err(e.to_string()),
        }
    };
    ratatui::restore();
    result
}

fn block(title: &str) -> Block<'_> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .title(Span::styled(format!(" {title} "), Style::default().fg(SUB).add_modifier(Modifier::BOLD)))
}

fn draw(f: &mut Frame, snap: &Result<Snapshot, String>, base: &str, note: Option<&str>) {
    let area = f.area();
    let s = match snap {
        Ok(s) => s,
        Err(e) => {
            let p = Paragraph::new(vec![
                Line::from(Span::styled("Not connected", Style::default().fg(BAD).add_modifier(Modifier::BOLD))),
                Line::from(""),
                Line::from(Span::styled(e.clone(), Style::default().fg(SUB))),
                Line::from(""),
                Line::from(Span::styled("Retrying every second. q to quit.", Style::default().fg(DIM))),
            ])
            .wrap(Wrap { trim: true })
            .block(block("lolc crawler"));
            f.render_widget(p, area);
            return;
        }
    };

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // header
            Constraint::Length(3), // phase gauge
            Constraint::Length(2 + s.windows.len().max(1) as u16), // rate
            Constraint::Length(9), // stats + errors
            Constraint::Min(5),    // log
            Constraint::Length(1), // footer
        ])
        .split(area);

    // Header.
    let (state, color) = if s.crawling {
        ("\u{25cf} CRAWLING", GOOD)
    } else if s.phase == "Error" {
        ("\u{25cf} ERROR", BAD)
    } else {
        ("\u{25cb} IDLE", SUB)
    };
    let mut head = vec![
        Span::styled(format!(" {state} "), Style::default().fg(color).add_modifier(Modifier::BOLD)),
        Span::styled(format!(" {} ", s.platform.to_uppercase()), Style::default().fg(FG)),
        Span::styled(format!(" patch {} ", if s.patch.is_empty() { "-" } else { &s.patch }), Style::default().fg(FG)),
        Span::styled(format!(" up {} ", dur(now().saturating_sub(s.started_at))), Style::default().fg(SUB)),
        Span::styled(format!(" runs {} ", s.runs), Style::default().fg(SUB)),
    ];
    if !s.crawling && s.next_run > 0 {
        head.push(Span::styled(format!(" next run in {} ", dur(s.next_run.saturating_sub(now()))), Style::default().fg(GOLD)));
    }
    f.render_widget(Paragraph::new(Line::from(head)).block(block(&format!("lolc crawler \u{2022} {base}"))), rows[0]);

    // Phase progress.
    let ratio = if s.total > 0 { (s.step as f64 / s.total as f64).min(1.0) } else if s.crawling { 0.0 } else { 1.0 };
    let label = if s.total > 0 {
        let eta_txt = eta(s).map(|e| format!("  \u{2022}  ETA {}", dur(e))).unwrap_or_default();
        format!("{}  {}/{}  ({:.0}%){eta_txt}", s.phase, s.step, s.total, ratio * 100.0)
    } else {
        s.phase.clone()
    };
    f.render_widget(
        Gauge::default()
            .block(block("Progress"))
            .gauge_style(Style::default().fg(Color::Rgb(200, 200, 210)).bg(Color::Rgb(35, 35, 40)))
            .label(Span::styled(label, Style::default().fg(FG).add_modifier(Modifier::BOLD)))
            .ratio(ratio),
        rows[1],
    );

    // Rate windows.
    let rate_block = block("Riot API rate (capped at 90% of the limit)");
    let inner = rate_block.inner(rows[2]);
    f.render_widget(rate_block, rows[2]);
    let lines = Layout::default()
        .direction(Direction::Vertical)
        .constraints(s.windows.iter().map(|_| Constraint::Length(1)).collect::<Vec<_>>())
        .split(inner);
    for (w, r) in s.windows.iter().zip(lines.iter()) {
        let ratio = if w.cap > 0 { (w.used as f64 / w.cap as f64).min(1.0) } else { 0.0 };
        let col = if ratio > 0.95 { GOLD } else { Color::Rgb(150, 150, 160) };
        f.render_widget(
            Gauge::default()
                .gauge_style(Style::default().fg(col).bg(Color::Rgb(30, 30, 35)))
                .label(format!("{:>4}s window  {}/{}  (Riot {})", w.secs, w.used, w.cap, w.riot_limit))
                .ratio(ratio),
            *r,
        );
    }

    // Stats + errors side by side.
    let mid = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[3]);
    let kv = |k: &str, v: String, c: Color| {
        Line::from(vec![Span::styled(format!("{k:<13}"), Style::default().fg(DIM)), Span::styled(v, Style::default().fg(c))])
    };
    let db_col = if s.db.starts_with("error") { BAD } else if s.db == "ok" { GOOD } else { SUB };
    let stats = vec![
        kv("Builds", format!("{} games \u{2022} {} champions", s.builds_matches, s.builds_champions), FG),
        kv("Stored", format!("{} games in MongoDB \u{2022} kept {} days", s.stored_games, s.ttl_days), FG),
        kv("This run", format!("+{} matches", s.matches_added_run), FG),
        kv("Since start", format!("+{} matches \u{2022} {} requests", s.matches_added_total, s.requests_total), FG),
        kv("MongoDB", format!("{} \u{2022} last write {}", s.db, ago(s.db_last_write)), db_col),
        kv("Last result", s.last_ok.clone().unwrap_or_else(|| "-".into()), SUB),
        kv("Finished", ago(s.last_finish), SUB),
    ];
    f.render_widget(Paragraph::new(stats).wrap(Wrap { trim: true }).block(block("Stats")), mid[0]);
    let errs: Vec<ListItem> = if s.errors.is_empty() {
        vec![ListItem::new(Span::styled("No errors", Style::default().fg(GOOD)))]
    } else {
        s.errors
            .iter()
            .rev()
            .take(6)
            .map(|(t, e)| {
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{} ", clock(*t)), Style::default().fg(DIM)),
                    Span::styled(e.clone(), Style::default().fg(BAD)),
                ]))
            })
            .collect()
    };
    f.render_widget(List::new(errs).block(block(&format!("Errors ({})", s.errors.len()))), mid[1]);

    // Log: newest at the bottom, as many lines as fit.
    let h = rows[4].height.saturating_sub(2) as usize;
    let log: Vec<ListItem> = s
        .log
        .iter()
        .skip(s.log.len().saturating_sub(h))
        .map(|(t, m)| {
            let c = if m.starts_with("ERROR") { BAD } else if m.starts_with("[db]") { GOOD } else { SUB };
            ListItem::new(Line::from(vec![
                Span::styled(format!("{} ", clock(*t)), Style::default().fg(DIM)),
                Span::styled(m.clone(), Style::default().fg(c)),
            ]))
        })
        .collect();
    f.render_widget(List::new(log).block(block("Log (UTC)")), rows[4]);

    // Footer.
    let mut foot = vec![
        Span::styled(" q ", Style::default().fg(Color::Black).bg(SUB)),
        Span::styled(" quit   ", Style::default().fg(DIM)),
        Span::styled(" r ", Style::default().fg(Color::Black).bg(SUB)),
        Span::styled(" run crawl now   ", Style::default().fg(DIM)),
    ];
    if let Some(n) = note {
        foot.push(Span::styled(n.to_string(), Style::default().fg(GOLD)));
    }
    f.render_widget(Paragraph::new(Line::from(foot)), rows[5]);
}

/// Render one frame to an off-screen buffer (used by tests).
#[cfg(test)]
pub fn render_to_string(s: &Snapshot, w: u16, h: u16) -> String {
    use ratatui::backend::TestBackend;
    let mut t = ratatui::Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| draw(f, &Ok(s.clone()), "http://127.0.0.1:8787", None)).unwrap();
    let buf = t.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        for x in 0..w {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::RateWindow;

    #[test]
    fn dashboard_renders_progress_rate_and_errors() {
        let t = now();
        let s = Snapshot {
            started_at: t - 3700,
            platform: "euw1".into(),
            phase: "Matches".into(),
            phase_started: t - 100,
            step: 50,
            total: 200,
            crawling: true,
            runs: 2,
            requests_total: 1234,
            windows: vec![
                RateWindow { secs: 1, used: 9, cap: 18, riot_limit: 20 },
                RateWindow { secs: 120, used: 88, cap: 90, riot_limit: 100 },
            ],
            patch: "16.23".into(),
            builds_matches: 356,
            builds_champions: 152,
            db: "ok".into(),
            errors: [(t, "EUW1_123: timeout".to_string())].into(),
            log: [(t, "[crawl] 434 new matches to fetch".to_string())].into(),
            ..Default::default()
        };
        let out = render_to_string(&s, 110, 34);
        assert!(out.contains("CRAWLING"), "{out}");
        assert!(out.contains("Matches  50/200  (25%)"), "{out}");
        assert!(out.contains("ETA 5m 00s"), "{out}");
        assert!(out.contains("88/90"), "{out}");
        assert!(out.contains("356 games"), "{out}");
        assert!(out.contains("EUW1_123: timeout"), "{out}");
        assert!(out.contains("434 new matches"), "{out}");
        println!("{out}");
    }
}
