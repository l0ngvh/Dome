use std::path::PathBuf;

use tracing_chrome::{ChromeLayerBuilder, FlushGuard, TraceStyle};
use tracing_error::ErrorLayer;
use tracing_subscriber::fmt::format::DefaultFields;
use tracing_subscriber::reload::{self, Handle};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Registry, fmt, layer::SubscriberExt};

use crate::config::{LogLevel, paths};

/// The environment variable that names the file to receive a Chrome trace of the spans and
/// events the log filter passes. Unset or empty means no trace.
const CHROME_TRACE_VARIABLE: &str = "DOME_CHROME_TRACE";

pub(crate) struct FileLogger {
    handle: Option<FilterHandle>,
    /// Dropping the guard writes the end of the Chrome trace and flushes it.
    _chrome_trace: Option<FlushGuard>,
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
        let chrome_trace_path = std::env::var_os(CHROME_TRACE_VARIABLE)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        let mut chrome_trace_error = None;
        let (chrome_layer, chrome_trace) = chrome_trace_path
            .as_ref()
            .and_then(|path| {
                std::fs::File::create(path)
                    .map_err(|error| chrome_trace_error = Some(error))
                    .ok()
            })
            .map(|file| {
                ChromeLayerBuilder::new()
                    .writer(file)
                    .include_args(true)
                    // Async style draws each span from its creation to its close, not from each
                    // enter to exit, so a span created on one thread and run on another shows
                    // the time it waited.
                    .trace_style(TraceStyle::Async)
                    .build()
            })
            .unzip();
        tracing_subscriber::registry()
            .with(filter)
            .with(fmt::layer())
            .with(file_layer)
            .with(ErrorLayer::default())
            .with(chrome_layer)
            .init();
        if let Some(error) = file_error {
            tracing::warn!(path = %format!("{log_dir}/dome.log"), %error,
                "File logging unavailable, continuing with console logging");
        }
        if let (Some(path), Some(error)) = (&chrome_trace_path, chrome_trace_error) {
            tracing::warn!(path = %path.display(), %error, "Chrome trace unavailable");
        }
        Self {
            handle,
            _chrome_trace: chrome_trace,
        }
    }
}

type FilterHandle = Handle<EnvFilter, Registry>;

impl Logger for FileLogger {
    fn set_level(&self, level: LogLevel) {
        if let Some(h) = &self.handle
            && let Err(error) = h.reload(make_filter(level))
        {
            tracing::warn!(level = level.as_str(), %error, "Log filter reload failed");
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
