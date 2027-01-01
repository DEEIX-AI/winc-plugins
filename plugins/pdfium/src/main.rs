mod annotations;
mod engine;
mod fonts;
mod lettering;
mod model;
mod native;
mod protocol;
mod sample;
mod text;
mod worker;

fn main() {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|v| v.to_str()) {
        Some("--worker") => worker::run(args.next().is_some_and(|v| v == "text-marks")),
        Some("--selftest") => protocol::selftest::run(args.next().map(Into::into)),
        _ => protocol::serve(),
    }
}
