#[cfg(windows)]
mod collector;
#[cfg(windows)]
mod fixture;
#[cfg(windows)]
mod focus_collector;
#[cfg(windows)]
mod focus_fixture;
#[cfg(windows)]
mod win32;

#[cfg(windows)]
fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match arguments.first().map(String::as_str) {
        Some("run") => collector::Options::parse(&arguments[1..]).and_then(collector::run),
        Some("focus") => {
            focus_collector::Options::parse(&arguments[1..]).and_then(focus_collector::run)
        }
        Some("fixture") => fixture::run(),
        Some("focus-fixture") => focus_fixture::run(),
        _ => Err(format!("{}\n{}", collector::USAGE, focus_collector::USAGE).into()),
    };
    if let Err(error) = result {
        eprintln!("windows-destroy-events: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("windows-destroy-events runs only on Windows.");
    std::process::exit(1);
}
