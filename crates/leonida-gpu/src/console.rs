//! Which console the title runs on. Titles pick settings (resolution,
//! memory budgets) by it, so the user chooses; Series X unless told.

use std::sync::atomic::{AtomicBool, Ordering};

const GIB: usize = 1 << 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Console {
    #[default]
    SeriesX,
    SeriesS,
}

impl Console {
    /// Title memory in bytes: (GPU-optimal, standard). Series X in the
    /// advanced configuration; Series S has one range, counted as standard
    /// (7,776 MiB, the published console-mode figure).
    // shortcut: later system updates gave Series S titles more (amount not
    // published here); the title sizes nothing from this figure
    // (it goes by the device type), so update it if a title does.
    pub const fn title_memory(self) -> (usize, usize) {
        match self {
            Console::SeriesX => (10 * GIB, 7 * GIB / 2),
            Console::SeriesS => (0, 7_776 << 20),
        }
    }

    /// The GPU's pipe configuration, which the addresses of the XOR swizzle
    /// modes follow (textures the title's CPU reads or writes in one).
    pub const fn pipes(self) -> leonida_formats::texture::Pipes {
        match self {
            Console::SeriesX => leonida_formats::texture::Pipes::SERIES_X,
            Console::SeriesS => leonida_formats::texture::Pipes::SERIES_S,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Console::SeriesX => "Xbox Series X",
            Console::SeriesS => "Xbox Series S",
        }
    }
}

static SERIES_S: AtomicBool = AtomicBool::new(false);

/// Set before the title starts.
pub fn set(console: Console) {
    SERIES_S.store(console == Console::SeriesS, Ordering::Relaxed);
}

pub fn current() -> Console {
    if SERIES_S.load(Ordering::Relaxed) {
        Console::SeriesS
    } else {
        Console::SeriesX
    }
}

/// The pipe configuration the layer's texture layouts (and `leonida-hle`'s
/// texture computer) address the pipe and bank XOR swizzle modes with, or
/// `None` to leave those without addressing.
///
/// `LEONIDA_XOR_ADDRESS=1` turns it on: the ocean height map the title's CPU
/// reads back is in an XOR mode, so without it the copy back cannot tile it
/// and boats sit on the sea bed. Off by default until measured, because
/// wrong addressing would garble every texture copied in an XOR mode.
pub fn xor_pipes() -> Option<leonida_formats::texture::Pipes> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| xor_address_on(std::env::var("LEONIDA_XOR_ADDRESS").ok()));
    on.then(|| current().pipes())
}

fn xor_address_on(value: Option<String>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_xor_address_switch_is_off_unless_set_to_1() {
        assert!(!xor_address_on(None));
        assert!(!xor_address_on(Some("0".into())));
        assert!(!xor_address_on(Some(String::new())));
        assert!(xor_address_on(Some("1".into())));
        assert_eq!(Console::SeriesS.pipes().pipes_log2, 3);
        assert_eq!(Console::SeriesX.pipes().pipes_log2, 5);
    }
}
