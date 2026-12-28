#![cfg_attr(windows, windows_subsystem = "windows")]

mod date_field;
mod deployment;
mod engine;
mod env_file;
mod launcher;
mod platforms;

use gpui_kit::component::Theme;
use gpui_kit::*;
use std::{path::PathBuf, rc::Rc};

fn configure_theme(cx: &mut App) {
    Theme::update(cx, |theme| {
        for config in [&mut theme.light_theme, &mut theme.dark_theme] {
            let colors = &mut Rc::make_mut(config).colors;
            colors.primary = Some("#4759c5".into());
            colors.primary_hover = Some("#3d4eb1".into());
            colors.primary_active = Some("#354399".into());
            colors.primary_foreground = Some("#ffffff".into());
            colors.ring = Some("#7888e2".into());
        }
    });
    Theme::change(Theme::global(cx).mode, None, cx);
}

fn main() {
    #[cfg(windows)]
    install_panic_log();

    let parent = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let executable = std::env::current_exe().expect("无法取得 Launcher 路径");
            let bin = executable.parent().unwrap();
            if bin.ends_with("Contents/MacOS") {
                bin.ancestors().nth(3).unwrap().to_path_buf()
            } else {
                bin.to_path_buf()
            }
        });
    application().with_assets(assets::AllAssets).run(move |cx| {
        init(cx);
        configure_theme(cx);
        component::set_locale("zh-CN");
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
        open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1120.), px(780.)),
                    cx,
                ))),
                window_min_size: Some(size(px(900.), px(660.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Backfill  ·  采集工作台".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| launcher::Launcher::new(parent.clone(), window, cx)),
        )
        .expect("无法创建 Launcher 窗口");
    });
}

#[cfg(windows)]
fn install_panic_log() {
    use std::io::Write;

    let path = std::env::temp_dir().join("launcher-gpui-error.log");
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |error| {
        if let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(log, "{error}");
        }
        default_hook(error);
    }));
}
