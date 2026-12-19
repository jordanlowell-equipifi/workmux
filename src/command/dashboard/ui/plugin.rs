//! Plugin tab rendering: a table of the plugin's rows and the selected row's preview.

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span, Text},
    widgets::{Cell, Paragraph, Row, Table, Wrap},
};
use unicode_width::UnicodeWidthStr;

use super::super::app::{App, PluginOutput};
use super::format;
use super::theme::ThemePalette;

/// Render the open plugin's rows, or why there are none to show. When a
/// refresh fails, the last rows stay under a line with the error.
pub fn render_plugin_table(f: &mut Frame, app: &mut App, area: Rect, index: usize) {
    let palette = &app.palette;
    let plugin = &mut app.plugins[index];
    let error = plugin.error.as_deref();
    match &plugin.output {
        Some(output) if !output.rows.is_empty() => {
            let area = match error {
                Some(error) => {
                    let [line, rest] =
                        Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
                    let message = format!("Refresh failed: {error}");
                    f.render_widget(status_line(message, palette.danger), line);
                    rest
                }
                None => area,
            };
            f.render_stateful_widget(plugin_table(output, palette), area, &mut plugin.table_state);
        }
        output => f.render_widget(plugin_status(output.as_ref(), error, palette), area),
    }
}

/// Render the selected row's `preview` text, keeping its ANSI colors.
pub fn render_plugin_preview(f: &mut Frame, app: &App, area: Rect, index: usize) {
    let row = app.plugins[index].selected_row();
    let title = match row.and_then(|row| row.cells.first()) {
        Some(first) => format!(" {first} "),
        None => " Preview ".to_string(),
    };
    let text = match row {
        Some(row) => row
            .preview
            .as_deref()
            .map_or_else(|| Text::raw("(no preview)"), format::ansi_text),
        None => Text::default(),
    };
    let paragraph = Paragraph::new(text)
        .block(format::panel_block(title, &app.palette))
        .wrap(Wrap { trim: false });
    f.render_widget(paragraph, area);
}

/// Placeholder for a plugin with no rows to show.
fn plugin_status<'a>(
    output: Option<&PluginOutput>,
    error: Option<&str>,
    palette: &ThemePalette,
) -> Paragraph<'a> {
    let (message, color) = match (error, output) {
        (Some(error), _) => (format!("Plugin failed: {error}"), palette.danger),
        (None, None) => ("Loading…".to_string(), palette.dimmed),
        (None, Some(_)) => ("No rows".to_string(), palette.dimmed),
    };
    status_line(message, color).wrap(Wrap { trim: false })
}

fn status_line<'a>(message: String, color: Color) -> Paragraph<'a> {
    Paragraph::new(Line::from(Span::styled(
        format!("  {message}"),
        Style::default().fg(color),
    )))
}

/// Columns size to their widest cell, and the last one takes the rest.
fn plugin_table<'a>(output: &'a PluginOutput, palette: &ThemePalette) -> Table<'a> {
    let last = output.columns.len().saturating_sub(1);
    let constraints: Vec<_> = output
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            if index == last {
                return Constraint::Fill(1);
            }
            let cells = output.rows.iter().filter_map(|row| row.cells.get(index));
            let width = std::iter::once(column)
                .chain(cells)
                .map(|text| text.width())
                .max()
                .unwrap_or(0);
            Constraint::Length(width.clamp(3, 50) as u16)
        })
        .collect();

    let header_style = Style::default().fg(palette.header).bold();
    let header = Row::new(
        output
            .columns
            .iter()
            .map(|column| Cell::from(column.as_str()).style(header_style)),
    );
    let rows = output
        .rows
        .iter()
        .map(|row| Row::new(row.cells.iter().map(|cell| Cell::from(cell.as_str()))));

    Table::new(rows, constraints)
        .header(header)
        .row_highlight_style(Style::default().bg(palette.highlight_row_bg))
        .highlight_symbol(Text::from(Line::from(Span::styled(
            "▌ ",
            Style::default().fg(palette.info),
        ))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ThemeConfig, ThemeMode};
    use ratatui::{Terminal, backend::TestBackend, widgets::TableState};

    fn palette() -> ThemePalette {
        ThemePalette::from_config(&ThemeConfig::default(), ThemeMode::Dark)
    }

    fn lines(width: u16, height: u16, draw: impl FnOnce(&mut Frame)) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(draw).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn rows_render_under_the_plugin_columns() {
        let output: PluginOutput = serde_json::from_str(
            r#"{"columns": ["Title", "Status", "Assignee"], "rows": [
                {"cells": ["LIN-1: Fix", "In Progress", "Sam"]},
                {"cells": ["LIN-22: Docs"]}
            ]}"#,
        )
        .unwrap();
        let palette = palette();
        let mut state = TableState::default().with_selected(Some(1));
        let lines = lines(60, 3, |f| {
            f.render_stateful_widget(plugin_table(&output, &palette), f.area(), &mut state)
        });
        assert_eq!(lines[0], "  Title        Status      Assignee");
        assert_eq!(lines[1], "  LIN-1: Fix   In Progress Sam");
        assert_eq!(lines[2], "▌ LIN-22: Docs");
    }

    #[test]
    fn loading_failure_and_empty_states_are_shown_in_place_of_rows() {
        let palette = palette();
        let empty = PluginOutput {
            columns: vec!["Title".into()],
            rows: Vec::new(),
        };
        let render = |output: Option<&PluginOutput>, error| {
            lines(50, 1, |f| {
                f.render_widget(plugin_status(output, error, &palette), f.area())
            })
            .remove(0)
        };
        assert_eq!(render(None, None), "  Loading…");
        assert_eq!(
            render(None, Some("timed out after 15s")),
            "  Plugin failed: timed out after 15s"
        );
        assert_eq!(render(Some(&empty), None), "  No rows");
    }
}
