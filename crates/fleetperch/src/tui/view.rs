//! Drawing. Reads [`App`] and never mutates it; all agent text is sanitized before use.

use super::app::{App, Mode, Pane};
use super::format::{
    clock, compact, duration, project_name, relative_to, sanitize, session_elapsed, session_tokens,
    severity_label, short_model, status_label, timeline_line, truncate, Tone,
};
use fleetperch_core::{brand, SessionStatus, Severity};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Paragraph, Row, Table, TableState};
use ratatui::Frame;

/// Below this width the three panes stack vertically.
const WIDE: u16 = 110;

pub fn draw(f: &mut Frame, app: &App, now_ms: i64) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(f.area());

    f.render_widget(Paragraph::new(header_line(app)), header);

    let (sessions_area, inbox_area, timeline_area) = if body.width >= WIDE {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)])
                .areas(body);
        let [top, bottom] =
            Layout::vertical([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(left);
        (top, bottom, right)
    } else {
        let [a, b, c] = Layout::vertical([
            Constraint::Percentage(40),
            Constraint::Percentage(25),
            Constraint::Percentage(35),
        ])
        .areas(body);
        (a, b, c)
    };

    draw_sessions(f, app, sessions_area, now_ms);
    draw_inbox(f, app, inbox_area, now_ms);
    draw_timeline(f, app, timeline_area);
    f.render_widget(Paragraph::new(footer_line(app)), footer);
}

fn pane_block(title: String, focused: bool) -> Block<'static> {
    let style = if focused {
        Style::new().fg(Color::Cyan)
    } else {
        Style::new().fg(Color::DarkGray)
    };
    Block::bordered()
        .border_style(style)
        .title(Span::styled(title, style.add_modifier(Modifier::BOLD)))
}

fn header_line(app: &App) -> Line<'static> {
    let open = app.attention.len();
    let mut spans = vec![
        Span::styled(format!(" {} ", brand::NAME), Style::new().bold().reversed()),
        Span::raw(format!(" {} ", app.endpoint)),
    ];
    let (state, style) = match (&app.error, app.live, app.loaded) {
        (Some(_), _, _) => ("offline", Style::new().fg(Color::Red)),
        (None, true, _) => ("live", Style::new().fg(Color::Green)),
        (None, false, true) => ("polling", Style::new().fg(Color::Yellow)),
        (None, false, false) => ("connecting", Style::new().fg(Color::DarkGray)),
    };
    spans.push(Span::styled(format!("● {state}"), style));
    spans.push(Span::raw(format!("   {} sessions", app.sessions.len())));
    let inbox_style = if open > 0 {
        Style::new().fg(Color::Yellow).bold()
    } else {
        Style::new()
    };
    spans.push(Span::styled(
        format!("   {open} need attention"),
        inbox_style,
    ));
    Line::from(spans)
}

fn footer_line(app: &App) -> Line<'static> {
    if app.mode == Mode::Filter {
        return Line::from(vec![
            Span::styled(" filter: ", Style::new().fg(Color::Cyan)),
            Span::raw(app.filter.clone()),
            Span::styled("▏", Style::new().fg(Color::Cyan)),
            Span::styled(
                "   enter apply · esc clear",
                Style::new().fg(Color::DarkGray),
            ),
        ]);
    }
    if let Some(e) = &app.error {
        return Line::styled(format!(" {e}"), Style::new().fg(Color::Red));
    }
    if let Some(n) = &app.notice {
        return Line::styled(format!(" {n}"), Style::new().fg(Color::Yellow));
    }
    let mut help = String::from(
        " tab pane · j/k move · enter open · r resolve · d dismiss · / filter · R refresh · q quit",
    );
    if !app.filter.is_empty() {
        help = format!(" [filter: {}] esc clears ·{help}", app.filter);
    }
    Line::styled(help, Style::new().fg(Color::DarkGray))
}

fn status_style(s: SessionStatus) -> Style {
    match s {
        SessionStatus::Working => Style::new().fg(Color::Green),
        SessionStatus::Waiting => Style::new().fg(Color::Yellow).bold(),
        SessionStatus::Idle => Style::new().fg(Color::Gray),
        SessionStatus::Ended => Style::new().fg(Color::DarkGray),
    }
}

fn severity_style(s: Severity) -> Style {
    match s {
        Severity::Critical => Style::new().fg(Color::Red).bold(),
        Severity::High => Style::new().fg(Color::Red),
        Severity::Warn => Style::new().fg(Color::Yellow),
        Severity::Info => Style::new().fg(Color::Blue),
        Severity::None => Style::new().fg(Color::DarkGray),
    }
}

fn draw_sessions(f: &mut Frame, app: &App, area: Rect, now_ms: i64) {
    let visible = app.visible_sessions();
    let title = format!(" Sessions ({}) ", visible.len());
    let block = pane_block(title, app.focus == Pane::Sessions);
    if visible.is_empty() {
        let msg = if !app.loaded {
            "Loading…"
        } else if app.filter.is_empty() {
            "No sessions yet. Start an agent and it shows up here."
        } else {
            "No session matches the filter."
        };
        f.render_widget(Paragraph::new(msg).block(block).dark_gray(), area);
        return;
    }
    let rows = visible.iter().map(|s| {
        let open = app.open_session.as_deref() == Some(s.id.as_str());
        let mut status = status_label(s.status).to_owned();
        if s.open_attention > 0 {
            status = format!("{status} !{}", s.open_attention);
        }
        let row = Row::new(vec![
            Cell::from(status).style(status_style(s.status)),
            Cell::from(app.agent_name(&s.agent)),
            Cell::from(project_name(s.cwd.as_deref())),
            Cell::from(sanitize(s.git_branch.as_deref().unwrap_or("-"))),
            Cell::from(short_model(s.model.as_deref())),
            Cell::from(duration(session_elapsed(s, now_ms))),
            Cell::from(compact(session_tokens(s))),
        ]);
        if open {
            row.style(Style::new().add_modifier(Modifier::BOLD))
        } else {
            row
        }
    });
    let header = Row::new([
        "status", "agent", "project", "branch", "model", "elapsed", "tokens",
    ])
    .style(Style::new().fg(Color::DarkGray));
    let table = Table::new(
        rows,
        [
            Constraint::Length(11),
            Constraint::Length(12),
            Constraint::Fill(3),
            Constraint::Fill(3),
            Constraint::Fill(2),
            Constraint::Length(7),
            Constraint::Length(7),
        ],
    )
    .header(header)
    .block(block)
    .row_highlight_style(Style::new().reversed())
    .highlight_symbol("› ");
    let mut state = TableState::default().with_selected(app.session_index());
    f.render_stateful_widget(table, area, &mut state);
}

fn draw_inbox(f: &mut Frame, app: &App, area: Rect, now_ms: i64) {
    let visible = app.visible_attention();
    let block = pane_block(
        format!(" Needs attention ({}) ", visible.len()),
        app.focus == Pane::Inbox,
    );
    if visible.is_empty() {
        let msg = if app.loaded {
            "All clear."
        } else {
            "Loading…"
        };
        f.render_widget(Paragraph::new(msg).block(block).dark_gray(), area);
        return;
    }
    let rows = visible.iter().map(|a| {
        Row::new(vec![
            Cell::from(severity_label(a.severity)).style(severity_style(a.severity)),
            Cell::from(duration(now_ms - a.ts)),
            Cell::from(app.agent_name(&a.agent)),
            Cell::from(sanitize(&a.title)),
        ])
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(4),
            Constraint::Length(6),
            Constraint::Length(12),
            Constraint::Fill(1),
        ],
    )
    .header(Row::new(["sev", "age", "agent", "what"]).style(Style::new().fg(Color::DarkGray)))
    .block(block)
    .row_highlight_style(Style::new().reversed())
    .highlight_symbol("› ");
    let mut state = TableState::default().with_selected(app.attention_index());
    f.render_stateful_widget(table, area, &mut state);
}

fn tone_style(t: Tone) -> Style {
    match t {
        Tone::Prompt => Style::new().fg(Color::Cyan).bold(),
        Tone::Agent => Style::new(),
        Tone::Dim => Style::new().fg(Color::DarkGray),
        Tone::Command => Style::new().fg(Color::Magenta),
        Tone::Ok => Style::new().fg(Color::Green),
        Tone::Failed => Style::new().fg(Color::Red),
        Tone::Edit => Style::new().fg(Color::Yellow),
        Tone::Tool => Style::new().fg(Color::Blue),
        Tone::Ask => Style::new().fg(Color::Yellow).bold(),
    }
}

fn draw_timeline(f: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Pane::Timeline;
    let Some(id) = app.open_session.as_deref() else {
        let block = pane_block(" Timeline ".into(), focused);
        let msg = "Select a session and press enter to follow it here.";
        f.render_widget(Paragraph::new(msg).block(block).dark_gray(), area);
        return;
    };
    let title = match app.open_session_info() {
        Some(s) => {
            let name = s
                .title
                .as_deref()
                .map(sanitize)
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| project_name(s.cwd.as_deref()));
            format!(" {} · {} ", app.agent_name(&s.agent), truncate(&name, 50))
        }
        None => format!(" Session {} ", truncate(&sanitize(id), 12)),
    };
    let cwd = app.open_session_info().and_then(|s| s.cwd.as_deref());
    let lines: Vec<Line> = app
        .timeline
        .iter()
        .filter_map(|e| timeline_line(e).map(|l| (e.ts, l)))
        .map(|(ts, l)| {
            Line::from(vec![
                Span::styled(format!("{} ", clock(ts)), Style::new().fg(Color::DarkGray)),
                Span::styled(format!("{:<5} ", l.tag), tone_style(l.tone)),
                Span::styled(relative_to(&l.text, cwd), tone_style(l.tone)),
            ])
        })
        .collect();
    let inner_height = area.height.saturating_sub(2) as usize;
    let (start, end) = window(lines.len(), inner_height, app.timeline_offset);
    let newer = lines.len() - end;
    let scrolled = if newer > 0 {
        format!("↓{newer} newer ")
    } else {
        String::new()
    };
    let block = pane_block(format!("{title}{scrolled}"), focused);
    let body: Vec<Line> = if lines.is_empty() {
        vec![Line::styled(
            "No activity loaded yet.",
            Style::new().fg(Color::DarkGray),
        )]
    } else {
        lines[start..end].to_vec()
    };
    f.render_widget(Paragraph::new(body).block(block), area);
}

/// Which `[start, end)` slice of `total` lines to show in `height` rows, `offset` lines up
/// from the newest.
fn window(total: usize, height: usize, offset: usize) -> (usize, usize) {
    let end = total.saturating_sub(offset).max(height.min(total));
    let start = end.saturating_sub(height);
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::Update;
    use fleetperch_core::{Attention, AttentionStatus, Session};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::collections::HashMap;

    #[test]
    fn window_follows_tail_and_scrolls() {
        assert_eq!(window(100, 10, 0), (90, 100));
        assert_eq!(window(100, 10, 5), (85, 95));
        assert_eq!(window(100, 10, 95), (0, 10));
        assert_eq!(window(3, 10, 0), (0, 3));
        assert_eq!(window(0, 10, 0), (0, 0));
    }

    fn render(app: &App, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).expect("terminal");
        term.draw(|f| draw(f, app, 120_000)).expect("draw");
        let buf = term.backend().buffer().clone();
        (0..h)
            .map(|y| {
                (0..w)
                    .map(|x| buf[(x, y)].symbol().to_owned())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn renders_sessions_and_inbox_without_escapes() {
        let mut app = App::new("127.0.0.1:7421".into(), HashMap::new());
        app.apply(Update::Data {
            sessions: vec![Session {
                id: "s1".into(),
                agent: "codex".into(),
                agent_version: None,
                model: Some("gpt-5".into()),
                cwd: Some("/w/shop".into()),
                git_branch: Some("main".into()),
                title: None,
                source_path: None,
                status: SessionStatus::Waiting,
                started_at: 0,
                last_event_at: 0,
                event_count: 3,
                tokens_in: 1500,
                tokens_out: 0,
                cache_read: 0,
                cache_write: 0,
                context_tokens: 0,
                open_attention: 1,
            }],
            attention: vec![Attention {
                id: "a1".into(),
                session_id: "s1".into(),
                event_id: "e".into(),
                agent: "codex".into(),
                rule_id: "r".into(),
                severity: Severity::High,
                title: "Runs \x1b[31mrm -rf\x1b[0m".into(),
                detail: String::new(),
                ts: 60_000,
                status: AttentionStatus::Open,
                auto_resolve: false,
            }],
        });
        let screen = render(&app, 140, 20);
        assert!(screen.contains("waiting !1"), "{screen}");
        assert!(screen.contains("shop"));
        assert!(screen.contains("1.5k"));
        assert!(screen.contains("2m"));
        assert!(screen.contains("Runs rm -rf"));
        assert!(!screen.contains('\x1b'));
        assert!(screen.contains("1 need attention"));
        // Narrow terminals stack the panes instead of failing.
        let narrow = render(&app, 60, 30);
        assert!(narrow.contains("Timeline"));
    }
}
