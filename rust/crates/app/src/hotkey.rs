//! Global shortcut that opens / closes the menu bar panel (ADR 0071). Registered from Rust only – the web view has no
//! access to the plugin (no capability), it only stores the text in `settings.json` → `panel.hotkey`.

use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, Modifiers, Shortcut, ShortcutState};

/// The setting's text → a shortcut; empty = none. A shortcut needs ⌘ / Ctrl / ⌥ (Alt): a plain or Shift-only key
/// would take that key from every other app.
pub fn parse(text: &str) -> Result<Option<Shortcut>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let shortcut: Shortcut = text
        .parse()
        .map_err(|e| format!("“{}” is no keyboard shortcut: {e}", text.escape_debug()))?;
    if !shortcut
        .mods
        .intersects(Modifiers::SUPER | Modifiers::CONTROL | Modifiers::ALT)
    {
        return Err("A shortcut needs ⌘, Ctrl or ⌥ (Alt) – a key alone would be taken from every other app".to_owned());
    }
    Ok(Some(shortcut))
}

/// Replaces the registered shortcut with `text` (empty = none). Call it off the main thread: the plugin waits for the
/// main thread to register.
pub fn apply(app: &AppHandle, text: &str) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    let _ = shortcuts.unregister_all();
    let Some(shortcut) = parse(text)? else {
        return Ok(());
    };
    shortcuts
        .on_shortcut(shortcut, |app, _, event| {
            if event.state == ShortcutState::Pressed {
                crate::tray::toggle_panel_by_shortcut(app);
            }
        })
        .map_err(|e| format!("The shortcut {text} could not be registered – another app may use it already ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_need_a_command_modifier() {
        assert!(parse("").is_ok_and(|s| s.is_none()));
        assert!(parse("  ").is_ok_and(|s| s.is_none()));
        assert!(parse("Alt+CommandOrControl+M").is_ok_and(|s| s.is_some()));
        assert!(parse("Ctrl+Shift+Space").is_ok_and(|s| s.is_some()));
        assert!(parse("M").is_err(), "a key alone");
        assert!(parse("Shift+M").is_err(), "Shift alone types a capital letter");
        assert!(parse("Ctrl+Nonsense").is_err());
        assert!(parse("Ctrl+M+Shift").is_err(), "wrong order");
    }
}
