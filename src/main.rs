use clap::Parser;
use rustmetrics::{config::is_config_error, run, Args, RunStatus};

fn main() {
    let args = Args::parse();
    match run(args) {
        Ok(RunStatus::Ok) => {}
        Ok(RunStatus::ThresholdViolations) => std::process::exit(1),
        Err(err) => {
            eprintln!("error: {err:#}");
            let code = if is_config_error(&err) { 2 } else { 1 };
            std::process::exit(code);
        }
    }
}
