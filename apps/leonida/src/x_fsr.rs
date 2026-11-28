//! `LEONIDA_X_FSR=1` (off by default; the opt-in amd profile sets it): on
//! Series X, where the title uses its own temporal pass and never loads its
//! upscaler, it is made to render through its FidelityFX path as for DLSS
//! (`crate::upscaler_path`, every site checked against the known build
//! first, nothing written on another), so that AMD's PC FidelityFX DLL
//! (`LEONIDA_FSR_DLL`) upscales it. `LEONIDA_X_FSR_QUALITY` picks the scale:
//! quality (default), balanced, performance or ultraperformance.
//!
//! Only with the PC DLL loaded and an upscaler context made on this PC's
//! card first: the title's own upscaler takes no Series X size, and the
//! title stops at its first upscaling without one. Nothing when DLSS
//! upscales already.
//!
//! Ported from PastiiJay/klbf-lab fa0cfe7 and fd62f4e by PastiiJay
//! (`KLBF_X_FSR`, `KLBF_X_FSR_QUALITY`), on the base's own path patch.

use leonida_hle::streamline::{self, Mode, fsr_dll};

use crate::Console;

/// The mode `LEONIDA_X_FSR_QUALITY` names (empty: quality), and why it is
/// not used if it is not one. DLAA is refused: at the scale 1.0 the Series
/// X memory plan overflows (klbf-lab fa0cfe7).
fn quality(value: Option<&str>) -> (Mode, Option<String>) {
    let value = value.unwrap_or("").trim();
    if value.is_empty() {
        return (Mode::Quality, None);
    }
    match Mode::from_name(value) {
        Some(Mode::Dlaa) | None => (
            Mode::Quality,
            Some(format!(
                "LEONIDA_X_FSR_QUALITY={value}: expected quality, balanced, performance or \
                 ultraperformance; quality is used"
            )),
        ),
        Some(mode) => (mode, None),
    }
}

/// The scale to patch the title's scene to for FSR on Series X, if
/// `LEONIDA_X_FSR=1` asks for it and it can run. Says why not otherwise.
pub fn mode(console: &Console) -> Option<Mode> {
    if std::env::var_os("LEONIDA_X_FSR").is_none_or(|v| v != "1") {
        return None;
    }
    if !matches!(console, Console::SeriesX) {
        println!(
            "fsr            LEONIDA_X_FSR is for Series X (Series S uses LEONIDA_FSR_DLL alone)"
        );
        return None;
    }
    if streamline::upscaling() {
        println!("fsr            LEONIDA_X_FSR left aside: DLSS upscales");
        return None;
    }
    if !fsr_dll::asked() {
        println!(
            "fsr            LEONIDA_X_FSR=1 needs LEONIDA_FSR_DLL (AMD's PC FidelityFX DLLs, \
             your own copy): the title's own temporal pass is used"
        );
        return None;
    }
    let value = std::env::var("LEONIDA_X_FSR_QUALITY").ok();
    let (mode, why) = quality(value.as_deref());
    if let Some(why) = why {
        println!("fsr            {why}");
    }
    match fsr_dll::probe() {
        Ok(()) => Some(mode),
        Err(why) => {
            println!(
                "fsr            AMD FSR cannot start on this PC ({why}): the title's own \
                 temporal pass is used"
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quality_names_a_mode_and_never_native() {
        assert!(matches!(quality(None), (Mode::Quality, None)));
        assert!(matches!(quality(Some(" ")), (Mode::Quality, None)));
        assert!(matches!(quality(Some("Balanced")), (Mode::Balanced, None)));
        assert!(matches!(quality(Some("performance")), (Mode::Performance, None)));
        assert!(matches!(quality(Some("ultraperformance")), (Mode::UltraPerformance, None)));
        assert!(matches!(quality(Some("dlaa")), (Mode::Quality, Some(_))));
        assert!(matches!(quality(Some("ultra")), (Mode::Quality, Some(_))));
    }
}
