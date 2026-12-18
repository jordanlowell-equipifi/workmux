//! Dashboard tabs backed by an external command (`dashboard.plugins`).

use ratatui::widgets::TableState;

use crate::config::PluginConfig;

/// Runtime state of one plugin tab.
pub struct PluginState {
    pub config: PluginConfig,
    pub table_state: TableState,
}

impl PluginState {
    pub fn new(config: PluginConfig) -> Self {
        Self {
            config,
            table_state: TableState::default(),
        }
    }
}
