//! Softfern Tasks desktop entry point.

use std::sync::Mutex;

use softfern_tasks::app::{self, App};
use softfern_tasks::paths::AppPaths;
use tracing_subscriber::EnvFilter;

fn init_logging(paths: &AppPaths) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new("info,wgpu=warn,naga=warn,iced_wgpu=warn,cosmic_text=warn")
    });
    let file = paths
        .log_file
        .parent()
        .map(std::fs::create_dir_all)
        .and_then(Result::ok)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&paths.log_file)
                .ok()
        });
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false);
    match file {
        Some(file) => builder.with_writer(Mutex::new(file)).init(),
        None => builder.with_writer(std::io::stderr).init(),
    }
}

fn main() -> iced::Result {
    init_logging(&AppPaths::resolve());
    tracing::info!(
        version = softfern_tasks::VERSION,
        "starting {}",
        softfern_tasks::APP_NAME
    );

    iced::application(app::boot, App::update, softfern_tasks::ui::view)
        .title(App::title)
        .subscription(App::subscription)
        .theme(App::iced_theme)
        .window(iced::window::Settings {
            size: iced::Size::new(1160.0, 760.0),
            min_size: Some(iced::Size::new(720.0, 520.0)),
            position: iced::window::Position::Centered,
            ..iced::window::Settings::default()
        })
        .run()
}
