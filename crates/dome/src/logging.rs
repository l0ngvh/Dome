use tracing_error::ErrorLayer;
use tracing_subscriber::fmt::format::DefaultFields;
use tracing_subscriber::reload::{self, Handle};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Registry, fmt, layer::SubscriberExt};

use crate::config::{LogLevel, paths};

#[derive(Clone)]
pub(crate) struct FileLogger {
    handle: Option<FilterHandle>,
}

pub(crate) trait Logger {
    fn set_level(&self, level: LogLevel);
}

impl FileLogger {
    /// When `RUST_LOG` holds a valid filter, that filter applies and `set_level` on the
    /// returned logger has no effect.
    pub(crate) fn init() -> Self {
        let (filter, handle) = match EnvFilter::try_from_default_env() {
            Ok(f) => (reload::Layer::new(f).0, None),
            Err(_) => {
                let (layer, h) = reload::Layer::new(make_filter(LogLevel::Info));
                (layer, Some(h))
            }
        };
        let log_dir = paths::log_dir();
        let mut file_error = None;
        let file_layer = std::fs::create_dir_all(&log_dir)
            .and_then(|_| std::fs::File::create(format!("{log_dir}/dome.log")))
            .map_err(|error| file_error = Some(error))
            .ok()
            .map(|f| {
                fmt::layer()
                    .fmt_fields(FileFields(DefaultFields::new()))
                    .with_ansi(false)
                    .with_writer(std::sync::Mutex::new(f))
            });
        tracing_subscriber::registry()
            .with(filter)
            .with(fmt::layer())
            .with(file_layer)
            .with(ErrorLayer::default())
            .init();
        if let Some(error) = file_error {
            tracing::warn!(operation = "initialize_file_logger", path = %format!("{log_dir}/dome.log"), %error,
                "File logging unavailable, continuing with console logging");
        }
        Self { handle }
    }
}

type FilterHandle = Handle<EnvFilter, Registry>;

impl Logger for FileLogger {
    fn set_level(&self, level: LogLevel) {
        if let Some(h) = &self.handle
            && let Err(error) = h.reload(make_filter(level))
        {
            tracing::warn!(operation = "set_log_level", level = level.as_str(), %error, "Log filter reload failed");
        }
    }
}

fn make_filter(level: LogLevel) -> EnvFilter {
    EnvFilter::new(format!("off,dome={}", level.as_str()))
}

// With the stdout layer's formatter type, the file layer would reuse the stdout layer's
// cached span fields, ANSI escape codes included.
struct FileFields(DefaultFields);

impl<'writer> fmt::FormatFields<'writer> for FileFields {
    fn format_fields<R: tracing_subscriber::field::RecordFields>(
        &self,
        writer: fmt::format::Writer<'writer>,
        fields: R,
    ) -> std::fmt::Result {
        self.0.format_fields(writer, fields)
    }
}
