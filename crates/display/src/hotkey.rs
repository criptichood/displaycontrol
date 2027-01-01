//! Accelerator parsing shared by the macOS Carbon global-hotkey registrar.
//!
//! Accepts strings such as `Option+P`, `Alt+P`, `Cmd+Option+Shift+R` or
//! `Control+Shift+P`. Modifiers are mapped to Carbon's `RegisterEventHotKey`
//! masks and keys to virtual key codes.

/// Carbon modifier masks used by `RegisterEventHotKey`.
pub const MOD_CMD: u32 = 256;
pub const MOD_SHIFT: u32 = 512;
pub const MOD_OPTION: u32 = 2048;
pub const MOD_CONTROL: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub key_code: u32,
    pub modifiers: u32,
}

/// Validates an accelerator string. An empty string disables the hotkey.
pub fn validate_hotkey(accelerator: &str) -> Result<(), String> {
    if accelerator.trim().is_empty() {
        return Ok(());
    }
    parse_hotkey(accelerator).map(|_| ())
}

pub fn parse_hotkey(accelerator: &str) -> Result<ParsedHotkey, String> {
    let trimmed = accelerator.trim();
    if trimmed.is_empty() {
        return Err("hotkey is empty".to_string());
    }

    let tokens: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    if tokens.len() < 2 {
        return Err(format!(
            "hotkey '{accelerator}' needs at least one modifier and a key"
        ));
    }

    let mut modifiers = 0u32;
    for raw in &tokens[..tokens.len() - 1] {
        match raw.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "super" | "commandorcontrol" | "cmdorctrl" => modifiers |= MOD_CMD,
            "opt" | "option" | "alt" => modifiers |= MOD_OPTION,
            "shift" => modifiers |= MOD_SHIFT,
            "ctrl" | "control" => modifiers |= MOD_CONTROL,
            other => {
                return Err(format!(
                    "unknown modifier '{other}' in hotkey '{accelerator}'"
                ))
            }
        }
    }
    if modifiers == 0 {
        return Err(format!(
            "hotkey '{accelerator}' needs at least one modifier"
        ));
    }

    let key = *tokens.last().unwrap_or(&"");
    let key_code = key_code(key)
        .ok_or_else(|| format!("unknown key '{key}' in hotkey '{accelerator}'"))?;
    Ok(ParsedHotkey {
        key_code,
        modifiers,
    })
}

fn key_code(key: &str) -> Option<u32> {
    match key.to_ascii_uppercase().as_str() {
        "A" => Some(0x00),
        "S" => Some(0x01),
        "D" => Some(0x02),
        "F" => Some(0x03),
        "H" => Some(0x04),
        "G" => Some(0x05),
        "Z" => Some(0x06),
        "X" => Some(0x07),
        "C" => Some(0x08),
        "V" => Some(0x09),
        "B" => Some(0x0b),
        "Q" => Some(0x0c),
        "W" => Some(0x0d),
        "E" => Some(0x0e),
        "R" => Some(0x0f),
        "Y" => Some(0x10),
        "T" => Some(0x11),
        "1" => Some(0x12),
        "2" => Some(0x13),
        "3" => Some(0x14),
        "4" => Some(0x15),
        "6" => Some(0x16),
        "5" => Some(0x17),
        "=" | "EQUAL" | "PLUS" => Some(0x18),
        "9" => Some(0x19),
        "7" => Some(0x1a),
        "-" | "MINUS" => Some(0x1b),
        "8" => Some(0x1c),
        "0" => Some(0x1d),
        "]" | "BRACKETRIGHT" => Some(0x1e),
        "O" => Some(0x1f),
        "U" => Some(0x20),
        "[" | "BRACKETLEFT" => Some(0x21),
        "I" => Some(0x22),
        "P" => Some(0x23),
        "ENTER" | "RETURN" => Some(0x24),
        "L" => Some(0x25),
        "J" => Some(0x26),
        "'" | "QUOTE" => Some(0x27),
        "K" => Some(0x28),
        ";" | "SEMICOLON" => Some(0x29),
        "\\" | "BACKSLASH" => Some(0x2a),
        "," | "COMMA" => Some(0x2b),
        "/" | "SLASH" => Some(0x2c),
        "N" => Some(0x2d),
        "M" => Some(0x2e),
        "." | "PERIOD" => Some(0x2f),
        "TAB" => Some(0x30),
        "SPACE" => Some(0x31),
        "`" | "BACKQUOTE" => Some(0x32),
        "BACKSPACE" | "DELETE" => Some(0x33),
        "ESCAPE" | "ESC" => Some(0x35),
        "F1" => Some(0x7a),
        "F2" => Some(0x78),
        "F3" => Some(0x63),
        "F4" => Some(0x76),
        "F5" => Some(0x60),
        "F6" => Some(0x61),
        "F7" => Some(0x62),
        "F8" => Some(0x64),
        "F9" => Some(0x65),
        "F10" => Some(0x6d),
        "F11" => Some(0x67),
        "F12" => Some(0x6f),
        "LEFT" | "ARROWLEFT" => Some(0x7b),
        "RIGHT" | "ARROWRIGHT" => Some(0x7c),
        "DOWN" | "ARROWDOWN" => Some(0x7d),
        "UP" | "ARROWUP" => Some(0x7e),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_accelerators() {
        let profile = parse_hotkey("Option+P").unwrap();
        assert_eq!(profile.key_code, 0x23);
        assert_eq!(profile.modifiers, MOD_OPTION);

        let restore = parse_hotkey("Cmd+Option+Shift+R").unwrap();
        assert_eq!(restore.key_code, 0x0f);
        assert_eq!(restore.modifiers, MOD_CMD | MOD_OPTION | MOD_SHIFT);
    }

    #[test]
    fn rejects_invalid_accelerators() {
        assert!(validate_hotkey("").is_ok());
        assert!(parse_hotkey("P").is_err());
        assert!(parse_hotkey("Option+NotAKey").is_err());
        assert!(parse_hotkey("Hyper+P").is_err());
    }
}
