//! Dashboard tabs backed by an external command (`dashboard.plugins`).

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ratatui::widgets::TableState;
use serde::Deserialize;

use crate::config::PluginConfig;
use crate::remote::transport::run_bounded;

use super::super::ansi::strip_ansi_escapes;
use super::App;
use super::types::{AppEvent, DashboardTab};

/// What a plugin command prints on stdout.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginOutput {
    pub columns: Vec<String>,
    pub rows: Vec<PluginRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginRow {
    pub cells: Vec<String>,
    /// Text for the preview pane while the row is selected. May hold ANSI colors.
    pub preview: Option<String>,
    /// Shell command run when Enter is pressed on the row.
    pub on_enter: Option<String>,
}

/// Runtime state of one plugin tab.
pub struct PluginState {
    pub config: PluginConfig,
    /// Latest run: the parsed output or why it failed. `None` before the
    /// first run finishes.
    pub result: Option<Result<PluginOutput, String>>,
    pub table_state: TableState,
    /// Start of the latest run. `None` means a run is due now.
    last_fetch: Option<Instant>,
    /// A run is in flight. Only the UI thread reads or writes it.
    fetching: bool,
}

impl PluginState {
    pub fn new(config: PluginConfig) -> Self {
        Self {
            config,
            result: None,
            table_state: TableState::default(),
            last_fetch: None,
            fetching: false,
        }
    }

    /// Rows of the latest successful run.
    pub fn rows(&self) -> &[PluginRow] {
        match &self.result {
            Some(Ok(output)) => &output.rows,
            _ => &[],
        }
    }

    fn fetch_due(&self) -> bool {
        self.last_fetch
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(self.config.interval_secs))
    }

    fn finish_fetch(&mut self, result: Result<PluginOutput, String>) {
        self.fetching = false;
        self.result = Some(result);
        // Rows carry no identity, so keep the cursor's position, clamped.
        let count = self.rows().len();
        let selected = match self.table_state.selected() {
            _ if count == 0 => None,
            Some(index) => Some(index.min(count - 1)),
            None => Some(0),
        };
        self.table_state.select(selected);
    }
}

impl App {
    /// Run plugin `index` in the background unless a run is in flight.
    pub(super) fn spawn_plugin_fetch(&mut self, index: usize) {
        let plugin = &mut self.plugins[index];
        if plugin.fetching {
            return;
        }
        plugin.fetching = true;
        plugin.last_fetch = Some(Instant::now());
        let tx = self.event_tx.clone();
        let command = plugin.config.command.clone();
        let timeout = Duration::from_secs(plugin.config.timeout_secs);
        std::thread::spawn(move || {
            let _ = tx.send(AppEvent::PluginOutput(index, run(&command, timeout)));
        });
    }

    /// Rerun the open plugin tab once its interval has passed.
    pub(super) fn refresh_active_plugin(&mut self) {
        if let DashboardTab::Plugin(index) = self.active_tab
            && self.plugins[index].fetch_due()
        {
            self.spawn_plugin_fetch(index);
        }
    }

    pub(super) fn apply_plugin_output(
        &mut self,
        index: usize,
        result: Result<PluginOutput, String>,
    ) {
        if let Some(plugin) = self.plugins.get_mut(index) {
            plugin.finish_fetch(result);
        }
    }
}

/// Run a plugin command with `sh -c` and parse what it prints.
fn run(command: &str, timeout: Duration) -> Result<PluginOutput, String> {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(command);
    // stdin is null so the command cannot read keystrokes meant for the
    // dashboard. shortcut: a timeout kills only `sh`, so the rest of a
    // pipeline runs on until it exits; kill the process group if that bites.
    let output = run_bounded(cmd, Stdio::null(), Some(timeout))
        .map_err(|e| format!("{e:#}"))?
        .ok_or_else(|| format!("timed out after {timeout:?}"))?;
    if !output.success() {
        let status = output.status.map_or_else(
            || "killed by a signal".to_string(),
            |code| format!("exited with status {code}"),
        );
        return Err(with_stderr_tail(status, &output.stderr));
    }
    parse_output(&output.stdout)
}

/// Parse plugin stdout. Column names and cells are drawn as plain text, so
/// ANSI escapes and control characters from the plugin are removed.
fn parse_output(stdout: &[u8]) -> Result<PluginOutput, String> {
    let mut output: PluginOutput =
        serde_json::from_slice(stdout).map_err(|e| format!("invalid JSON: {e}"))?;
    let cells = output.rows.iter_mut().flat_map(|row| row.cells.iter_mut());
    for text in output.columns.iter_mut().chain(cells) {
        *text = plain_line(text);
    }
    Ok(output)
}

/// Append the last non-empty line of `stderr` to `message`.
pub(super) fn with_stderr_tail(message: String, stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    match stderr.lines().map(str::trim).rfind(|line| !line.is_empty()) {
        Some(line) => format!("{message}: {}", plain_line(line)),
        None => message,
    }
}

/// `text` as one line of printable characters.
fn plain_line(text: &str) -> String {
    strip_ansi_escapes(text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[&str], preview: Option<&str>, on_enter: Option<&str>) -> PluginRow {
        PluginRow {
            cells: cells.iter().map(|cell| cell.to_string()).collect(),
            preview: preview.map(str::to_string),
            on_enter: on_enter.map(str::to_string),
        }
    }

    #[test]
    fn parses_rows_with_and_without_optional_fields() {
        let output = parse_output(
            br#"{"columns": ["Title", "Status"], "rows": [
                {"cells": ["LIN-1: Fix", "Todo"], "preview": "body", "on_enter": "workmux add lin-1"},
                {"cells": ["LIN-2: Docs", "Done"]}
            ]}"#,
        )
        .unwrap();
        assert_eq!(output.columns, ["Title", "Status"]);
        assert_eq!(
            output.rows,
            [
                row(
                    &["LIN-1: Fix", "Todo"],
                    Some("body"),
                    Some("workmux add lin-1")
                ),
                row(&["LIN-2: Docs", "Done"], None, None),
            ]
        );
    }

    #[test]
    fn rejects_invalid_json_and_wrong_types() {
        for stdout in [
            "not json",
            "",
            r#"{"columns": "Title", "rows": []}"#,
            r#"{"columns": ["Title"], "rows": [{"cells": [1]}]}"#,
            r#"{"columns": ["Title"], "rows": [{"cells": ["a"], "on_enter": true}]}"#,
            r#"{"columns": ["Title"]}"#,
        ] {
            let error = parse_output(stdout.as_bytes()).unwrap_err();
            assert!(error.starts_with("invalid JSON: "), "{stdout:?}: {error}");
        }
    }

    #[test]
    fn cells_and_columns_are_drawn_as_plain_text() {
        let output = parse_output(
            br#"{"columns": ["\u001b[1mTitle\u001b[0m"], "rows": [{"cells": ["a\nb\tc\u001b[31m!"], "preview": "\u001b[31mred"}]}"#,
        )
        .unwrap();
        assert_eq!(output.columns, ["Title"]);
        assert_eq!(output.rows[0].cells, ["a b c!"]);
        // The preview keeps its colors for the ANSI-aware preview pane.
        assert_eq!(output.rows[0].preview.as_deref(), Some("\u{1b}[31mred"));
    }

    #[test]
    fn runs_command_and_parses_stdout() {
        let output = run(
            r#"echo '{"columns": ["A"], "rows": [{"cells": ["x"]}]}'"#,
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(output.rows, [row(&["x"], None, None)]);
    }

    #[test]
    fn large_output_is_not_mistaken_for_a_timeout() {
        // More than a pipe buffer: the command blocks unless stdout is drained.
        let command = r#"printf '{"columns":["A"],"rows":[{"cells":["%s"]}]}' "$(head -c 200000 /dev/zero | tr '\0' x)""#;
        let output = run(command, Duration::from_secs(10)).unwrap();
        assert_eq!(output.rows[0].cells[0].len(), 200_000);
    }

    #[test]
    fn failures_are_reported_not_raised() {
        assert_eq!(
            run(
                "echo partial; echo first >&2; echo oops >&2; exit 3",
                Duration::from_secs(5)
            ),
            Err("exited with status 3: oops".into())
        );
        assert_eq!(
            run("exit 1", Duration::from_secs(5)),
            Err("exited with status 1".into())
        );
        assert_eq!(
            run("sleep 5", Duration::from_millis(200)),
            Err("timed out after 200ms".into())
        );
        assert!(
            run("echo '{}'", Duration::from_secs(5))
                .unwrap_err()
                .starts_with("invalid JSON: ")
        );
    }

    fn state() -> PluginState {
        PluginState::new(PluginConfig {
            name: "Linear".into(),
            command: "true".into(),
            interval_secs: 60,
            timeout_secs: 15,
        })
    }

    fn output(rows: usize) -> PluginOutput {
        PluginOutput {
            columns: vec!["A".into()],
            rows: (0..rows).map(|_| row(&["x"], None, None)).collect(),
        }
    }

    #[test]
    fn a_new_plugin_is_due_and_a_run_resets_its_interval() {
        let mut plugin = state();
        assert!(plugin.fetch_due());
        plugin.last_fetch = Some(Instant::now());
        assert!(!plugin.fetch_due());
    }

    #[test]
    fn selection_survives_refreshes_within_the_new_rows() {
        let mut plugin = state();
        plugin.finish_fetch(Ok(output(3)));
        assert_eq!(plugin.table_state.selected(), Some(0));
        plugin.table_state.select(Some(2));
        plugin.finish_fetch(Ok(output(2)));
        assert_eq!(plugin.table_state.selected(), Some(1));
        plugin.finish_fetch(Err("timed out after 15s".into()));
        assert_eq!(plugin.table_state.selected(), None);
        assert!(plugin.rows().is_empty());
    }
}
