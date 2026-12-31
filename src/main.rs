#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod log_manager;
mod macro_manager;
mod serial_session;
mod split_tree;
mod terminal;
mod terminal_widget;
mod ui_theme;

use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontTweak};

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Serial Console")
            .with_inner_size([1220.0, 760.0])
            .with_min_inner_size([600.0, 380.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Serial Console",
        options,
        Box::new(|cc| {
            ui_theme::apply_light_theme(&cc.egui_ctx);
            configure_fonts(&cc.egui_ctx);
            Ok(Box::new(app::SerialConsoleApp::new(cc)))
        }),
    )
}

/// Loads harmonious platform-native UI sans, Regular monospace, and baseline-aligned CJK fallback fonts.
fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    // 1. Native proportional UI sans-serif so English/digits match OS UI weight instead of thin Ubuntu-Light.
    let ui_sans_candidates: &[&str] = &[
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/SFNS.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/HelveticaNeue.ttc",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\segoeui.ttf",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ];

    for path in ui_sans_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("sys_ui".to_owned(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "sys_ui".to_owned());
            break;
        }
    }

    // 2. Native Regular-weight monospace font (prefer Menlo over SFNSMono Light on macOS for crisp light-theme contrast).
    let mono_candidates: &[&str] = &[
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Menlo.ttc",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/SFNSMono.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Monaco.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\consola.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\lucon.ttf",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
    ];

    for path in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("sys_mono".to_owned(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "sys_mono".to_owned());
            break;
        }
    }

    // 3. CJK fallback tuned with optical scale & baseline offset so Chinese and Latin blend seamlessly.
    let cjk_candidates: &[(&str, FontTweak)] = &[
        #[cfg(target_os = "macos")]
        (
            "/System/Library/Fonts/PingFang.ttc",
            FontTweak {
                scale: 0.96,
                y_offset_factor: -0.01,
                ..Default::default()
            },
        ),
        #[cfg(target_os = "macos")]
        (
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            FontTweak {
                scale: 0.92,
                y_offset_factor: -0.02,
                ..Default::default()
            },
        ),
        #[cfg(target_os = "macos")]
        (
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            FontTweak {
                scale: 0.95,
                y_offset_factor: 0.0,
                ..Default::default()
            },
        ),
        #[cfg(target_os = "macos")]
        (
            "/System/Library/Fonts/STHeiti Medium.ttc",
            FontTweak {
                scale: 0.93,
                y_offset_factor: -0.02,
                ..Default::default()
            },
        ),
        #[cfg(target_os = "windows")]
        (
            r"C:\Windows\Fonts\msyh.ttc",
            FontTweak {
                scale: 0.96,
                y_offset_factor: -0.01,
                ..Default::default()
            },
        ),
        #[cfg(target_os = "windows")]
        (r"C:\Windows\Fonts\simhei.ttf", FontTweak::default()),
        #[cfg(target_os = "windows")]
        (r"C:\Windows\Fonts\simsun.ttc", FontTweak::default()),
        #[cfg(target_os = "linux")]
        (
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            FontTweak {
                scale: 0.95,
                y_offset_factor: -0.01,
                ..Default::default()
            },
        ),
        #[cfg(target_os = "linux")]
        (
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            FontTweak::default(),
        ),
        #[cfg(target_os = "linux")]
        (
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            FontTweak::default(),
        ),
    ];

    for (path, tweak) in cjk_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut font_data = FontData::from_owned(bytes);
            font_data.tweak = *tweak;
            fonts
                .font_data
                .insert("sys_cjk".to_owned(), Arc::new(font_data));

            // Insert CJK right after the primary system font so it supersedes egui's bundled fallback.
            let prop_list = fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default();
            let prop_idx = usize::min(1, prop_list.len());
            prop_list.insert(prop_idx, "sys_cjk".to_owned());

            let mono_list = fonts.families.entry(FontFamily::Monospace).or_default();
            let mono_idx = usize::min(1, mono_list.len());
            mono_list.insert(mono_idx, "sys_cjk".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_fonts_load_and_measure_cjk() {
        let ctx = egui::Context::default();
        configure_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let w_ascii = ctx.fonts(|f| f.glyph_width(&egui::FontId::monospace(14.0), 'W'));
            let w_cjk = ctx.fonts(|f| f.glyph_width(&egui::FontId::proportional(14.0), '串'));
            let w_cjk_mono = ctx.fonts(|f| f.glyph_width(&egui::FontId::monospace(14.0), '串'));
            assert!(w_ascii > 0.0, "ASCII monospace glyph width should be positive");
            assert!(
                w_cjk > w_ascii * 1.15,
                "CJK proportional glyph width ({w_cjk}) should be full-width (> {w_ascii})"
            );
            assert!(
                w_cjk_mono > w_ascii * 1.15,
                "CJK monospace fallback glyph width ({w_cjk_mono}) should be full-width"
            );
        });
    }
}
