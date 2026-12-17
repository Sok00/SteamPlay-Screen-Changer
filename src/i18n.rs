// SPDX-License-Identifier: GPL-3.0-or-later
//! UI language: German when the Windows display language is German, English otherwise.
//! Set the environment variable `SPSC_LANG=de` or `en` to force one (handy for testing).
//!
//! Texts live right in the code as pairs:
//! `tr!("Deutsch", "English")`, or `trf!("… {x} …", "… {x} …")` for formatted text.

use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lang {
    De,
    En,
}

static LANG: OnceLock<Lang> = OnceLock::new();

#[link(name = "kernel32")]
extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
}

fn detect() -> Lang {
    if let Ok(v) = std::env::var("SPSC_LANG") {
        match v.trim().to_ascii_lowercase().as_str() {
            "de" => return Lang::De,
            "en" => return Lang::En,
            _ => {}
        }
    }
    // Primary language id 0x07 = German (de-DE, de-AT, de-CH, ...)
    let id = unsafe { GetUserDefaultUILanguage() };
    if id & 0x3ff == 0x07 {
        Lang::De
    } else {
        Lang::En
    }
}

pub fn lang() -> Lang {
    *LANG.get_or_init(detect)
}

pub fn is_de() -> bool {
    lang() == Lang::De
}

/// Text in the current language: `tr!("Deutsch", "English")`.
macro_rules! tr {
    ($de:expr, $en:expr $(,)?) => {
        if $crate::i18n::is_de() {
            $de
        } else {
            $en
        }
    };
}

/// Formatted text in the current language: `trf!("Hallo {name}", "Hello {name}")`.
macro_rules! trf {
    ($de:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_de() {
            format!($de $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn macros_pick_a_language() {
        let n = 3;
        let s = trf!("{n} Geräte", "{n} devices");
        assert!(s == "3 Geräte" || s == "3 devices");
        let t: &str = tr!("Ja", "Yes");
        assert!(t == "Ja" || t == "Yes");
    }
}
